//! A database of a test's own on the server the tests run on, with none of a test's own transaction around what is done in it: what
//! one session holds, another waits for, and what one keeps, another sees.

use laravel::db::{self, AssertSqlSafe};
use laravel::foundation::{Application, ApplicationBuilder};
use laravel::model;
use laravel::testing::prelude::*;

use super::{Account, database, driver, migrations};

async fn run(sql: String) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql))
        .unprepared()
        .await
        .map(drop)
}

/// Drops the database `name`, whoever is still connected: PostgreSQL has to be told so, and has words for it from 13 on.
async fn drops(name: &str) -> laravel::Result<()> {
    if driver() == "postgres" {
        let others = format!("select pg_terminate_backend(pid) from pg_stat_activity where datname = '{name}'");
        run(others).await?;
    }

    run(format!("drop database if exists {name}")).await
}

/// The host application, on the database at `url`, as it is served: in the environment `testing` a change of the admin's
/// is a part of a test's transaction.
fn on(connection: &str, url: String) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_ENV", "staging")
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", url)
        .with_migrations(migrations())
        .with_auth(|auth, _| {
            auth.session::<model::Users<Account>>();
        })
        .with_providers(|providers| {
            providers.add(otwdesign_admin::service_provider::<Account>());
            providers.add(otwdesign_content::service_provider::<Account>());
        })
}

/// Runs `test` with the host application on a database `name` that is made for it and dropped after it. The server is
/// reached at the address that `by_way_of` gives for its own. On SQLite, which has no sessions, nothing is run.
pub async fn with_a_database(
    name: &str,
    by_way_of: impl FnOnce(&str) -> String,
    test: impl AsyncFn(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    with_a_site(name, by_way_of, |app| app, test).await
}

/// The same with an application that has what `has` gives it.
pub async fn with_a_site(
    name: &str,
    by_way_of: impl FnOnce(&str) -> String,
    has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder,
    test: impl AsyncFn(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    let (connection, url) = database();
    if connection == "sqlite" {
        eprintln!("One writer at a time on SQLite: this test runs on PostgreSQL, MySQL and MariaDB.");
        return Ok(());
    }
    let there = on(&connection, url.clone()).create();
    let made = there.scope(async || {
        drops(name).await?;

        run(format!("create database {name}")).await
    });
    made.await?;
    let (user, rest) = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split_once('@'))
        .expect("a user");
    let host = by_way_of(rest.split('/').next().expect("a host"));
    let plain = if connection == "postgres" {
        "sslmode=disable"
    } else {
        "ssl-mode=DISABLED"
    };
    // A connection sends the words of a statement once and its number from then on. Whatever stands in front of the
    // server reads words, so with it every statement is sent in words each time.
    let words = if rest.starts_with(&host) {
        ""
    } else {
        "&statement_cache_capacity=0"
    };
    let app = has(on(
        &connection,
        format!("{connection}://{user}@{host}/{name}?{plain}{words}"),
    ))
    .create();
    let ended = app.scope(async || {
        app.command("migrate --force").await.assert_exit_code(0);
        app.command("admin:install").await;

        test(&app).await
    });
    let ended = ended.await;
    app.scope(async || {
        db::manager().shutdown().await;
        Ok::<_, laravel::Error>(())
    })
    .await?;
    there.scope(async || drops(name).await).await?;

    ended
}

/// The same on any database: on SQLite in a file, which has nothing around what is done in it either.
pub async fn with_any_database(
    name: &str,
    test: impl AsyncFn(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    with_any_site(name, |app| app, test).await
}

/// The same with an application that has what `has` gives it.
pub async fn with_any_site(
    name: &str,
    has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder,
    test: impl AsyncFn(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    if driver() != "sqlite" {
        return with_a_site(name, str::to_owned, has, test).await;
    }
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.sqlite"));
    let _ = std::fs::remove_file(&file);
    let app = has(on("sqlite", format!("sqlite://{}?mode=rwc", file.display()))).create();

    app.scope(async || {
        app.command("migrate --force").await.assert_exit_code(0);

        test(&app).await
    })
    .await
}

/// Another copy of the application `app`, on the same database, with what `has` gives it: what one has in memory the
/// other doesn't have.
pub fn another(app: &Application, has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder) -> Application {
    let database = &app.config().database;
    let connection = database.connections[&database.default].clone();

    has(on(&database.default, String::new()))
        .with_config(move |config, _| {
            let name = config.database.default.clone();
            config.database.connections.insert(name, connection);
        })
        .create()
}

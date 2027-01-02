//! A database of a test's own on the server the tests run on, with none of a test's own transaction around what is done in it: what
//! one session holds, another waits for, and what one keeps, another sees.

use std::time::Duration;

use laravel::db::{self, AssertSqlSafe};
use laravel::foundation::{Application, ApplicationBuilder};
use laravel::model;
use laravel::task::sleep;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use otwdesign_content::ContentServiceProvider;
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::{Account, database, driver, migrations};

/// When one of the tests that run at once last asked MySQL or MariaDB who waits.
static ASKED: Mutex<Option<Instant>> = Mutex::const_new(None);

/// How many sessions wait for a lock in this database, on a row or on a table.
///
/// MySQL and MariaDB answer from a copy, which is made anew only once nobody has asked for a tenth of a second. Tests that run at once
/// and ask as each likes would all be told for seconds what was so before any of them waited. So each asks in its turn.
pub async fn waiting() -> laravel::Result<i64> {
    if driver() == "postgres" {
        sleep(20.milliseconds()).await;

        return ask(
            "select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'",
        )
        .await;
    }
    let mut asked = ASKED.lock().await;
    tokio::time::sleep_until(asked.unwrap_or_else(Instant::now) + Duration::from_millis(120)).await;
    let many = ask(
        "select count(*) from information_schema.processlist left join information_schema.innodb_trx on id = trx_mysql_thread_id \
         where db = database() and (trx_state = 'LOCK WAIT' or state = 'Waiting for table metadata lock')",
    )
    .await;
    *asked = Some(Instant::now());

    many
}

async fn ask(sql: &'static str) -> laravel::Result<i64> {
    let many: Option<i64> = db::default_connection()?.query(sql).scalar().await?;

    Ok(many.unwrap_or_default())
}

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

/// What a host says of this package that says nothing.
fn plain() -> ContentServiceProvider<Account> {
    otwdesign_content::service_provider()
}

/// The host application, on the database at `url`, as it is served: in the environment `testing` a change of the admin's
/// is a part of a test's transaction. `content` is what it says of this package.
fn on(connection: &str, url: String, content: ContentServiceProvider<Account>) -> ApplicationBuilder {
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
            providers.add(content);
        })
}

/// The host on the database `name` that is on the tests' server already, with what `content` says of this package.
pub fn on_the_database(name: &str, content: ContentServiceProvider<Account>) -> Application {
    let (connection, url) = database();
    let (server, _) = url.rsplit_once('/').expect("a database's name");

    on(&connection, format!("{server}/{name}"), content).create()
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
    with_a_host(name, by_way_of, plain(), has, test).await
}

/// The same with an application that says `content` of this package.
pub async fn with_a_host(
    name: &str,
    by_way_of: impl FnOnce(&str) -> String,
    content: ContentServiceProvider<Account>,
    has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder,
    test: impl AsyncFn(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    let (connection, url) = database();
    if connection == "sqlite" {
        eprintln!("One writer at a time on SQLite: this test runs on PostgreSQL, MySQL and MariaDB.");
        return Ok(());
    }
    let there = on(&connection, url.clone(), plain()).create();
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
    let in_the_clear = if connection == "postgres" {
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
        format!("{connection}://{user}@{host}/{name}?{in_the_clear}{words}"),
        content,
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
    with_any_host(name, plain(), has, test).await
}

/// The same with an application that says `content` of this package.
pub async fn with_any_host(
    name: &str,
    content: ContentServiceProvider<Account>,
    has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder,
    test: impl AsyncFn(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    if driver() != "sqlite" {
        return with_a_host(name, str::to_owned, content, has, test).await;
    }
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.sqlite"));
    let _ = std::fs::remove_file(&file);
    let app = has(on("sqlite", format!("sqlite://{}?mode=rwc", file.display()), content)).create();

    app.scope(async || {
        app.command("migrate --force").await.assert_exit_code(0);

        test(&app).await
    })
    .await
}

/// Another copy of the application `app`, on the same database, with what `has` gives it: what one has in memory the
/// other doesn't have.
pub fn another(app: &Application, has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder) -> Application {
    another_host(app, plain(), has)
}

/// The same with a copy that says `content` of this package.
pub fn another_host(
    app: &Application,
    content: ContentServiceProvider<Account>,
    has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder,
) -> Application {
    let database = &app.config().database;
    let connection = database.connections[&database.default].clone();

    has(on(&database.default, String::new(), content))
        .with_config(move |config, _| {
            let name = config.database.default.clone();
            config.database.connections.insert(name, connection);
        })
        .create()
}

/// Waits until a change waits for what another holds, a row or a table. SQLite has one writer and says nothing of who waits for
/// it: there it is given the time to come to that.
pub async fn until_somebody_waits() -> laravel::Result<()> {
    if driver() == "sqlite" {
        sleep(400.milliseconds()).await;

        return Ok(());
    }
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(5) {
        if waiting().await? > 0 {
            return Ok(());
        }
    }
    panic!("nobody waits");
}

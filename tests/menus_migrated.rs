//! The migration that makes the menus' tables: what is there already, a run that was cut short, and who works meanwhile.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::menus;
use common::server::{with_a_site, with_any_site};
use common::{account_as, bulk, driver, enter, moment, plant, save};
use laravel::db::{self, AssertSqlSafe, col, values};
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, RegistersContent, Status, find_published, menu};

/// In the order they are made in: the other two point at the first.
const TABLES: [&str; 3] = ["content_menus", "content_menu_places", "content_menu_items"];
const MIGRATION: &str = "2027_01_02_120000_create_content_menus";
const THEN: &str = "2026-12-01T10:00:00Z";

/// The tests that make databases don't run beside each other: one of them changes the format of the rows for the whole server.
static SERVER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A site that shows a menu on pages of its own.
fn with_a_place(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_env("CONTENT_PAGE_ADDRESS", "/{path}").with_services(|app| {
        app.content().menu_place("top", "At the top");
    })
}

async fn run(sql: impl Into<String>) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql.into()))
        .unprepared()
        .await
        .map(drop)
}

/// Leaves nothing of what the migration makes, and has `migrate` run it when it is next asked to.
async fn without() -> laravel::Result<()> {
    for table in TABLES.iter().rev() {
        db::default_connection()?.schema().drop_if_exists(*table).await?;
    }
    db::table("migrations")
        .filter(col("migration").eq(MIGRATION))
        .delete()
        .await
        .map(drop)
}

/// What MySQL or MariaDB says the three tables are.
async fn as_they_are() -> laravel::Result<String> {
    let mut all = String::new();
    for table in TABLES {
        let rows = db::default_connection()?
            .query(AssertSqlSafe(format!("show create table {table}")))
            .select()
            .await?;
        let made: String = rows.first().expect("the table is there").try_get("Create Table")?;
        all.push_str(&made);
        all.push('\n');
    }

    Ok(all)
}

/// A table of the application's own by one of the three names is left as it is, with its row, and none of the three is made.
/// Under another name it is out of the way, as `migrate` says.
#[laravel::test]
async fn a_table_of_the_applications_own_is_left_alone() -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    with_any_site(
        "content_menus_own",
        |app| app,
        async |app| {
            for own in TABLES {
                without().await?;
                run(format!(
                    "create table {own} (id integer primary key, title varchar(20))"
                ))
                .await?;
                run(format!("insert into {own} (id, title) values (1, 'Ours')")).await?;
                let refused = app.command("migrate --force").await;
                refused.assert_exit_code(1);
                let says = refused.error_output();
                let is_named = format!("This migration makes tables that are there already ({own})");
                assert!(says.contains(&is_named), "{says}");
                for table in TABLES {
                    let there = db::default_connection()?.schema().has_table(table).await?;
                    assert_eq!(there, table == own, "{table} beside {own}");
                }
                assert_eq!(db::table(own).value::<String>("title").await?.as_deref(), Some("Ours"));

                run(format!("alter table {own} rename to ours_now")).await?;
                app.command("migrate --force").await.assert_exit_code(0);
                assert_eq!(db::table("ours_now").count().await?, 1, "{own}");
                run("drop table ours_now").await?;
            }

            Ok(())
        },
    )
    .await
}

/// MySQL and MariaDB keep each statement that changes a table, whatever becomes of the run it is in. Wherever one ended,
/// whoever does what `migrate` says and runs it again has what a run that came to its end leaves. And the tables are made on a
/// server whose rows are in the older format, which takes no index of more than 767 bytes for a column.
#[laravel::test]
async fn a_run_that_was_cut_short_is_made_good_wherever_it_ended() -> laravel::Result<()> {
    if !["mysql", "mariadb"].contains(&driver().as_str()) {
        eprintln!(
            "SQLite and PostgreSQL keep nothing of a run that was cut short: this test runs on MySQL and MariaDB."
        );
        return Ok(());
    }
    let _alone = SERVER.lock().await;
    with_any_site(
        "content_menus_cut_short",
        |app| app,
        async |app| {
            let whole = as_they_are().await?;
            without().await?;
            let heard = Arc::new(Mutex::new(Vec::new()));
            let hears = Arc::clone(&heard);
            db::listen(move |query| {
                if ["create ", "alter "].iter().any(|verb| query.sql.starts_with(verb)) {
                    hears.lock().unwrap().push(query.sql.clone());
                }
            });
            app.command("migrate --force").await.assert_exit_code(0);
            let made: Vec<String> = std::mem::take(&mut heard.lock().unwrap());
            assert!(made.len() > TABLES.len(), "{made:?}");
            assert_eq!(as_they_are().await?, whole);
            for ended in 0..=made.len() {
                without().await?;
                for sql in &made[..ended] {
                    run(sql.clone()).await?;
                }
                let mut again = app.command("migrate --force").await;
                if ended > 0 {
                    assert_ne!(again.exit_code(), 0, "{ended}");
                    let says = again.error_output().to_owned();
                    let (_, drops) = says.split_once("drop them, in this order: ").expect(&says);
                    let (drops, _) = drops.split_once(". Then run `migrate` again").expect(&says);
                    for table in drops.split(", ") {
                        run(format!("drop table {}", table.trim_matches('`'))).await?;
                    }
                    again = app.command("migrate --force").await;
                }
                assert_eq!(again.exit_code(), 0, "{ended}: {}", again.error_output());
                assert_eq!(as_they_are().await?, whole, "after {:?}", made[..ended].last());
            }

            without().await?;
            let before: Option<String> = db::default_connection()?
                .query("select @@global.innodb_default_row_format")
                .scalar()
                .await?;
            run("set global innodb_default_row_format = 'compact'").await?;
            let ran = app.command("migrate --force").await;
            let before = before.expect("a format");
            run(format!("set global innodb_default_row_format = '{before}'")).await?;
            assert_eq!(ran.exit_code(), 0, "{}", ran.error_output());

            Ok(())
        },
    )
    .await
}

/// Before `migrate` has run everything answers that asks for no menu. What does is an error and changes nothing: the page that
/// shows one, the screen, and a deletion for good, which has to look whether what goes is in a menu. A site that shows no menu
/// deletes as it did.
#[laravel::test]
async fn before_the_migration_only_what_needs_the_tables_fails() -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    for shows_menus in [true, false] {
        let has = move |app: ApplicationBuilder| if shows_menus { with_a_place(app) } else { app };
        with_any_site("content_menus_not_yet", has, async |app| {
            let ada = account_as("Ada", "administrator").await?;
            let adas = enter(app, "Ada").await;
            let id = plant(Kind::Page, &ada, "Team", Status::Publish, moment(THEN)).await?.id;
            without().await?;

            assert!(find_published(Kind::Page, "team").await?.is_some());
            let form = [("title", "The team"), ("slug", "team"), ("status", "publish")];
            save(app, &adas, "pages", id, &form).await.assert_redirect();
            bulk(app, &adas, "pages", "trash", &[id]).await.assert_redirect();

            let is_there = async || db::table("content_entries").filter(col("id").eq(id)).exists().await;
            let deleted = bulk(app, &adas, "pages", "delete", &[id]).await;
            assert_eq!(is_there().await?, shows_menus);
            if !shows_menus {
                deleted.assert_redirect();
                assert_eq!(app.command("migrate --force").await.exit_code(), 0);
                return Ok(());
            }
            deleted.assert_status(500);
            assert!(menu("top").await.is_err());
            app.get("/admin/nav-menus")
                .with_cookies_from(&adas)
                .await
                .assert_status(500);

            app.command("migrate --force").await.assert_exit_code(0);
            bulk(app, &adas, "pages", "delete", &[id]).await.assert_redirect();
            assert!(!is_there().await?);
            assert!(menu("top").await?.is_empty());
            app.get("/admin/nav-menus").with_cookies_from(&adas).await.assert_ok();

            Ok(())
        })
        .await?;
    }

    Ok(())
}

/// The tables are made beside the ones that are there, and point at none of them. So a change that holds an entry goes on while
/// `migrate` runs, and `migrate` waits for no change.
#[laravel::test]
async fn nobody_waits_for_the_tables_and_they_wait_for_nobody() -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    with_a_site("content_menus_meet", str::to_owned, with_a_place, async |app| {
        let ada = account_as("Ada", "administrator").await?;
        let id = plant(Kind::Page, &ada, "Team", Status::Publish, moment(THEN)).await?.id;
        without().await?;

        let mut change = db::begin().await?;
        let row = || db::table("content_entries").filter(col("id").eq(id));
        change
            .scope(async |_| row().lock_for_update().pluck::<i64>("id").await)
            .await?;
        let migrates = tokio::time::timeout(Duration::from_secs(20), app.command("migrate --force"));
        migrates
            .await
            .expect("it waits for nobody who is at an entry")
            .assert_exit_code(0);
        change
            .scope(async |_| row().update(values! { title: "The team" }).await)
            .await?;
        change.commit().await?;

        menus::stored("Main", &["top"], &[menus::entry(id)]).await?;
        assert_eq!(menu("top").await?[0].title, "The team");

        Ok(())
    })
    .await
}

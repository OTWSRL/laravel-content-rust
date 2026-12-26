//! What `migrate` does to a site that ran before entries had a history: nothing to its entries, and nothing to a
//! table of its own that has one of the names. And what a run of it leaves that is cut short, or that meets a save.

mod common;

/// The migration itself, as the crate ships it: the test runs its function.
#[path = "../database/migrations/2026_12_26_000001_create_content_revisions.rs"]
mod revisions;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::server::{with_a_database, with_any_database};
use common::*;
use laravel::db::schema::Blueprint;
use laravel::db::{self, AssertSqlSafe, Transaction, col, values};
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, published};
// The migration calls it by this crate's name, as it does in the package.
use otwdesign_admin::begin_again;
use serde_json::Value;

/// How the application made a table of its own.
type Makes = fn(&mut Blueprint);

const MIGRATION: &str = "2026_12_26_000001_create_content_revisions";
const TABLES: [&str; 2] = ["content_revisions", "content_autosaves"];
const COLUMNS: [(&str, &str); 4] = [
    ("content_entries", "written_by"),
    ("content_entries", "written_at"),
    ("content_entries", "written_mark"),
    ("content_state", "revisions_kept"),
];

fn is_mysql() -> bool {
    ["mysql", "mariadb"].contains(&driver().as_str())
}

async fn run(sql: String) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql))
        .unprepared()
        .await
        .map(drop)
}

/// Has `migrate` run the migration when it is next asked to.
async fn is_to_run() -> laravel::Result<()> {
    let noted = db::table("migrations").filter(col("migration").eq(MIGRATION));

    noted.delete().await.map(drop)
}

/// What stands between backquotes in `says`, but for the command.
fn told(says: &str) -> Vec<&str> {
    let told = says.split('`').skip(1).step_by(2);

    told.filter(|told| *told != "migrate").collect()
}

/// Runs `told`, where the admin prints statements: one after the other. Where it names tables and indexes, the caller
/// says it to the database.
async fn are_run(told: &[&str]) -> laravel::Result<bool> {
    if !told.iter().any(|told| told.ends_with(';')) {
        return Ok(false);
    }
    for statement in told.concat().split_inclusive(';') {
        run(statement.trim().to_owned()).await?;
    }

    Ok(true)
}

/// Drops what a run left that was cut short, as `says` has it.
async fn drops_what_is_left(says: &str) -> laravel::Result<()> {
    let (_, left) = says.split_once("If a run of it was cut short").expect(says);
    let (left, _) = left.split_once("for itself").expect(says);
    let left = told(left);
    assert!(!left.is_empty(), "{says}");
    if !are_run(&left).await? {
        for table in left {
            run(format!("DROP TABLE {table}")).await?;
        }
    }

    Ok(())
}

/// Gives the application's own `tables` other names, and their indexes, as `says` has it.
async fn gives_way(says: &str, tables: &[(&str, Makes)]) -> laravel::Result<()> {
    let (_, own) = says.split_once("for itself").expect(says);
    let indexes = told(own);
    if are_run(&indexes).await? {
        return Ok(());
    }
    assert_eq!(indexes.is_empty(), is_mysql(), "{says}");
    for index in indexes {
        // SQLite can't rename one. The application makes it again, by another name.
        run(if driver() == "sqlite" {
            format!("DROP INDEX \"{index}\"")
        } else {
            format!("ALTER INDEX \"{index}\" RENAME TO \"{index}_own\"")
        })
        .await?;
    }
    for (table, _) in tables {
        run(format!("ALTER TABLE {table} RENAME TO {table}_own")).await?;
    }

    Ok(())
}

/// Leaves nothing of what the migration makes.
async fn without() -> laravel::Result<()> {
    let database = db::default_connection()?;
    for table in TABLES {
        database.schema().drop_if_exists(table).await?;
    }
    for (table, column) in COLUMNS {
        if driver() == "postgres" {
            // What the framework asks it about a table's columns, 11 has no answer for.
            run(format!("alter table {table} drop column if exists {column}")).await?;
        } else if database.schema().has_column(table, column).await? {
            database
                .schema()
                .alter(table, |table| {
                    table.drop_column(column);
                })
                .await?;
        }
    }

    Ok(())
}

/// Runs `before`, and then the migration, on a database without what it makes, and returns its own answer.
///
/// MySQL and MariaDB end a test's transaction at the first statement that changes a table, and the framework then
/// finds its savepoint gone (see `migrated` in `tests/tables.rs`).
async fn migrated(before: impl AsyncFn(&mut Transaction<'_>) -> laravel::Result<()>) -> laravel::Result<()> {
    let answer = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&answer);
    let _ = db::transaction(async move |tx| {
        without().await?;
        before(tx).await?;
        *kept.lock().unwrap() = Some(revisions::migrate(tx).await);
        Ok(())
    })
    .await;
    answer.lock().unwrap().take().expect("the migration was run")
}

async fn has(table: &str) -> laravel::Result<bool> {
    db::connection(&driver())?.schema().has_table(table).await
}

/// Whether the entries have the columns, as one of them says: see `has_the_column` in `tests/upgrade.rs`.
async fn has_columns(asked: u8) -> laravel::Result<bool> {
    let sql = format!("select * from content_entries limit {asked}");
    let rows = db::default_connection()?.query(AssertSqlSafe(sql)).select().await?;
    let read: laravel::Result<Option<i64>> = rows.first().expect("an entry").try_get("written_mark");

    Ok(read.is_ok())
}

/// What the database knows the entries' table by: another once it was written anew.
async fn identity() -> laravel::Result<String> {
    let sql = match driver().as_str() {
        "sqlite" => "select cast(rootpage as text) as said from sqlite_schema where name = 'content_entries'",
        "postgres" => "select cast(pg_relation_filenode('content_entries') as text) as said",
        "mysql" => {
            "select cast(table_id as char) as said from information_schema.innodb_tables \
             where name = concat(database(), '/content_entries')"
        }
        _ => {
            "select cast(table_id as char) as said from information_schema.innodb_sys_tables \
             where name = concat(database(), '/content_entries')"
        }
    };
    let rows = db::connection(&driver())?.query(sql).select().await?;

    rows.first().expect("the table is there").try_get("said")
}

/// Every entry as the model reads it.
async fn entries() -> laravel::Result<Vec<String>> {
    let entries: Vec<Entry> = Entry::query().order_by(Entry::id.asc()).get().await?;

    Ok(entries.iter().map(|entry| format!("{entry:?}")).collect())
}

/// One test for the whole file: see `tests/tables.rs`.
#[laravel::test(app = create)]
async fn a_site_from_before_has_its_entries_and_from_then_on_their_history(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment("2026-12-01T00:00:00Z");
    for number in 0..50 {
        let status = [Status::Draft, Status::Publish][number % 2];
        plant(Kind::Post, &people.author, &format!("Before {number}"), status, at).await?;
    }
    // Every tenth was saved since it was added.
    db::table("content_entries")
        .filter(col("title").like("%0"))
        .update(db::values! { updated_at: moment("2026-12-02T00:00:00Z") })
        .await?;
    let before = entries().await?;

    // A table of the application's own under one of the names: nothing is made, and it says which.
    for (asked, name) in (1..).zip(TABLES) {
        let refused = migrated(async |tx| {
            let sql = AssertSqlSafe(format!(
                "create table {name} (id integer primary key, title varchar(20))"
            ));
            tx.query(sql).statement().await?;
            Ok(())
        })
        .await
        .expect_err("the application's own table is in the way")
        .to_string();
        assert!(
            refused.starts_with(&format!("This migration makes tables that are there already ({name})")),
            "{refused}"
        );
        for other in TABLES.into_iter().filter(|other| *other != name) {
            assert!(!has(other).await?, "{name}");
        }
        assert!(!has_columns(asked).await?, "{name}");
    }

    let stood = Mutex::new(String::new());
    migrated(async |_| {
        let stands = identity().await?;
        *stood.lock().unwrap() = stands;
        Ok(())
    })
    .await?;
    assert!(has("content_revisions").await? && has("content_autosaves").await? && has_columns(3).await?);
    // The columns are noted, and the entries were not written anew.
    assert_eq!(identity().await?, stood.into_inner().unwrap());
    if is_mysql() {
        // Any character, whatever the database was made with.
        let sets = db::connection(&driver())?
            .query(
                "select concat(table_name, '.', column_name, ' ', character_set_name) as said \
                 from information_schema.columns where table_schema = database() \
                 and table_name in ('content_revisions', 'content_autosaves') and character_set_name <> 'utf8mb4' \
                 order by table_name, column_name",
            )
            .select()
            .await?;
        let sets: Vec<String> = sets
            .iter()
            .map(|row| row.try_get("said"))
            .collect::<laravel::Result<_>>()?;
        assert_eq!(sets, ["content_autosaves.id ascii", "content_autosaves.mark ascii"]);
    }

    assert_eq!(entries().await?, before, "every entry is as it was");
    assert_eq!(published(Kind::Post).get().await?.len(), 25);
    // Their first save leaves what they said, by whoever added them, or by nobody where somebody saved them since.
    let eves = enter(&app, "Eve").await;
    for (title, by) in [("Before 1", Value::from("Art")), ("Before 20", Value::Null)] {
        let entry = titled(title).await?;
        let edit = format!("/admin/posts/{}/edit", entry.id);
        assert_eq!(page(&app, &eves, &edit).await["history"]["revisions"], Value::Null);
        save(&app, &eves, "posts", entry.id, &[("title", "Now"), ("status", "draft")])
            .await
            .assert_redirect_to(&edit);
        let screen = page(&app, &eves, &format!("/admin/posts/{}/revisions", entry.id)).await;
        let versions = screen["options"]["versions"].clone();
        assert_eq!(
            (&versions[0]["by"], &versions[1]["by"]),
            (&by, &Value::from("Eve")),
            "{title}"
        );
    }

    Ok(())
}

/// What the server says each of the tables is.
async fn as_they_are() -> laravel::Result<Vec<String>> {
    let mut tables = Vec::new();
    for table in [
        "content_entries",
        "content_state",
        "content_revisions",
        "content_autosaves",
    ] {
        let sql = AssertSqlSafe(format!("show create table {table}"));
        let rows = db::default_connection()?.query(sql).select().await?;
        tables.push(rows.first().expect(table).try_get("Create Table")?);
    }

    Ok(tables)
}

/// MySQL and MariaDB keep each statement that changes a table, whatever becomes of the run it is in. Wherever one ended,
/// whoever runs `migrate` again and does what it says has what a run that came to its end leaves. And there is nothing to do where it ended at a column: that is where it waits for whoever is at the entries.
#[laravel::test]
async fn a_run_that_was_cut_short_is_made_good_wherever_it_ended() -> laravel::Result<()> {
    if !is_mysql() {
        // The others keep nothing of such a run.
        return Ok(());
    }
    with_a_database("content_cut_short", str::to_owned, async |app| {
        let whole = as_they_are().await?;
        let ran = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&ran);
        db::listen(move |query| heard.lock().unwrap().push(query.sql.clone()));
        without().await?;
        is_to_run().await?;
        ran.lock().unwrap().clear();
        app.command("migrate --force").await.assert_exit_code(0);
        let made: Vec<String> = std::mem::take(&mut *ran.lock().unwrap());
        let made: Vec<String> = made
            .into_iter()
            .filter(|sql| ["create ", "alter "].iter().any(|verb| sql.starts_with(verb)))
            .collect();
        assert!(made.len() > 6, "{made:?}");
        assert_eq!(as_they_are().await?, whole);
        for ended in 0..=made.len() {
            without().await?;
            is_to_run().await?;
            for sql in &made[..ended] {
                run(sql.clone()).await?;
            }
            let mut again = app.command("migrate --force").await;
            if again.exit_code() != 0 {
                let says = again.error_output();
                let left = made[..ended].iter().any(|sql| sql.starts_with("create table"));
                assert!(left, "{ended}: {says}");
                drops_what_is_left(says).await?;
                again = app.command("migrate --force").await;
            }
            assert_eq!(again.exit_code(), 0, "{ended}: {}", again.error_output());
            assert_eq!(as_they_are().await?, whole, "after {:?}", made[..ended].last());
        }

        Ok(())
    })
    .await
}

/// Tables of the application's own that have the names of the two: whoever does what `migrate` says has both, and every
/// row of theirs.
#[laravel::test]
async fn tables_of_the_applications_own_make_way_as_it_is_said() -> laravel::Result<()> {
    let own: Makes = |table| {
        table.id();
        table.string("ours").unique();
        table.big_integer("user_id").nullable().index();
    };
    let cases: [&[(&str, Makes)]; 3] = [
        &[("content_revisions", own)],
        &[("content_autosaves", own)],
        &[("content_revisions", own), ("content_autosaves", own)],
    ];
    with_any_database("content_own_history", async |app| {
        let database = db::default_connection()?;
        for own in cases {
            without().await?;
            is_to_run().await?;
            for (table, make) in own {
                database.schema().drop_if_exists(format!("{table}_own")).await?;
                database.schema().create(*table, make).await?;
                db::table(*table).insert(values! { ours: "ours" }).await?;
            }
            let mut ran = app.command("migrate --force").await;
            ran.assert_exit_code(1);
            for (table, _) in own {
                assert!(ran.error_output().contains(table), "{}", ran.error_output());
            }
            // It says it of all of them at once, or of one each time.
            for _ in own {
                if ran.exit_code() != 0 {
                    gives_way(ran.error_output(), own).await?;
                    ran = app.command("migrate --force").await;
                }
            }
            assert_eq!(ran.exit_code(), 0, "{}", ran.error_output());
            for (table, _) in own {
                let ours = db::table(format!("{table}_own")).filter(col("ours").eq("ours"));
                assert_eq!(ours.count().await?, 1, "{table}");
            }
        }

        Ok(())
    })
    .await
}

/// A save that has its entry already and writes it once the migration waits: both are made. Held in two steps, the
/// table would be the migration's for the one and the save's for the other, and the server would end either.
#[laravel::test]
async fn a_save_on_its_way_and_the_migration_are_both_made() -> laravel::Result<()> {
    with_a_database("content_meets_a_save", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        let entry = plant(
            Kind::Post,
            &eve,
            "Before",
            Status::Draft,
            moment("2026-12-01T00:00:00Z"),
        )
        .await?;
        without().await?;
        is_to_run().await?;
        let saves = laravel::task::spawn(async move {
            db::transaction(async move |_| {
                let row = db::table("content_entries").filter(col("id").eq(entry.id));
                row.clone().lock_for_update().pluck::<i64>("id").await?;
                tokio::time::sleep(Duration::from_secs(2)).await;
                row.update(db::values! { title: "Saved" }).await
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let ran = app.command("migrate --force").await;
        assert_eq!(ran.exit_code(), 0, "{}", ran.error_output());
        assert_eq!(saves.await??, 1);
        assert_eq!(titled("Saved").await?.id, entry.id);

        Ok(())
    })
    .await
}

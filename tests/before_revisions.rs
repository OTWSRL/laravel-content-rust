//! What `migrate` does to a site that ran before entries had a history: nothing to its entries, and nothing to a
//! table of its own that has one of the names.

mod common;

/// The migration itself, as the crate ships it: the test runs its function.
#[path = "../database/migrations/2026_12_26_000001_create_content_revisions.rs"]
mod revisions;

use std::sync::{Arc, Mutex};

use common::*;
use laravel::db::{self, AssertSqlSafe, Transaction, col};
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, published};
use serde_json::Value;

const COLUMNS: [&str; 3] = ["written_by", "written_at", "written_mark"];

/// Runs `before`, and then the migration, on a database without what it makes, and returns its own answer.
///
/// MySQL and MariaDB end a test's transaction at the first statement that changes a table, and the framework then
/// finds its savepoint gone (see `migrated` in `tests/tables.rs`).
async fn migrated(before: impl AsyncFn(&mut Transaction<'_>) -> laravel::Result<()>) -> laravel::Result<()> {
    let answer = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&answer);
    let _ = db::transaction(async move |tx| {
        tx.schema().drop_if_exists("content_revisions").await?;
        tx.schema().drop_if_exists("content_autosaves").await?;
        for column in COLUMNS {
            if tx.schema().has_column("content_entries", column).await? {
                tx.schema()
                    .alter("content_entries", |table| {
                        table.drop_column(column);
                    })
                    .await?;
            }
        }
        if tx.schema().has_column("content_state", "revisions_kept").await? {
            tx.schema()
                .alter("content_state", |table| {
                    table.drop_column("revisions_kept");
                })
                .await?;
        }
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

async fn has_columns() -> laravel::Result<bool> {
    db::connection(&driver())?
        .schema()
        .has_columns("content_entries", COLUMNS)
        .await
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
    for name in ["content_revisions", "content_autosaves"] {
        let refused = migrated(async |tx| {
            let name = AssertSqlSafe(format!(
                "create table {name} (id integer primary key, title varchar(20))"
            ));
            tx.query(name).statement().await?;
            Ok(())
        })
        .await
        .expect_err("the application's own table is in the way")
        .to_string();
        assert!(refused.contains(&format!("another table called `{name}`")), "{refused}");
        let other = if name == "content_revisions" {
            "content_autosaves"
        } else {
            "content_revisions"
        };
        assert!(!has(other).await? && !has_columns().await?, "{name}");
    }

    migrated(async |_| Ok(())).await?;
    assert!(has("content_revisions").await? && has("content_autosaves").await? && has_columns().await?);
    // Run again, as after a run that was cut short on MySQL or MariaDB, it finds what it made.
    let stands = identity().await?;
    db::transaction(async |tx| revisions::migrate(tx).await).await?;
    assert_eq!(identity().await?, stands);
    if ["mysql", "mariadb"].contains(&driver().as_str()) {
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

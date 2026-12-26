//! What `migrate` does to the entries of a site that ran before entries had a featured image.

mod common;

/// The migration itself, as the crate ships it: the test runs its function.
#[path = "../database/migrations/2026_12_25_000001_add_featured_media_to_content_entries.rs"]
mod featured_media;

use common::*;
use laravel::db::{self, AssertSqlSafe};
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, published};

/// What the database knows the table by. It is another once the table was written anew, and the
/// same after a change that the database only noted.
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

/// Whether the entries have the column. A row says it: what the framework asks PostgreSQL about a table's columns, 11 has
/// no answer for. Each look has words of its own (`asked`), since the server refuses a statement it was asked before the
/// column came.
async fn has_the_column(asked: u8) -> laravel::Result<bool> {
    let database = db::connection(&driver())?;
    let sql = format!("select * from content_entries limit {asked}");
    let rows = database.query(AssertSqlSafe(sql)).select().await?;
    let read: laravel::Result<Option<i64>> = rows.first().expect("an entry").try_get("featured_media");

    Ok(read.is_ok())
}

#[laravel::test(app = create)]
async fn the_entries_of_before_have_no_featured_image_and_none_is_written(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment("2026-12-01T00:00:00Z");
    for number in 0..50 {
        let status = [Status::Draft, Status::Publish][number % 2];
        plant(Kind::Post, &people.editor, &format!("Before {number}"), status, at).await?;
    }
    // MySQL and MariaDB end a test's transaction at a statement that changes a table, and the
    // framework then finds its savepoint gone: that answer is not what is asked here.
    let _ = db::transaction(async |tx| {
        tx.schema()
            .alter("content_entries", |table| {
                table.drop_column("featured_media");
            })
            .await
    })
    .await;
    assert!(!has_the_column(1).await?);
    let before = identity().await?;

    let _ = db::transaction(async |tx| featured_media::migrate(tx).await).await;
    assert!(has_the_column(2).await?);
    if ["mysql", "mariadb"].contains(&driver().as_str()) {
        // A run that was cut short behind the column: it is there, and nothing says so. The next one makes it good.
        let asked = db::connection(&driver())?
            .query("select database()")
            .scalar::<String>()
            .await?;
        assert!(asked.is_some());
        let mut tx = db::begin().await?;
        featured_media::migrate(&mut tx).await?;
        tx.commit().await?;
    }
    // The table was not written anew: what the migration takes doesn't grow with the entries.
    assert_eq!(identity().await?, before);

    // Every entry is there as it was, with no image, for the site and for the admin.
    assert_eq!(
        Entry::query().filter(Entry::featured_media.is_null()).count().await?,
        50
    );
    assert_eq!(published(Kind::Post).get().await?.len(), 25);
    let entry = titled("Before 1").await?;
    assert_eq!((entry.body.as_str(), entry.featured_media), ("<p>Before 1</p>", None));
    let eves = enter(&app, "Eve").await;
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[
            ("title", "Before 1, saved"),
            ("slug", "before-1"),
            ("status", "publish"),
        ],
    )
    .await
    .assert_redirect();
    assert_eq!(titled("Before 1, saved").await?.featured_media, None);

    Ok(())
}

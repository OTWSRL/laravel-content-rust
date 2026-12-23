//! The table holds any character on every database, whatever character set the database it was
//! made in has: a migration of its own converts it on MySQL and MariaDB, and keeps its rows.

mod common;

/// The migration itself, as the crate ships it: the test runs its function.
#[path = "../database/migrations/2026_12_23_000000_content_entries_take_any_character.rs"]
mod conversion;

use std::sync::{Arc, Mutex};

use common::*;
use laravel::db::{self, AssertSqlSafe};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, TABLE};

/// Every character set and collation the table and its columns have, and each column's type:
/// what a conversion changes, and what leaving a table alone leaves as it is.
async fn shape() -> laravel::Result<Vec<String>> {
    let mut shape = Vec::new();
    for sql in [
        "select concat('table ', table_collation) as said from information_schema.tables \
         where table_schema = database() and table_name = 'content_entries'",
        "select concat(column_name, ' ', column_type, ' ', coalesce(character_set_name, '-'), ' ', \
         coalesce(collation_name, '-')) as said from information_schema.columns \
         where table_schema = database() and table_name = 'content_entries' order by ordinal_position",
    ] {
        for row in db::connection(&driver())?.query(sql).select().await? {
            shape.push(row.try_get::<String>("said")?);
        }
    }

    Ok(shape)
}

/// The character sets of the table's text columns, without repeats.
fn character_sets(shape: &[String]) -> Vec<String> {
    let mut sets: Vec<String> = shape
        .iter()
        .filter(|line| !line.starts_with("table "))
        .filter_map(|line| line.rsplit(' ').nth(1).map(str::to_owned))
        .filter(|set| set != "-")
        .collect();
    sets.sort();
    sets.dedup();

    sets
}

/// Runs the conversion as `migrate` runs a migration: its function, in a transaction. Returns
/// the statements that changed a table.
///
/// MySQL and MariaDB end the transaction a statement that changes a table is sent in. A test's
/// connection runs in one transaction that the framework opened, with a savepoint for each
/// transaction the code under test asks for, so after such a statement the framework finds its
/// savepoint gone and says so. That is the test's own scaffolding and not the migration's: the
/// migration's answer is kept apart and is what is asked, and the test's transaction is opened
/// again so that what follows runs as it does in every other test. (`migrate` itself, on a
/// database of each character set, is run by hand before a release: see the README.)
async fn converted(statements: &Arc<Mutex<Vec<String>>>) -> laravel::Result<Vec<String>> {
    statements.lock().unwrap().clear();
    let answer = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&answer);
    let framework = db::transaction(async move |tx| {
        *kept.lock().unwrap() = Some(conversion::migrate(tx).await);
        Ok(())
    })
    .await;
    let changed: Vec<String> = std::mem::take(&mut *statements.lock().unwrap())
        .into_iter()
        .filter(|sql| sql.starts_with("alter"))
        .collect();
    answer
        .lock()
        .unwrap()
        .take()
        .expect("the migration's function was run")?;
    if changed.is_empty() {
        framework?;
    } else {
        db::connection(&driver())?
            .query("start transaction")
            .unprepared()
            .await?;
    }

    Ok(changed)
}

/// Adds a post through the admin, as an author does.
async fn written(app: &Application, session: &TestResponse, title: &str) -> TestResponse {
    add(
        app,
        session,
        "posts",
        &[
            ("title", title),
            ("body", &format!("<p>{title}</p>")),
            ("excerpt", title),
            ("status", "draft"),
        ],
    )
    .await
}

async fn stored_as(title: &str) -> laravel::Result<Option<Entry>> {
    Entry::query().filter(Entry::title.eq(title)).first().await
}

/// What a review showed on MySQL and MariaDB, in a database whose character set is `utf8mb3` or
/// `latin1`: an author's post with an emoji in it was answered with an error, because the table
/// had taken the database's character set. The conversion makes the table one that holds any
/// character, keeps the rows it has, and leaves a table that is `utf8mb4` already untouched.
#[laravel::test(app = create)]
async fn the_table_holds_any_character_whatever_set_its_database_has(app: Application) -> laravel::Result<()> {
    account_as("Art", "author").await?;
    let arts = enter(&app, "Art").await;
    let statements = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&statements);
    db::listen(move |query| seen.lock().unwrap().push(query.sql.to_lowercase()));
    let any = "שלום, 日本語, Crème brûlée, 😀🎉 𝔗";

    // As every test's database is made: by all the migrations, in a database of the server's own
    // character set. Any character is kept, on every database.
    written(&app, &arts, any).await.assert_redirect();
    let kept = stored_as(any).await?.expect("the post is there");
    assert_eq!(
        (kept.title.as_str(), kept.body.as_str(), kept.excerpt.as_str()),
        (any, format!("<p>{any}</p>").as_str(), any)
    );

    if !["mysql", "mariadb"].contains(&driver().as_str()) {
        // PostgreSQL and SQLite keep any character whatever the table says: the conversion
        // changes nothing there, and says nothing to the database.
        assert!(converted(&statements).await?.is_empty());
        assert!(stored_as(any).await?.is_some());
        return Ok(());
    }

    // A table that is utf8mb4 already is left exactly as it is: no statement changes it, and
    // its collations and its columns are what they were.
    let before = shape().await?;
    assert_eq!(character_sets(&before), ["utf8mb4"], "{before:?}");
    assert!(converted(&statements).await?.is_empty());
    assert_eq!(shape().await?, before);
    Entry::query().delete().await?;

    for (set, holds) in [
        // What each set holds: the three-byte one has Hebrew and Japanese and no emoji.
        ("utf8mb3", "שלום, 日本語, Crème brûlée"),
        ("latin1", "Crème brûlée, ÅÄÖ ß"),
    ] {
        // The table as the first migration left it in a database of this character set.
        db::connection(&driver())?
            .query(AssertSqlSafe(format!(
                "alter table {TABLE} convert to character set {set}"
            )))
            .unprepared()
            .await?;
        db::connection(&driver())?
            .query("start transaction")
            .unprepared()
            .await?;
        assert_eq!(character_sets(&shape().await?), [set]);
        // A row written then, in what the set holds.
        written(&app, &arts, holds).await.assert_redirect();
        assert!(stored_as(holds).await?.is_some(), "{set}");
        // And what the review showed: a title with an emoji is not kept. The server refuses it,
        // or, told not to be strict, stores something else.
        let refused = written(&app, &arts, any).await;
        assert!(
            refused.status().is_server_error() || stored_as(any).await?.is_none(),
            "{set}: an emoji was kept before the conversion ({})",
            refused.status()
        );
        Entry::query().filter(Entry::title.ne(holds)).delete().await?;

        // The conversion runs, on a table that has rows.
        let changed = converted(&statements).await?;
        assert_eq!(changed.len(), 1, "{set}: {changed:?}");
        let after = shape().await?;
        assert_eq!(character_sets(&after), ["utf8mb4"], "{set}: {after:?}");
        assert!(after[0].starts_with("table utf8mb4_"), "{set}: {after:?}");
        // The row from before reads as it was written.
        let old = stored_as(holds).await?.expect("the row from before is there");
        assert_eq!(
            (old.title.as_str(), old.body.as_str(), old.excerpt.as_str()),
            (holds, format!("<p>{holds}</p>").as_str(), holds),
            "{set}"
        );
        // And the table holds any character now.
        written(&app, &arts, any).await.assert_redirect();
        let kept = stored_as(any).await?.expect("the post is there");
        assert_eq!(
            (kept.title.as_str(), kept.body.as_str(), kept.excerpt.as_str()),
            (any, format!("<p>{any}</p>").as_str(), any),
            "{set}"
        );
        // Run once more it has nothing left to do.
        assert!(converted(&statements).await?.is_empty(), "{set}");
        Entry::query().delete().await?;
    }

    Ok(())
}

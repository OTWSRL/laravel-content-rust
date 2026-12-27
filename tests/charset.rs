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

/// The format of the table's rows, in small letters.
async fn row_format() -> laravel::Result<String> {
    let said: String = db::connection(&driver())?
        .query(
            "select lower(row_format) as said from information_schema.tables \
             where table_schema = database() and table_name = 'content_entries'",
        )
        .select()
        .await?
        .first()
        .expect("the table is there")
        .try_get("said")?;

    Ok(said)
}

/// The character sets of the table's text columns, without repeats.
fn character_sets(shape: &[String]) -> Vec<String> {
    let mut sets: Vec<String> = shape
        .iter()
        .filter(|line| !line.starts_with("table "))
        .filter_map(|line| line.rsplit(' ').nth(1))
        .filter(|set| *set != "-")
        // Older servers' name of it.
        .map(|set| if set == "utf8" { "utf8mb3" } else { set }.to_owned())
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
    converted_under(statements, None).await
}

/// The same, with `mode` added to the session's `sql_mode` for as long as the migration runs:
/// the session is the one the migration's own statements go through.
async fn converted_under(
    statements: &Arc<Mutex<Vec<String>>>,
    mode: Option<&'static str>,
) -> laravel::Result<Vec<String>> {
    statements.lock().unwrap().clear();
    let answer = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&answer);
    let framework = db::transaction(async move |tx| {
        let Some(mode) = mode else {
            *kept.lock().unwrap() = Some(conversion::migrate(tx).await);
            return Ok(());
        };
        let before: Option<String> = tx.query("select @@session.sql_mode").scalar().await?;
        tx.query(AssertSqlSafe(format!(
            "set session sql_mode = concat(@@session.sql_mode, ',{mode}')"
        )))
        .statement()
        .await?;
        let now: Option<String> = tx.query("select @@session.sql_mode").scalar().await?;
        assert!(now.unwrap_or_default().contains(mode), "the session took the mode");
        *kept.lock().unwrap() = Some(conversion::migrate(tx).await);
        tx.query(AssertSqlSafe(format!(
            "set session sql_mode = '{}'",
            before.unwrap_or_default()
        )))
        .statement()
        .await?;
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
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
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
    // First on a server that takes a backslash for a letter. The question was once asked with a
    // pattern, which such a server read as matching nothing: a table that was utf8mb4 already
    // was converted, and took the server's collation in place of its owner's (the fourth
    // review). It is asked here before the session has seen the migration's statements at all:
    // a server reads a statement by the mode it was first sent under.
    let asked = converted_under(&statements, Some("NO_BACKSLASH_ESCAPES")).await?;
    assert!(asked.is_empty(), "a backslash that is no escape: {asked:?}");
    assert_eq!(shape().await?, before);
    assert!(converted(&statements).await?.is_empty());
    assert_eq!(shape().await?, before);
    // And a table in utf8mb4 with a collation of its owner's choosing keeps that collation.
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {TABLE} convert to character set utf8mb4 collate utf8mb4_bin"
        )))
        .unprepared()
        .await?;
    db::connection(&driver())?
        .query("start transaction")
        .unprepared()
        .await?;
    let chosen = shape().await?;
    assert!(chosen[0].starts_with("table utf8mb4_bin"), "{chosen:?}");
    assert!(converted(&statements).await?.is_empty());
    assert_eq!(shape().await?, chosen);
    // This is the table the review's server converted: its collation went from the one its
    // owner chose to the server's own, and its unique index began to fold capitals.
    let asked = converted_under(&statements, Some("NO_BACKSLASH_ESCAPES")).await?;
    assert!(
        asked.is_empty(),
        "a backslash that is no escape, on a table of a chosen collation: {asked:?}"
    );
    assert_eq!(shape().await?, chosen);
    // A table of a chosen collation in which ONE column is in another character set: the
    // column is converted, and every text column has the collation the table's owner chose.
    // Converted with no collation named, the whole table took the server's own, and its unique
    // index on the public slug began to fold capitals and accents (the fifth review).
    Entry::query().delete().await?;
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {TABLE} modify excerpt text character set latin1 not null"
        )))
        .unprepared()
        .await?;
    db::connection(&driver())?
        .query("start transaction")
        .unprepared()
        .await?;
    assert_eq!(character_sets(&shape().await?), ["latin1", "utf8mb4"]);
    let changed = converted(&statements).await?;
    assert_eq!(changed.len(), 1, "{changed:?}");
    let now = shape().await?;
    assert_eq!(character_sets(&now), ["utf8mb4"], "{now:?}");
    assert!(now[0].starts_with("table utf8mb4_bin"), "{now:?}");
    let collations: Vec<&str> = now[1..]
        .iter()
        .filter_map(|line| line.rsplit(' ').next())
        .filter(|collation| *collation != "-")
        .collect();
    assert!(
        collations.iter().all(|collation| *collation == "utf8mb4_bin"),
        "every text column keeps the collation the table's owner chose: {now:?}"
    );
    assert!(
        converted(&statements).await?.is_empty(),
        "and a second run changes nothing"
    );
    // A table whose own character set is another one while every text column is utf8mb4
    // already, in a collation its owner chose: the columns stay exactly as they are, and the
    // table takes their collation. (Converted with no collation named, such a table's columns
    // took the server's own: the fifth review's finding by another way in.)
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {TABLE} default character set latin1"
        )))
        .unprepared()
        .await?;
    db::connection(&driver())?
        .query("start transaction")
        .unprepared()
        .await?;
    let columns_before = shape().await?[1..].to_vec();
    assert!(shape().await?[0].starts_with("table latin1"));
    let changed = converted(&statements).await?;
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(
        changed[0].contains("default character set utf8mb4 collate utf8mb4_bin") && !changed[0].contains("convert"),
        "only the table's default is set, and nothing is rewritten: {changed:?}"
    );
    let now = shape().await?;
    assert!(now[0].starts_with("table utf8mb4_bin"), "{now:?}");
    assert_eq!(now[1..], columns_before[..], "no column of such a table is changed");
    assert!(converted(&statements).await?.is_empty());
    // The same with two collations among the columns: there is still no column to convert, so
    // there is nothing to refuse. The default is set, and every column stays as it is.
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {TABLE} modify title varchar(255) collate utf8mb4_general_ci not null, \
             default character set latin1"
        )))
        .unprepared()
        .await?;
    db::connection(&driver())?
        .query("start transaction")
        .unprepared()
        .await?;
    let columns_before = shape().await?[1..].to_vec();
    let changed = converted(&statements).await?;
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(
        changed[0].contains("default character set utf8mb4") && !changed[0].contains("convert"),
        "{changed:?}"
    );
    let now = shape().await?;
    assert!(now[0].starts_with("table utf8mb4_"), "{now:?}");
    assert_eq!(now[1..], columns_before[..], "no column of such a table is changed");
    assert!(converted(&statements).await?.is_empty());
    // Text columns in two collations of utf8mb4, and one column in another character set:
    // there is no one collation to convert to that leaves every utf8mb4 column as its owner
    // set it. The migration changes nothing and says what to do; once the one column is
    // converted by hand, it has nothing left to do.
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {TABLE} modify excerpt mediumtext character set latin1 not null"
        )))
        .unprepared()
        .await?;
    db::connection(&driver())?
        .query("start transaction")
        .unprepared()
        .await?;
    let mixed = shape().await?;
    let refused = converted(&statements).await;
    let said = refused.err().map(|error| error.to_string()).unwrap_or_default();
    assert!(
        said.contains("excerpt") && said.contains("more than one collation"),
        "the migration says which column and why: {said:?}"
    );
    assert_eq!(shape().await?, mixed, "and has changed nothing");
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {TABLE} modify excerpt mediumtext character set utf8mb4 collate utf8mb4_bin not null"
        )))
        .unprepared()
        .await?;
    db::connection(&driver())?
        .query("start transaction")
        .unprepared()
        .await?;
    let by_hand = shape().await?;
    assert!(converted(&statements).await?.is_empty());
    assert_eq!(shape().await?, by_hand);
    // Back to the collation the rest of this test starts from.
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {TABLE} convert to character set utf8mb4"
        )))
        .unprepared()
        .await?;
    db::connection(&driver())?
        .query("start transaction")
        .unprepared()
        .await?;
    Entry::query().delete().await?;

    for (set, rows, holds) in [
        // What each set holds: the three-byte one has Hebrew and Japanese and no emoji.
        ("utf8mb3", "dynamic", "שלום, 日本語, Crème brûlée"),
        ("latin1", "dynamic", "Crème brûlée, ÅÄÖ ß"),
        // Rows in the two formats whose indexes hold 767 bytes of a column: the public slug's
        // unique index needs 800 in utf8mb4, and the conversion alone was refused there (the
        // fourth review).
        ("utf8mb3", "compact", "שלום, 日本語, Crème brûlée"),
        ("latin1", "redundant", "Crème brûlée, ÅÄÖ ß"),
    ] {
        // The table as the first migration left it in a database of this character set, on a
        // server that gives its tables rows of this format.
        db::connection(&driver())?
            .query(AssertSqlSafe(format!(
                "alter table {TABLE} convert to character set {set}, row_format = {rows}"
            )))
            .unprepared()
            .await?;
        db::connection(&driver())?
            .query("start transaction")
            .unprepared()
            .await?;
        assert_eq!(character_sets(&shape().await?), [set]);
        assert_eq!(row_format().await?, rows, "{set}");
        // A row written then, in what the set holds.
        written(&app, &arts, holds).await.assert_redirect();
        assert!(stored_as(holds).await?.is_some(), "{set}");
        // And what the review showed: a title with an emoji is not kept. The server refuses it,
        // or, told not to be strict, stores something else.
        let refused = written(&app, &arts, any).await;
        assert!(
            refused.status().is_server_error() || stored_as(any).await?.is_none(),
            "{set}, {rows}: an emoji was kept before the conversion ({})",
            refused.status()
        );
        Entry::query().filter(Entry::title.ne(holds)).delete().await?;
        // Until the table is converted, text its character set can't hold is text no row of
        // it has: asked for as an address, or searched for, it finds nothing, and is no error.
        // (A review asked a site's page for an emoji on such a table and was answered with
        // the server's complaint about collations.)
        for asked in ["😀", "𝔗-post", "שלום-日本語"] {
            let found = otwdesign_content::find_published(otwdesign_content::Kind::Post, asked).await;
            assert!(
                matches!(found, Ok(None)),
                "{set}, {rows}: {asked} asked for as an address: {:?}",
                found.err()
            );
            // A search of the list, and a search in the parent picker of a page's form.
            for path in [
                format!("/admin/posts?s={asked}"),
                format!("/admin/pages/new?lookup=parent&s={asked}"),
            ] {
                let answered = app.get(&path).with_cookies_from(&eves).await;
                assert!(
                    answered.status().is_success(),
                    "{set}, {rows}: {path} answered {}",
                    answered.status()
                );
            }
        }

        // The conversion runs, on a table that has rows.
        let changed = converted(&statements).await?;
        assert_eq!(changed.len(), 1, "{set}: {changed:?}");
        let after = shape().await?;
        assert_eq!(character_sets(&after), ["utf8mb4"], "{set}: {after:?}");
        assert!(after[0].starts_with("table utf8mb4_"), "{set}: {after:?}");
        assert_eq!(row_format().await?, "dynamic", "{set}, from {rows}");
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

//! A database that an earlier version of the package made, brought forward by the migrations.
//!
//! The second review found the table's change written into the first migration: a database made
//! before it answered every page with an error, and `migrate` found nothing to run. The change is
//! a migration of its own now, and the first is again what the first version shipped.
//!
//! Each test's database is made by the framework's own migrator from the package's two
//! migrations with a fixture between them (`tests/upgrade/*`): the first migration alone, rows
//! written into what it made, then the second. Each fixture refuses to run on a table that isn't
//! in the first shape. A database is made that way on every engine, with no change to a table
//! inside a test: MySQL and MariaDB can't undo one.

// Each fixture is a migration file, a module of its own, and each includes the rows they share.
#![allow(clippy::duplicate_mod)]

mod common;

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, TABLE, find_published, published};

laravel::db::migrations!(fn rows_of_the_first_version = "tests/upgrade/from_the_first");
laravel::db::migrations!(fn a_run_that_stopped = "tests/upgrade/half_way");
laravel::db::migrations!(fn as_the_edited_migration_made_it = "tests/upgrade/already_new");
laravel::db::migrations!(fn the_first_shape_made_by_hand = "tests/upgrade/by_hand");

const NOW: &str = "2026-12-22T10:00:00Z";

fn from_the_first() -> Application {
    bare().with_migrations(rows_of_the_first_version()).create()
}

fn half_way() -> Application {
    bare().with_migrations(a_run_that_stopped()).create()
}

fn by_hand() -> Application {
    bare().with_migrations(the_first_shape_made_by_hand()).create()
}

fn already_new() -> Application {
    bare().with_migrations(as_the_edited_migration_made_it()).create()
}

async fn public_slugs() -> laravel::Result<Vec<(String, Option<String>)>> {
    db::table(TABLE)
        .select(["title", "public_slug"])
        .order_by("id")
        .get()
        .await
}

/// The two indexes: the one on the public slug is there, and the first version's is gone.
async fn indexes() -> laravel::Result<(bool, bool)> {
    let schema = db::default_connection()?;

    Ok((
        schema.schema().has_unique(TABLE, ["type", "public_slug"]).await?,
        schema.schema().has_unique(TABLE, ["type", "slug"]).await?,
    ))
}

/// What the second review did: a database made by the first migration, with rows in it. The
/// second migration gives every published and scheduled row the slug the public finds it by,
/// moves the unique index, and the site and the admin read the table again.
#[laravel::test(app = from_the_first)]
async fn a_database_the_first_migration_made_is_brought_forward_with_its_rows(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Eve", "editor").await?;

    let slug = |slug: &str| Some(slug.to_owned());
    assert_eq!(
        public_slugs().await?,
        [
            ("Old published".to_owned(), slug("old-published")),
            ("Old scheduled".to_owned(), slug("old-scheduled")),
            ("Old draft".to_owned(), None),
            ("Old pending".to_owned(), None),
            ("Old trashed".to_owned(), None),
            ("Old page".to_owned(), slug("old-published")),
            ("Old odd".to_owned(), None),
        ]
    );
    assert_eq!(indexes().await?, (true, false));
    // The site reads what was published, and the scheduled one when its time comes.
    let titles_of = async |kind: Kind| -> laravel::Result<Vec<String>> {
        Ok(published(kind)
            .get()
            .await?
            .into_iter()
            .map(|entry| entry.title)
            .collect())
    };
    assert_eq!(titles_of(Kind::Post).await?, ["Old published"]);
    assert_eq!(titles_of(Kind::Page).await?, ["Old page"]);
    assert!(find_published(Kind::Post, "old-published").await?.is_some());
    assert!(find_published(Kind::Post, "old-scheduled").await?.is_none());
    // The admin reads it: the list with its counts, an edit screen, a save and an add. The row
    // under a status of something else's making is the draft it always was.
    let eves = enter(&app, "Eve").await;
    let list = page(&app, &eves, "/admin/posts").await;
    let counted = counts(&list);
    assert_eq!(
        (
            counted["publish"],
            counted["future"],
            counted["draft"],
            counted["pending"],
            counted["trash"]
        ),
        (1, 1, 2, 1, 1),
        "{counted:?}"
    );
    let draft: i64 = db::table(TABLE)
        .filter(col("slug").eq("old-draft"))
        .value("id")
        .await?
        .unwrap();
    let edit = format!("/admin/posts/{draft}/edit");
    visit(&app, &eves, &edit).await.assert_ok();
    // The index moved: a draft may now have a slug that another entry has, and two published
    // entries of a kind still may not.
    add(&app, &eves, "posts", &[("title", "Old published"), ("status", "draft")])
        .await
        .assert_redirect_to("/admin/posts");
    save(
        &app,
        &eves,
        "posts",
        draft,
        &[("title", "Old draft"), ("slug", "old-published"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(&edit);
    let now_public: Option<String> = db::table(TABLE)
        .filter(col("id").eq(draft))
        .value("public_slug")
        .await?;
    assert_eq!(
        now_public.as_deref(),
        Some("old-published-2"),
        "a second published entry is given a number"
    );
    let taken = db::table(TABLE)
        .filter(col("id").eq(draft))
        .update(values! { public_slug: "old-published" })
        .await;
    assert!(taken.is_err_and(|error| db::is_unique_violation(&error)));
    app.travel_to(moment("2026-12-25T00:00:01Z"));
    assert!(find_published(Kind::Post, "old-scheduled").await?.is_some());

    Ok(())
}

/// A run of the second migration that stopped after it added the column, which MySQL and MariaDB
/// can't undo: the next run finishes it.
#[laravel::test(app = half_way)]
async fn a_migration_that_stopped_half_way_is_finished_by_the_next_run(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));

    assert_eq!(
        public_slugs().await?,
        [
            ("Half way".to_owned(), Some("half-way".to_owned())),
            ("Half way draft".to_owned(), None)
        ]
    );
    assert_eq!(indexes().await?, (true, false));
    assert!(find_published(Kind::Post, "half-way").await?.is_some());

    Ok(())
}

/// For a few hours the first migration itself made the table in its new shape, and databases
/// made then exist. The second migration finds the column and the index there and leaves the
/// table and its rows as they are: a published row without its public slug, which only something
/// else could have written there, is not given one behind anyone's back, and the migration
/// doesn't stop on the index.
#[laravel::test(app = already_new)]
async fn a_database_already_in_the_new_shape_is_left_as_it_is(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));

    assert_eq!(
        public_slugs().await?,
        [
            ("Has it".to_owned(), Some("has-it".to_owned())),
            ("Written by something else".to_owned(), None)
        ]
    );
    assert_eq!(indexes().await?, (true, false));
    assert_eq!(published(Kind::Post).count().await?, 1);

    Ok(())
}

/// What the second review's probe did: it put a table into the first shape by hand, and on
/// PostgreSQL its unique index was a plain index, where the first migration makes a constraint.
/// The second migration brings that table forward too.
#[laravel::test(app = by_hand)]
async fn a_table_put_into_the_first_shape_by_hand_is_brought_forward_too(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));

    assert_eq!(
        public_slugs().await?,
        [
            ("By hand".to_owned(), Some("by-hand".to_owned())),
            ("By hand draft".to_owned(), None)
        ]
    );
    assert_eq!(indexes().await?, (true, false));
    assert!(find_published(Kind::Post, "by-hand").await?.is_some());

    Ok(())
}

//! A save is made before anything is deleted of the history beyond the setting: what goes wrong with that is told to
//! the log and to nobody else.
//!
//! A file of its own: it changes a table, which MySQL and MariaDB keep at once.

mod common;

use std::time::Duration;

use common::*;
use laravel::db::{self, AssertSqlSafe};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};

/// Gives a column another name, so that whatever names it fails. The transaction the test runs in is ended by that on
/// MySQL and MariaDB, and another begins.
async fn renamed(table: &str, column: &str, to: &str) -> laravel::Result<()> {
    let connection = db::connection(&driver())?;
    connection
        .query(AssertSqlSafe(format!(
            "alter table {table} rename column {column} to {to}"
        )))
        .unprepared()
        .await?;
    if matches!(driver().as_str(), "mysql" | "mariadb") {
        connection.query("start transaction").unprepared().await?;
    }

    Ok(())
}

async fn saved(app: &Application, session: &TestResponse, id: i64, title: &str) -> laravel::Result<()> {
    app.put(format!("/admin/posts/{id}/edit"))
        .with_cookies_from(session)
        .form(form(&[("title", title), ("status", "draft")]))
        .await
        .assert_redirect_to(format!("/admin/posts/{id}/edit"));
    assert_eq!(stored(id).await?.unwrap().title, title);

    Ok(())
}

fn keeps_one() -> Application {
    bare().with_env("CONTENT_REVISIONS", "1").create()
}

#[laravel::test(app = keeps_one)]
async fn a_save_is_made_whatever_becomes_of_the_older_versions(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let id = plant(
        Kind::Post,
        &eve,
        "A post",
        Status::Draft,
        moment("2026-12-26T10:00:00Z"),
    )
    .await?
    .id;
    let versions = async || db::table("content_revisions").count().await;

    // Neither what the setting was nor which versions are over can be read.
    renamed("content_state", "revisions_kept", "elsewhere").await?;
    renamed("content_revisions", "id", "elsewhere").await?;
    for title in ["One", "Two", "Three"] {
        saved(&app, &eves, id, title).await?;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(versions().await?, 3);

    // The next save tries again.
    renamed("content_revisions", "elsewhere", "id").await?;
    renamed("content_state", "elsewhere", "revisions_kept").await?;
    saved(&app, &eves, id, "Four").await?;
    for _ in 0..200 {
        if versions().await? == 1 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    panic!("{} versions are there, and one should be", versions().await?);
}

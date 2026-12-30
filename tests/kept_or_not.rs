//! What becomes of a change when the answer to its commit is lost, or never comes, and of the filing when its
//! connection falls silent. The database is reached through something that lets everything by but the one
//! thing. It is told on the servers, since SQLite has no connection to lose.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use common::log::{keep_the_log, logged};
use common::proxy::{Does, holds, in_front_of};
use common::server::with_a_database;
use common::*;
use laravel::db::{self, col, values};
use laravel::foundation::Application;
use otwdesign_content::{Entry, Kind, Status};

const NOTHING: u8 = 0;
/// The next commit reaches the server, and its answer nobody.
const LOSES: u8 = 1;
/// The next commit doesn't get there, and nothing on its connection does after that.
const SWALLOWS: u8 = 2;
/// The connection on which the filing begins is heard no more, from then on.
const SILENCES: u8 = 3;

/// What becomes of `sent` where the test `wants` something, once.
fn becomes(sent: &[u8], wants: &AtomicU8) -> Does {
    let wanted = wants.load(Ordering::SeqCst);
    let is_it = match wanted {
        LOSES | SWALLOWS => holds(sent, &["COMMIT"]),
        SILENCES => holds(
            sent,
            &[
                r#"select "unfiled_at" from "content_state""#,
                "select `unfiled_at` from `content_state`",
            ],
        ),
        _ => false,
    };
    if !is_it {
        return Does::Passes;
    }
    wants.store(NOTHING, Ordering::SeqCst);

    if wanted == LOSES { Does::Loses } else { Does::Swallows }
}

/// Each change of the screens, its commit sent and not answered: it is made, whoever sent it is told that nobody knows,
/// and the log names them and it.
async fn a_lost_answer_is_told_as_one(app: &Application, does: &AtomicU8) -> laravel::Result<()> {
    let eves = enter(app, "Eve").await;
    let nobody_knows =
        "The database did not say whether this was made. Look how it stands now before you send it again.";
    // Whether the last one was told as it should be, at the form of `path` or where the page stands, and the line that `says` it.
    let is_told = async |sent: laravel::testing::TestResponse, path: &str, says: &str| -> laravel::Result<()> {
        if path.is_empty() {
            assert_eq!(told_in_place(&sent), (504, nobody_knows.to_owned()), "{says}");
        } else {
            let page = page(app, &sent, path).await;
            assert!(page.to_string().contains(nobody_knows), "{says}: {page}");
        }
        let lines: Vec<String> = logged().into_iter().filter(|line| line.contains(says)).collect();
        assert_eq!(lines.len(), 1, "{says}: {lines:?}");
        assert!(
            lines[0].contains("not known") && lines[0].contains("actor="),
            "{lines:?}"
        );

        Ok(())
    };
    let next_is_lost = || {
        logged();
        does.store(LOSES, Ordering::SeqCst);
    };

    next_is_lost();
    let sent = add(app, &eves, "tags", &[("name", "Rust")]).await;
    is_told(sent, "/admin/tags", "a category or a tag was added").await?;
    let rust = term("content_tag", "Rust").await?;

    next_is_lost();
    let sent = save(app, &eves, "tags", rust, &[("name", "Ferris"), ("slug", "rust")]).await;
    is_told(
        sent,
        &format!("/admin/tags/{rust}/edit"),
        "a category or a tag was changed",
    )
    .await?;
    assert_eq!(term("content_tag", "Ferris").await?, rust);

    next_is_lost();
    let sent = add(
        app,
        &eves,
        "posts",
        &[("title", "One"), ("status", "publish"), ("tags", "New")],
    )
    .await;
    is_told(sent, "/admin/posts/new", "an entry was added").await?;
    let post = titled("One").await?.id;

    next_is_lost();
    let sent = save(
        app,
        &eves,
        "posts",
        post,
        &[("title", "Two"), ("status", "publish"), ("tags", "Newer")],
    )
    .await;
    is_told(sent, &format!("/admin/posts/{post}/edit"), "an entry was changed").await?;
    assert_eq!(titled("Two").await?.id, post);

    next_is_lost();
    let sent = bulk(app, &eves, "posts", "trash", &[post]).await;
    is_told(sent, "", "an entry was moved to the Trash").await?;
    let trashed = Entry::find(post).await?.expect("the post");
    assert_eq!(trashed.status, Status::Trash);

    next_is_lost();
    let sent = bulk(app, &eves, "tags", "delete", &[rust]).await;
    is_told(sent, "", "a category or a tag was deleted").await?;
    assert!(terms_called("content_tag", "Ferris").await?.is_empty());

    // One that never got there: nothing is made, it is over after its limit, and holds nothing.
    logged();
    does.store(SWALLOWS, Ordering::SeqCst);
    let begun = Instant::now();
    let sent = add(app, &eves, "tags", &[("name", "Zig")]).await;
    assert!(begun.elapsed() < Duration::from_secs(20), "{:?}", begun.elapsed());
    assert!(sent.status().as_u16() < 500, "{}", sent.status());
    assert!(terms_called("content_tag", "Zig").await?.is_empty());
    let again = add(app, &eves, "tags", &[("name", "Zig")]).await;
    assert_eq!(errors(app, &again, "/admin/tags").await, serde_json::json!({}));
    term("content_tag", "Zig").await?;

    Ok(())
}

async fn unfiled() -> laravel::Result<u64> {
    let filed = db::table("taggables").select(["taggable_id"]);

    db::table("content_entries")
        .filter(col("id").is_not_in(filed))
        .count()
        .await
}

/// The filing whose first look is never answered gives up, and the next that somebody asks for goes through them all.
async fn a_silent_connection_ends_no_filing_for_good(app: &Application, does: &AtomicU8) -> laravel::Result<()> {
    let eves = enter(app, "Eve").await;
    let eve = Account::query().first().await?.expect("Eve");
    for number in 0..3 {
        let title = format!("Post {number}");
        plant(Kind::Post, &eve, &title, Status::Draft, moment("2026-12-22T10:00:00Z")).await?;
    }
    let nobody_works = async || {
        let at = laravel::now().timestamp().as_microsecond() - 61_000_000;
        db::table("content_state").update(values! { unfiled_at: at }).await
    };
    logged();
    does.store(SILENCES, Ordering::SeqCst);
    nobody_works().await?;
    visit(app, &eves, "/admin/posts").await.assert_ok();
    let begun = Instant::now();
    while !logged()
        .iter()
        .any(|line| line.contains("posts of a deleted category are left without one"))
    {
        assert!(begun.elapsed() < Duration::from_secs(45), "it waits still");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(does.load(Ordering::SeqCst), NOTHING, "it was silenced");
    assert_eq!(unfiled().await?, 3);
    nobody_works().await?;
    visit(app, &eves, "/admin/posts").await.assert_ok();
    for _ in 0..100 {
        if unfiled().await? == 0 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    Err(laravel::Error::msg("the posts are left without a category"))
}

#[laravel::test]
async fn what_the_database_does_not_answer_is_told_and_gone_on_with() -> laravel::Result<()> {
    keep_the_log();
    let does = Arc::new(AtomicU8::new(NOTHING));
    with_a_database(
        "content_kept_or_not",
        |server| {
            let wants = Arc::clone(&does);

            in_front_of(server, move |sent| becomes(sent, &wants))
        },
        async |app| {
            account_as("Eve", "editor").await?;
            a_lost_answer_is_told_as_one(app, &does).await?;

            a_silent_connection_ends_no_filing_for_good(app, &does).await
        },
    )
    .await
}

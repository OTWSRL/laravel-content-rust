//! What follows a change that is kept, whatever else goes wrong after it: its answer, its line in the log, and
//! the posts that a deleted category left.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use common::log::{keep_the_log, logged};
use common::*;
use laravel::db::{self, col, values};
use laravel::event::Event;
use laravel::model::{Created, Deleted, Updated};
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use spatie_tags::{Tag, Taggable};

const NOW: &str = "2026-12-22T10:00:00Z";

/// Whether what the application tells of a change is away: a search index, or a queue.
static AWAY: AtomicBool = AtomicBool::new(false);

async fn tells() -> laravel::Result<()> {
    if AWAY.load(Ordering::SeqCst) {
        return Err(laravel::Error::msg("the search index is away"));
    }

    Ok(())
}

fn with_a_search_index() -> Application {
    bare()
        .with_events(|events, _| {
            events.listen(|_: Event<Created<Entry>>| tells());
            events.listen(|_: Event<Updated<Entry>>| tells());
            events.listen(|_: Event<Deleted<Entry>>| tells());
            events.listen(|_: Event<Created<Tag>>| tells());
            events.listen(|_: Event<Updated<Tag>>| tells());
            events.listen(|_: Event<Deleted<Tag>>| tells());
        })
        .create()
}

/// The log is the whole program's.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The lines that hold `word`, among those logged since the last call.
fn lines_about(word: &str) -> Vec<String> {
    logged().into_iter().filter(|line| line.contains(word)).collect()
}

/// How many posts have no category.
async fn unfiled() -> laravel::Result<u64> {
    let filed = db::table("taggables")
        .join("tags", col("tags.id").eq(col("taggables.tag_id")))
        .filter(col("tags.type").eq("content_category"))
        .filter(col("taggable_type").eq("content_entry"))
        .select(["taggable_id"]);

    db::table("content_entries")
        .filter(col("type").eq("post") & col("id").is_not_in(filed))
        .count()
        .await
}

async fn until_all_are_filed() -> laravel::Result<()> {
    for _ in 0..200 {
        if unfiled().await? == 0 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    Err(laravel::Error::msg(format!(
        "{} posts have no category",
        unfiled().await?
    )))
}

/// What is written down of posts that are left without a category.
async fn written_down() -> laravel::Result<Option<i64>> {
    Ok(db::table("content_state")
        .value::<Option<i64>>("unfiled_at")
        .await?
        .flatten())
}

#[laravel::test(app = with_a_search_index)]
async fn a_change_that_is_kept_is_answered_and_followed_as_made(app: Application) -> laravel::Result<()> {
    let _alone = ONE_AT_A_TIME.lock().await;
    keep_the_log();
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    logged();
    // The default category that the application makes by itself is said like every other.
    plant(Kind::Post, &eve, "Old", Status::Draft, moment(NOW)).await?;
    app.command("content:file-posts").await.assert_exit_code(0);
    let made = lines_about("a category or a tag was added");
    assert!(made.len() == 1 && made[0].contains("actor=the application"), "{made:?}");
    let crowd = add_category(&app, &eves, "Crowd", None).await?;
    let default = term("content_category", "Uncategorized").await?;
    for number in 0..80 {
        let post = plant(Kind::Post, &eve, &format!("Post {number}"), Status::Draft, moment(NOW)).await?;
        Taggable::<Tag>::for_model("content_entry", post.id)
            .attach(&[crowd])
            .await?;
    }
    logged();

    AWAY.store(true, Ordering::SeqCst);
    // Each is made, says so, and leaves its line.
    let sent = add(
        &app,
        &eves,
        "posts",
        &[("title", "News"), ("status", "publish"), ("tags", "Rust")],
    )
    .await;
    assert_eq!(notice(&app, &sent, "/admin/posts").await["kind"], "success");
    let post = titled("News").await?;
    assert_eq!(lines_about("an entry was added").len(), 1);
    let sent = save(
        &app,
        &eves,
        "posts",
        post.id,
        &[("title", "Newer"), ("status", "publish"), ("tags", "Go")],
    )
    .await;
    let path = format!("/admin/posts/{}/edit", post.id);
    assert_eq!(notice(&app, &sent, &path).await["kind"], "success");
    assert_eq!(lines_about("an entry was changed").len(), 1);
    add(&app, &eves, "pages", &[("title", "About"), ("status", "draft")])
        .await
        .assert_redirect_to("/admin/pages");
    assert_eq!(lines_about("an entry was added").len(), 1);
    for (screen, name) in [("tags", "Zig"), ("categories", "Sport")] {
        let kind = if screen == "tags" {
            "content_tag"
        } else {
            "content_category"
        };
        let path = format!("/admin/{screen}");
        let sent = add(&app, &eves, screen, &[("name", name)]).await;
        assert_eq!(notice(&app, &sent, &path).await["kind"], "success", "{name}");
        assert_eq!(lines_about("a category or a tag was added").len(), 1, "{name}");
        let id = term(kind, name).await?;
        let renamed = format!("{name} 2");
        let sent = save(&app, &eves, screen, id, &[("name", &renamed)]).await;
        assert_eq!(
            notice(&app, &sent, &format!("{path}/{id}/edit")).await["kind"],
            "success"
        );
        assert_eq!(lines_about("a category or a tag was changed").len(), 1, "{name}");
        let sent = bulk(&app, &eves, screen, "delete", &[id]).await;
        assert_eq!(notice(&app, &sent, &path).await["kind"], "success", "{name}");
        assert_eq!(lines_about("a category or a tag was deleted").len(), 1, "{name}");
    }

    // And what is to follow it follows: the posts of a deleted category are put under the default one.
    let sent = bulk(&app, &eves, "categories", "delete", &[crowd]).await;
    let said = notice(&app, &sent, "/admin/categories").await["message"].to_string();
    assert!(said.contains("1 category deleted"), "{said}");
    assert_eq!(lines_about("a category or a tag was deleted").len(), 1);
    until_all_are_filed().await?;
    for _ in 0..100 {
        if written_down().await?.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(written_down().await?, None);
    AWAY.store(false, Ordering::SeqCst);

    // Posts that nobody works on any more are found by whoever opens the posts, once it is a minute that nobody gave a
    // sign, and not before: another copy of the application may be at them.
    let microseconds = |ago: i64| laravel::now().timestamp().as_microsecond() - ago * 1_000_000;
    let left = async |ago: i64| {
        db::table("content_state")
            .update(values! { unfiled_at: microseconds(ago) })
            .await
    };
    db::table("taggables")
        .filter(col("tag_id").eq(default))
        .delete()
        .await?;
    let posts = unfiled().await?;
    assert!(posts > 100 / 2, "{posts}");
    left(50).await?;
    page(&app, &eves, "/admin/posts").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(unfiled().await?, posts);
    left(61).await?;
    // It rests as long as it worked: what a round takes is made long here, and the next begins as much later.
    let rounds: Arc<Mutex<Vec<(Instant, bool)>>> = Arc::default();
    let seen = Arc::clone(&rounds);
    db::listen(move |query| {
        let attaches = query
            .sql
            .to_lowercase()
            .replace(['`', '"'], "")
            .contains("into taggables");
        if attaches {
            std::thread::sleep(Duration::from_millis(4));
        }
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((Instant::now(), attaches));
    });
    page(&app, &eves, "/admin/posts").await;
    // Another copy deletes a category meanwhile, and what it writes down stands: whoever began before it may have
    // passed its posts.
    tokio::time::sleep(Duration::from_millis(100)).await;
    left(0).await?;
    let theirs = written_down().await?;
    assert!(theirs.is_some() && unfiled().await? > 0);
    until_all_are_filed().await?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(written_down().await?, theirs);
    let rounds = std::mem::take(&mut *rounds.lock().unwrap_or_else(PoisonError::into_inner));
    let at: Vec<Instant> = rounds
        .iter()
        .filter(|(_, attaches)| *attaches)
        .map(|(at, _)| *at)
        .collect();
    let rest = at
        .windows(2)
        .map(|two| two[1] - two[0])
        .max()
        .expect("more than one was put under it");
    assert!(
        rest >= Duration::from_millis(200),
        "fifty took that long, and the next came after {rest:?}"
    );

    Ok(())
}

/// How many lines about filing posts are written as somebody lists a post without a category, twice.
async fn said_of_a_post_without_one(app: &Application, unfiled_at: Option<i64>) -> laravel::Result<(usize, usize)> {
    keep_the_log();
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(app, "Eve").await;
    let lists = async || {
        lines_about("");
        app.get("/admin/posts").with_cookies_from(&eves).await.assert_ok();

        lines_about("content:file-posts").len()
    };
    add(app, &eves, "posts", &[("title", "Filed"), ("status", "draft")])
        .await
        .assert_redirect();
    assert_eq!(lists().await, 0);
    let post = plant(Kind::Post, &eve, "Not filed", Status::Draft, moment(NOW)).await?;
    db::table("content_state")
        .update(values! { unfiled_at: unfiled_at })
        .await?;
    let said = (lists().await, lists().await);
    assert!(carried(post.id).await?.is_empty(), "nothing is done by itself");

    Ok(said)
}

/// Posts that lost their category with nothing written down of it, by a query, or where the application was killed in the
/// moment after: whoever lists them has the log say so, once a minute, and what files them. Nothing files them by itself,
/// since a backup that is being put back looks the same.
#[laravel::test(app = create)]
async fn the_log_says_when_posts_have_no_category_and_nobody_files_them(app: Application) -> laravel::Result<()> {
    let _alone = ONE_AT_A_TIME.lock().await;
    assert_eq!(said_of_a_post_without_one(&app, None).await?, (1, 0), "once a minute");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_log_says_nothing_of_posts_that_somebody_files(app: Application) -> laravel::Result<()> {
    let _alone = ONE_AT_A_TIME.lock().await;
    let now = laravel::now().timestamp().as_microsecond();
    assert_eq!(said_of_a_post_without_one(&app, Some(now)).await?, (0, 0));

    Ok(())
}

/// A query gave the default category another type, or deleted it: its posts are under none, and nothing says so but
/// them. As soon as a post needs a default again the log names the command that files the others, which does.
#[laravel::test(app = create)]
async fn the_log_says_when_the_default_category_was_lost(app: Application) -> laravel::Result<()> {
    let _alone = ONE_AT_A_TIME.lock().await;
    keep_the_log();
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let says = || lines_about("content:file-posts").len();
    let saves = async |title: &str| {
        add(&app, &eves, "posts", &[("title", title), ("status", "draft")])
            .await
            .assert_redirect();
        titled(title).await.map(|post| post.id)
    };
    lines_about("");
    saves("First").await?;
    assert_eq!(says(), 0, "there is no other post it could have been taken off");
    for (number, is_deleted) in [false, true].into_iter().enumerate() {
        let default = term("content_category", "Uncategorized").await?;
        let row = db::table("tags").filter(col("id").eq(default));
        if is_deleted {
            row.delete().await?;
        } else {
            row.update(values! { type: "colour" }).await?;
        }
        lines_about("");
        let post = saves(&format!("After {number}")).await?;
        assert_eq!(says(), 1);
        saves(&format!("After {number} too")).await?;
        assert_eq!(says(), 0);
        app.command("content:file-posts").await.assert_exit_code(0);
        let of_it = carried(post).await?;
        let first = carried(titled("First").await?.id).await?;
        assert!(
            of_it.iter().all(|category| first.contains(category)),
            "{first:?} {of_it:?}"
        );
    }

    Ok(())
}

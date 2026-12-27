//! What an application does once a post is kept, in a listener that waits for the commit, goes on for as long as it likes, on
//! a connection of its own. However many posts one person sends meanwhile, everybody's pages have a connection.

mod common;

use std::time::{Duration, Instant};

use common::server::with_a_site;
use common::*;
use laravel::db::{self, AssertSqlSafe};
use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;
use laravel::model::Created;
use laravel::task::sleep;
use laravel::time::ToSpan;
use otwdesign_content::Entry;

/// Longer than a save waits for its turn, in seconds.
const TAKES: u8 = 14;

/// Has the search index built again after each post, on a server that is slow today.
async fn is_indexed(event: Event<Created<Entry>>) -> laravel::Result<()> {
    if !event.model.title.starts_with("Slow") {
        return Ok(());
    }
    let waits = if driver() == "postgres" { "pg_sleep" } else { "sleep" };
    let asked = db::default_connection()?.query(AssertSqlSafe(format!("select {waits}({TAKES})")));

    asked.unprepared().await.map(drop)
}

/// Ten drafts of one contributor at once, on a site with `connections`: `made` of them are, and of any other they are told that
/// nothing was changed, and so it is. An editor reads the list of posts all the while.
async fn ten_drafts_at_once(connections: u32, made: usize) -> laravel::Result<()> {
    let slow = |app: ApplicationBuilder| {
        app.with_env("DB_MAX_CONNECTIONS", connections.to_string())
            .with_events(|events, _| {
                events.listen(is_indexed);
            })
    };
    let name = format!("content_slow_{connections}");
    with_a_site(&name, str::to_owned, slow, async |app| {
        account_as("Cy", "contributor").await?;
        account_as("Eve", "editor").await?;
        let (cys, eves) = (enter(app, "Cy").await, enter(app, "Eve").await);
        let one = async |nth: u8| {
            let title = format!("Slow {nth}");
            let sent = add(app, &cys, "posts", &[("title", &title), ("status", "draft")]).await;

            (title, sent)
        };
        let drafts = async {
            <[_; 10]>::from(tokio::join!(
                one(0),
                one(1),
                one(2),
                one(3),
                one(4),
                one(5),
                one(6),
                one(7),
                one(8),
                one(9)
            ))
        };
        let reads = async {
            let mut slowest = Duration::ZERO;
            for _ in 0..18 {
                sleep(500.milliseconds()).await;
                let began = Instant::now();
                visit(app, &eves, "/admin/posts").await.assert_ok();
                slowest = slowest.max(began.elapsed());
            }

            slowest
        };
        let (drafts, slowest) = tokio::join!(drafts, reads);
        assert!(slowest < Duration::from_secs(1), "the list of posts took {slowest:?}");
        let (mut there, mut refused) = (0, None);
        for (title, sent) in drafts {
            let is_there = Entry::query().filter(Entry::title.eq(title.as_str())).count().await? == 1;
            there += usize::from(is_there);
            sent.assert_redirect_to(if is_there { "/admin/posts" } else { "/admin/posts/new" });
            refused = refused.or((!is_there).then_some(sent));
        }
        // They are of one session, which has the words for the last of them.
        let says = errors(app, &refused.expect("one is refused"), "/admin/posts/new").await;
        assert_eq!(
            says["_form"],
            "This took too long and was given up. Nothing was changed: send it again."
        );
        assert_eq!(there, made, "with {connections} connections");

        Ok(())
    })
    .await
}

#[laravel::test]
async fn ten_slow_drafts_leave_everybody_a_connection() -> laravel::Result<()> {
    ten_drafts_at_once(10, 6).await
}

#[laravel::test]
async fn ten_slow_drafts_leave_everybody_a_connection_of_five() -> laravel::Result<()> {
    ten_drafts_at_once(5, 1).await
}

//! An application may run a request under another connection than its own, with a database for each customer say. What the
//! package keeps in memory of one database says nothing of another: work that waits at the one, or was done there, is
//! neither waited for nor left out at the other.

mod common;

use std::time::{Duration, Instant};

use common::customer::{CUSTOMER, ForACustomer, with_a_customer};
use common::*;
use laravel::db::{self, col, values};
use laravel::foundation::ApplicationBuilder;
use laravel::http::MiddlewareConfig;
use laravel::time::ToSpan;
use otwdesign_content::{Kind, Status};
use serde_json::json;
use spatie_tags::{Tag, Tags};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const NOW: &str = "2026-12-20T10:00:00Z";
/// How long what waits for nobody takes at most here.
const SOON: Duration = Duration::from_secs(3);

fn switches(middleware: &mut MiddlewareConfig, visits: ForACustomer) {
    middleware.append(visits);
}

fn as_it_is(app: ApplicationBuilder) -> ApplicationBuilder {
    app
}

/// Waits until `is_so`, for as long as `within`, and says whether it was.
async fn becomes(is_so: impl AsyncFn() -> laravel::Result<bool>, within: Duration) -> laravel::Result<bool> {
    let begun = Instant::now();
    while !is_so().await? {
        if begun.elapsed() > within {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    Ok(true)
}

/// What `asks` reads at the customer's.
async fn at_theirs<T>(asks: impl Future<Output = laravel::Result<T>>) -> laravel::Result<T> {
    db::using_connection(CUSTOMER, asks).await
}

/// Has something hold what `words` lock, on the connection of the moment, until it is told to let go.
async fn held(words: &'static str) -> (oneshot::Sender<()>, JoinHandle<laravel::Result<()>>) {
    let (let_go, waits) = oneshot::channel::<()>();
    let holds = laravel::task::spawn(async move {
        db::transaction(async |tx| {
            tx.query(words).unprepared().await?;
            let _ = waits.await;

            Ok(())
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;

    (let_go, holds)
}

/// Whether something can be held here while the rest of the database is written to. The log says where a test ends there.
fn holds_one_row() -> bool {
    let holds = driver() != "sqlite";
    if !holds {
        eprintln!("One writer at a time on SQLite: this test runs on PostgreSQL, MySQL and MariaDB.");
    }

    holds
}

/// When it was written down that posts are left without a category, if it is.
async fn written_down() -> laravel::Result<Option<i64>> {
    Ok(db::table("content_state")
        .value::<Option<i64>>("unfiled_at")
        .await?
        .flatten())
}

/// The application takes a category away of its own and one of the customer's. The customer's is written down there while
/// what is written of its own waits, and that is written as well.
#[laravel::test]
async fn a_category_taken_away_is_written_down_where_it_was() -> laravel::Result<()> {
    if !holds_one_row() {
        return Ok(());
    }
    with_a_customer(
        ["content_note", "content_note_customer"],
        as_it_is,
        switches,
        async |[own, theirs], copy, _| {
            let mut news = Vec::new();
            for each in [own, theirs] {
                let made = each.scope(async || {
                    let adas = enter(each, "Ada").await;
                    add_category(each, &adas, "News", None).await
                });
                news.push(made.await?);
            }
            let app = copy();
            app.scope(async || {
                let (let_go, holds) = held("select id from content_state for update").await;
                Tag::find(news[0]).await?.expect("its own").delete().await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                at_theirs(async { Tag::find(news[1]).await?.expect("theirs").delete().await }).await?;
                let is_there = becomes(async || Ok(at_theirs(written_down()).await?.is_some()), SOON).await?;
                let _ = let_go.send(());
                holds.await??;
                assert!(is_there, "nothing is written down at the customer's");
                assert!(becomes(async || Ok(written_down().await?.is_some()), Duration::from_secs(20)).await?);

                Ok(())
            })
            .await
        },
    )
    .await
}

/// Posts are left without a category at both. The customer's are filed while the application's own wait for whoever holds
/// one of them.
#[laravel::test]
async fn posts_are_filed_where_they_are_left() -> laravel::Result<()> {
    if !holds_one_row() {
        return Ok(());
    }
    with_a_customer(
        ["content_files", "content_files_customer"],
        as_it_is,
        switches,
        async |[own, theirs], copy, visits| {
            let mut posts = Vec::new();
            for each in [own, theirs] {
                let left = each.scope(async || {
                    let ada = named("Ada").await?;
                    let post = plant(Kind::Post, &ada, "Left", Status::Draft, moment(NOW)).await?;
                    let long_ago = (laravel::now() - 1.hour()).timestamp().as_microsecond();
                    db::table("content_state")
                        .update(values! { unfiled_at: long_ago })
                        .await?;

                    Ok::<_, laravel::Error>(post.id)
                });
                posts.push(left.await?);
            }
            let app = copy();
            app.scope(async || {
                let mut sessions = Vec::new();
                for at_the_customers in [false, true] {
                    visits.is(at_the_customers);
                    sessions.push(enter(&app, "Ada").await);
                }
                let (let_go, holds) = held("select id from content_entries for update").await;
                for (at_the_customers, session) in [false, true].into_iter().zip(&sessions) {
                    visits.is(at_the_customers);
                    visit(&app, session, "/admin/posts").await.assert_ok();
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                let filed = becomes(async || Ok(!at_theirs(carried(posts[1])).await?.is_empty()), SOON).await?;
                let _ = let_go.send(());
                holds.await??;
                assert!(filed, "the customer's post is under no category");
                assert!(
                    becomes(
                        async || Ok(!carried(posts[0]).await?.is_empty()),
                        Duration::from_secs(20)
                    )
                    .await?
                );

                Ok(())
            })
            .await
        },
    )
    .await
}

fn keeps_four(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_env("CONTENT_REVISIONS", "4")
}

/// How many earlier versions the entry `id` has.
async fn versions(id: i64) -> laravel::Result<u64> {
    db::table("content_revisions")
        .filter(col("entry_id").eq(id))
        .count()
        .await
}

/// A post, and one beside it with ten versions, as a larger setting left them: the keys of the two.
async fn with_ten_versions() -> laravel::Result<[i64; 2]> {
    let ada = named("Ada").await?;
    let saved = plant(Kind::Post, &ada, "Saved", Status::Draft, moment(NOW)).await?;
    let old = plant(Kind::Post, &ada, "Old", Status::Draft, moment(NOW)).await?;
    let ten = vec![values! { entry_id: old.id, title: "Old", body: "", excerpt: "", written_mark: 0 }; 10];
    db::table("content_revisions").insert(ten).await?;
    db::table("content_state")
        .update(values! { revisions_kept: 200 })
        .await?;

    Ok([saved.id, old.id])
}

/// A setting that was lowered is gone through at each, beside the first text that is changed there.
#[laravel::test]
async fn a_lowered_setting_is_gone_through_at_each() -> laravel::Result<()> {
    with_a_customer(
        ["content_lowered", "content_lowered_customer"],
        keeps_four,
        switches,
        async |[own, theirs], copy, visits| {
            let mut posts = Vec::new();
            for each in [own, theirs] {
                posts.push(each.scope(with_ten_versions).await?);
            }
            let app = copy();
            app.scope(async || {
                for (at_the_customers, [saved, old]) in [false, true].into_iter().zip(posts) {
                    visits.is(at_the_customers);
                    let adas = enter(&app, "Ada").await;
                    save(&app, &adas, "posts", saved, &[("title", "Anew"), ("status", "draft")])
                        .await
                        .assert_redirect();
                    let are_gone = async || {
                        let left = if at_the_customers {
                            at_theirs(versions(old)).await?
                        } else {
                            versions(old).await?
                        };

                        Ok(left == 4)
                    };
                    assert!(becomes(are_gone, SOON).await?, "the customer's: {at_the_customers}");
                }

                Ok(())
            })
            .await
        },
    )
    .await
}

/// The versions of the customer's post beyond the setting go while those of the application's own wait for whoever holds
/// one.
#[laravel::test]
async fn versions_go_where_they_are_too_many() -> laravel::Result<()> {
    if !holds_one_row() {
        return Ok(());
    }
    with_a_customer(
        ["content_versions", "content_versions_customer"],
        keeps_four,
        switches,
        async |[own, theirs], copy, visits| {
            let mut posts = Vec::new();
            for (extra, each) in [own, theirs].into_iter().enumerate() {
                let made = each.scope(async || {
                    // The numbers of the two differ, so that nothing is right by chance.
                    let ada = named("Ada").await?;
                    for _ in 0..extra * 3 {
                        plant(Kind::Post, &ada, "Before", Status::Draft, moment(NOW)).await?;
                    }

                    with_ten_versions().await
                });
                posts.push(made.await?);
            }
            let app = copy();
            app.scope(async || {
                let mut sessions = Vec::new();
                for at_the_customers in [false, true] {
                    visits.is(at_the_customers);
                    sessions.push(enter(&app, "Ada").await);
                }
                let (let_go, holds) = held("select id from content_revisions for update").await;
                for ((at_the_customers, session), [_, old]) in [false, true].into_iter().zip(&sessions).zip(&posts) {
                    visits.is(at_the_customers);
                    save(&app, session, "posts", *old, &[("title", "Anew"), ("status", "draft")])
                        .await
                        .assert_redirect();
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                let gone = becomes(async || Ok(at_theirs(versions(posts[1][1])).await? == 4), SOON).await?;
                let _ = let_go.send(());
                holds.await??;
                assert!(gone, "the customer's post has its old versions");

                Ok(())
            })
            .await
        },
    )
    .await
}

/// What the application makes waits for a table of its own database, and once that took long the rest of it is left for a
/// while. What it makes at the customer's is written there at once.
#[laravel::test]
async fn a_table_that_is_held_at_one_leaves_nothing_out_at_the_other() -> laravel::Result<()> {
    if !holds_one_row() {
        return Ok(());
    }
    with_a_customer(
        ["content_pause", "content_pause_customer"],
        as_it_is,
        switches,
        async |_, copy, _| {
            let app = copy();
            app.scope(async || {
                let makes = async |name: &'static str| {
                    let made = Tags::new("en")?
                        .create(json!({ "en": name }), Some("content_tag"))
                        .await?;

                    Ok::<_, laravel::Error>(made.id)
                };
                let has_a_row = async |id: i64| {
                    Ok::<_, laravel::Error>(db::table("content_terms").filter(col("tag_id").eq(id)).count().await? == 1)
                };
                let (let_go, holds) = held(if driver() == "postgres" {
                    "lock table content_terms in access exclusive mode"
                } else {
                    "select tag_id from content_terms for update"
                })
                .await;
                // Waited for as long as it may take, and given up.
                makes("Waits").await?;
                let theirs = at_theirs(makes("Theirs")).await?;
                let is_there = at_theirs(has_a_row(theirs)).await?;
                let _ = let_go.send(());
                holds.await??;
                assert!(is_there, "the customer's tag has no address");
                let left_out = makes("Left out").await?;
                assert!(!has_a_row(left_out).await?, "its own rest as they did");

                Ok(())
            })
            .await
        },
    )
    .await
}

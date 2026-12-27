//! What an application does once a post is kept, in a listener that waits for the commit, goes on for as long as it likes,
//! and so does a transaction of its own that has a post. Nobody waits for either who has nothing to do with it.

mod common;

use std::future::poll_fn;
use std::task::Poll;
use std::time::{Duration, Instant};

use common::server::with_a_site;
use common::*;
use laravel::db::{self, col};
use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;
use laravel::model::Created;
use laravel::task::sleep;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use otwdesign_content::{Entry, Status};

/// Tells another service of each post, which takes a second to answer.
async fn is_told_elsewhere(event: Event<Created<Entry>>) -> laravel::Result<()> {
    if event.model.title.starts_with("Told") {
        sleep(1.seconds()).await;
    }

    Ok(())
}

/// Ten drafts at the same moment on a site with half as many connections: each is kept after its second, and somebody who
/// reads or saves beside them doesn't notice.
#[laravel::test]
async fn ten_drafts_at_once_are_kept_whatever_follows_them() -> laravel::Result<()> {
    let small = |app: ApplicationBuilder| {
        app.with_env("DB_MAX_CONNECTIONS", "5").with_events(|events, _| {
            events.listen(is_told_elsewhere);
        })
    };
    with_a_site("content_told", str::to_owned, small, async |app| {
        account_as("Cy", "contributor").await?;
        account_as("Eve", "editor").await?;
        let (cys, eves) = (enter(app, "Cy").await, enter(app, "Eve").await);
        let one = async |nth: u8| {
            let title = format!("Told {nth}");
            let began = Instant::now();
            let sent = add(app, &cys, "posts", &[("title", &title), ("status", "draft")]).await;

            (sent, began.elapsed())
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
        let beside = async {
            sleep(300.milliseconds()).await;
            let began = Instant::now();
            visit(app, &eves, "/admin/posts").await.assert_ok();
            let sent = add(app, &eves, "posts", &[("title", "Beside"), ("status", "draft")]).await;
            sent.assert_redirect_to("/admin/posts");

            began.elapsed()
        };
        let (drafts, beside) = tokio::join!(drafts, beside);
        assert!(beside < Duration::from_millis(700), "beside them it took {beside:?}");
        for (sent, took) in drafts {
            sent.assert_redirect_to("/admin/posts");
            assert!(took < Duration::from_secs(3), "one took {took:?}");
        }
        let told = Entry::query().filter(Entry::title.like("Told %")).count().await?;
        assert_eq!(told, 10);

        Ok(())
    })
    .await
}

/// The application has a post and somebody's account, in a transaction that goes on, on a site with five connections. The
/// post is saved and trashed meanwhile, and that person's words are kept as they type. These three wait, and nobody else:
/// whoever does anything beside them is served, and once the transaction is through all of it is made.
#[laravel::test]
async fn whoever_needs_a_held_post_waits_alone() -> laravel::Result<()> {
    let small = |app: ApplicationBuilder| app.with_env("DB_MAX_CONNECTIONS", "5");
    with_a_site("content_held_post", str::to_owned, small, async |app| {
        let cy = account_as("Cy", "contributor").await?;
        account_as("Eve", "editor").await?;
        let (cys, eves) = (enter(app, "Cy").await, enter(app, "Eve").await);
        for title in ["Held", "Typed", "Binned"] {
            add(app, &cys, "posts", &[("title", title), ("status", "draft")]).await;
        }
        let (held, typed) = (titled("Held").await?.id, titled("Typed").await?.id);
        let binned = titled("Binned").await?.id;

        let both = [held, binned];
        let mut goes_on = db::begin().await?;
        goes_on
            .scope(async |_| {
                let entries = db::table("content_entries").filter(col("id").is_in(both));
                entries.update(db::values! { excerpt: "Imported" }).await?;
                let account = db::table("accounts").filter(col("id").eq(cy.id));

                account.update(db::values! { staff: false }).await
            })
            .await?;
        let saves = async || {
            save(
                app,
                &cys,
                "posts",
                held,
                &[("title", "Held again"), ("status", "draft")],
            )
            .await
        };
        let types = async || {
            app.post(format!("/admin/posts/{typed}/autosave"))
                .with_cookies_from(&cys)
                .header("accept", "application/json")
                .form(form(&[("title", "Typed on"), ("body", ""), ("excerpt", "")]))
                .await
        };
        let waits = async { tokio::join!(saves(), types(), bulk(app, &eves, "posts", "trash", &both)) };
        let others = async {
            let mut slowest = Duration::ZERO;
            for nth in 0..5 {
                sleep(500.milliseconds()).await;
                let began = Instant::now();
                visit(app, &eves, "/admin/posts").await.assert_ok();
                let title = format!("Beside {nth}");
                let sent = add(app, &eves, "posts", &[("title", &title), ("status", "draft")]).await;
                sent.assert_redirect_to("/admin/posts");
                slowest = slowest.max(began.elapsed());
            }
            goes_on.commit().await?;

            Ok::<_, laravel::Error>(slowest)
        };
        let (waited, slowest) = tokio::join!(waits, others);
        let slowest = slowest?;
        assert!(slowest < Duration::from_secs(1), "somebody else waited {slowest:?}");
        waited.1.assert_ok();
        assert_eq!(db::table("content_autosaves").count().await?, 1);
        for id in both {
            let post = stored(id).await?.expect("the post");
            assert_eq!(post.status, Status::Trash);
            assert!(post.excerpt == "Imported" || id == held, "{post:?}");
        }

        Ok(())
    })
    .await
}

/// One person sends ten saves of a post at the same moment, on a site with half as many connections, while something has
/// that post. They wait for each other, a few at a time, and leave the others their connections. Once it is through all
/// ten are made.
#[laravel::test]
async fn one_persons_saves_leave_the_others_their_connections() -> laravel::Result<()> {
    let small = |app: ApplicationBuilder| app.with_env("DB_MAX_CONNECTIONS", "5");
    with_a_site("content_many_saves", str::to_owned, small, async |app| {
        account_as("Cy", "contributor").await?;
        account_as("Eve", "editor").await?;
        let (cys, eves) = (enter(app, "Cy").await, enter(app, "Eve").await);
        add(app, &cys, "posts", &[("title", "Held"), ("status", "draft")]).await;
        let held = titled("Held").await?.id;

        let mut goes_on = db::begin().await?;
        let entry = db::table("content_entries").filter(col("id").eq(held));
        goes_on
            .scope(async |_| entry.update(db::values! { excerpt: "Imported" }).await)
            .await?;
        let one = async |nth: u8| {
            let title = format!("Held {nth}");
            let values = [("title", title.as_str()), ("status", "draft")];

            save(app, &cys, "posts", held, &values).await
        };
        let saves = async {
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
        let others = async {
            let mut slowest = Duration::ZERO;
            for nth in 0..4 {
                sleep(500.milliseconds()).await;
                let began = Instant::now();
                visit(app, &eves, "/admin/posts").await.assert_ok();
                let title = format!("Beside {nth}");
                let sent = add(app, &eves, "posts", &[("title", &title), ("status", "draft")]).await;
                sent.assert_redirect_to("/admin/posts");
                slowest = slowest.max(began.elapsed());
            }
            goes_on.commit().await?;

            Ok::<_, laravel::Error>(slowest)
        };
        let (saved, slowest) = tokio::join!(saves, others);
        let slowest = slowest?;
        assert!(slowest < Duration::from_secs(1), "somebody else waited {slowest:?}");
        for sent in saved {
            sent.assert_redirect_to(format!("/admin/posts/{held}/edit"));
        }

        Ok(())
    })
    .await
}

/// Thirty of one person's wait at the most, each with all that was typed in memory. One more goes back to its form at once,
/// which says that nothing of it was kept.
#[laravel::test]
async fn whoever_has_very_many_on_their_way_goes_back_to_the_form() -> laravel::Result<()> {
    let small = |app: ApplicationBuilder| app.with_env("DB_MAX_CONNECTIONS", "5");
    with_a_site("content_very_many", str::to_owned, small, async |app| {
        account_as("Cy", "contributor").await?;
        account_as("Eve", "editor").await?;
        let (cys, eves) = (enter(app, "Cy").await, enter(app, "Eve").await);
        let elsewhere = enter(app, "Cy").await;
        add(app, &eves, "categories", &[("name", "Held")]).await;
        let category = term("content_category", "Held").await?;

        let mut goes_on = db::begin().await?;
        let row = db::table("tags").filter(col("id").eq(category));
        goes_on
            .scope(async |_| row.update(db::values! { order_column: 7 }).await)
            .await?;
        let category = category.to_string();
        let posts = async |by: &TestResponse, title: &str| {
            let values = [("title", title), ("status", "draft"), ("categories", &category)];

            add(app, by, "posts", &values).await
        };
        // Two are made and thirty wait. Each is on the heap: so many in one frame are more than a thread's stack has.
        let mut on_their_way: Vec<_> = (0..32).map(|_| Box::pin(posts(&cys, "One of many"))).collect();
        let many = poll_fn(|context| {
            on_their_way.retain_mut(|one| match one.as_mut().poll(context) {
                Poll::Ready(answer) => {
                    answer.assert_redirect_to("/admin/posts");
                    false
                }
                Poll::Pending => true,
            });

            if on_their_way.is_empty() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        });
        let one_more = async {
            sleep(1.seconds()).await;
            let began = Instant::now();
            let sent = posts(&elsewhere, "One more").await;
            let took = began.elapsed();
            goes_on.commit().await?;

            Ok::<_, laravel::Error>((sent, took))
        };
        let ((), one_more) = tokio::join!(many, one_more);
        let (sent, took) = one_more?;
        assert!(took < Duration::from_secs(1), "it waited: {took:?}");
        sent.assert_redirect_to("/admin/posts/new");
        let says = errors(app, &sent, "/admin/posts/new").await["_form"].to_string();
        assert!(says.contains("nothing was changed by this one"), "{says}");
        let kept = |title: &'static str| Entry::query().filter(Entry::title.eq(title)).count();
        assert_eq!((kept("One of many").await?, kept("One more").await?), (32, 0));

        Ok(())
    })
    .await
}

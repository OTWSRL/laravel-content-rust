//! Pages that are drawn once and sent again: what each costs, and that nobody is shown what isn't so any more.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::view::Html;
use otwdesign_content::{Entry, Kind, Part, Place, RegistersContent, ShownPage, Status, redraw_pages};

mod common;

use common::server::{another_host, with_any_host};
use common::site::{Statements, as_visitors_see_it, changes, drawn_by, html, line, probe, said};
use common::{Account, add, add_category, bulk, driver, enter, moment, people, plant, save, titled};

const THEN: &str = "2026-12-01T10:00:00Z";

fn create() -> Application {
    drawn_by(probe()).create()
}

/// How often a page was drawn.
#[derive(Clone, Default)]
struct Drawings(Arc<AtomicUsize>);

impl Drawings {
    /// Counts them with a part at the foot of each page, which takes `takes`.
    fn of(&self, app: ApplicationBuilder, takes: Duration) -> ApplicationBuilder {
        let drawings = Arc::clone(&self.0);

        app.with_services(move |app| {
            app.content().place(Place::Foot, move |_| {
                let drawings = Arc::clone(&drawings);

                async move {
                    drawings.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(takes).await;

                    Ok(Html::raw("<p>drawn</p>"))
                }
            });
        })
    }

    /// Since this was last asked.
    fn since(&self) -> usize {
        self.0.swap(0, Ordering::SeqCst)
    }
}

/// What a browser asks that has the page by its tag.
async fn again(app: &Application, path: &str, tag: &str) -> TestResponse {
    app.get(path).header("if-none-match", tag).await
}

#[laravel::test(app = create)]
async fn a_page_that_is_kept_is_one_small_question(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    for number in 1..=12 {
        plant(
            Kind::Post,
            &people.author,
            &format!("Post {number}"),
            Status::Publish,
            moment(THEN),
        )
        .await?;
    }
    plant(Kind::Page, &people.author, "About", Status::Publish, moment(THEN)).await?;
    add_category(&app, &session, "News", None).await?;
    let paths = [
        "/",
        "/?page=2",
        "/blog/post-1",
        "/about",
        "/category/news",
        "/feed",
        "/sitemap.xml",
        "/robots.txt",
    ];
    let mut first = Vec::new();
    for path in paths {
        first.push(app.get(path).await);
    }
    let statements = Statements::listen();
    for (path, first) in paths.into_iter().zip(&first) {
        let second = app.get(path).await;
        let asked = statements.take();
        assert_eq!(asked.len(), 1, "{path}: {asked:#?}");
        assert!(asked[0].contains("from content_changes"), "{path}: {asked:?}");
        assert_eq!(second.status(), first.status(), "{path}");
        assert_eq!(second.text(), first.text(), "{path}");
        assert_eq!(second.header("etag"), first.header("etag"), "{path}");
        assert_eq!(second.header("cache-control"), Some("public, no-cache"), "{path}");
        assert_eq!(second.header("set-cookie"), None, "{path}");

        // A browser that has it is told that it is still right.
        let tag = second.header("etag").expect("a tag");
        let third = again(&app, path, tag).await;
        assert_eq!(third.status(), 304, "{path}");
        assert_eq!(third.text(), "", "{path}");
        assert_eq!(statements.take().len(), 1, "{path}");
    }

    // An address where nothing is isn't kept: there are as many as somebody can think of. What they are shown is, once for all.
    // Where an entry could be, one question is what is there and another one what was there once.
    let nothing = app.get("/nowhere").await;
    statements.take();
    for (path, looks) in [
        ("/nowhere", 2),
        ("/blog/nowhere", 4),
        ("/category/nowhere", 3),
        ("/nowhere/at/all", 2),
    ] {
        let answered = app.get(path).await;
        answered.assert_not_found();
        assert_eq!(answered.text(), nothing.text(), "{path}");
        assert_eq!(answered.header("cache-control"), Some("public, no-cache"), "{path}");
        let asked = statements.take();
        assert_eq!(asked.len(), 1 + looks, "{path}: {asked:#?}");
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn the_first_visit_asks_as_many_questions_however_much_there_is(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let news = add_category(&app, &session, "News", None).await?.to_string();
    for title in ["First", "Second"] {
        let values = [
            ("title", title),
            ("body", "<p>x</p>"),
            ("status", "publish"),
            ("categories", &news),
            ("tags", "Ink"),
        ];
        add(&app, &session, "posts", &values).await.assert_redirect();
    }
    for title in ["About", "Team"] {
        plant(Kind::Page, &people.author, title, Status::Publish, moment(THEN)).await?;
    }
    // Each of them as the first visit after a change.
    let statements = Statements::listen();
    let of_each = async |expected: &[(&str, usize)]| {
        for (path, expected) in expected {
            redraw_pages().await?;
            statements.take();
            app.get(*path).await;
            let asked = statements.take();
            assert_eq!(asked.len(), *expected, "{path}: {asked:#?}");
        }

        Ok::<_, laravel::Error>(())
    };
    // SQLite is asked first how many posts a category has, and in which way they are then found.
    let of_a_category = if driver() == "sqlite" { 12 } else { 10 };
    // Three are of the whole site: the changes, the next planned entry, the settings. The first pages for the menu are a fourth.
    let pages = [
        ("/", 9),
        ("/blog/first", 8),
        ("/about", 8),
        ("/category/news", of_a_category),
        ("/tag/ink", of_a_category),
        ("/feed", 6),
        ("/sitemap.xml", 9),
        ("/robots.txt", 3),
        ("/nowhere", 6),
    ];
    of_each(&pages).await?;
    // What is of the whole site is asked once, whatever page is drawn after that.
    redraw_pages().await?;
    html(&app, "/").await;
    statements.take();
    html(&app, "/about").await;
    assert_eq!(
        statements.take().len(),
        5,
        "the changes, the page, its template, who wrote it, and all pages for the tree that it shows"
    );
    html(&app, "/team").await;
    assert_eq!(statements.take().len(), 3, "the next page has the last two already");
    for number in 0..40 {
        let values = [
            ("title", format!("Post {number}")),
            ("body", "<p>x</p>".to_owned()),
            ("status", "publish".to_owned()),
            ("categories", news.clone()),
            ("tags", format!("Ink, Tag {number}")),
        ];
        let values: Vec<(&str, &str)> = values.iter().map(|(key, value)| (*key, value.as_str())).collect();
        add(&app, &session, "posts", &values).await.assert_redirect();
        plant(
            Kind::Page,
            &people.author,
            &format!("Page {number}"),
            Status::Publish,
            moment(THEN),
        )
        .await?;
    }

    of_each(&pages).await
}

#[laravel::test(app = create)]
async fn what_is_changed_in_the_admin_is_there_at_the_next_visit(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let titles = async |path: &str| -> Vec<String> {
        said(&html(&app, path).await, "listed")
            .iter()
            .map(|line| line.split(" > ").next().unwrap_or_default().to_owned())
            .collect()
    };
    assert!(titles("/").await.is_empty());
    let values = [("title", "One"), ("body", "<p>first</p>"), ("status", "publish")];
    add(&app, &session, "posts", &values).await.assert_redirect();
    assert_eq!(titles("/").await, ["One"]);
    assert!(
        html(&app, "/blog/one")
            .await
            .contains("<article><p>first</p></article>")
    );

    let one = titled("One").await?.id;
    let values = [
        ("title", "One"),
        ("body", "<p>second</p>"),
        ("status", "publish"),
        ("slug", "one"),
    ];
    save(&app, &session, "posts", one, &values).await.assert_redirect();
    assert!(
        html(&app, "/blog/one")
            .await
            .contains("<article><p>second</p></article>")
    );

    // A draft is nobody's business: the pages stay as they are.
    let before = changes().await?;
    let values = [("title", "Two"), ("body", "<p>x</p>"), ("status", "draft")];
    add(&app, &session, "posts", &values).await.assert_redirect();
    // The category that every post is in was there already.
    assert_eq!(changes().await?, before);

    let two = titled("Two").await?.id;
    let values = [
        ("title", "Two"),
        ("body", "<p>x</p>"),
        ("status", "publish"),
        ("slug", "two"),
    ];
    save(&app, &session, "posts", two, &values).await.assert_redirect();
    assert_eq!(titles("/").await, ["Two", "One"]);
    bulk(&app, &session, "posts", "trash", &[one]).await;
    assert_eq!(titles("/").await, ["Two"]);
    app.get("/blog/one").await.assert_not_found();
    bulk(&app, &session, "posts", "delete", &[one]).await;
    assert_eq!(titles("/").await, ["Two"]);

    // What is at an address that had nothing a moment ago.
    app.get("/about").await.assert_not_found();
    let values = [("title", "About"), ("body", "<p>x</p>"), ("status", "publish")];
    add(&app, &session, "pages", &values).await.assert_redirect();
    assert_eq!(line(&html(&app, "/about").await, "taken"), "page");

    // A category by another name, and gone.
    let news = add_category(&app, &session, "News", None).await?;
    assert_eq!(
        line(&html(&app, "/category/news").await, "term").split(" | ").next(),
        Some("News")
    );
    save(
        &app,
        &session,
        "categories",
        news,
        &[("name", "Latest"), ("slug", "news")],
    )
    .await
    .assert_redirect();
    assert_eq!(
        line(&html(&app, "/category/news").await, "term").split(" | ").next(),
        Some("Latest")
    );
    bulk(&app, &session, "categories", "delete", &[news]).await;
    app.get("/category/news").await.assert_not_found();

    Ok(())
}

#[laravel::test(app = create)]
async fn what_a_program_changes_through_the_model_is_there_too(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    html(&app, "/").await;
    let mut post = plant(Kind::Post, &people.author, "One", Status::Publish, moment(THEN)).await?;
    assert_eq!(said(&html(&app, "/").await, "listed").len(), 1);
    update!(post { title: "Another" }).await?;
    assert!(said(&html(&app, "/").await, "listed")[0].starts_with("Another > "));
    post.delete().await?;
    assert!(said(&html(&app, "/").await, "listed").is_empty());

    // Whoever writes past the model says so.
    plant(Kind::Post, &people.author, "Two", Status::Publish, moment(THEN)).await?;
    html(&app, "/").await;
    db::table("content_entries")
        .update(db::values! { title: "Past it" })
        .await?;
    assert!(said(&html(&app, "/").await, "listed")[0].starts_with("Two > "));
    redraw_pages().await?;
    assert!(said(&html(&app, "/").await, "listed")[0].starts_with("Past it > "));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_planned_post_is_there_at_its_minute(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    plant(
        Kind::Post,
        &people.author,
        "Soon",
        Status::Publish,
        moment("2026-12-20T09:05:00Z"),
    )
    .await?;
    let statements = Statements::listen();
    assert!(said(&html(&app, "/").await, "listed").is_empty());
    app.get("/blog/soon").await.assert_not_found();
    app.travel_to(moment("2026-12-20T09:04:59Z"));
    statements.take();
    assert!(said(&html(&app, "/").await, "listed").is_empty());
    app.get("/blog/soon").await.assert_not_found();
    assert_eq!(
        statements.take().len(),
        6,
        "the page was kept until now, and the address was looked for"
    );
    app.travel_to(moment("2026-12-20T09:05:00Z"));
    assert_eq!(said(&html(&app, "/").await, "listed").len(), 1);
    html(&app, "/blog/soon").await;
    assert!(html(&app, "/feed").await.contains("<title>Soon</title>"));
    assert!(html(&app, "/sitemap.xml").await.contains("/blog/soon</loc>"));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_planned_post_that_is_given_another_minute_is_there_at_that_one(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = |minute: u8| moment(&format!("2026-12-20T09:0{minute}:00Z"));
    app.travel_to(at(0));
    let mut post = plant(Kind::Post, &people.author, "Moved", Status::Publish, at(5)).await?;
    for title in ["Two", "At one moment"] {
        plant(Kind::Post, &people.author, title, Status::Publish, at(6)).await?;
    }
    let listed = async || said(&html(&app, "/").await, "listed").len();
    assert_eq!(listed().await, 0);
    update!(post { published_at: at(3) }).await?;
    assert_eq!(listed().await, 0);
    app.travel_to(at(3));
    assert_eq!(listed().await, 1);
    update!(post { published_at: at(8) }).await?;
    assert_eq!(listed().await, 0);
    app.travel_to(at(6));
    assert_eq!(listed().await, 2);
    app.travel_to(at(8));
    assert_eq!(listed().await, 3);

    Ok(())
}

#[laravel::test(app = create)]
async fn no_page_is_older_than_ten_minutes(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    plant(Kind::Post, &people.author, "One", Status::Publish, moment(THEN)).await?;
    assert!(html(&app, "/").await.contains("| Art |"));
    // Somebody is called otherwise now, and no content has changed.
    let mut art = people.author.clone();
    update!(art { name: "Arthur" }).await?;
    app.travel_to(moment("2026-12-20T09:09:59Z"));
    assert!(html(&app, "/").await.contains("| Art |"));
    app.travel_to(moment("2026-12-20T09:10:00Z"));
    assert!(html(&app, "/").await.contains("| Arthur |"));

    Ok(())
}

/// A database that is put back to an earlier day has seen fewer changes than the pages that are kept were drawn under. They go by
/// their time then, and those that follow are kept as ever.
#[laravel::test(app = create)]
async fn a_database_that_was_put_back_has_its_pages_kept_again(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    plant(Kind::Post, &people.author, "One", Status::Publish, moment(THEN)).await?;
    redraw_pages().await?;
    let listed = async |app: &Application| said(&html(app, "/").await, "listed").len();
    assert_eq!(listed(&app).await, 1);
    db::table("content_changes").delete().await?;

    plant(Kind::Post, &people.author, "Two", Status::Publish, moment(THEN)).await?;
    assert_eq!(changes().await?, 1);
    app.travel(10.minutes());
    assert_eq!(listed(&app).await, 2);
    let statements = Statements::listen();
    assert_eq!(listed(&app).await, 2);
    assert_eq!(statements.take().len(), 1, "it is kept");
    plant(Kind::Post, &people.author, "Three", Status::Publish, moment(THEN)).await?;
    assert_eq!(listed(&app).await, 3);

    Ok(())
}

#[laravel::test]
async fn a_change_that_is_undone_leaves_every_page_as_it_is() -> laravel::Result<()> {
    let drawings = Drawings::default();
    let app = drawings.of(drawn_by(probe()), Duration::ZERO).create();
    app.scope(async || {
        let people = people().await?;
        let mut post = plant(Kind::Post, &people.author, "One", Status::Publish, moment(THEN)).await?;
        let before = html(&app, "/").await;
        drawings.since();
        let seen = changes().await?;

        let undone: laravel::Result<()> = db::transaction(async |_| {
            update!(post { title: "Another" }).await?;

            Err(laravel::Error::msg("something behind it failed"))
        })
        .await;
        assert!(undone.is_err());
        assert_eq!(changes().await?, seen);
        assert_eq!(html(&app, "/").await, before);
        assert_eq!(drawings.since(), 0);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test]
async fn a_page_is_drawn_once_for_all_who_wait_for_it() -> laravel::Result<()> {
    let drawings = Drawings::default();
    let app = drawings.of(drawn_by(probe()), Duration::from_millis(300)).create();
    app.scope(async || {
        let waiting: Vec<_> = (0..20).map(|_| app.get("/")).collect();
        let mut waiting: Vec<_> = waiting.into_iter().map(|asked| Box::pin(asked.into_future())).collect();
        // All of them are on their way before the first has its answer.
        let mut answers = Vec::new();
        std::future::poll_fn(|context| {
            waiting.retain_mut(|asked| match asked.as_mut().poll(context) {
                std::task::Poll::Ready(answer) => {
                    answers.push(answer);
                    false
                }
                std::task::Poll::Pending => true,
            });
            if waiting.is_empty() {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        })
        .await;
        assert_eq!(answers.len(), 20);
        for answer in &answers {
            answer.assert_ok();
            assert_eq!(answer.text(), answers[0].text());
        }
        assert_eq!(drawings.since(), 1);

        // Whoever goes away before it is there leaves it to the next.
        redraw_pages().await?;
        let gone = tokio::time::timeout(Duration::from_millis(100), app.get("/").into_future()).await;
        assert!(gone.is_err(), "the page takes longer than they waited");
        assert_eq!(html(&app, "/").await, answers[0].text());
        assert_eq!(drawings.since(), 1);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test]
async fn a_change_while_a_page_is_drawn_has_it_drawn_again() -> laravel::Result<()> {
    let drawings = Drawings::default();
    let app = drawings.of(drawn_by(probe()), Duration::from_millis(300)).create();
    app.scope(async || {
        let people = people().await?;
        let drawing = tokio::spawn(app.get("/").into_future());
        while drawings.0.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        plant(Kind::Post, &people.author, "Meanwhile", Status::Publish, moment(THEN)).await?;
        let second = html(&app, "/").await;
        assert!(
            !drawing.is_finished() || drawings.0.load(Ordering::SeqCst) == 2,
            "they met"
        );
        assert_eq!(said(&second, "listed").len(), 1, "who comes after the change sees it");
        drawing.await.expect("an answer").assert_ok();
        // What was begun before the change isn't what is kept.
        assert_eq!(said(&html(&app, "/").await, "listed").len(), 1);
        assert_eq!(drawings.since(), 2);

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// A part that says what number it was given when it was drawn, and fails on demand.
#[laravel::test]
async fn a_page_without_a_part_that_failed_is_kept_for_a_minute() -> laravel::Result<()> {
    let fails = Arc::new(AtomicUsize::new(0));
    let failing = Arc::clone(&fails);
    let app = drawn_by(probe())
        .with_services(move |app| {
            app.content().place(Place::Foot, move |_| {
                let fails = failing.load(Ordering::SeqCst);
                async move {
                    match fails {
                        1 => Err(laravel::Error::msg("the other server said no")),
                        2 => panic!("nobody thought of this"),
                        _ => Ok(Html::raw("<p>the part</p>")),
                    }
                }
            });
        })
        .create();
    app.scope(async || {
        app.travel_to(moment("2026-12-20T09:00:00Z"));
        for how in [1, 2] {
            fails.store(how, Ordering::SeqCst);
            redraw_pages().await?;
            let without = html(&app, "/").await;
            assert!(
                without.contains("taken: front-page") && !without.contains("the part"),
                "{without}"
            );
            fails.store(0, Ordering::SeqCst);
            assert!(!html(&app, "/").await.contains("the part"), "it is kept a while");
            app.travel(1.minute());
            assert!(html(&app, "/").await.contains("<p>the part</p>"));
        }

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// A package asks another server for its part, and that one never answers.
#[laravel::test]
async fn a_part_that_never_comes_keeps_its_page_for_three_seconds_and_no_other() -> laravel::Result<()> {
    let app = drawn_by(probe())
        .with_services(|app| {
            app.content().place(Place::Foot, async |page: ShownPage| {
                if page.url() == "/blog/hello" {
                    std::future::pending::<()>().await;
                }

                Ok(Html::raw("<p>the part</p>"))
            });
        })
        .create();
    app.scope(async || {
        let people = people().await?;
        plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
        let begun = Instant::now();
        let (slow, quick) = tokio::join!(html(&app, "/blog/hello"), async {
            let page = html(&app, "/").await;

            (page, begun.elapsed())
        });
        let took = begun.elapsed();
        assert!(
            line(&slow, "here").contains("Hello") && !slow.contains("the part"),
            "{slow}"
        );
        assert!(took >= Duration::from_secs(3), "{took:?}");
        let (page, took) = quick;
        assert!(page.contains("<p>the part</p>"), "{page}");
        assert!(took < Duration::from_secs(3), "{took:?}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test]
async fn a_part_that_ends_at_a_known_moment_is_gone_then() -> laravel::Result<()> {
    let app = drawn_by(probe())
        .with_services(|app| {
            app.content().place(Place::Foot, async |_| {
                let ends = moment("2026-12-20T09:05:00Z");
                let is_over = laravel::now().timestamp() >= ends;

                Ok(if is_over {
                    Part::default()
                } else {
                    Part::from(Html::raw("<p>today only</p>")).until(ends)
                })
            });
        })
        .create();
    app.scope(async || {
        for (now, is_there) in [
            ("2026-12-20T09:00:00Z", true),
            ("2026-12-20T09:04:59Z", true),
            ("2026-12-20T09:05:00Z", false),
            ("2026-12-20T09:06:00Z", false),
        ] {
            app.travel_to(moment(now));
            assert_eq!(html(&app, "/").await.contains("today only"), is_there, "{now}");
        }

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test]
async fn what_one_copy_of_the_site_changes_the_other_shows_at_its_next_visit() -> laravel::Result<()> {
    let theme = || otwdesign_content::service_provider().theme(probe());
    with_any_host("content_site_copies", theme(), as_visitors_see_it, async |one| {
        let author = create!(Account {
            name: "Art",
            email: "art@example.test",
            password: "x",
            staff: false
        })
        .await?;
        let two = another_host(one, theme(), as_visitors_see_it);
        let seen = async |by: &Application| -> laravel::Result<usize> {
            by.scope(async || Ok(said(&html(by, "/").await, "listed").len())).await
        };
        assert_eq!((seen(one).await?, seen(&two).await?), (0, 0));
        for number in 1..=3 {
            plant(
                Kind::Post,
                &author,
                &format!("Post {number}"),
                Status::Publish,
                moment(THEN),
            )
            .await?;
            assert_eq!((seen(&two).await?, seen(one).await?), (number, number));
        }
        // A change that is taken back in the end leaves everything as it was.
        let before = changes().await?;
        let undone: laravel::Result<()> = db::transaction(async |_| {
            plant(Kind::Post, &author, "Never", Status::Publish, moment(THEN)).await?;

            Err(laravel::Error::msg("no"))
        })
        .await;
        assert!(undone.is_err());
        assert_eq!(changes().await?, before);
        assert_eq!((seen(&two).await?, seen(one).await?), (3, 3));

        Ok(())
    })
    .await
}

#[laravel::test]
async fn what_one_copy_changes_while_the_other_draws_it_is_drawn_again_there() -> laravel::Result<()> {
    let theme = || otwdesign_content::service_provider().theme(probe());
    with_any_host("content_site_meeting", theme(), as_visitors_see_it, async |one| {
        let author = create!(Account {
            name: "Art",
            email: "art@example.test",
            password: "x",
            staff: false
        })
        .await?;
        let drawings = Drawings::default();
        let slow = |app: ApplicationBuilder| drawings.of(as_visitors_see_it(app), Duration::from_millis(300));
        let two = another_host(one, theme(), slow);
        let seen = async || two.scope(async || said(&html(&two, "/").await, "listed").len()).await;
        let (_, changed) = tokio::join!(seen(), async {
            while drawings.0.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            plant(Kind::Post, &author, "Meanwhile", Status::Publish, moment(THEN)).await?;
            assert_eq!(drawings.0.load(Ordering::SeqCst), 1, "they met");
            assert_eq!(seen().await, 1, "who comes after the change sees it");

            Ok::<_, laravel::Error>(())
        });
        changed?;
        assert_eq!(seen().await, 1, "what was begun before the change isn't what is kept");
        assert_eq!(drawings.since(), 2);

        Ok(())
    })
    .await
}

/// A page may have been taken back since it was drawn, and only the database knows.
#[laravel::test]
async fn while_the_database_has_no_answer_there_is_no_page_and_then_it_is_back() -> laravel::Result<()> {
    let theme = otwdesign_content::service_provider().theme(probe());
    with_any_host("content_site_silent", theme, as_visitors_see_it, async |app| {
        let run = async |sql: &'static str| db::default_connection()?.query(sql).unprepared().await.map(drop);
        let before = html(app, "/").await;
        run("alter table content_changes rename to content_changes_away").await?;
        for path in ["/", "/", "/feed", "/nowhere"] {
            app.get(path).await.assert_server_error();
        }
        run("alter table content_changes_away rename to content_changes").await?;
        assert_eq!(html(app, "/").await, before);

        Ok(())
    })
    .await
}

/// What the page was drawn before, and what it doesn't know of: a change that began before and is kept after it was drawn.
#[laravel::test]
async fn a_change_that_is_kept_late_is_missed_by_no_page() -> laravel::Result<()> {
    if driver() == "sqlite" {
        eprintln!("One writer at a time on SQLite: this test runs on PostgreSQL, MySQL and MariaDB.");
        return Ok(());
    }
    let theme = otwdesign_content::service_provider().theme(probe());
    with_any_host("content_site_late", theme, as_visitors_see_it, async |app| {
        let author = create!(Account {
            name: "Art",
            email: "art@example.test",
            password: "x",
            staff: false
        })
        .await?;
        let listed = async || said(&html(app, "/").await, "listed").len();
        assert_eq!(listed().await, 0);
        let (written, is_written) = tokio::sync::oneshot::channel();
        let (go, goes) = tokio::sync::oneshot::channel::<()>();
        let late = {
            let author = author.clone();
            laravel::task::spawn(async move {
                db::transaction(async |_| {
                    plant(Kind::Post, &author, "Late", Status::Publish, moment(THEN)).await?;
                    written.send(()).expect("somebody waits for it");
                    goes.await.expect("a word");

                    Ok::<_, laravel::Error>(())
                })
                .await
            })
        };
        is_written.await.expect("it was written");
        // Another change comes, is kept, and its page is drawn, while the first one is still open. Neither waits for the other.
        let quick = tokio::time::timeout(
            Duration::from_secs(2),
            plant(Kind::Post, &author, "Quick", Status::Publish, moment(THEN)),
        );
        quick.await.expect("it didn't have to wait")?;
        assert_eq!(listed().await, 1, "the quick one alone");
        assert!(!late.is_finished(), "the late one is open while the page is drawn");
        go.send(()).expect("the change waits");
        late.await.expect("it ended")?;
        assert_eq!(listed().await, 2, "both");

        Ok(())
    })
    .await
}

/// How many statements more a change runs with a theme than without one. It fails where it runs others than it does without, or
/// where one of those more isn't about what the site has seen.
async fn more_with_a_theme(
    change: impl AsyncFn(&Application, &common::People, &Statements) -> laravel::Result<()>,
) -> laravel::Result<usize> {
    let mut ran = [Vec::new(), Vec::new()];
    for (app, ran) in [common::bare(), drawn_by(probe())].into_iter().zip(&mut ran) {
        // Earlier versions that are one too many are taken away beside a save, and so at no fixed moment.
        let app = app.with_env("CONTENT_REVISIONS", "all").create();
        let asked: laravel::Result<Vec<String>> = app
            .scope(async || {
                let people = people().await?;
                let statements = Statements::listen();
                change(&app, &people, &statements).await?;

                Ok(statements.take())
            })
            .await;
        *ran = asked?;
    }
    let [without, with] = ran;
    let (marks, others): (Vec<String>, Vec<String>) = with
        .into_iter()
        .partition(|statement| statement.contains("content_changes"));
    assert_eq!(others, without, "all else is the same");

    Ok(marks.len())
}

#[laravel::test]
async fn a_save_runs_one_statement_more_for_the_site() -> laravel::Result<()> {
    let more = more_with_a_theme(async |app, _, statements| {
        let session = enter(app, "Ada").await;
        let values = [("title", "One"), ("body", "<p>x</p>"), ("status", "publish")];
        add(app, &session, "posts", &values).await.assert_redirect();
        let one = titled("One").await?.id;
        let with = |body| [("title", "One"), ("body", body), ("status", "publish"), ("slug", "one")];
        // The first change of a text has each process look once for versions that are too many, beside the save.
        save(app, &session, "posts", one, &with("<p>y</p>"))
            .await
            .assert_redirect();
        statements.wait_for("revisions_kept").await;
        statements.take();
        save(app, &session, "posts", one, &with("<p>z</p>"))
            .await
            .assert_redirect();

        Ok(())
    })
    .await?;
    assert_eq!(more, 1);
    // A draft runs none.
    let more = more_with_a_theme(async |app, _, statements| {
        let session = enter(app, "Ada").await;
        let values = [("title", "One"), ("body", "<p>x</p>"), ("status", "draft")];
        add(app, &session, "posts", &values).await.assert_redirect();
        let one = titled("One").await?.id;
        statements.take();
        save(app, &session, "posts", one, &values).await.assert_redirect();

        Ok(())
    })
    .await?;
    assert_eq!(more, 0);

    Ok(())
}

#[laravel::test]
async fn many_entries_at_once_are_one_change() -> laravel::Result<()> {
    // As many as the list shows on its longest page.
    let more = more_with_a_theme(async |app, people, statements| {
        let session = enter(app, "Ada").await;
        for number in 0..100 {
            plant(
                Kind::Post,
                &people.author,
                &format!("Post {number}"),
                Status::Publish,
                moment(THEN),
            )
            .await?;
        }
        let ids: Vec<i64> = Entry::query().pluck(Entry::id).await?;
        statements.take();
        bulk(app, &session, "posts", "trash", &ids).await;
        assert_eq!(
            Entry::query().filter(Entry::status.eq(Status::Trash)).count().await?,
            100
        );

        Ok(())
    })
    .await?;
    // The check that they are in the Trash is one in both.
    assert_eq!(more, 1);

    // What a thousand posts of a person who is deleted are given to somebody else with.
    let more = more_with_a_theme(async |app, people, statements| {
        let session = enter(app, "Ada").await;
        for number in 0..1_000 {
            plant(
                Kind::Post,
                &people.author,
                &format!("Post {number}"),
                Status::Publish,
                moment(THEN),
            )
            .await?;
        }
        statements.take();
        app.post(format!("/admin/users/delete?ids={}", people.author.id))
            .with_cookies_from(&session)
            .header("accept", "application/json")
            .json(serde_json::json!({ "action": "delete", "values": { "to": people.editor.id.to_string() } }))
            .await
            .assert_ok();
        let given = Entry::query().filter(Entry::author_id.eq(people.editor.id));
        assert_eq!(given.count().await?, 1_000);

        Ok(())
    })
    .await?;
    assert_eq!(more, 1);

    Ok(())
}

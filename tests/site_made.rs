//! Answers of the application's own that are kept as the site's pages are, `kept_like_a_page`, and what it has read of the site for
//! many of them, `remembered`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::http::Method;
use laravel::lang;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use otwdesign_content::{Kind, Status, kept_like_a_page, published, redraw_pages, remembered};
use tokio::task::JoinSet;

mod common;

use common::site::{Statements, begun, drawn_by, html, set};
use common::{bare, enter, moment, people, plant};

const THEN: &str = "2026-12-01T10:00:00Z";

/// How often each handler was asked to make its answer. Each belongs to one test.
static TITLES: AtomicUsize = AtomicUsize::new(0);
static SLOW: AtomicUsize = AtomicUsize::new(0);
static SEEN: AtomicUsize = AtomicUsize::new(0);
static LARGE: AtomicUsize = AtomicUsize::new(0);
static FOUND: AtomicUsize = AtomicUsize::new(0);
static READ: AtomicUsize = AtomicUsize::new(0);
static READ_SLOWLY: AtomicUsize = AtomicUsize::new(0);
/// Whether the next reading fails.
static FAILS: AtomicBool = AtomicBool::new(false);

async fn titles() -> laravel::Result<Option<String>> {
    let posts = published(Kind::Post).in_brief().await?;
    let titles: Vec<String> = posts.into_iter().map(|post| post.title).collect();

    Ok(Some(serde_json::to_string(&titles)?))
}

/// `GET /titles.json`
async fn of_all(request: Request) -> laravel::Result<Response> {
    kept_like_a_page(&request, "application/json", || {
        TITLES.fetch_add(1, Ordering::SeqCst);
        titles()
    })
    .await
}

/// `GET /twice`: one path with two answers, by what was asked for.
async fn twice(request: Request) -> laravel::Result<Response> {
    let kind = if request.accepts(&["text/html"]) {
        "text/html; charset=utf-8"
    } else {
        "text/plain; charset=utf-8"
    };

    kept_like_a_page(&request, kind, move || async move {
        Ok(Some(format!("{} in {}", kind, lang::locale())))
    })
    .await
}

/// `GET /here`: the site by the name that it was asked for by.
async fn here(request: Request) -> laravel::Result<Response> {
    kept_like_a_page(&request, "text/plain", || async { Ok(Some(laravel::url::to("/here"))) }).await
}

/// `GET /slow`
async fn slow(request: Request) -> laravel::Result<Response> {
    kept_like_a_page(&request, "text/plain", || async {
        SLOW.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;

        Ok(Some("made".to_owned()))
    })
    .await
}

/// `GET /seen`: how often it was made.
async fn seen(request: Request) -> laravel::Result<Response> {
    kept_like_a_page(&request, "text/plain", || async {
        let before = SEEN.fetch_add(1, Ordering::SeqCst);

        Ok(Some((before + 1).to_string()))
    })
    .await
}

/// `GET /changing`: for `?undone` it is made inside a change that isn't kept.
async fn changing(request: Request) -> laravel::Result<Response> {
    if request.uri().query() != Some("undone") {
        return kept_like_a_page(&request, "text/plain", || async { Ok(Some("as it is".to_owned())) }).await;
    }
    let mut answer = None;
    let undone: laravel::Result<()> = db::transaction(async |_| {
        redraw_pages().await?;
        answer = Some(kept_like_a_page(&request, "text/plain", || async { Ok(Some("never was".to_owned())) }).await?);

        Err(laravel::Error::msg("something else is wrong"))
    })
    .await;
    assert!(undone.is_err());

    Ok(answer.expect("an answer"))
}

/// `GET /large`: as long as a hundred pages.
async fn large(request: Request) -> laravel::Result<Response> {
    kept_like_a_page(&request, "text/plain", || async {
        LARGE.fetch_add(1, Ordering::SeqCst);

        Ok(Some("x".repeat(2_100_000)))
    })
    .await
}

/// `GET /of/{name}`: nothing is at most of them.
async fn of_one(request: Request) -> laravel::Result<Response> {
    let name = request.path().trim_start_matches("/of/").to_owned();
    kept_like_a_page(&request, "text/plain", move || {
        FOUND.fetch_add(1, Ordering::SeqCst);
        let name = name.clone();

        async move {
            match name.as_str() {
                "ann" => Ok(Some("Ann".to_owned())),
                "broken" => Err(laravel::Error::msg("the printer is on fire")),
                _ => Ok(None),
            }
        }
    })
    .await
}

/// The titles of all posts, read once for many answers.
struct Titles(String);

async fn remembered_titles() -> laravel::Result<String> {
    let titles = remembered(|| async {
        READ.fetch_add(1, Ordering::SeqCst);

        Ok(Titles(titles().await?.unwrap_or_default()))
    })
    .await?;

    Ok(titles.0.clone())
}

/// `GET /for?ann`: an answer for whoever asks, in the language that stands behind a `,`.
async fn for_whom(request: Request) -> laravel::Result<Response> {
    let asked = request.uri().query().unwrap_or_default();
    let (name, language) = asked.split_once(',').unwrap_or((asked, "en"));
    lang::set_locale(language);

    Ok(Response::new(format!("{} for {name}", remembered_titles().await?)))
}

/// What takes its time to be read.
struct Slowly(usize);

/// `GET /slowly`: which reading the answer is of.
async fn slowly() -> laravel::Result<Response> {
    let read = remembered(|| async {
        let before = READ_SLOWLY.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;
        if FAILS.swap(false, Ordering::SeqCst) {
            return Err(laravel::Error::msg("the printer is on fire"));
        }

        Ok(Slowly(before + 1))
    })
    .await?;

    Ok(Response::new(read.0.to_string()))
}

/// `GET /being-changed`: what is read inside a change that isn't kept.
async fn being_changed() -> laravel::Result<Response> {
    let mut read = String::new();
    let undone: laravel::Result<()> = db::transaction(async |_| {
        db::query!("update content_entries set title = 'Never was'")
            .update()
            .await?;
        redraw_pages().await?;
        read = remembered_titles().await?;

        Err(laravel::Error::msg("something else is wrong"))
    })
    .await;
    assert!(undone.is_err());

    Ok(Response::new(read))
}

fn with_answers(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_routing(|routing, _| {
        routing.routes(|route| {
            route.get("/titles.json", of_all);
            route.get("/twice", twice);
            route.get("/here", here);
            route.get("/seen", seen);
            route.get("/changing", changing);
            route.get("/slow", slow);
            route.get("/large", large);
            route.get("/of/{name}", of_one);
            route.get("/for", for_whom);
            route.get("/being-changed", being_changed);
            route.get("/slowly", slowly);
        });
    })
}

fn create() -> Application {
    with_answers(drawn_by(begun())).create()
}

#[laravel::test(app = create)]
async fn an_answer_is_made_once_and_then_it_is_one_small_question(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    plant(
        Kind::Post,
        &people.author,
        "Soon",
        Status::Publish,
        moment("2026-12-20T09:05:00Z"),
    )
    .await?;
    let first = app.get("/titles.json").await;
    first
        .assert_ok()
        .assert_header("content-type", "application/json")
        .assert_header("cache-control", "public, no-cache");
    assert_eq!(first.text(), r#"["Hello"]"#);
    assert!(first.header("set-cookie").is_none());

    let statements = Statements::listen();
    for path in ["/titles.json", "/titles.json?v=2", "/titles.json?v=3"] {
        assert_eq!(html(&app, path).await, r#"["Hello"]"#);
        assert_eq!(statements.take().len(), 1, "{path}");
    }
    let tag = first.header("etag").expect("a tag").to_owned();
    let told = app.get("/titles.json").header("if-none-match", &tag).await;
    told.assert_status(304).assert_header("etag", &tag);
    assert!(told.bytes().is_empty());
    let head = app.request(Method::HEAD, "/titles.json").await;
    head.assert_ok().assert_header("etag", &tag);
    assert_eq!(head.text(), "");
    assert_eq!(TITLES.load(Ordering::SeqCst), 1);

    // A planned post is in it from its minute on, and what is changed is there at the next visit.
    app.travel_to(moment("2026-12-20T09:05:00Z"));
    assert_eq!(html(&app, "/titles.json").await, r#"["Soon","Hello"]"#);
    plant(Kind::Post, &people.author, "More", Status::Publish, moment(THEN)).await?;
    redraw_pages().await?;
    assert_eq!(html(&app, "/titles.json").await.matches('"').count(), 6);
    assert_eq!(TITLES.load(Ordering::SeqCst), 3);
    app.travel_to(moment("2026-12-20T09:05:00Z") + 11.minutes());
    html(&app, "/titles.json").await;
    assert_eq!(TITLES.load(Ordering::SeqCst), 4, "none is older than ten minutes");

    Ok(())
}

#[laravel::test(app = create)]
async fn two_kinds_of_one_address_are_two_answers(app: Application) {
    for _ in 0..2 {
        for (asked, answered) in [
            ("text/html", "text/html; charset=utf-8"),
            ("text/plain", "text/plain; charset=utf-8"),
        ] {
            let answer = app.get("/twice").header("accept", asked).await;
            answer.assert_ok().assert_header("content-type", answered);
            assert_eq!(answer.text(), format!("{answered} in en"));
        }
    }
}

#[laravel::test(app = create)]
async fn the_name_by_which_one_asked_is_given_to_no_other(app: Application) {
    for (host, answered) in [
        ("old.example.com", "https://old.example.com/here"),
        ("other.example.com", "https://other.example.com/here"),
        ("www.example.com", "https://www.example.com/here"),
        // By now the site's own is there for everybody.
        ("old.example.com", "https://www.example.com/here"),
    ] {
        assert_eq!(app.get("/here").header("host", host).await.text(), answered);
    }
}

#[laravel::test(app = create)]
async fn it_is_made_once_for_all_who_wait_for_it(app: Application) {
    let answers = tokio::join!(app.get("/slow"), app.get("/slow"), app.get("/slow"), app.get("/slow"));
    for answer in [answers.0, answers.1, answers.2, answers.3] {
        assert_eq!(answer.text(), "made");
    }
    assert_eq!(SLOW.load(Ordering::SeqCst), 1);
}

#[laravel::test(app = create)]
async fn what_would_take_the_place_of_a_hundred_pages_is_sent_and_not_kept(app: Application) {
    for visit in 1..=2 {
        let answer = app.get("/large").header("accept-encoding", "gzip, br").await;
        answer.assert_ok().assert_header("content-encoding", "br");
        assert!(answer.bytes().len() < 1_000);
        assert_eq!(LARGE.load(Ordering::SeqCst), visit);
    }
}

#[laravel::test(app = create)]
async fn what_is_not_there_is_a_404_and_what_fails_an_error_and_neither_is_kept(app: Application) {
    for visit in 1..=2 {
        app.get("/of/nobody").await.assert_not_found();
        app.get("/of/broken").await.assert_status(500);
        assert_eq!(FOUND.load(Ordering::SeqCst), 2 * visit);
    }
    for _ in 0..2 {
        assert_eq!(html(&app, "/of/ann").await, "Ann");
        assert_eq!(FOUND.load(Ordering::SeqCst), 5);
    }
}

#[laravel::test(app = create)]
async fn search_engines_are_told_to_leave_it_alone_with_the_pages(app: Application) -> laravel::Result<()> {
    people().await?;
    app.get("/twice").await.assert_header_missing("x-robots-tag");
    let ada = enter(&app, "Ada").await;
    let reading = [
        ("front", "posts"),
        ("posts_per_page", "10"),
        ("discourage_search_engines", "1"),
    ];
    set(&app, &ada, "/admin/settings/reading", &reading)
        .await
        .assert_redirect();
    app.get("/twice")
        .await
        .assert_header("x-robots-tag", "noindex, nofollow");

    Ok(())
}

/// The number that an answer is kept under is the next change's, where this one is undone.
#[laravel::test(app = create)]
async fn what_is_made_inside_a_change_is_for_whoever_made_it(app: Application) -> laravel::Result<()> {
    let own = app.get("/changing?undone").await;
    assert_eq!(own.text(), "never was");
    own.assert_header("cache-control", "private, no-store");

    redraw_pages().await?;
    let after = app.get("/changing").await;
    assert_eq!(after.text(), "as it is");
    after.assert_header("cache-control", "public, no-cache");

    Ok(())
}

#[laravel::test(app = create)]
async fn what_was_read_of_the_site_is_remembered_until_something_is_changed(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let soon = moment("2026-12-20T09:05:00Z");
    plant(Kind::Post, &people.author, "Soon", Status::Publish, soon).await?;
    assert_eq!(html(&app, "/for?ann").await, r#"["Hello"] for ann"#);

    let statements = Statements::listen();
    for name in ["ben", "cem"] {
        assert_eq!(
            html(&app, &format!("/for?{name}")).await,
            format!(r#"["Hello"] for {name}"#)
        );
        assert_eq!(statements.take().len(), 1, "{name}");
    }
    assert_eq!(READ.load(Ordering::SeqCst), 1);
    html(&app, "/for?ann,de").await;
    assert_eq!(READ.load(Ordering::SeqCst), 2, "another language");
    // Whoever asks may name any number of them. Those that were asked for last are remembered.
    for number in 0..100 {
        html(&app, &format!("/for?ann,x{number}")).await;
    }
    html(&app, "/for?ann,x99").await;
    assert_eq!(READ.load(Ordering::SeqCst), 102);
    html(&app, "/for?ann,x0").await;
    assert_eq!(READ.load(Ordering::SeqCst), 103);

    // What is read inside a change is for that alone, also where the next change has the same number.
    assert_eq!(html(&app, "/being-changed").await, r#"["Never was"]"#);
    redraw_pages().await?;
    assert_eq!(html(&app, "/for?ann").await, r#"["Hello"] for ann"#);

    app.travel_to(soon);
    assert_eq!(html(&app, "/for?ann").await, r#"["Soon","Hello"] for ann"#);
    let read = READ.load(Ordering::SeqCst);
    app.travel_to(soon + 9.minutes());
    html(&app, "/for?ann").await;
    assert_eq!(READ.load(Ordering::SeqCst), read);
    app.travel_to(soon + 11.minutes());
    html(&app, "/for?ann").await;
    assert_eq!(READ.load(Ordering::SeqCst), read + 1, "none is older than ten minutes");

    Ok(())
}

#[laravel::test(app = create)]
async fn fifty_who_ask_right_after_a_change_read_it_once(app: Application) -> laravel::Result<()> {
    let fifty = async || {
        let asked: JoinSet<_> = (0..50).map(|_| app.get("/slowly").into_future()).collect();

        asked.join_all().await
    };
    for reading in ["1", "2"] {
        assert!(fifty().await.iter().all(|answer| answer.text() == reading), "{reading}");
        redraw_pages().await?;
    }
    assert_eq!(READ_SLOWLY.load(Ordering::SeqCst), 2);

    // Nobody is given what one of them failed with.
    FAILS.store(true, Ordering::SeqCst);
    let failed = fifty().await.iter().filter(|answer| answer.status() == 500).count();
    assert_eq!(failed, 1);

    Ok(())
}

/// The host while somebody works on it.
fn at_work() -> Application {
    with_answers(drawn_by(begun())).with_env("APP_DEBUG", "true").create()
}

#[laravel::test(app = at_work)]
async fn it_is_made_for_each_visit_while_somebody_works_on_the_site(app: Application) {
    for visit in 1..=2 {
        let answer = app.get("/seen").await;
        assert_eq!(answer.text(), visit.to_string());
        answer.assert_header("cache-control", "private, no-store");
    }
}

/// What both say where the site has no theme.
async fn refused(request: Request) -> laravel::Result<Response> {
    let kept = kept_like_a_page(&request, "text/plain", titles).await.map(|_| ());
    let read = remembered_titles().await.map(|_| ());
    let said = [kept, read].map(|refused| refused.map_or_else(|error| error.to_string(), |()| "answered".to_owned()));

    Ok(Response::new(said.join("\n")))
}

fn without_a_theme() -> Application {
    bare()
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.get("/refused", refused);
            });
        })
        .create()
}

#[laravel::test(app = without_a_theme)]
async fn a_site_without_a_theme_is_told_what_it_lacks(app: Application) {
    let said = html(&app, "/refused").await;
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 2, "{said}");
    for (line, name) in lines.into_iter().zip(["kept_like_a_page", "remembered"]) {
        assert!(
            line.starts_with(&format!("`{name}` needs a site with a theme")),
            "{said}"
        );
    }
}

//! "Discourage search engines from indexing this site": who may tick it, which answers say it, how every copy of the
//! application comes to know, and that no page asks the database for it.

mod common;

/// The migration itself, as the crate ships it: a test runs its function.
#[path = "../database/migrations/2026_12_30_000000_create_content_settings.rs"]
mod settings_table;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use common::reading::*;
use common::server::{another, with_a_site, with_any_site};
use common::*;
use laravel::db::{self, AssertSqlSafe};
use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::CacheHeaders;
use laravel::http::{Middleware, MiddlewareConfig, Next};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::view::Html;
// The migration calls it by this crate's name, as it does in the package.
use otwdesign_admin::begin_again;
use otwdesign_content::{DiscourageSearchEngines, Kind, Status, discourages_search_engines};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// A site with pages of every kind an answer can be.
fn site() -> ApplicationBuilder {
    on_site().with_routing(|routing, _| {
        routing.web(|route| {
            route.get("/front/page", async || Html::raw("<h1>Front</h1>".to_owned()));
            route
                .get("/front/kept", async || Html::raw("<h1>Kept</h1>".to_owned()))
                .middleware(CacheHeaders::new().etag());
            route.get("/front/own", async || {
                Html::raw("<h1>Own</h1>".to_owned())
                    .into_response()
                    .with_header("x-robots-tag", "noarchive")
            });
            route
                .get("/front/left-out", async || Html::raw("<h1>Shown</h1>".to_owned()))
                .without_middleware::<DiscourageSearchEngines>();
            route.get("/front/feed", async || {
                laravel::http::Response::new("<rss/>").with_header("content-type", "application/rss+xml")
            });
            route.get("/front/picture", async || {
                laravel::http::Response::new("<svg/>").with_header("content-type", "image/svg+xml")
            });
            route.get("/front/data", async || laravel::http::Json(json!({ "a": 1 })));
            route.get("/front/sitemap", async || -> laravel::Result<String> {
                if discourages_search_engines().await? {
                    laravel::abort!(404);
                }

                Ok("the addresses".to_owned())
            });
        });
        // A page that a shared cache may keep has no session, and its route is in no group.
        routing.routes(|route| {
            route.get("/shared/without", async || Html::raw("<h1>Shared</h1>".to_owned()));
            route
                .get("/shared/with", async || Html::raw("<h1>Shared</h1>".to_owned()))
                .middleware(DiscourageSearchEngines);
        });
    })
}

#[laravel::test]
async fn the_pages_of_the_site_say_it_while_it_is_ticked_and_nothing_else_does() -> laravel::Result<()> {
    let app = site().create();
    app.scope(async || {
        let ada = account_as("Ada", "administrator").await?;
        plant(
            Kind::Post,
            &ada,
            "News",
            Status::Publish,
            moment("2026-01-01T00:00:00Z"),
        )
        .await?;
        let adas = enter(&app, "Ada").await;
        let kept = app.get("/front/kept").await;
        let mark = kept.headers()["etag"].to_str().unwrap().to_owned();
        let pages = [
            "/blog/news",
            "/front/page",
            "/front/kept",
            "/shared/with",
            "/blog/nothing-here",
        ];
        let others = [
            "/front/feed",
            "/front/picture",
            "/front/data",
            "/front/left-out",
            "/shared/without",
            "/admin/login",
        ];

        // Nobody ticked it: not a byte.
        for path in pages.iter().chain(&others) {
            assert_eq!(told(&app.get(path).await), NOTHING, "{path}");
        }
        assert_eq!(told(&app.get("/front/own").await), ["noarchive"]);
        app.get("/front/sitemap").await.assert_ok();

        tick(&app, &adas, true).await.assert_redirect_to(SCREEN);
        for path in pages {
            assert_eq!(told(&app.get(path).await), DISCOURAGED, "{path}");
        }
        // Whoever kept the page hears of it with the word that it is as it was.
        let as_it_was = app.get("/front/kept").header("if-none-match", &mark).await;
        as_it_was.assert_status(304);
        assert_eq!(told(&as_it_was), DISCOURAGED);
        assert_eq!(told(&app.get("/front/own").await), ["noarchive", "noindex, nofollow"]);
        for path in others {
            assert_eq!(told(&app.get(path).await), NOTHING, "{path}");
        }
        assert_eq!(told(&visit(&app, &adas, "/admin").await), NOTHING);
        app.get("/front/sitemap").await.assert_not_found();
        assert_eq!(
            page(&app, &adas, SCREEN).await["options"]["values"],
            json!({ "discourage_search_engines": "1" })
        );

        tick(&app, &adas, false).await.assert_redirect_to(SCREEN);
        for path in pages {
            assert_eq!(told(&app.get(path).await), NOTHING, "{path}");
        }
        app.get("/front/sitemap").await.assert_ok();

        Ok(())
    })
    .await
}

/// A site that writes the meta tag itself takes the header off everywhere, and the screen works as before.
#[laravel::test]
async fn a_site_can_do_without_the_header() -> laravel::Result<()> {
    let app = site()
        .with_middleware(|middleware, _| {
            middleware.remove::<DiscourageSearchEngines>();
        })
        .create();
    app.scope(async || {
        account_as("Ada", "administrator").await?;
        let adas = enter(&app, "Ada").await;
        tick(&app, &adas, true).await.assert_redirect_to(SCREEN);
        assert_eq!(told(&app.get("/front/page").await), NOTHING);
        app.get("/front/sitemap").await.assert_not_found();

        Ok(())
    })
    .await
}

/// The labels of the menu, each under the one it stands under.
fn menu(props: &Value) -> Vec<String> {
    props["admin"]["menu"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| match item["under"].as_str() {
            Some(_) => format!("> {}", item["label"].as_str().unwrap()),
            None => item["label"].as_str().unwrap().to_owned(),
        })
        .collect()
}

#[laravel::test(app = create)]
async fn the_screen_is_wordpresss_and_an_administrators_alone(app: Application) -> laravel::Result<()> {
    people().await?;
    let adas = enter(&app, "Ada").await;
    let screen = page(&app, &adas, SCREEN).await;
    assert_eq!(screen["title"], "Reading");
    let group = &screen["options"]["groups"][0];
    assert_eq!(group["title"], "Search engine visibility");
    let field = &group["fields"][0]["field"];
    assert_eq!(field["label"], "Discourage search engines from indexing this site");
    assert_eq!(field["help"], "It is up to search engines to honor this request.");
    assert_eq!(field["type"], "checkbox");
    assert_eq!(
        screen["options"]["values"],
        json!({ "discourage_search_engines": "" }),
        "off until somebody ticks it"
    );
    let seen = menu(&screen);
    assert!(
        seen.windows(1).any(|item| item[0] == "Settings") && seen.contains(&"> Reading".to_owned()),
        "{seen:?}"
    );

    for name in ["Eve", "Art", "Cy", "Sue"] {
        let session = enter(&app, name).await;
        visit(&app, &session, SCREEN).await.assert_forbidden();
        app.put(SCREEN)
            .with_cookies_from(&session)
            .form([
                ("seen", screen["options"]["seen"].as_str().unwrap()),
                ("values[discourage_search_engines]", "1"),
            ])
            .await
            .assert_forbidden();
        let seen = menu(&page(&app, &session, "/admin").await);
        assert!(
            !seen
                .iter()
                .any(|item| item.contains("Settings") || item.contains("Reading")),
            "{name}: {seen:?}"
        );
    }
    assert!(!discourages_search_engines().await?);

    // Whoever is given the capability may, whatever else they hold.
    role_with("steward", &["access_admin", "manage_reading_settings"]).await?;
    account_as("Stu", "steward").await?;
    let stus = enter(&app, "Stu").await;
    tick(&app, &stus, true).await.assert_redirect_to(SCREEN);
    assert!(discourages_search_engines().await?);

    Ok(())
}

/// Sends twenty visits to `app` at once.
async fn twenty(app: &Application) {
    let ten = async || {
        let get = || app.get("/front/page");
        tokio::join!(get(), get(), get(), get(), get(), get(), get(), get(), get(), get())
    };
    tokio::join!(ten(), ten());
}

/// Two copies of the application on one database. The one it was ticked on says it with the next page. The other goes on
/// as it was until its last look is a minute old. Whoever visits it then is told what it knew, and has it look.
#[laravel::test]
async fn a_second_copy_follows_when_it_is_visited() -> laravel::Result<()> {
    with_any_site("content_two_copies", with_a_page, async |one| {
        account_as("Ada", "administrator").await?;
        let two = another(one, with_a_page);
        two.tick(TICK).await?;
        let adas = enter(one, "Ada").await;
        for on in [true, false] {
            let (before, after): (&[&str], &[&str]) = if on {
                (&NOTHING, &DISCOURAGED)
            } else {
                (&DISCOURAGED, &NOTHING)
            };
            tick(one, &adas, on).await.assert_redirect_to(SCREEN);
            assert_eq!(told(&one.get("/front/page").await), after, "the copy it was changed on");
            let others = async || told(&two.get("/front/page").await);
            two.travel(59.seconds());
            assert_eq!(others().await, before, "the other, within the minute");
            two.travel(1.second());
            assert_eq!(others().await, before, "the visit that has it look");
            follows(&two, after).await;
        }
        // One that is started now knows nothing until its first look, and says nothing until then.
        tick(one, &adas, true).await.assert_redirect_to(SCREEN);
        let three = another(one, with_a_page);
        assert_eq!(told(&three.get("/front/page").await), NOTHING);
        follows(&three, &DISCOURAGED).await;

        Ok(())
    })
    .await
}

/// Runs a request under the connection `customer` while it is told to, as an application does that has a database for each
/// of its customers.
#[derive(Clone, Default)]
struct ForACustomer(Arc<AtomicBool>);

impl ForACustomer {
    fn is(&self, theirs: bool) {
        self.0.store(theirs, Ordering::SeqCst);
    }
}

impl Middleware for ForACustomer {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if self.0.load(Ordering::SeqCst) {
            return Ok(db::using_connection("customer", next.run(request)).await);
        }

        Ok(next.run(request).await)
    }
}

/// Runs `test` with copies of an application on a database of its own, which has a customer's beside it. `switches` puts the
/// middleware where the application has it. An administrator is in each database, and `test` has an application for each
/// that knows of no other.
async fn with_a_customer(
    names: [&str; 2],
    switches: fn(&mut MiddlewareConfig, ForACustomer),
    test: impl AsyncFn([&Application; 2], &dyn Fn() -> Application, &ForACustomer) -> laravel::Result<()>,
) -> laravel::Result<()> {
    with_any_site(names[0], with_a_page, async |own| {
        with_any_site(names[1], with_a_page, async |theirs| {
            for each in [own, theirs] {
                each.scope(async || account_as("Ada", "administrator").await).await?;
            }
            let database = &theirs.config().database;
            let customer = &database.connections[&database.default];
            let visits = ForACustomer::default();
            let copy = || {
                another(own, |app| {
                    let (customer, visits) = (customer.clone(), visits.clone());
                    with_a_page(app)
                        .with_config(move |config, _| {
                            config.database.connections.insert("customer".into(), customer);
                        })
                        .with_middleware(move |middleware, _| switches(middleware, visits))
                })
            };

            test([own, theirs], &copy, &visits).await
        })
        .await
    })
    .await
}

/// An application may run a request under another connection than its own. What is ticked on the one is said by its pages
/// and by no other's, also by a copy that has to look first, and beside the first page of each.
#[laravel::test]
async fn each_connection_has_a_setting_of_its_own() -> laravel::Result<()> {
    with_a_customer(
        ["content_own", "content_customer"],
        |middleware, visits| {
            middleware.append(visits);
        },
        async |_, copy, visits| {
            let one = copy();
            let mut sessions = Vec::new();
            for theirs in [false, true] {
                visits.is(theirs);
                sessions.push(enter(&one, "Ada").await);
            }
            let says = async |app: &Application, theirs: bool| {
                visits.is(theirs);
                told(&app.get("/front/page").await)
            };
            for ticked in [true, false] {
                visits.is(ticked);
                tick(&one, &sessions[usize::from(ticked)], true)
                    .await
                    .assert_redirect_to(SCREEN);
                let other = !ticked;
                assert_eq!(says(&one, ticked).await, DISCOURAGED, "the customer's: {ticked}");
                assert_eq!(says(&one, other).await, NOTHING, "the customer's: {other}");
                // A copy that knows of neither has each looked at beside its own first page.
                let two = copy();
                for theirs in [ticked, other] {
                    assert_eq!(says(&two, theirs).await, NOTHING, "nothing is known yet");
                }
                visits.is(ticked);
                follows(&two, &DISCOURAGED).await;
                // And once more when the last looks are a minute old.
                for app in [&one, &two] {
                    app.travel(60.seconds());
                    for _ in 0..2 {
                        assert_eq!(says(app, ticked).await, DISCOURAGED, "the customer's: {ticked}");
                        assert_eq!(says(app, other).await, NOTHING, "the customer's: {other}");
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                    assert_eq!(app.get("/front/asks").await.text(), "false", "the customer's: {other}");
                }
                visits.is(ticked);
                tick(&one, &sessions[usize::from(ticked)], false)
                    .await
                    .assert_redirect_to(SCREEN);
                assert_eq!(says(&one, ticked).await, NOTHING);
            }

            Ok(())
        },
    )
    .await
}

/// One that switches in the `web` group does so behind the package's header, which then goes by the application's own
/// connection. Put behind it, as the README says, the header goes by the customer's.
#[laravel::test]
async fn the_header_goes_by_a_switch_that_stands_in_front_of_it() -> laravel::Result<()> {
    with_a_customer(
        ["content_behind", "content_behind_customer"],
        |middleware, visits| {
            middleware.remove::<DiscourageSearchEngines>();
            middleware.web(|web| {
                web.append(visits).append(DiscourageSearchEngines);
            });
        },
        async |alone, copy, visits| {
            for ticked in [true, false] {
                let where_it_is = alone[usize::from(ticked)];
                let adas = where_it_is.scope(async || enter(where_it_is, "Ada").await).await;
                tick(where_it_is, &adas, true).await.assert_redirect_to(SCREEN);
                let app = copy();
                visits.is(ticked);
                follows(&app, &DISCOURAGED).await;
                visits.is(!ticked);
                for _ in 0..2 {
                    assert_eq!(
                        told(&app.get("/front/page").await),
                        NOTHING,
                        "the customer's: {}",
                        !ticked
                    );
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                tick(where_it_is, &adas, false).await.assert_redirect_to(SCREEN);
            }

            Ok(())
        },
    )
    .await
}

/// A page that runs under a connection the application doesn't have, and asks nothing of it, is answered.
#[laravel::test]
async fn a_connection_that_is_not_there_fails_no_page() -> laravel::Result<()> {
    with_any_site(
        "content_no_connection",
        |app| {
            with_a_page(app).with_middleware(|middleware, _| {
                let visits = ForACustomer::default();
                visits.is(true);
                middleware.append(visits);
            })
        },
        async |app| {
            let page = app.get("/front/page").await;
            page.assert_ok();
            assert_eq!(told(&page), NOTHING);

            Ok(())
        },
    )
    .await
}

/// However many visit a copy, there is one look in a minute, and none within it.
#[laravel::test]
async fn twenty_visits_at_once_begin_one_look() -> laravel::Result<()> {
    with_any_site("content_twenty", with_a_page, async |one| {
        account_as("Ada", "administrator").await?;
        let adas = enter(one, "Ada").await;
        tick(one, &adas, true).await.assert_redirect_to(SCREEN);
        let two = another(one, with_a_page);
        let statements = two.scope(async || Statements::listen()).await;
        let looks = async || {
            tokio::time::sleep(Duration::from_millis(300)).await;
            statements.take().len()
        };
        two.freeze_time();
        for minute in 0..3 {
            twenty(&two).await;
            assert_eq!(looks().await, 1, "minute {minute}");
            two.travel(59.seconds());
            twenty(&two).await;
            assert_eq!(looks().await, 0, "within minute {minute}");
            two.travel(1.second());
        }
        assert_eq!(told(&two.get("/front/page").await), DISCOURAGED);

        Ok(())
    })
    .await
}

/// Has something hold the table of the settings until it is told to let go.
async fn the_settings_are_held() -> (oneshot::Sender<()>, JoinHandle<laravel::Result<()>>) {
    let (let_go, waits) = oneshot::channel::<()>();
    let holds = laravel::task::spawn(async {
        db::transaction(async |tx| {
            let (hold, end) = if driver() == "postgres" {
                ("lock table content_settings in access exclusive mode", "select 1")
            } else {
                ("lock tables content_settings write", "unlock tables")
            };
            tx.query(hold).unprepared().await?;
            let _ = waits.await;
            tx.query(end).unprepared().await.map(drop)
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(500)).await;

    (let_go, holds)
}

/// The look waits at the server for as long as something holds the table. Whoever visits meanwhile doesn't.
#[laravel::test]
async fn no_visit_waits_for_a_look() -> laravel::Result<()> {
    with_a_site("content_look_waits", str::to_owned, with_a_page, async |one| {
        account_as("Ada", "administrator").await?;
        let adas = enter(one, "Ada").await;
        let two = another(one, with_a_page);
        two.tick(TICK).await?;
        tick(one, &adas, true).await.assert_redirect_to(SCREEN);
        let (let_go, holds) = the_settings_are_held().await;
        two.travel(60.seconds());
        let visits = tokio::time::timeout(Duration::from_secs(2), async {
            let first = told(&two.get("/front/page").await);
            twenty(&two).await;

            (first, told(&two.get("/front/page").await))
        })
        .await;
        let _ = let_go.send(());
        holds.await??;
        let nothing: (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        assert_eq!(visits.expect("no visit waits"), nothing, "the look can't have ended");
        follows(&two, &DISCOURAGED).await;

        Ok(())
    })
    .await
}

/// A copy of `one` as it is really served, with what is asked about the setting in it.
struct Served {
    at: SocketAddr,
    looks: Statements,
    serves: JoinHandle<std::io::Result<()>>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.serves.abort();
    }
}

impl Served {
    async fn of(
        one: &Application,
        has: impl FnOnce(ApplicationBuilder) -> ApplicationBuilder,
    ) -> laravel::Result<Self> {
        // A port that was free a moment ago.
        let at = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        let looks = Statements::default();
        let hears = looks.clone();
        let copy = another(one, |app| has(app).booted(async move |_| hears.hear()));
        let serves = tokio::spawn(copy.serve(at));
        let served = Self { at, looks, serves };
        let begun = Instant::now();
        while TcpStream::connect(at).await.is_err() {
            assert!(begun.elapsed() < Duration::from_secs(10), "it isn't served");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        Ok(served)
    }

    /// What it answers at `path`, headers and all.
    async fn answers(&self, path: &str) -> laravel::Result<String> {
        let mut to = TcpStream::connect(self.at).await?;
        to.write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes())
            .await?;
        let mut answer = String::new();
        to.read_to_string(&mut answer).await?;
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");

        Ok(answer)
    }

    /// Whether the page has the header.
    async fn discourages(&self) -> laravel::Result<bool> {
        Ok(self
            .answers("/front/page")
            .await?
            .to_lowercase()
            .contains("x-robots-tag: noindex, nofollow"))
    }

    /// What `discourages_search_engines` says there.
    async fn says(&self) -> laravel::Result<bool> {
        Ok(self.answers("/front/asks").await?.ends_with("true"))
    }
}

/// Asks `what` until it answers `with`, for a few seconds.
async fn becomes(with: bool, what: impl AsyncFn() -> laravel::Result<bool>) -> laravel::Result<()> {
    let begun = Instant::now();
    while what().await? != with {
        assert!(begun.elapsed() < Duration::from_secs(4), "it never became {with}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    Ok(())
}

/// A server knows it without a visit or a save of its own: it looks as it starts, once. Its pages and the function answer
/// from memory.
#[laravel::test]
async fn a_server_looks_as_it_starts() -> laravel::Result<()> {
    with_any_site("content_served", with_a_page, async |one| {
        account_as("Ada", "administrator").await?;
        let adas = enter(one, "Ada").await;
        tick(one, &adas, true).await.assert_redirect_to(SCREEN);
        let served = Served::of(one, with_a_page).await?;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(served.looks.take().len(), 1, "nobody visited it yet");
        for _ in 0..5 {
            assert!(served.discourages().await?);
            assert!(served.says().await?);
        }
        assert_eq!(served.looks.take(), NOTHING);

        Ok(())
    })
    .await
}

/// The same over real minutes, on one server whose pages have the header, and on one that took it off and only asks:
/// while nobody visits them neither asks the database anything, and with an even rhythm of visits each asks it once a
/// minute. It takes more than two minutes, so `./test-all.sh` runs it by name, and `--quick` doesn't.
#[laravel::test]
#[ignore = "waits for more than two minutes"]
async fn a_server_that_nobody_visits_asks_nothing_and_a_visited_one_once_a_minute() -> laravel::Result<()> {
    with_any_site("content_minutes", with_a_page, async |one| {
        account_as("Ada", "administrator").await?;
        let adas = enter(one, "Ada").await;
        tick(one, &adas, true).await.assert_redirect_to(SCREEN);
        let pages = Served::of(one, with_a_page).await?;
        let asks = Served::of(one, |app| {
            with_a_page(app).with_middleware(|middleware, _| {
                middleware.remove::<DiscourageSearchEngines>();
            })
        })
        .await?;
        becomes(true, async || pages.discourages().await).await?;
        becomes(true, async || asks.says().await).await?;
        tick(one, &adas, false).await.assert_redirect_to(SCREEN);
        let looks = || (pages.looks.take().len(), asks.looks.take().len());
        assert_eq!(looks(), (1, 1), "as they started");

        tokio::time::sleep(Duration::from_secs(63)).await;
        assert_eq!(looks(), (0, 0), "nobody was there");
        // The first to come is told what was known, and those after them what is so.
        assert!(pages.discourages().await?);
        assert!(asks.says().await?);
        becomes(false, async || pages.discourages().await).await?;
        becomes(false, async || asks.says().await).await?;
        assert_eq!(looks(), (1, 1), "the first visit of each");

        tick(one, &adas, true).await.assert_redirect_to(SCREEN);
        let begun = Instant::now();
        let (mut page_after, mut ask_after) = (None, None);
        while begun.elapsed() < Duration::from_secs(66) {
            if pages.discourages().await? {
                page_after.get_or_insert(begun.elapsed());
            }
            if asks.says().await? {
                ask_after.get_or_insert(begun.elapsed());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(looks(), (1, 1), "a visit every quarter of a second");
        for after in [page_after, ask_after] {
            let after = after.expect("it followed");
            assert!(
                after > Duration::from_secs(50) && after < Duration::from_secs(63),
                "{after:?}"
            );
        }

        Ok(())
    })
    .await
}

/// A change that isn't kept isn't followed.
#[laravel::test]
async fn a_save_that_is_undone_changes_nothing() -> laravel::Result<()> {
    with_any_site("content_undone", with_a_page, async |app| {
        account_as("Ada", "administrator").await?;
        let adas = enter(app, "Ada").await;
        let screen = page(app, &adas, SCREEN).await;
        let old = screen["options"]["seen"].as_str().unwrap().to_owned();
        tick(app, &adas, true).await.assert_redirect_to(SCREEN);

        // A form that was drawn before somebody else's save is refused, and the box is as they left it.
        app.put(SCREEN)
            .with_cookies_from(&adas)
            .form([("seen", old.as_str()), ("values[discourage_search_engines]", "")])
            .await;
        assert_eq!(told(&app.get("/front/page").await), DISCOURAGED);
        assert!(app.scope(discourages_search_engines).await?);

        Ok(())
    })
    .await
}

/// The setting is written, and the change is undone as it is about to be kept: the copy goes by what is kept. PostgreSQL
/// alone can be told to refuse a change that late.
#[laravel::test]
async fn a_change_that_is_undone_at_its_end_is_not_followed() -> laravel::Result<()> {
    if driver() != "postgres" {
        return Ok(());
    }
    with_any_site("content_undone_late", with_a_page, async |app| {
        account_as("Ada", "administrator").await?;
        let adas = enter(app, "Ada").await;
        for statement in [
            "create function refused() returns trigger language plpgsql as $$ begin raise exception 'not kept'; end $$",
            "create constraint trigger refuses after insert or update on content_settings \
             deferrable initially deferred for each row execute procedure refused()",
        ] {
            db::default_connection()?.query(statement).unprepared().await?;
        }
        tick(app, &adas, true).await.assert_server_error();
        assert_eq!(told(&app.get("/front/page").await), NOTHING);
        assert!(!app.scope(discourages_search_engines).await?);

        Ok(())
    })
    .await
}

/// Every statement since the last `take`.
#[derive(Clone, Default)]
struct Statements(Arc<Mutex<Vec<String>>>);

impl Statements {
    fn listen() -> Self {
        let statements = Self::default();
        statements.hear();

        statements
    }

    fn hear(&self) {
        let seen = self.clone();
        db::listen(move |query| {
            seen.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(query.sql.clone());
        });
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Neither a page of the site nor one of the admin asks for the setting, ticked or not: a page of the site that reads
/// nothing runs no statement at all. A look is one statement, and a save's is one more.
#[laravel::test]
async fn no_page_asks_the_database_for_it() -> laravel::Result<()> {
    let app = site().create();
    app.scope(async || {
        account_as("Ada", "administrator").await?;
        let adas = enter(&app, "Ada").await;
        app.get("/front/page").await.assert_ok();
        let statements = Statements::listen();
        for on in [false, true] {
            tick(&app, &adas, on).await.assert_redirect_to(SCREEN);
            statements.take();
            for path in ["/front/page", "/front/own", "/blog/nothing-here", "/admin/login"] {
                app.get(path).await;
                let asked = statements.take();
                assert!(
                    !asked.iter().any(|sql| sql.contains("content_settings")),
                    "{path}: {asked:?}"
                );
            }
            for path in ["/admin", "/admin/posts"] {
                visit(&app, &adas, path).await.assert_ok();
                let asked = statements.take();
                assert!(
                    !asked.iter().any(|sql| sql.contains("content_settings")),
                    "{path}: {asked:?}"
                );
            }
            app.tick(TICK).await?;
            let asked = statements.take();
            assert_eq!(asked.len(), 1, "{asked:?}");
        }
        // In a test a page has no look beside it either, however old the last one is.
        app.travel(1.hour());
        app.get("/front/page").await.assert_ok();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let asked = statements.take();
        assert!(asked.is_empty(), "{asked:?}");

        Ok(())
    })
    .await
}

/// `migrate` leaves a table of the application's own by that name as it is, and says what to do.
#[laravel::test(app = create)]
async fn a_table_of_the_applications_own_is_left_alone(_app: Application) -> laravel::Result<()> {
    let refused = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&refused);
    // MySQL and MariaDB end a test's transaction at a statement that changes a table, and the framework then finds its
    // savepoint gone: that answer is not what is asked here.
    let _ = db::transaction(async move |tx| {
        tx.schema().drop_if_exists("content_settings").await?;
        tx.query(AssertSqlSafe(
            "create table content_settings (id integer primary key, title varchar(20))".to_owned(),
        ))
        .statement()
        .await?;
        *kept.lock().unwrap() = Some(settings_table::migrate(tx).await);
        Ok(())
    })
    .await;
    let refused = refused.lock().unwrap().take().expect("the migration was run");
    let refused = refused
        .expect_err("the application's own table is in the way")
        .to_string();
    assert!(
        refused.starts_with("This migration makes tables that are there already (content_settings)"),
        "{refused}"
    );

    Ok(())
}

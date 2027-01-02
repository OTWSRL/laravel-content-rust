//! Who looks at a page: an Edit link for whoever may use it and for nobody else, what a package shows each visitor, and that
//! nobody is given a cookie for looking.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use laravel::auth::Auth;
use laravel::auth::events::LoggedIn;
use laravel::db;
use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;
use laravel::head::Head;
use laravel::model::update;
use laravel::prelude::*;
use laravel::session::csrf_token;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::view::Html;
use otwdesign_admin::capability::ACCESS_ADMIN;
use otwdesign_admin::{Checked, Person, RegistersAdmin, SignInStep, Visit, Way, Ways};
use otwdesign_content::capability::POSTS;
use otwdesign_content::{ContentType, Entry, Kind, PageKind, Place, RegistersContent, ShownPage, Status, redraw_pages};
use serde_json::json;
use spatie_permission::HasRoles;

mod common;

use common::site::{Statements, drawn_by, html, line, probe, said, shown};
use common::types::{doc, docs};
use common::{Account, PASSWORD, account_as, add_category, enter, moment, page, people, plant, role_with, typed};

const THEN: &str = "2026-12-01T10:00:00Z";

fn create() -> Application {
    drawn_by(probe()).create()
}

/// The page at `path`, as the browser sees it that `session` was given.
async fn seen(app: &Application, session: &TestResponse, path: &str) -> TestResponse {
    let seen = app.get(path).with_cookies_from(session).await;
    assert_eq!(
        seen.header("set-cookie"),
        None,
        "nobody is given a cookie for looking at {path}"
    );

    seen
}

/// The preview of the post `id` with what was typed into its form just now, before it is saved.
async fn previewed(app: &Application, session: &TestResponse, id: i64, typing: [&str; 3]) -> TestResponse {
    let kept = typed(app, session, "posts", id, typing).await;
    kept.assert_ok();
    let mark = kept.json()["mark"].as_str().expect("a mark").to_owned();
    let preview = app
        .get(format!("/admin/posts/{id}/preview/{mark}"))
        .with_cookies_from(session)
        .await;
    preview.assert_ok();

    preview
}

#[laravel::test(app = create)]
async fn whoever_may_edit_what_they_look_at_is_given_its_link(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let arts = plant(Kind::Post, &people.author, "By Art", Status::Publish, moment(THEN)).await?;
    let eves = plant(Kind::Post, &people.editor, "By Eve", Status::Publish, moment(THEN)).await?;
    let about = plant(Kind::Page, &people.author, "About", Status::Publish, moment(THEN)).await?;
    let edits = |screen: &str, id: i64| format!("/admin/{screen}/{id}/edit");
    let all = [
        ("/blog/by-art", edits("posts", arts.id)),
        ("/blog/by-eve", edits("posts", eves.id)),
        ("/about", edits("pages", about.id)),
    ];
    let everybodys: Vec<String> = {
        let mut pages = Vec::new();
        for (path, _) in &all {
            pages.push(html(&app, path).await);
        }
        pages
    };
    for (name, may) in [
        ("Ada", vec![0, 1, 2]),
        ("Eve", vec![0, 1, 2]),
        // An author edits what is their own, and no page.
        ("Art", vec![0]),
        ("Cy", vec![]),
        ("Sue", vec![]),
    ] {
        let session = enter(&app, name).await;
        for (number, (path, edit)) in all.iter().enumerate() {
            let answered = seen(&app, &session, path).await;
            answered.assert_ok();
            let page = answered.text();
            if may.contains(&number) {
                assert_eq!(said(&page, "edit"), [edit.as_str()], "{name} at {path}");
                assert_eq!(
                    answered.header("cache-control"),
                    Some("private, no-store"),
                    "{name} at {path}"
                );
                assert_eq!(answered.header("etag"), None, "{name} at {path}");
            } else {
                assert_eq!(page, everybodys[number], "{name} at {path}");
                assert_eq!(
                    answered.header("cache-control"),
                    Some("public, no-cache"),
                    "{name} at {path}"
                );
            }
            // Whoever comes next sees what everybody sees.
            assert_eq!(html(&app, path).await, everybodys[number], "after {name}");
        }
        let home = seen(&app, &session, "/").await.text();
        let links = said(&home, "listed")
            .iter()
            .filter(|line| line.contains(" | edit "))
            .count();
        assert_eq!(
            links,
            may.iter().filter(|number| **number < 2).count(),
            "{name} on the front page"
        );
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_visitor_with_a_session_costs_what_it_takes_to_know_them(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    for path in ["/blog/hello", "/category/nothing", "/"] {
        app.get(path).await;
    }
    let (sues, arts) = (enter(&app, "Sue").await, enter(&app, "Art").await);
    // A form of the application's own gave this one a session, and they aren't signed in.
    let guests = app.get("/admin/login").await;
    let statements = Statements::listen();
    let counted = async |session: Option<&TestResponse>, path: &str| {
        statements.take();
        match session {
            Some(session) => drop(seen(&app, session, path).await),
            None => drop(app.get(path).await),
        }

        statements.take().len()
    };
    assert_eq!(counted(None, "/blog/hello").await, 1);
    // The session is in the cookie here, and there is nobody in it.
    assert_eq!(counted(Some(&guests), "/blog/hello").await, 1);
    // Who they are, and what they may do.
    let subscriber = counted(Some(&sues), "/blog/hello").await;
    assert!((2..=5).contains(&subscriber), "{subscriber}");
    // Nobody is asked about where the page has no place for an answer.
    assert_eq!(
        counted(Some(&arts), "/category/nothing").await,
        4,
        "the changes, the category, a page of that name, and one that had it once"
    );
    assert_eq!(counted(Some(&arts), "/vendor/theme/probe.css").await, 0);

    // Whoever may edit what is on a page has it drawn for them, and nothing of the whole site is asked again for that.
    redraw_pages().await?;
    app.get("/").await;
    let drawn = counted(None, "/blog/hello").await;
    assert_eq!(counted(Some(&arts), "/blog/hello").await, drawn + 2);

    Ok(())
}

/// A step after the password that asks everybody, and that nobody has passed.
struct Watchword;

impl SignInStep for Watchword {
    fn name(&self) -> &str {
        "watchword"
    }

    async fn ways(&self, _: &Person, _: &Visit) -> laravel::Result<Ways> {
        Ok(Ways::of([Way::new(
            "word",
            "Use your watchword",
            "Type your watchword.",
        )]))
    }

    fn may_ask(&self, user_id: &str, _: &Visit) -> Option<db::Builder> {
        let user: i64 = user_id.parse().ok()?;

        Some(db::table("accounts").filter(db::col("id").eq(user)))
    }

    async fn check(&self, _: &Person, _: &str, _: &str, _: &Visit) -> laravel::Result<Checked> {
        Ok(false.into())
    }
}

/// A host with a sign-in of its own, which asks for nothing.
fn with_a_door(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_routing(|routing, _| {
        routing.web(|route| {
            route.get("/door/{id}", async |Params(id): Params<i64>, auth: Auth<Account>| {
                auth.login(&Account::find(id).await?.expect("somebody")).await?;

                Ok::<_, laravel::Error>("in")
            });
        });
    })
}

#[laravel::test]
async fn whoever_has_not_passed_the_second_step_is_given_no_link() -> laravel::Result<()> {
    for (step, links) in [(false, 1), (true, 0)] {
        let app = with_a_door(drawn_by(probe()))
            .with_services(move |app| {
                if step {
                    app.admin().sign_in_step(Watchword);
                }
            })
            .create();
        let done: laravel::Result<()> = app
            .scope(async || {
                let people = people().await?;
                plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
                let session = app.get(format!("/door/{}", people.editor.id)).await;
                session.assert_ok();
                let page = seen(&app, &session, "/blog/hello").await;
                assert_eq!(said(&page.text(), "edit").len(), links, "with a step: {step}");

                Ok(())
            })
            .await;
        done?;
    }

    Ok(())
}

/// The link leads into the admin. Somebody may hold each right on the posts and not the one to go in there.
#[laravel::test]
async fn whoever_may_not_open_the_admin_is_given_no_link() -> laravel::Result<()> {
    let app = with_a_door(drawn_by(probe())).create();
    app.scope(async || {
        let people = people().await?;
        plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
        let edits = [POSTS.edit, POSTS.edit_others, POSTS.edit_published];
        for (name, rights, links) in [
            ("inside", [&edits[..], &[ACCESS_ADMIN]].concat(), 1),
            ("outside", edits.to_vec(), 0),
        ] {
            role_with(name, &rights).await?;
            let somebody = account_as(name, name).await?;
            let session = app.get(format!("/door/{}", somebody.id)).await;
            session.assert_ok();
            let page = seen(&app, &session, "/blog/hello").await;
            assert_eq!(said(&page.text(), "edit").len(), links, "{name}");
        }

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// The cookies that a browser has from `given`, as it sends them.
fn cookies(given: &TestResponse) -> String {
    let cookies: Vec<&str> = given
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|cookie| cookie.to_str().ok()?.split(';').next())
        .collect();

    cookies.join("; ")
}

/// A cookie by the name of the session's that holds none: cut off, made up, or left by another site at the same host.
#[laravel::test(app = create)]
async fn a_session_that_nobody_can_read_is_nobodys(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let everybodys = html(&app, "/blog/hello").await;
    let own = cookies(&enter(&app, "Ada").await);
    let (_, own) = own.split_once("laravel_session=").expect("a session");
    let own = own.split(';').next().unwrap_or_default();
    let long = "a".repeat(4_000);
    for value in ["", "x", "eyJpdiI6IiJ9", "%00%ff", &long, &own[..own.len() / 2]] {
        let page = app
            .get("/blog/hello")
            .header("cookie", format!("laravel_session={value}"))
            .await;
        page.assert_ok();
        assert_eq!(page.text(), everybodys, "{value}");
        assert_eq!(page.header("cache-control"), Some("public, no-cache"), "{value}");
        assert_eq!(page.header("set-cookie"), None, "{value}");
    }

    Ok(())
}

#[laravel::test]
async fn looking_at_a_page_signs_nobody_in() -> laravel::Result<()> {
    let times = Arc::new(AtomicUsize::new(0));
    let heard = Arc::clone(&times);
    let app = drawn_by(probe())
        .with_events(move |events, _| {
            events.listen(move |_: Event<LoggedIn<Account>>| {
                heard.fetch_add(1, Ordering::SeqCst);
                async {}
            });
        })
        .create();
    app.scope(async || {
        let people = people().await?;
        plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
        let form = [("email", "ada@example.test"), ("password", PASSWORD), ("remember", "1")];
        let signed_in = app.post("/admin/login").form(form).await;
        signed_in.assert_redirect();
        let remembers = signed_in
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|cookie| cookie.to_str().ok())
            .find(|cookie| cookie.starts_with("remember_web="))
            .expect("a browser that is remembered")
            .split(';')
            .next()
            .unwrap_or_default()
            .to_owned();
        times.store(0, Ordering::SeqCst);

        // The session is over, and the cookie is still there: the admin would sign them in again.
        let page = app.get("/blog/hello").header("cookie", remembers.clone()).await;
        page.assert_ok();
        assert!(said(&page.text(), "edit").is_empty());
        assert_eq!(page.header("set-cookie"), None);
        assert_eq!(times.load(Ordering::SeqCst), 0);
        // And with a session of a guest's beside it.
        let guests = app.get("/admin/login").await;
        let session = cookies(&guests);
        assert!(session.contains("laravel_session="), "{session}");
        let page = app
            .get("/blog/hello")
            .header("cookie", format!("{session}; {remembers}"))
            .await;
        assert!(said(&page.text(), "edit").is_empty());
        assert_eq!(times.load(Ordering::SeqCst), 0);
        // The browser that is signed in has its link by its session.
        assert_eq!(
            said(&seen(&app, &signed_in, "/blog/hello").await.text(), "edit").len(),
            1
        );
        assert_eq!(times.load(Ordering::SeqCst), 0);

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test(app = create)]
async fn whoever_loses_the_right_loses_the_link_at_the_next_visit(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let eves = enter(&app, "Eve").await;
    let links = async || said(&seen(&app, &eves, "/blog/hello").await.text(), "edit").len();
    assert_eq!(links().await, 1);
    people.editor.remove_role("editor").await?;
    people.editor.assign_role("subscriber").await?;
    assert_eq!(links().await, 0);
    people.editor.assign_role("editor").await?;
    assert_eq!(links().await, 1);
    app.post("/admin/logout")
        .with_cookies_from(&eves)
        .await
        .assert_redirect();
    assert_eq!(links().await, 0);

    Ok(())
}

/// What the session of the host's own holds, as a shop would show how much is in somebody's basket.
fn with_a_basket(app: ApplicationBuilder, drawn: Arc<AtomicUsize>) -> ApplicationBuilder {
    app.with_routing(|routing, _| {
        routing.web(|route| {
            route.get("/put/{many}", async |Params(many): Params<i64>, request: Request| {
                request.session()?.put("basket", many);

                Ok::<_, laravel::Error>("done")
            });
        });
    })
    .with_services(move |app| {
        app.content()
            .place(Place::Foot, move |_| {
                drawn.fetch_add(1, Ordering::SeqCst);
                async { Ok(None::<Html>) }
            })
            .place_for_each_visit(Place::Foot, async |page: ShownPage, request: Arc<Request>| {
                let many: Option<i64> = request.session()?.get("basket");

                Ok(Html::raw(format!("basket: {} at {}\n", many.unwrap_or(0), page.url())))
            });
    })
}

#[laravel::test]
async fn what_is_of_one_visitor_is_shown_to_that_one() -> laravel::Result<()> {
    let drawn = Arc::new(AtomicUsize::new(0));
    let app = with_a_basket(drawn_by(probe()), Arc::clone(&drawn)).create();
    app.scope(async || {
        let people = people().await?;
        plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
        let (one, two) = (app.get("/put/3").await, app.get("/put/7").await);
        for path in ["/blog/hello", "/"] {
            drawn.store(0, Ordering::SeqCst);
            for (session, many) in [(Some(&one), 3), (Some(&two), 7), (None, 0), (Some(&one), 3)] {
                let answered = match session {
                    Some(session) => seen(&app, session, path).await,
                    None => app.get(path).await,
                };
                assert_eq!(line(&answered.text(), "basket"), format!("{many} at {path}"));
                assert_eq!(answered.header("cache-control"), Some("private, no-store"));
                assert_eq!(answered.header("set-cookie"), None);
                assert!(!answered.text().contains(['\u{fdd0}', '\u{fdd1}']));
            }
            assert_eq!(drawn.load(Ordering::SeqCst), 1, "the rest of {path} is drawn once");
        }
        // Together with an Edit link.
        let eves = enter(&app, "Eve").await;
        let page = seen(&app, &eves, "/blog/hello").await.text();
        assert_eq!(
            (said(&page, "edit").len(), line(&page, "basket")),
            (1, "0 at /blog/hello")
        );

        Ok::<_, laravel::Error>(())
    })
    .await
}

fn token() -> laravel::Result<Html> {
    Ok(Html::raw(format!("token: {}\n", csrf_token()?)))
}

/// The token of a form is the secret of one session. A page that everybody is given has none, whatever a package tries.
#[laravel::test]
async fn the_token_of_a_session_gets_into_no_page_that_others_see() -> laravel::Result<()> {
    let app = drawn_by(probe())
        .with_services(|app| {
            app.content()
                .place(Place::Foot, async |_| token())
                .place(Place::AfterEntry, async |_| view("host::form", ()).render())
                .place_for_each_visit(Place::BeforeEntry, async |_, _: Arc<Request>| token());
            app.views().namespace("host", laravel::embed!("tests/views"));
        })
        .create();
    app.scope(async || {
        let people = people().await?;
        plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
        // Neither of them may edit the post, and both have a session.
        let (cy, sue) = (enter(&app, "Cy").await, enter(&app, "Sue").await);
        let mut tokens = Vec::new();
        for session in [&cy, &sue, &cy] {
            let page = seen(&app, session, "/blog/hello").await.text();
            assert!(!page.contains("_token"), "{page}");
            assert_eq!(said(&page, "token").len(), 1, "{page}");
            tokens.push(line(&page, "token").to_owned());
        }
        assert!(tokens[0].len() >= 32, "{tokens:?}");
        assert!(tokens[0] == tokens[2] && tokens[0] != tokens[1], "{tokens:?}");
        // The front page shows no entry, so nothing of it is drawn for each visit.
        let front = app.get("/").with_cookies_from(&cy).await;
        assert!(said(&front.text(), "token").is_empty());
        assert_eq!(front.header("cache-control"), Some("public, no-cache"));

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// A part that is drawn for every visit has its place in the page that is kept. No text can have such a place in it, whatever
/// somebody writes.
#[laravel::test]
async fn a_text_never_has_what_a_package_shows_each_visitor() -> laravel::Result<()> {
    let app = with_a_basket(drawn_by(probe()), Arc::default()).create();
    app.scope(async || {
        let people = people().await?;
        let mut post = plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
        let body = "<p>Before \u{fdd0}0\u{fdd1} and \u{fdd0}1\u{fdd1} behind</p>";
        update!(post { body: body }).await?;

        let page = html(&app, "/blog/hello").await;

        assert_eq!(said(&page, "basket").len(), 1, "{page}");
        assert!(page.contains(&format!("<article>{body}</article>")), "{page}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test(app = create)]
async fn a_long_text_of_odd_characters_costs_no_more_than_another(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let long = |title: &'static str| plant(Kind::Post, &people.author, title, Status::Publish, moment(THEN));
    let (mut odd, mut headed) = (long("Odd").await?, long("Headed").await?);
    update!(odd {
        body: "\u{fdd0}".repeat(500_000)
    })
    .await?;
    update!(headed {
        body: "<h2>a</h2>".repeat(50_000)
    })
    .await?;

    for path in ["/blog/odd", "/blog/headed"] {
        for visit in ["the first", "the next"] {
            let asked = Instant::now();
            app.get(path).await.assert_ok();
            let took = asked.elapsed();
            // It takes a fraction of a second. The rest is for a machine that has other work at the same time.
            assert!(took < Duration::from_secs(3), "{path}, {visit} visit: {took:?}");
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_package_is_told_what_page_it_is_on() -> laravel::Result<()> {
    let app = drawn_by(probe())
        .with_services(|app| {
            app.content()
                .place(Place::AfterEntry, async |page: ShownPage| {
                    let entry = page.entry().map(|entry| entry.title.clone()).unwrap_or_default();

                    Ok(Html::raw(format!("after: {entry} {}\n", page.is_preview())))
                })
                .place(Place::BeforeEntry, async |page: ShownPage| {
                    Ok(Html::raw(format!("before: {}\n", page.body().unwrap_or_default())))
                })
                .place(Place::Head, async |page: ShownPage| {
                    Ok((page.kind() != PageKind::NotFound).then(|| Html::raw("<meta name=\"probe\">\n")))
                })
                .place(Place::Foot, async |page: ShownPage| {
                    let term = page.term().map(|term| term.name.clone()).unwrap_or_default();

                    Ok(Html::raw(format!(
                        "first: {:?} | {} | {} | {term}\n",
                        page.kind(),
                        page.url(),
                        page.title()
                    )))
                })
                .place(Place::Foot, async |_: ShownPage| Ok(Html::raw("second: \n")));
        })
        .create();
    app.scope(async || {
        let people = people().await?;
        let session = enter(&app, "Ada").await;
        let hello = plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
        add_category(&app, &session, "News", None).await?;
        for (path, expected) in [
            ("/", "Home | / | Latest posts | "),
            ("/blog/hello", "Entry | /blog/hello | Hello | "),
            ("/category/news", "Category | /category/news | News | News"),
        ] {
            let page = html(&app, path).await;
            assert_eq!(line(&page, "first"), expected.trim_end(), "{path}");
            assert!(page.contains("<meta name=\"probe\">"), "{path}");
            let (first, second) = (page.find("first: "), page.find("second: "));
            assert!(first < second, "in the order in which they were put there");
        }
        let nothing = app.get("/nowhere").await.text();
        assert_eq!(line(&nothing, "first"), "NotFound |  | Page not found |");
        assert!(!nothing.contains("<meta name=\"probe\">"));
        let page = html(&app, "/blog/hello").await;
        assert_eq!(line(&page, "before"), "<p>Hello</p>");
        assert_eq!(line(&page, "after"), "Hello false");

        // A preview is drawn with the same parts, and they are told so.
        let preview = previewed(&app, &session, hello.id, ["Hello there", "<p>typed</p>", ""]).await;
        assert_eq!(line(&preview.text(), "after"), "Hello there true");

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test(app = create)]
async fn the_admin_leads_to_the_page_and_shows_a_draft_in_the_theme(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let hello = plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let draft = plant(Kind::Post, &people.author, "Draft", Status::Draft, moment(THEN)).await?;
    let form = page(&app, &session, &format!("/admin/posts/{}/edit", hello.id)).await;
    assert_eq!(form["site"]["at"], "/blog/hello", "{}", form["site"]);
    for (id, title) in [(hello.id, "Hello"), (draft.id, "Draft")] {
        let preview = previewed(&app, &session, id, [title, "<h2>Not saved</h2>", ""]).await;
        let shown = preview.text();
        assert_eq!(line(&shown, "taken"), "single");
        assert!(
            shown.contains("<article><h2 id=\"not-saved\">Not saved</h2></article>"),
            "{shown}"
        );
        let kept = preview.header("cache-control").unwrap_or_default();
        assert!(kept.contains("no-store"), "{kept}");
    }
    // Nobody else has seen anything of it.
    assert!(
        html(&app, "/blog/hello")
            .await
            .contains("<article><p>Hello</p></article>")
    );
    app.get("/blog/draft").await.assert_not_found();
    app.get(format!("/admin/posts/{}/preview", draft.id))
        .await
        .assert_redirect();
    assert_eq!(json!(said(&html(&app, "/").await, "listed").len()), 1);

    Ok(())
}

/// The page that draws an entry where no theme does.
async fn drawn_by_its_package(entry: Entry) -> laravel::Result<Html> {
    Ok(Html::raw(format!("<h1>A page of its own: {}</h1>", entry.title)))
}

/// A package brings a type with a page for the sites that have no theme. Of the other one the application itself says that it has
/// a page of its own for it.
fn with_types_of_a_package() -> Application {
    let events = ContentType::new("events", "Events").at("/events/{slug}");

    shown(
        otwdesign_content::service_provider()
            .theme(probe())
            .content_type(docs().previews(drawn_by_its_package))
            .content_type(events)
            .previews(Kind::own("events"), drawn_by_its_package),
    )
    .create()
}

/// Whoever looks at a preview sees the page that its visitors will.
#[laravel::test(app = with_types_of_a_package)]
async fn a_preview_is_drawn_by_what_draws_the_page(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    for (kind, by_the_theme) in [(doc(), true), (Kind::own("events"), false)] {
        let draft = plant(kind, &people.author, "Draft", Status::Draft, moment(THEN)).await?;
        let preview = app
            .get(format!("/admin/{}/{}/preview", kind.name(), draft.id))
            .with_cookies_from(&session)
            .await;
        preview.assert_ok();
        let preview = preview.text();
        assert_eq!(
            preview.contains("<article><p>Draft</p></article>"),
            by_the_theme,
            "{preview}"
        );
        assert_eq!(preview.contains("A page of its own: Draft"), !by_the_theme, "{preview}");
    }

    Ok(())
}

/// A package that says of a post what search engines are to show of it, and one that adds a line of its own.
fn with_words_for_search_engines() -> Application {
    drawn_by(probe())
        .with_services(|app| {
            app.content()
                .place(Place::Head, async |page: ShownPage| {
                    if let Some(post) = page.entry() {
                        let words = Head::new()
                            .exact_title(format!("Buy {} now", post.title))
                            .description("Fresh & warm.");
                        laravel::head::merge(words);
                    }

                    Ok(None::<Html>)
                })
                .place(Place::Head, async |_: ShownPage| Ok(Html::raw("<meta name=\"probe\">")));
        })
        .create()
}

#[laravel::test(app = with_words_for_search_engines)]
async fn what_a_package_says_of_a_page_takes_the_place_of_what_the_theme_says(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Bread", Status::Publish, moment(THEN)).await?;
    let post = html(&app, "/blog/bread").await;
    assert!(post.contains("<title>Buy Bread now</title>"), "{post}");
    assert_eq!(post.matches("<title>").count(), 1, "{post}");
    assert_eq!(post.matches("name=\"description\"").count(), 1, "{post}");
    assert!(
        post.contains("<meta name=\"description\" content=\"Fresh &amp; warm.\">"),
        "{post}"
    );
    // What it says nothing of stays.
    assert!(
        post.contains("<link rel=\"canonical\" href=\"https://www.example.com/blog/bread\">"),
        "{post}"
    );
    assert!(
        post.contains("<meta property=\"og:title\" content=\"Bread\">"),
        "{post}"
    );
    assert!(post.contains("<meta name=\"probe\">"), "{post}");
    let front = html(&app, "/").await;
    assert!(front.contains("<title>Laravel</title>"), "{front}");

    Ok(())
}

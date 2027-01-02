//! What a site answers besides its pages: its feed, its site map and its `robots.txt`. And what of the application's own stands in
//! front of all of them: its files, and its middleware.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use laravel::db::{self, values};
use laravel::http::{Method, Next, middleware};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::view::{Html, use_csp_nonce};
use otwdesign_content::{Kind, Place, RegistersContent, Status, redraw_pages};

mod common;

use common::site::{SITE, begun, drawn_by, html, set, shown};
use common::types::{doc, nested_docs, set as store, under};
use common::{add, add_category, enter, moment, people, plant};

const THEN: &str = "2026-12-01T10:00:00Z";

fn create() -> Application {
    drawn_by(begun()).create()
}

/// What stands in each element called `name` within `written`, one after the other.
fn all_in<'a>(written: &'a str, name: &str) -> Vec<&'a str> {
    let (begins, ends) = (format!("<{name}>"), format!("</{name}>"));

    written
        .split(begins.as_str())
        .skip(1)
        .map(|rest| rest.split(ends.as_str()).next().unwrap_or_default())
        .collect()
}

/// The paths of the addresses in a site map.
fn places(map: &str) -> Vec<&str> {
    all_in(map, "loc")
        .into_iter()
        .map(|address| {
            address
                .strip_prefix(SITE)
                .unwrap_or_else(|| panic!("{address} is on the site"))
        })
        .collect()
}

#[laravel::test(app = create)]
async fn the_feed_has_the_ten_latest_posts_and_what_is_said_of_them(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let ada = enter(&app, "Ada").await;
    let category = add_category(&app, &ada, "News & Views", None).await?.to_string();
    for day in 0..11 {
        let title = format!("Day {day}");
        plant(
            Kind::Post,
            &people.author,
            &title,
            Status::Publish,
            moment(THEN) + (day * 24).hours(),
        )
        .await?;
    }
    let soon = laravel::now().timestamp() + 1.hours();
    for (kind, title, status, at) in [
        (Kind::Page, "About", Status::Publish, moment(THEN)),
        (Kind::Post, "Draft", Status::Draft, moment(THEN)),
        (Kind::Post, "Binned", Status::Trash, moment(THEN)),
        (Kind::Post, "Planned", Status::Publish, soon),
    ] {
        plant(kind, &people.author, title, status, at).await?;
    }
    let sent = add(
        &app,
        &ada,
        "posts",
        &[
            ("title", "Tea & <cake>"),
            ("slug", "tea"),
            ("excerpt", "At \"four\""),
            ("body", "<p>Come & see ]]> it.</p>"),
            ("status", "publish"),
            ("categories", &category),
            ("tags", "Ink"),
        ],
    )
    .await;
    sent.assert_redirect();
    let tea = common::titled("Tea & <cake>").await?;
    let last = common::titled("Day 10").await?;
    store(last.id, values! { body: "<h2>Hours</h2><p>Open all day</p>" }).await?;

    let answered = app.get("/feed").await;
    answered
        .assert_ok()
        .assert_header("content-type", "application/rss+xml; charset=utf-8");
    let feed = answered.text();
    assert_eq!(
        all_in(&feed, "title"),
        [
            "Laravel",
            "Tea &amp; &lt;cake&gt;",
            "Day 10",
            "Day 9",
            "Day 8",
            "Day 7",
            "Day 6",
            "Day 5",
            "Day 4",
            "Day 3",
            "Day 2",
        ]
    );
    assert_eq!(
        all_in(&feed, "link")[..2],
        [format!("{SITE}/"), format!("{SITE}/blog/tea")]
    );
    let first = all_in(&feed, "item")[0];
    for (name, said) in [
        ("dc:creator", vec!["Ada"]),
        ("category", vec!["News &amp; Views", "Ink"]),
        ("description", vec!["At &quot;four&quot;"]),
        (
            "content:encoded",
            vec!["<![CDATA[<p>Come & see ]]]]><![CDATA[> it.</p>]]>"],
        ),
    ] {
        assert_eq!(all_in(first, name), said, "{name}");
    }
    let guid = format!("<guid isPermaLink=\"false\">{SITE}/?post={}</guid>", tea.id);
    assert!(first.contains(&guid), "{first}");
    let second = all_in(&feed, "item")[1];
    assert_eq!(all_in(second, "pubDate"), ["Fri, 11 Dec 2026 10:00:00 +0000"]);
    assert_eq!(
        all_in(second, "description"),
        ["Hours · Open all day"],
        "the first words, where nobody typed an excerpt"
    );

    // Whoever asks again is told that nothing is new, until something is.
    let tag = answered.header("etag").expect("a tag").to_owned();
    let again = async || app.get("/feed").header("if-none-match", &tag).await.status().as_u16();
    assert_eq!(again().await, 304);
    plant(
        Kind::Post,
        &people.author,
        "Later",
        Status::Publish,
        laravel::now().timestamp(),
    )
    .await?;
    assert_eq!(again().await, 200);

    Ok(())
}

fn with_a_handbook() -> Application {
    shown(
        otwdesign_content::service_provider()
            .theme(begun())
            .content_type(nested_docs()),
    )
    .create()
}

#[laravel::test(app = with_a_handbook)]
async fn the_site_map_has_everything_that_is_on_the_site_and_nothing_else(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let ada = enter(&app, "Ada").await;
    let category = add_category(&app, &ada, "News", None).await?.to_string();
    let sent = add(
        &app,
        &ada,
        "posts",
        &[
            ("title", "Tea"),
            ("status", "publish"),
            ("categories", &category),
            ("tags", "Ink"),
        ],
    )
    .await;
    sent.assert_redirect();
    let about = under(Kind::Page, &people.author, "About", None).await?;
    under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
    let guides = under(doc(), &people.author, "Guides", None).await?;
    let install = under(doc(), &people.author, "Install", Some(guides.id)).await?;
    let soon = laravel::now().timestamp() + 1.hours();
    for kind in [Kind::Post, Kind::Page, doc()] {
        for (title, status, at) in [
            ("Draft", Status::Draft, moment(THEN)),
            ("Pending", Status::Pending, moment(THEN)),
            ("Binned", Status::Trash, moment(THEN)),
            ("Planned", Status::Publish, soon),
        ] {
            plant(kind, &people.author, title, status, at).await?;
        }
    }

    let answered = app.get("/sitemap.xml").await;
    answered
        .assert_ok()
        .assert_header("content-type", "application/xml; charset=utf-8");
    let map = answered.text();
    assert_eq!(
        places(&map),
        [
            "/",
            "/docs",
            "/blog/tea",
            "/about",
            "/about/team",
            "/docs/guides",
            "/docs/guides/install",
            "/category/news",
            "/tag/ink",
        ]
    );
    for path in places(&map) {
        app.get(path).await.assert_ok();
    }
    assert!(!map.contains("2026-12-24"), "{map}");

    // When it was last changed is there, as a robot reads it.
    store(install.id, values! { updated_at: moment("2026-12-24T18:30:00Z") }).await?;
    redraw_pages().await?;
    let map = html(&app, "/sitemap.xml").await;
    let place = format!("<loc>{SITE}/docs/guides/install</loc><lastmod>2026-12-24T18:30:00+00:00</lastmod>");
    assert!(map.contains(&place), "{map}");

    assert_eq!(
        html(&app, "/robots.txt").await,
        format!("User-agent: *\nDisallow:\n\nSitemap: {SITE}/sitemap.xml\n")
    );
    app.get("/sitemap-1.xml").await.assert_not_found();

    Ok(())
}

/// Search engines take so many addresses in one file and no more.
#[laravel::test(app = create)]
async fn a_site_with_very_many_addresses_has_a_site_map_of_several_files(app: Application) -> laravel::Result<()> {
    const MANY: usize = 10_001;
    let people = people().await?;
    let numbers: Vec<usize> = (0..MANY).collect();
    for some in numbers.chunks(500) {
        let rows = some.iter().map(|number| {
            let slug = format!("post-{number}");

            values! {
                "type": "post",
                title: slug.clone(),
                slug: slug.clone(),
                public_slug: slug,
                body: "",
                excerpt: "",
                status: "publish",
                author_id: people.author.id,
                published_at: moment(THEN) + i64::try_from(*number).unwrap_or_default().seconds(),
                month: 0,
                created_at: moment(THEN),
                updated_at: moment(THEN),
            }
        });
        db::table("content_entries").insert(rows.collect::<Vec<_>>()).await?;
    }

    let names = html(&app, "/sitemap.xml").await;
    assert_eq!(places(&names), ["/sitemap-1.xml", "/sitemap-2.xml"]);
    let mut all = BTreeSet::new();
    for (file, many) in [("/sitemap-1.xml", 10_000), ("/sitemap-2.xml", 2)] {
        let map = html(&app, file).await;
        let places = places(&map);
        assert_eq!(places.len(), many, "{file}");
        all.extend(places.into_iter().map(str::to_owned));
    }
    assert_eq!(all.len(), MANY + 1, "each of them once, and the front page");
    for file in ["/sitemap-0.xml", "/sitemap-3.xml", "/sitemap-01.xml", "/sitemap-.xml"] {
        app.get(file).await.assert_not_found();
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_site_that_search_engines_leave_out_says_so_wherever_they_look(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let pages = ["/", "/blog/hello", "/nowhere", "/feed", "/robots.txt"];
    for path in pages {
        app.get(path).await.assert_header_missing("x-robots-tag");
    }
    let ada = enter(&app, "Ada").await;
    let reading = [
        ("front", "posts"),
        ("posts_per_page", "10"),
        ("discourage_search_engines", "1"),
    ];
    set(&app, &ada, "/admin/settings/reading", &reading)
        .await
        .assert_redirect();

    for path in pages {
        app.get(path).await.assert_header("x-robots-tag", "noindex, nofollow");
    }
    for path in ["/", "/blog/hello"] {
        app.get(path)
            .await
            .assert_see_html("<meta name=\"robots\" content=\"noindex, nofollow\">");
    }
    // A robot that may not read a page never learns that it is to be left out.
    assert_eq!(html(&app, "/robots.txt").await, "User-agent: *\nDisallow:\n");
    app.get("/sitemap.xml").await.assert_not_found();

    Ok(())
}

/// A folder of an application with `files` in it.
fn folder_with(name: &str, files: &[(&str, &str)]) -> String {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    for (path, written) in files {
        let file = folder.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("a folder for the files");
        fs::write(file, written).expect("a file");
    }

    folder.to_str().expect("a name in letters").to_owned()
}

#[laravel::test]
async fn a_file_in_public_comes_before_what_the_site_has_there() -> laravel::Result<()> {
    let folder = folder_with(
        "files-in-front",
        &[
            ("public/robots.txt", "User-agent: *\nDisallow: /\n"),
            ("public/about", "a file"),
            ("public/pictures/sea.txt", "the sea"),
        ],
    );
    let app = drawn_by(begun()).with_env("APP_BASE_PATH", &folder).create();
    app.scope(async || {
        let people = people().await?;
        let pictures = under(Kind::Page, &people.author, "Pictures", None).await?;
        for (title, parent) in [("About", None), ("Sea", Some(pictures.id))] {
            under(Kind::Page, &people.author, title, parent).await?;
        }
        assert_eq!(html(&app, "/robots.txt").await, "User-agent: *\nDisallow: /\n");
        assert_eq!(html(&app, "/about").await, "a file");
        assert_eq!(html(&app, "/pictures/sea.txt").await, "the sea");
        assert!(html(&app, "/pictures/sea").await.contains("<h1>Sea</h1>"));

        // A folder there has the name of a page. The files are asked first and send whoever asks for a folder to its name with a
        // `/` behind it, where the page is then, and not sent back.
        let page = app.get("/pictures").follow_redirects().await;
        page.assert_ok();
        assert!(page.text().contains("<h1>Pictures</h1>"), "{}", page.text());
        assert!(
            page.text()
                .contains(&format!("<link rel=\"canonical\" href=\"{SITE}/pictures\">")),
            "{}",
            page.text()
        );
        // Without such a folder a page has one address.
        app.get("/pictures/sea/").await.assert_redirect_to("/pictures/sea");

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// A server may be asked for a page by any name that somebody writes into their request. What is drawn for them is kept for all
/// who come after, by the site's own name.
#[laravel::test]
async fn nobody_is_given_a_page_with_the_name_that_another_asked_by() -> laravel::Result<()> {
    let page = "framework: {{ url(\"/x\") }}\npackage: {{ foot() }}\n";
    let folder = folder_with("by-another-name", &[("resources/views/vendor/theme/page.html", page)]);
    for (says_its_own, asked_by) in [
        (false, "package: <p></p>"),
        (true, "package: <p>https://evil.example.com/y</p>"),
    ] {
        let app = drawn_by(begun())
            .with_env("APP_BASE_PATH", &folder)
            .with_services(move |app| {
                app.content().place(Place::Foot, move |_| async move {
                    let address = if says_its_own {
                        laravel::url::to("/y")
                    } else {
                        String::new()
                    };

                    Ok(Html::raw(format!("<p>{address}</p>")))
                });
            })
            .create();
        app.scope(async || {
            let people = people().await?;
            plant(Kind::Page, &people.author, "About", Status::Publish, moment(THEN)).await?;
            let theirs = app.get("/about").header("host", "evil.example.com").await.text();
            assert!(theirs.contains(&format!("framework: {SITE}/x\n")), "{theirs}");
            assert!(theirs.contains(asked_by), "{theirs}");

            let ours = html(&app, "/about").await;
            assert!(ours.contains(&format!("framework: {SITE}/x\n")), "{ours}");
            assert!(!ours.contains("evil"), "{ours}");

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_request_for_the_head_of_a_page_has_the_same_and_nothing_else_is_asked_of_one(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    for path in ["/", "/blog/hello", "/feed"] {
        let (page, head) = (app.get(path).await, app.request(Method::HEAD, path).await);
        head.assert_ok();
        assert_eq!(head.text(), "", "{path}");
        for name in ["content-type", "etag", "cache-control", "vary"] {
            assert!(page.header(name).is_some(), "{path} has a {name}");
            assert_eq!(head.header(name), page.header(name), "{name} of {path}");
        }
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            app.request(method, path).await.assert_not_found();
        }
    }

    Ok(())
}

/// A policy by which a browser runs and draws only what has the word of this one answer.
#[middleware]
async fn with_a_policy(request: Request, next: Next) -> Response {
    let nonce = laravel::str::random(32);
    use_csp_nonce(&nonce);
    let answer = next.run(request).await;

    answer.with_header("content-security-policy", format!("style-src 'self' 'nonce-{nonce}'"))
}

/// What only the routes of the `web` group have.
#[middleware]
async fn of_the_group(request: Request, next: Next) -> Response {
    next.run(request).await.with_header("x-group", "web")
}

fn guarded() -> Application {
    drawn_by(begun())
        .with_middleware(|middleware, _| {
            middleware.append(with_a_policy);
            middleware.web(|web| {
                web.append(of_the_group);
            });
        })
        .create()
}

/// What an application runs in front of everything, with `middleware.append(..)`, runs in front of the theme's pages too. Its
/// `web` group doesn't: it would give each visitor a session and a cookie.
#[laravel::test(app = guarded)]
async fn what_runs_in_front_of_everything_runs_in_front_of_the_pages_too(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let mut words = BTreeSet::new();
    for _ in 0..3 {
        let page = app.get("/blog/hello").await;
        page.assert_ok()
            .assert_header("cache-control", "private, no-store")
            .assert_header_missing("etag")
            .assert_header_missing("set-cookie")
            .assert_header_missing("x-group");
        let policy = page.header("content-security-policy").expect("the policy").to_owned();
        let word = policy
            .split("'nonce-")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .expect("a word");
        page.assert_see_html(&format!("<style nonce=\"{word}\">"));
        assert_eq!(page.text().matches("nonce=").count(), page.text().matches(word).count());
        words.insert(word.to_owned());
    }
    assert_eq!(words.len(), 3);

    Ok(())
}

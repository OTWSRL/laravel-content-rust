//! The public side: a site whose posts and pages a theme draws.

use laravel::db::values;
use laravel::model::update;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use otwdesign_content::{
    ContentConfig, ContentServiceProvider, ContentType, Kind, Status, headings, redraw_pages, service_provider,
};

mod common;

use common::site::{
    HILLS, PAPER, SEA, SECRET, SITE, Statements, begun, drawn_by, html, line, probe, said, shown, walked, with_files,
};
use common::types::{doc, nested_docs, set, under};
use common::{Account, add, add_category, bare, bulk, enter, menus, moment, page, people, plant, titled, with};

fn create() -> Application {
    drawn_by(probe()).create()
}

/// The host with the theme that `make:theme` writes.
fn with_the_first_theme() -> Application {
    drawn_by(begun()).create()
}

/// Where `path` leads whoever asks for it.
async fn leads_to(app: &Application, path: &str) -> Option<String> {
    let answered = app.get(path).await;
    if answered.status() == 301 {
        return answered.header("location").map(str::to_owned);
    }
    assert_eq!(answered.status(), 404, "{path}: {:?}", answered.text());

    None
}

#[laravel::test(app = with_the_first_theme)]
async fn a_theme_draws_the_home_page_a_post_and_a_page(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(
        Kind::Post,
        &people.author,
        "Hello world",
        Status::Publish,
        moment("2026-12-01T10:00:00Z"),
    )
    .await?;
    plant(
        Kind::Page,
        &people.editor,
        "About",
        Status::Publish,
        moment("2026-12-01T10:00:00Z"),
    )
    .await?;
    let home = html(&app, "/").await;
    assert!(home.contains("<a href=\"/blog/hello-world\">Hello world</a>"), "{home}");
    assert!(html(&app, "/blog/hello-world").await.contains("<p>Hello world</p>"));
    assert!(html(&app, "/about").await.contains("<h1>About</h1>"));
    let nothing = app.get("/nothing/here").await;
    nothing.assert_not_found();
    assert!(nothing.text().contains("Page not found"));

    Ok(())
}

#[laravel::test]
async fn a_host_without_a_theme_has_no_page_of_ours() -> laravel::Result<()> {
    let app = bare().create();
    app.scope(async || {
        let people = people().await?;
        plant(
            Kind::Page,
            &people.editor,
            "About",
            Status::Publish,
            moment("2026-12-01T10:00:00Z"),
        )
        .await?;
        for path in [
            "/",
            "/about",
            "/feed",
            "/sitemap.xml",
            "/robots.txt",
            "/vendor/theme/probe.css",
        ] {
            app.get(path).await.assert_not_found();
        }

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test(app = create)]
async fn each_page_has_the_template_that_wordpress_would_take(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let at = moment("2026-12-01T10:00:00Z");
    for title in ["Plain", "Special"] {
        plant(Kind::Post, &people.author, title, Status::Publish, at).await?;
    }
    for title in ["About", "Team"] {
        plant(Kind::Page, &people.author, title, Status::Publish, at).await?;
    }
    for name in ["News", "Events"] {
        add_category(&app, &session, name, None).await?;
    }
    for (path, template) in [
        ("/", "front-page"),
        ("/blog/plain", "single"),
        ("/blog/special", "single-post-special"),
        ("/about", "page"),
        ("/team", "page-team"),
        ("/category/news", "category-news"),
        ("/category/events", "archive"),
    ] {
        assert_eq!(line(&html(&app, path).await, "taken"), template, "{path}");
    }
    let nothing = app.get("/nowhere").await;
    nothing.assert_not_found();
    assert_eq!(line(&nothing.text(), "taken"), "404");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_post_says_everything_there_is_to_say_of_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let parent = add_category(&app, &session, "News & Views", None).await?;
    let category = add_category(&app, &session, "Rust", Some(parent)).await?.to_string();
    plant(
        Kind::Post,
        &people.author,
        "Before",
        Status::Publish,
        moment("2026-11-30T10:00:00Z"),
    )
    .await?;
    plant(
        Kind::Post,
        &people.author,
        "Behind",
        Status::Publish,
        moment("2026-12-02T10:00:00Z"),
    )
    .await?;
    let sent = add(
        &app,
        &session,
        "posts",
        &[
            ("title", "Less < more"),
            ("slug", "less"),
            (
                "body",
                "<h2>One & two</h2><p>Words of the <em>text</em>.</p><h3>Deeper</h3>",
            ),
            ("status", "publish"),
            ("categories", &category),
            ("tags", "Ink, Paper"),
        ],
    )
    .await;
    sent.assert_redirect();
    let post = titled("Less < more").await?;
    set(
        post.id,
        laravel::db::values! { published_at: moment("2026-12-01T10:00:00Z") },
    )
    .await?;

    let page = html(&app, "/blog/less").await;
    assert_eq!(line(&page, "here"), "entry | Less &lt; more | /blog/less");
    assert_eq!(
        line(&page, "entry"),
        format!("{} | post | less | Less &lt; more | /blog/less | Ada", post.id)
    );
    assert_eq!(
        line(&page, "dates"),
        "December 1, 2026 | 01.12.2026 | 2026-12-01T10:00:00+00:00 | false"
    );
    assert_eq!(
        line(&page, "excerpt"),
        "One &amp; two · Words of the text. Deeper | false",
        "nobody has typed one"
    );
    assert_eq!(line(&page, "categories"), "[Rust > /category/rust rust category]");
    assert_eq!(line(&page, "tags"), "[Ink > /tag/ink][Paper > /tag/paper]");
    assert_eq!(line(&page, "previous"), "Before > /blog/before");
    assert_eq!(line(&page, "next"), "Behind > /blog/behind");
    assert_eq!(line(&page, "headings"), "[2 one-two One &amp; two][3 deeper Deeper]");
    let of_the_body: Vec<_> = headings(&post.body).into_iter().map(|heading| heading.id).collect();
    assert_eq!(of_the_body, ["one-two", "deeper"], "a site's own code is told the same");
    assert!(
        page.contains("<h2 id=\"one-two\">One & two</h2><p>Words of the <em>text</em>.</p>"),
        "{page}"
    );
    assert!(page.contains("<body class=\"entry type-post slug-less\">"));
    assert!(said(&page, "edit").is_empty(), "nobody is signed in");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_list_says_what_is_in_it_and_where_it_goes_on(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    for number in 1..=25 {
        let at = moment(&format!("2026-11-{number:02}T10:00:00Z"));
        plant(
            Kind::Post,
            &people.author,
            &format!("Post {number}"),
            Status::Publish,
            at,
        )
        .await?;
    }
    let first = html(&app, "/").await;
    assert_eq!(said(&first, "listed").len(), 10);
    assert_eq!(
        said(&first, "listed")[0],
        "Post 25 > /blog/post-25 | Art | 2026-11-25 | Post 25 |"
    );
    assert_eq!(line(&first, "pagination"), "1 of 3, 25 in all |  | /?page=2 | 1* 2 3");
    assert!(first.contains("<body class=\"home\">"));
    let last = html(&app, "/?page=3").await;
    assert_eq!(said(&last, "listed").len(), 5);
    assert_eq!(line(&last, "pagination"), "3 of 3, 25 in all | /?page=2 |  | 1 2 3*");
    assert!(last.contains("<body class=\"home paged\">"));

    // No page of the list is so.
    for nowhere in [
        "4",
        "9999",
        "0",
        "-1",
        "1.5",
        "two",
        "02",
        "",
        "18446744073709551616",
        "1e3",
    ] {
        app.get(format!("/?page={nowhere}")).await.assert_not_found();
    }
    // What belongs to somebody else, such as a campaign's name, is no other page.
    assert_eq!(html(&app, "/?utm_source=letter").await, first);
    assert_eq!(html(&app, "/?utm_source=letter&page=3").await, last);
    // The first one has one address.
    assert_eq!(html(&app, "/?page=1").await, first);
    // Of two numbers the first one counts, and where there is no list none does.
    assert_eq!(html(&app, "/?page=3&page=2").await, last);
    let post = html(&app, "/blog/post-7").await;
    for number in ["1", "2", "9999", "x"] {
        assert_eq!(
            html(&app, &format!("/blog/post-7?page={number}")).await,
            post,
            "{number}"
        );
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_list_of_nothing_is_a_page_and_its_second_page_is_not(app: Application) -> laravel::Result<()> {
    let empty = html(&app, "/").await;
    assert!(said(&empty, "listed").is_empty());
    assert_eq!(line(&empty, "pagination"), "1 of 1, 0 in all |  |  | 1*");
    app.get("/?page=2").await.assert_not_found();

    Ok(())
}

#[laravel::test(app = create)]
async fn a_page_has_one_address_and_every_other_spelling_leads_there(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let at = moment("2026-12-01T10:00:00Z");
    plant(Kind::Post, &people.author, "Hello", Status::Publish, at).await?;
    let about = plant(Kind::Page, &people.author, "About", Status::Publish, at).await?;
    under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
    add_category(&app, &session, "News", None).await?;
    for (asked, address) in [
        ("/blog/hello/", "/blog/hello"),
        ("//blog/hello", "/blog/hello"),
        ("/blog//hello", "/blog/hello"),
        ("/BLOG/Hello", "/blog/hello"),
        ("/blog/%68ello", "/blog/hello"),
        (
            "/blog/hello/?utm_source=a%20letter",
            "/blog/hello?utm_source=a%20letter",
        ),
        ("/About/", "/about"),
        ("/team", "/about/team"),
        ("/somewhere/else/team", "/about/team"),
        ("/category/News/", "/category/news"),
        ("/category/NEWS?page=1", "/category/news?page=1"),
        ("/feed/", "/feed"),
        ("/sitemap.xml/", "/sitemap.xml"),
    ] {
        assert_eq!(leads_to(&app, asked).await.as_deref(), Some(address), "{asked}");
    }
    for nowhere in [
        "/blog/%68ell%6f%2f",
        "/blog/hel%00lo",
        "/blog/%ff%fe",
        "/blog/..%2fhello",
        "/%2e%2e/hello",
        "/blog/hello/more",
        "/category/nothing",
        "/tag/news",
        "/category",
        "/blog",
        "/%",
        "/blog/\u{2028}",
    ] {
        let asked = nowhere.replace('\u{2028}', "%E2%80%A8");
        assert_eq!(leads_to(&app, &asked).await, None, "{nowhere}");
    }
    // Longer than any address of ours, in one part and in many. Longer still, and a file couldn't have the name: the framework
    // looks for one in `public/` before it asks anybody else.
    for long in [
        "a".repeat(250),
        vec!["a"; 300].join("/"),
        vec!["a".repeat(200); 3].join("/"),
    ] {
        assert_eq!(leads_to(&app, &format!("/{long}")).await, None);
        assert_eq!(leads_to(&app, &format!("/blog/{long}")).await, None);
    }

    Ok(())
}

/// Another program may store an entry with any slug, or with none. One that no address leads to is nowhere on the site, and
/// everything that is somewhere leads to what it names.
#[laravel::test]
async fn whatever_is_on_the_site_leads_somewhere() -> laravel::Result<()> {
    let notes = Kind::own("notes");
    let app = shown(
        service_provider()
            .theme(begun())
            .content_type(nested_docs())
            .content_type(ContentType::new("notes", "Notes").at("/notes/{slug}")),
    )
    .create();
    app.scope(async || {
        let people = people().await?;
        let found = [
            "why?",
            "50%",
            "a b&c",
            "\"it's\"<b>",
            "c:\\d",
            "\u{442}\u{435}\u{441}\u{442}",
            "...",
            "#top",
        ];
        let lost = ["", ".", "..", "one/two", "/", "three\tfour", "five\u{85}"];
        let mut in_a_menu = Vec::new();
        // One of each beside one of the others, whichever way they are in order.
        for kind in [Kind::Post, Kind::Page, doc(), notes] {
            for (day, slug) in (1..).step_by(2).zip(found).chain((2..).step_by(2).zip(lost)) {
                let name = if lost.contains(&slug) { "Lost" } else { "Found" };
                let at = moment(&format!("2026-11-{day:02}T10:00:00Z"));
                let entry = plant(
                    kind,
                    &people.author,
                    &format!("{name} {day:02} {}", kind.name()),
                    Status::Publish,
                    at,
                )
                .await?;
                set(entry.id, values! { slug: slug, public_slug: slug }).await?;
                in_a_menu.push(menus::entry(entry.id));
            }
        }

        let pages = walked(&app).await;
        for (begins, kind) in [("/blog/", "post"), ("/docs/", "docs"), ("/notes/", "notes")] {
            let there = pages.keys().filter(|address| address.starts_with(begins)).count();
            assert_eq!(there, found.len(), "{kind}: {:?}", pages.keys());
        }
        assert!(
            pages.contains_key("/50%25") && pages.contains_key("/why%3F"),
            "{:?}",
            pages.keys()
        );
        // And with each of them in a menu that is on every page.
        menus::stored("Everything", &["top"], &in_a_menu).await?;
        redraw_pages().await?;
        let with_a_menu = walked(&app).await;
        assert!(pages.keys().eq(with_a_menu.keys()), "{:?}", with_a_menu.keys());
        for (address, page) in pages.iter().chain(&with_a_menu) {
            assert!(
                !page.contains("Lost"),
                "`{address}` names one that no address leads to: {page}"
            );
        }
        let (front, found) = (&with_a_menu["/"], found.len() * 4);
        let named = front
            .split("</nav>")
            .next()
            .unwrap_or_default()
            .matches("Found")
            .count();
        assert_eq!(named, found, "{front}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// The same site with pages that are found by their own slugs, whatever they stand under.
fn without_what_is_above() -> Application {
    drawn_by(begun())
        .with_config(|config, _| {
            config.section_mut::<ContentConfig>().page_address = Some("/{slug}".to_owned());
        })
        .create()
}

#[laravel::test(app = without_what_is_above)]
async fn a_page_under_another_is_where_the_site_says_that_its_pages_are(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    let mut team = under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
    under(Kind::Page, &people.author, "Alice", Some(team.id)).await?;

    let pages = walked(&app).await;
    for (address, title) in [("/about", "About"), ("/team", "Team"), ("/alice", "Alice")] {
        let page = pages
            .get(address)
            .unwrap_or_else(|| panic!("{address}: {:?}", pages.keys()));
        assert!(page.contains(&format!("<h1>{title}</h1>")), "{page}");
    }
    for (asked, address) in [("/Team/", Some("/team")), ("/about/team", None)] {
        assert_eq!(leads_to(&app, asked).await.as_deref(), address, "{asked}");
    }

    // Another slug is another address, and the old one leads there.
    update!(team {
        slug: "people",
        public_slug: Some("people".to_owned())
    })
    .await?;
    assert_eq!(leads_to(&app, "/team").await.as_deref(), Some("/people"));
    assert!(html(&app, "/people").await.contains("<h1>Team</h1>"));

    Ok(())
}

#[laravel::test(app = create)]
async fn what_is_not_public_is_at_no_address(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let soon = laravel::now().timestamp() + laravel::time::SignedDuration::from_hours(1);
    let was = moment("2026-12-01T10:00:00Z");
    for (title, status, at) in [
        ("Draft", Status::Draft, was),
        ("Pending", Status::Pending, was),
        ("Binned", Status::Trash, was),
        ("Planned", Status::Publish, soon),
    ] {
        plant(Kind::Post, &people.author, title, status, at).await?;
        plant(Kind::Page, &people.author, title, status, at).await?;
        let name = title.to_lowercase();
        for path in [
            format!("/blog/{name}"),
            format!("/{name}"),
            format!("/{}", name.to_uppercase()),
        ] {
            let answered = app.get(&path).await;
            answered.assert_not_found();
            assert!(!answered.text().contains(title), "{path} says nothing of it");
        }
    }
    let home = html(&app, "/").await;
    assert!(said(&home, "listed").is_empty(), "{home}");
    assert!(said(&home, "menu").is_empty(), "{home}");

    Ok(())
}

/// Nothing that leads anywhere, and no page that it leads to, says a word of what isn't public: no list, no number, no neighbour, no
/// menu, no category and no tag, no feed and no site map.
#[laravel::test(app = create)]
async fn no_page_says_a_word_of_what_is_not_public(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let ada = enter(&app, "Ada").await;
    let news = add_category(&app, &ada, "News", None).await?.to_string();
    let about = under(Kind::Page, &people.author, "About", None).await?;
    for (title, status, date, tags) in [
        ("Shown first", "publish", "2026-12-01T10:00", "Ink"),
        ("Hidden draft", "draft", "2026-12-02T10:00", "Ink, Hidden tag"),
        ("Hidden pending", "pending", "2026-12-03T10:00", "Ink"),
        ("Hidden binned", "publish", "2026-12-04T10:00", "Ink, Hidden tag"),
        ("Hidden planned", "publish", "2099-12-05T10:00", "Ink, Hidden tag"),
        ("Shown last", "publish", "2026-12-06T10:00", "Ink"),
    ] {
        let values = [
            ("title", title),
            ("body", "<p>x</p>"),
            ("status", status),
            ("published_at", date),
            ("categories", &news),
            ("tags", tags),
        ];
        add(&app, &ada, "posts", &values).await.assert_redirect();
        titled(title).await?;
    }
    let binned = titled("Hidden binned").await?.id;
    bulk(&app, &ada, "posts", "trash", &[binned]).await;
    for (title, status) in [("Hidden page", Status::Draft), ("Hidden bin", Status::Trash)] {
        let at = moment("2026-12-01T10:00:00Z");
        let mut page = plant(Kind::Page, &people.author, title, status, at).await?;
        update!(page {
            parent_id: Some(about.id)
        })
        .await?;
    }

    let pages = walked(&app).await;
    for address in [
        "/",
        "/feed",
        "/sitemap.xml",
        "/blog/shown-first",
        "/blog/shown-last",
        "/about",
        "/category/news",
        "/tag/ink",
    ] {
        assert!(pages.contains_key(address), "{address}: {:?}", pages.keys());
    }
    for (address, page) in &pages {
        assert!(!page.to_lowercase().contains("hidden"), "{address}: {page}");
    }
    for list in ["/", "/category/news", "/tag/ink"] {
        assert!(line(&pages[list], "pagination").contains(", 2 in all"), "{list}");
    }
    assert_eq!(
        line(&pages["/blog/shown-first"], "next"),
        "Shown last > /blog/shown-last"
    );
    assert_eq!(
        line(&pages["/blog/shown-last"], "previous"),
        "Shown first > /blog/shown-first"
    );
    // Nobody is told that there is such a tag either.
    app.get("/tag/hidden-tag").await.assert_not_found();

    Ok(())
}

fn with_posts_at_the_root() -> Application {
    drawn_by(probe()).with_env("CONTENT_POST_ADDRESS", "/{slug}").create()
}

#[laravel::test(app = with_posts_at_the_root)]
async fn posts_can_be_at_the_root_beside_the_pages(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment("2026-12-01T10:00:00Z");
    let about = plant(Kind::Page, &people.author, "About", Status::Publish, at).await?;
    under(Kind::Page, &people.author, "Hello", Some(about.id)).await?;
    for title in ["Hello", "About"] {
        plant(Kind::Post, &people.author, title, Status::Publish, at).await?;
    }
    assert_eq!(
        line(&html(&app, "/hello").await, "entry").split(" | ").nth(1),
        Some("post")
    );
    assert_eq!(
        line(&html(&app, "/about/hello").await, "here"),
        "entry | Hello | /about/hello"
    );
    // One address is of one of them, whichever the site names.
    let about = html(&app, "/about").await;
    assert_eq!(line(&about, "here"), "entry | About | /about");
    for (address, page) in walked(&app).await {
        if address.starts_with("/about") || address == "/hello" {
            assert!(page.contains(&format!("href=\"{SITE}{address}\"")), "{address}: {page}");
        }
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_page_named_as_something_of_the_site_stays_where_it_is(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let at = moment("2026-12-01T10:00:00Z");
    plant(Kind::Post, &people.author, "Hello", Status::Publish, at).await?;
    for title in ["Blog", "Category", "Feed", "Tag"] {
        plant(Kind::Page, &people.author, title, Status::Publish, at).await?;
    }
    let category = titled("Category").await?;
    under(Kind::Page, &people.author, "News", Some(category.id)).await?;
    // Below a page named as the posts' folder is what no post has the name of.
    let blog = titled("Blog").await?;
    for title in ["Hello", "Rules"] {
        under(Kind::Page, &people.author, title, Some(blog.id)).await?;
    }
    assert_eq!(
        line(&html(&app, "/blog/rules").await, "here"),
        "entry | Rules | /blog/rules"
    );
    // While no category has the name, the page is at the address.
    assert_eq!(line(&html(&app, "/category/news").await, "taken"), "page");
    add_category(&app, &session, "News", None).await?;
    otwdesign_content::redraw_pages().await?;
    assert_eq!(line(&html(&app, "/category/news").await, "taken"), "category-news");
    assert_eq!(line(&html(&app, "/blog").await, "here"), "entry | Blog | /blog");
    assert_eq!(
        line(&html(&app, "/category").await, "here"),
        "entry | Category | /category"
    );
    assert_eq!(line(&html(&app, "/blog/hello").await, "taken"), "single");
    // The feed has no other address, and a page can be given one.
    assert!(html(&app, "/feed").await.starts_with("<?xml"));

    Ok(())
}

#[laravel::test(app = create)]
async fn what_the_host_and_its_files_answer_stays_theirs() -> laravel::Result<()> {
    let app = drawn_by(probe())
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/", || async { "the host's home" });
                route.get("/blog/{slug}", |Params(slug): Params<String>| async move {
                    format!("the host's {slug}")
                });
            });
        })
        .create();
    app.scope(async || {
        let people = people().await?;
        let at = moment("2026-12-01T10:00:00Z");
        plant(Kind::Post, &people.author, "Hello", Status::Publish, at).await?;
        plant(Kind::Page, &people.author, "About", Status::Publish, at).await?;
        assert_eq!(html(&app, "/").await, "the host's home");
        assert_eq!(html(&app, "/blog/hello").await, "the host's hello");
        assert_eq!(line(&html(&app, "/about").await, "taken"), "page");

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test]
async fn a_type_of_its_own_has_its_entries_and_its_list() -> laravel::Result<()> {
    let app = shown(
        otwdesign_content::service_provider()
            .theme(probe())
            .content_type(nested_docs()),
    )
    .create();
    app.scope(async || {
        let people = people().await?;
        let guides = under(doc(), &people.author, "Guides", None).await?;
        let mut install = under(doc(), &people.author, "Install", Some(guides.id)).await?;
        under(doc(), &people.author, "Linux", Some(install.id)).await?;
        under(doc(), &people.author, "Use", Some(guides.id)).await?;

        let list = html(&app, "/docs").await;
        assert_eq!(line(&list, "taken"), "archive-docs");
        assert_eq!(line(&list, "here"), "archive | Docs | /docs");
        let listed: Vec<&str> = said(&list, "listed")
            .iter()
            .map(|line| line.split(" | ").next().unwrap())
            .collect();
        assert_eq!(
            listed,
            [
                "Guides > /docs/guides",
                "Install > /docs/guides/install",
                "Linux > /docs/guides/install/linux",
                "Use > /docs/guides/use"
            ],
            "as one reads them"
        );
        let entry = html(&app, "/docs/guides/install").await;
        assert_eq!(line(&entry, "taken"), "single-docs");
        assert_eq!(said(&entry, "crumb"), ["Docs > /docs", "Guides > /docs/guides"]);
        assert_eq!(line(&entry, "previous"), "Guides > /docs/guides");
        assert_eq!(line(&entry, "next"), "Linux > /docs/guides/install/linux");
        assert_eq!(line(&entry, "children"), "[Linux > /docs/guides/install/linux]");
        // Found from the top down alone.
        assert_eq!(leads_to(&app, "/docs/install").await, None);
        assert_eq!(
            leads_to(&app, "/docs/guides/install/").await.as_deref(),
            Some("/docs/guides/install")
        );

        // What stands under one that isn't public isn't on the site.
        update!(install { status: Status::Draft }).await?;
        otwdesign_content::redraw_pages().await?;
        for gone in ["/docs/guides/install", "/docs/guides/install/linux"] {
            assert_eq!(leads_to(&app, gone).await, None, "{gone}");
        }
        assert_eq!(said(&html(&app, "/docs").await, "listed").len(), 2);

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// The documentation of a program: chapters, questions that stand alone, and a reference that a program writes.
#[laravel::test]
async fn types_at_one_address_are_one_part_of_the_site() -> laravel::Result<()> {
    let [faqs, tools] = ["faqs", "tools"].map(Kind::own);
    let app = shown(
        service_provider()
            .theme(probe())
            .content_type(nested_docs())
            .content_type(ContentType::new("faqs", "FAQs").at("/docs/{slug}"))
            .content_type(
                ContentType::new("tools", "Tools")
                    .nested()
                    .at("/docs/{path}")
                    .read_only(),
            ),
    )
    .create();
    app.scope(async || {
        let people = people().await?;
        let guides = under(doc(), &people.author, "Guides", None).await?;
        under(doc(), &people.author, "Install", Some(guides.id)).await?;
        under(faqs, &people.author, "Is it free", None).await?;
        let parts = under(tools, &people.author, "Parts", None).await?;
        under(tools, &people.author, "Saw", Some(parts.id)).await?;

        let the_list = "Docs > /docs".to_owned();
        for (path, template, above) in [
            ("/docs/guides/install", "single-docs", vec!["Guides > /docs/guides"]),
            ("/docs/is-it-free", "single", vec![]),
            ("/docs/parts/saw", "single", vec!["Parts > /docs/parts"]),
        ] {
            let page = html(&app, path).await;
            assert_eq!(line(&page, "taken"), template, "{path}");
            // What stands above all of them is the one list that is at the address.
            let crumbs: Vec<&str> = [the_list.as_str()].into_iter().chain(above).collect();
            assert_eq!(said(&page, "crumb"), crumbs, "{path}");
        }
        // It is that of the type that was added first.
        let list = html(&app, "/docs").await;
        assert_eq!(line(&list, "here"), "archive | Docs | /docs");
        assert_eq!(said(&list, "listed").len(), 2);

        let map = html(&app, "/sitemap.xml").await;
        let addresses: Vec<&str> = map
            .split("<loc>")
            .skip(1)
            .filter_map(|rest| rest.split("</loc>").next()?.strip_prefix(SITE))
            .collect();
        let expected = [
            "/",
            "/docs",
            "/docs/guides",
            "/docs/guides/install",
            "/docs/is-it-free",
            "/docs/parts",
            "/docs/parts/saw",
        ];
        assert_eq!(addresses, expected, "{map}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// A link without words is one that nobody sees, and that says nothing to whoever hears the page.
#[laravel::test]
async fn an_entry_without_a_title_has_words_for_it_wherever_it_is_named() -> laravel::Result<()> {
    let app = shown(
        otwdesign_content::service_provider()
            .theme(probe())
            .content_type(nested_docs()),
    )
    .create();
    app.scope(async || {
        let people = people().await?;
        let guides = under(doc(), &people.author, "Guides", None).await?;
        let mut install = under(doc(), &people.author, "Install", Some(guides.id)).await?;
        under(doc(), &people.author, "Linux", Some(install.id)).await?;
        let mut about = under(Kind::Page, &people.author, "About", None).await?;
        let mut team = under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
        under(Kind::Page, &people.author, "Ada", Some(team.id)).await?;
        for untitled in [&mut install, &mut about, &mut team] {
            update!(untitled { title: "" }).await?;
        }

        let (install, linux) = ("/docs/guides/install", "/docs/guides/install/linux");
        let tree = format!("[Guides > /docs/guides[(no title) > {install}[Linux > {linux}]]]");
        for (path, name, expected) in [
            ("/docs/guides", "children", format!("[(no title) > {install}]")),
            ("/docs/guides", "next", format!("(no title) > {install}")),
            (linux, "previous", format!("(no title) > {install}")),
            (linux, "tree", tree),
            ("/about", "children", "[(no title) > /about/team]".to_owned()),
        ] {
            assert_eq!(line(&html(&app, path).await, name), expected, "{path}");
        }
        assert_eq!(
            said(&html(&app, linux).await, "crumb"),
            [
                "Docs > /docs".to_owned(),
                "Guides > /docs/guides".to_owned(),
                format!("(no title) > {install}")
            ]
        );
        let ada = html(&app, "/about/team/ada").await;
        assert_eq!(said(&ada, "crumb"), ["(no title) > /about", "(no title) > /about/team"]);
        assert_eq!(said(&ada, "menu"), ["(no title) > /about active 0"]);
        assert_eq!(
            said(&html(&app, "/docs").await, "listed")[1].split(" | ").next(),
            Some(&*format!("(no title) > {install}"))
        );

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test(app = create)]
async fn the_menu_has_the_pages_until_somebody_makes_one(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
    under(Kind::Page, &people.author, "Contact", None).await?;
    let page = html(&app, "/about/team").await;
    assert_eq!(said(&page, "menu"), ["About > /about active 0", "Contact > /contact 0"]);
    assert_eq!(line(&page, "foot menu"), "0");
    assert_eq!(
        said(&html(&app, "/about").await, "menu")[0],
        "About > /about current active 0"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_head_says_what_search_engines_and_shared_links_need(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let post = plant(
        Kind::Post,
        &people.author,
        "Tea & <cake>",
        Status::Publish,
        moment("2026-12-01T10:00:00Z"),
    )
    .await?;
    set(
        post.id,
        laravel::db::values! { excerpt: "What to have \"at four\"", public_slug: "tea", slug: "tea" },
    )
    .await?;
    let page = html(&app, "/blog/tea").await;
    for tag in [
        "<title>Tea &amp; &lt;cake&gt; \u{2013} Laravel</title>",
        "<meta name=\"description\" content=\"What to have &quot;at four&quot;\">",
        "<link rel=\"canonical\" href=\"https://www.example.com/blog/tea\">",
        "<meta property=\"og:url\" content=\"https://www.example.com/blog/tea\">",
        "<meta property=\"og:type\" content=\"article\">",
        "<meta property=\"article:published_time\" content=\"2026-12-01T10:00:00+00:00\">",
        "<link rel=\"alternate\" href=\"https://www.example.com/feed\" type=\"application/rss+xml\" title=\"Laravel\">",
        "<style>:root{--accent:#7a3b12}</style>",
    ] {
        assert!(page.contains(tag), "{tag} is in {page}");
    }
    assert!(!page.contains("noindex"));
    assert_eq!(line(&page, "excerpt"), "What to have &quot;at four&quot; | true");
    let nothing = app.get("/nowhere").await.text();
    assert!(
        nothing.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"),
        "{nothing}"
    );
    assert!(!nothing.contains("canonical"), "{nothing}");

    Ok(())
}

fn with_a_library() -> Application {
    with_files(drawn_by(probe())).create()
}

#[laravel::test(app = with_a_library)]
async fn a_post_has_its_picture_in_its_sizes_and_none_that_visitors_may_not_see(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment("2026-12-01T10:00:00Z");
    for (title, picture) in [
        ("Sea", SEA),
        ("Hills", HILLS),
        ("Paper", PAPER),
        ("Secret", SECRET),
        ("Gone", 987_654),
    ] {
        let mut post = plant(Kind::Post, &people.author, title, Status::Publish, at).await?;
        update!(post {
            featured_media: Some(picture)
        })
        .await?;
    }

    let sea = html(&app, "/blog/sea").await;
    assert_eq!(
        line(&sea, "image"),
        "<img src=\"/kept/sea.png\" srcset=\"/kept/sea-400.png 400w, /kept/sea-1200.png 1200w, /kept/sea.png 2400w\" \
         sizes=\"100vw\" width=\"2400\" height=\"1600\" alt=\"The sea at &quot;Brighton&quot;\" loading=\"lazy\" \
         decoding=\"async\">"
    );
    // Whoever shares the page shows the size that is made for it.
    for tag in [
        "<meta property=\"og:image\" content=\"https://www.example.com/kept/sea-1200.png\">",
        "<meta property=\"og:image:width\" content=\"1200\">",
        "<meta property=\"og:image:alt\" content=\"The sea at &quot;Brighton&quot;\">",
    ] {
        assert!(sea.contains(tag), "{tag} is in {sea}");
    }
    let hills = html(&app, "/blog/hills").await;
    assert_eq!(
        line(&hills, "image"),
        "<img src=\"/kept/hills.png\" width=\"640\" height=\"480\" alt=\"\" loading=\"lazy\" decoding=\"async\">"
    );
    for none in ["paper", "secret", "gone"] {
        let page = html(&app, &format!("/blog/{none}")).await;
        assert!(page.lines().any(|line| line.trim_end() == "image:"), "{page}");
        assert!(!page.contains("og:image") && !page.contains("/kept/"), "{page}");
    }

    Ok(())
}

/// What somebody whom the site trusts with any HTML has typed.
const WITH_A_SCRIPT: &str = "<p onclick=\"alert(1)\">Come in</p><script>alert(2 < 3)</script>\
                             <iframe src=\"https://www.example.com/film\">No frames</iframe>";

/// `/blog/hello` and the feed, where the post has a script in it, on a site whose content is `content`.
async fn with_a_script(content: ContentServiceProvider<Account>) -> laravel::Result<[String; 2]> {
    let app = shown(content).create();
    app.scope(async || {
        let people = people().await?;
        let day = moment("2026-12-01T10:00:00Z");
        let mut post = plant(Kind::Post, &people.author, "Hello", Status::Publish, day).await?;
        update!(post { body: WITH_A_SCRIPT }).await?;

        Ok([html(&app, "/blog/hello").await, html(&app, "/feed").await])
    })
    .await
}

#[laravel::test]
async fn the_scripts_of_a_text_run_unless_the_site_says_no() -> laravel::Result<()> {
    let [page, feed] = with_a_script(service_provider().theme(begun())).await?;
    assert!(page.contains(WITH_A_SCRIPT), "{page}");
    assert!(feed.contains("alert(2"), "{feed}");

    for without in [
        service_provider().theme(begun()).without_scripts(),
        service_provider().without_scripts().theme(begun()),
    ] {
        let [page, feed] = with_a_script(without).await?;
        assert!(page.contains("<p>Come in</p>"), "{page}");
        for (name, answer) in [("page", page), ("feed", feed)] {
            for gone in ["alert(", "No frames", "iframe"] {
                assert!(!answer.contains(gone), "{gone} is in the {name}: {answer}");
            }
        }
    }

    Ok(())
}

/// Whoever asks for texts without scripts counts on it. Where no theme draws the pages nothing takes them out, so they are told.
#[laravel::test]
async fn nobody_counts_on_texts_without_scripts_where_no_theme_takes_them_out() {
    let failed = with(service_provider().without_scripts())
        .create()
        .boot()
        .await
        .expect_err("no theme takes them out");
    let failed = failed.to_string();
    for says in ["`.without_scripts()`", "`.theme(..)`", "filter_html(&entry.body)"] {
        assert!(failed.contains(says), "{says}: {failed}");
    }
}

#[laravel::test(app = create)]
async fn a_site_that_is_asked_for_by_another_name_says_its_own(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(
        Kind::Page,
        &people.author,
        "About",
        Status::Publish,
        moment("2026-12-01T10:00:00Z"),
    )
    .await?;
    let asked = app.get("/about").header("host", "evil.www.example.com").await;
    asked.assert_ok();
    assert!(!asked.text().contains("evil"), "{}", asked.text());
    assert!(asked.text().contains(&format!("href=\"{SITE}/about\"")));

    Ok(())
}

#[laravel::test]
async fn the_words_of_a_site_are_in_its_language() -> laravel::Result<()> {
    let app = drawn_by(probe()).with_env("APP_LOCALE", "de").create();
    app.scope(async || {
        let people = people().await?;
        plant(
            Kind::Post,
            &people.author,
            "Hallo",
            Status::Publish,
            moment("2026-12-01T10:00:00Z"),
        )
        .await?;
        let home = html(&app, "/").await;
        assert!(home.contains("<html lang=\"de\" dir=\"ltr\">"), "{home}");
        assert_eq!(line(&home, "here"), "home | Neueste Beiträge | /");
        assert_eq!(
            line(&home, "words"),
            "Ältere Beiträge | Von &lt;Ada&gt; | 1 Beitrag | 2 Beiträge"
        );
        // What the type of an entry is called is among them.
        assert_eq!(line(&home, "types"), "[Beitrag]");
        let nothing = app.get("/nirgends").await.text();
        assert!(nothing.contains("<title>Seite nicht gefunden"), "{nothing}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test]
async fn a_site_in_a_language_from_the_right_says_so() -> laravel::Result<()> {
    let app = drawn_by(probe()).with_env("APP_LOCALE", "he").create();
    app.scope(async || {
        let home = html(&app, "/").await;
        assert!(home.contains("<html lang=\"he\" dir=\"rtl\">"), "{home}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

#[laravel::test(app = create)]
async fn the_files_of_the_theme_are_fetched_once_and_nothing_else_of_it_is(app: Application) -> laravel::Result<()> {
    let home = html(&app, "/").await;
    let (_, rest) = home
        .split_once("<link rel=\"stylesheet\" href=\"")
        .expect("a style sheet");
    let style = rest.split('"').next().unwrap().to_owned();
    assert!(style.starts_with("/vendor/theme/probe.css?v="), "{style}");
    let sent = app.get(&style).await;
    sent.assert_ok();
    assert_eq!(sent.header("content-type"), Some("text/css; charset=utf-8"));
    assert_eq!(
        sent.header("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    // It is named from where the style sheet is, and by what it holds.
    let font = sent
        .text()
        .split("url(")
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap()
        .to_owned();
    assert!(font.starts_with("fonts/probe.woff2?v="), "{font}");
    let fetched = app.get(format!("/vendor/theme/{font}")).await;
    assert_eq!(fetched.header("content-type"), Some("font/woff2"));
    assert_eq!(
        fetched.header("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    let old = app.get("/vendor/theme/probe.css?v=0123").await;
    assert_eq!(old.header("cache-control"), Some("public, no-cache"));
    for hidden in [
        "/vendor/theme/../theme.json",
        "/vendor/theme/%2e%2e/theme.json",
        "/vendor/theme/..%2ftheme.json",
        "/vendor/theme/theme.json",
        "/vendor/theme/index.html",
        "/theme.json",
        "/vendor/theme/",
        "/vendor/theme",
    ] {
        app.get(hidden).await.assert_not_found();
    }

    Ok(())
}

/// The admin of a site that another application shows. It names the theme all the same: the settings and the templates of a page
/// are the theme's.
fn of_a_site_elsewhere() -> Application {
    drawn_by(probe())
        .with_config(|config, _| {
            let content = config.section_mut::<ContentConfig>();
            content.post_address = Some("https://blog.example.org/blog/{slug}".to_owned());
            content.page_address = Some("https://blog.example.org/{path}".to_owned());
        })
        .create()
}

#[laravel::test(app = of_a_site_elsewhere)]
async fn an_application_that_has_only_the_admin_shows_nothing_of_the_site(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let then = moment("2026-12-01T10:00:00Z");
    plant(Kind::Post, &people.author, "Hello", Status::Publish, then).await?;
    let about = plant(Kind::Page, &people.editor, "About", Status::Publish, then).await?;
    add_category(&app, &enter(&app, "Ada").await, "News", None).await?;
    let statements = Statements::listen();
    for path in [
        "/",
        "/?page=2",
        "/blog/hello",
        "/about",
        "/category/news",
        "/feed",
        "/sitemap.xml",
        "/robots.txt",
        "/nowhere",
    ] {
        let answered = app.get(path).await;
        answered.assert_not_found();
        assert!(!answered.text().contains("taken: "), "{path}: {}", answered.text());
    }
    assert_eq!(statements.take(), [""; 0], "nothing is asked for it");

    let session = enter(&app, "Ada").await;
    let form = page(&app, &session, &format!("/admin/pages/{}/edit", about.id)).await;
    assert_eq!(form["site"]["at"], "https://blog.example.org/about");
    let boxes = form["fields"].as_array().expect("the fields");
    assert!(
        boxes.iter().any(|field| field["key"] == "box-content_template"),
        "{boxes:?}"
    );
    page(&app, &session, "/admin/settings/theme").await;

    Ok(())
}

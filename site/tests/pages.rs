//! The example site's own pages: what they print of an entry that something else wrote.

mod common;

use app::models::Account;
use common::create;
use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use otwdesign_content::{Entry, Kind, Status, TABLE, published};
use serde_json::json;
use spatie_permission::HasRoles;
use spatie_tags::{HasTags, Tags};

async fn row(title: &str, slug: &str, body: &str) -> laravel::Result<()> {
    row_at(title, slug, slug, body).await
}

/// A published row whose slug is `slug` and whose address is `public`, as an import may write
/// one.
async fn row_at(title: &str, slug: &str, public: &str, body: &str) -> laravel::Result<()> {
    let at: Timestamp = "2026-12-01T00:00:00Z".parse().expect("a moment in time");
    db::table(TABLE)
        .insert(values! {
            "type": "post",
            title: title,
            slug: slug,
            public_slug: public,
            body: body,
            excerpt: "",
            status: "publish",
            author_id: 1,
            menu_order: 0,
            published_at: at,
            month: 202_612,
            created_at: at,
            updated_at: at,
        })
        .await?;

    Ok(())
}

/// Everything but the body is printed as text, a slug too: something else can have stored one with
/// markup in it.
#[laravel::test(app = create)]
async fn the_pages_escape_everything_they_print_but_the_body(app: Application) -> laravel::Result<()> {
    row(
        "<b>Loud</b> & \"quoted\"",
        "\"><script>alert(1)</script><a href='",
        "<p>Stored <em>as it is</em></p>",
    )
    .await?;
    row("<i>Plain slug</i>", "plain-slug", "<p>Body <em>kept</em></p>").await?;

    let home = app.get("/").await;
    home.assert_ok();
    let home = home.text();
    assert!(
        !home.contains("<script>") && !home.contains("<b>") && !home.contains("<i>"),
        "{home}"
    );
    assert!(!home.contains("href='"), "{home}");
    for escaped in [
        "<a href=\"/blog/%22%3E%3Cscript%3Ealert%281%29%3C%2Fscript%3E%3Ca%20href%3D%27\">",
        "&lt;b&gt;Loud&lt;/b&gt; &amp; &quot;quoted&quot;",
        "<a href=\"/blog/plain-slug\">&lt;i&gt;Plain slug&lt;/i&gt;</a>",
    ] {
        assert!(home.contains(escaped), "{escaped} in {home}");
    }

    let post = app.get("/blog/plain-slug").await;
    post.assert_ok();
    assert_eq!(
        post.text(),
        "<title>&lt;i&gt;Plain slug&lt;/i&gt;</title><h1>&lt;i&gt;Plain slug&lt;/i&gt;</h1><p>Body <em>kept</em></p>\
         <p>Older: <a rel=\"prev\" href=\"/blog/%22%3E%3Cscript%3Ealert%281%29%3C%2Fscript%3E%3Ca%20href%3D%27\">\
         &lt;b&gt;Loud&lt;/b&gt; &amp; &quot;quoted&quot;</a></p>"
    );
    // A slug that no entry has finds nothing, and the one that something else planted has a
    // page under its own spelling, printed as text like the rest.
    app.get("/blog/%22%3E%3Cscript%3E").await.assert_not_found();
    let planted = app
        .get("/blog/%22%3E%3Cscript%3Ealert(1)%3C%2Fscript%3E%3Ca%20href%3D'")
        .await;
    planted.assert_ok();
    assert!(
        planted.text().contains("<h1>&lt;b&gt;Loud&lt;/b&gt;") && !planted.text().contains("<script>"),
        "{}",
        planted.text()
    );

    Ok(())
}

/// The table allows a row without a date. A row the package can't read is public nowhere, and the home
/// page and the row's own answer as if it weren't there.
#[laravel::test(app = create)]
async fn a_row_that_cannot_be_read_stops_no_page(app: Application) -> laravel::Result<()> {
    row("Real", "real", "<p>Real</p>").await?;
    for (number, column) in ["created_at", "updated_at", "public_slug"].into_iter().enumerate() {
        let slug = format!("odd-{number}");
        row(&format!("Odd {number}"), &slug, "<p>Odd</p>").await?;
        let odd = db::table(TABLE).filter(db::col("slug").eq(slug));
        match column {
            "created_at" => odd.update(values! { created_at: None::<Timestamp> }).await?,
            "updated_at" => odd.update(values! { updated_at: None::<Timestamp> }).await?,
            _ => odd.update(values! { public_slug: None::<String> }).await?,
        };
    }

    let home = app.get("/").await;
    home.assert_ok();
    assert!(
        home.text().contains("Real") && !home.text().contains("Odd"),
        "{}",
        home.text()
    );
    app.get("/blog/real").await.assert_ok();
    for number in 0..3 {
        app.get(format!("/blog/odd-{number}")).await.assert_not_found();
    }

    Ok(())
}

/// The home page links each entry by the address it answers at: its public slug, written as one
/// segment of a path. A row whose address is not its slug, which an import can store, was linked
/// by its slug, to a page that isn't there; and a stored address with a space, a `?` or a `#` in
/// it led somewhere else.
#[laravel::test(app = create)]
async fn the_home_page_links_each_entry_by_the_address_it_answers_at(app: Application) -> laravel::Result<()> {
    let entries = [
        ("Plain", "plain", "plain"),
        ("Imported", "asked-for", "given-address"),
        ("Spaced", "spaced", "two words"),
        ("Marked", "marked", "what?x=1#top"),
        ("Signed", "signed", "50%+1&more"),
        ("Accented", "accented", "Crème-Brûlée"),
        ("Slashed", "slashed", "a/b"),
    ];
    for (title, slug, public) in entries {
        row_at(title, slug, public, &format!("<p>{title}</p>")).await?;
    }

    let home = app.get("/").await;
    home.assert_ok();
    let home = home.text();
    let links: Vec<&str> = home
        .split("<a href=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(links.len(), entries.len(), "{home}");
    for (title, slug, public) in entries {
        // Followed as a browser would follow it, the link leads to the entry.
        let link = links
            .iter()
            .find(|link| home.contains(&format!("<a href=\"{link}\">{title}</a>")))
            .unwrap_or_else(|| panic!("{title} is linked in {home}"));
        assert!(
            link.starts_with("/blog/")
                && link[6..]
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-._~%".contains(&byte)),
            "{link}"
        );
        let page = app.get(*link).await;
        page.assert_ok();
        let its_own = format!("<title>{title}</title><h1>{title}</h1><p>{title}</p>");
        assert!(page.text().starts_with(&its_own), "{link}: {}", page.text());
        // And the slug that is not its address leads nowhere.
        if slug != public {
            app.get(format!("/blog/{slug}")).await.assert_not_found();
        }
    }

    // Each post leads to the ones beside it, all of the same second here: from the newest down to the oldest, and up.
    let mut link = links[0].to_owned();
    for (rel, titles) in [
        ("prev", entries.iter().rev().map(|entry| entry.0).collect::<Vec<_>>()),
        ("next", entries.iter().map(|entry| entry.0).collect()),
    ] {
        for (place, title) in titles.iter().enumerate() {
            let page = app.get(&*link).await;
            page.assert_ok();
            let page = page.text();
            assert!(page.contains(&format!("<h1>{title}</h1>")), "{rel} from {link}: {page}");
            let on = page
                .split_once(&format!("<a rel=\"{rel}\" href=\""))
                .and_then(|(_, rest)| rest.split_once('"'));
            assert_eq!(on.is_some(), place + 1 < titles.len(), "{rel} from {link}: {page}");
            if let Some((address, _)) = on {
                address.clone_into(&mut link);
            }
        }
    }

    Ok(())
}

/// A category or a tag of the site's, as its screen writes one: Spatie's row, and the package's.
async fn term(kind: &str, name: &str, slug: &str, parent: Option<i64>) -> laravel::Result<i64> {
    let tag = Tags::new("en")?.create(json!({ "en": name }), Some(kind)).await?;
    // The package gave it its row as it was made.
    db::table("content_terms")
        .filter(db::col("tag_id").eq(tag.id))
        .update(values! {
            slug: slug,
            parent_id: parent,
            description: "All about <em>it</em> & more",
        })
        .await?;

    Ok(tag.id)
}

/// The pages of a category and of a tag, and the links to them: names and descriptions are what
/// somebody typed, and are printed as text.
#[laravel::test(app = create)]
async fn a_category_and_a_tag_have_a_page_and_are_linked_as_text(app: Application) -> laravel::Result<()> {
    row("First post", "first-post", "<p>Body</p>").await?;
    row("Second post", "second-post", "<p>Body</p>").await?;
    let news = term("content_category", "News <script>alert(1)</script>", "news", None).await?;
    let local = term("content_category", "Local", "local", Some(news)).await?;
    term("content_category", "Empty", "empty", None).await?;
    let tag = term("content_tag", "\"R&B\"", "r-b", None).await?;
    let posts = published(Kind::Post).get().await?;
    let first = posts.iter().find(|post| post.title == "First post").expect("planted");
    first.taggable().attach(&[local, tag]).await?;

    let post = app.get("/blog/first-post").await.text();
    assert!(
        post.contains(
            "<p>In <a href=\"/category/local\">Local</a></p><p>Tagged <a href=\"/tag/r-b\">&quot;R&amp;B&quot;</a></p>"
        ),
        "{post}"
    );
    app.get("/blog/second-post").await.assert_ok();
    let home = app.get("/").await.text();
    assert!(
        home.contains("<h2>Categories</h2><ul><li>&mdash; <a href=\"/category/local\">Local</a> (1)</li></ul>"),
        "{home}"
    );
    for (path, posts) in [
        ("/category/news", 1),
        ("/category/local", 1),
        ("/category/empty", 0),
        ("/tag/r-b", 1),
    ] {
        let page = app.get(path).await;
        page.assert_ok();
        let page = page.text();
        assert_eq!(page.matches("/blog/first-post").count(), posts, "{path}: {page}");
        assert!(
            !page.contains("second-post") && !page.contains("<script>"),
            "{path}: {page}"
        );
        assert!(
            page.contains("<p>All about &lt;em&gt;it&lt;/em&gt; &amp; more</p>"),
            "{path}: {page}"
        );
    }
    for path in [
        "/category/r-b",
        "/tag/news",
        "/category/News",
        "/tag/nothing",
        "/category/%00",
    ] {
        app.get(path).await.assert_not_found();
    }

    Ok(())
}

/// The site's own page of a post and of a page, for a visitor and as a preview: the title, the picture, the excerpt, the
/// text and what a post is filed under. A preview has what is typed in the words, and the rest as it was saved.
#[laravel::test(app = create)]
async fn a_preview_is_the_sites_own_page_with_the_words_that_are_typed(app: Application) -> laravel::Result<()> {
    otwdesign_admin::install().await?;
    let editor = create!(Account {
        name: "Eve",
        email: "eve@example.test",
        password: "only-for-this-test-1",
        staff: false,
    })
    .await?;
    editor.assign_role("editor").await?;
    let session = app
        .post("/admin/login")
        .form([("email", "eve@example.test"), ("password", "only-for-this-test-1")])
        .await;
    let add = async |screen: &str, more: (&'static str, &'static str)| {
        app.post(format!("/admin/{screen}"))
            .form([
                ("values[title]", "Summer & sun"),
                ("values[body]", "<p>At <em>noon</em>.</p>"),
                ("values[excerpt]", "In short <b>"),
                ("values[featured_media]", "2"),
                ("values[status]", "draft"),
                more,
            ])
            .with_cookies_from(&session)
            .await
    };

    for (kind, screen, address, filed, more) in [
        (
            Kind::Post,
            "posts",
            "/blog/summer-sun",
            "<p>In <a href=\"/category/uncategorized\">Uncategorized</a></p><p>Tagged <a href=\"/tag/beach\">Beach</a>, <a \
             href=\"/tag/rb\">R&amp;B</a></p>",
            ("values[tags]", "Beach, R&B"),
        ),
        (Kind::Page, "pages", "/summer-sun", "", ("values[menu_order]", "0")),
    ] {
        let added = add(screen, more).await;
        let entry = Entry::query()
            .filter(Entry::kind.eq(kind))
            .first()
            .await?
            .expect("added");
        added.assert_redirect_to(format!("/admin/{screen}/{}/edit", entry.id));
        let drawn = |title: &str, excerpt: &str, body: &str| {
            let head = if kind == Kind::Post {
                format!("<title>{title}</title>")
            } else {
                String::new()
            };

            format!(
                "{head}<h1>{title}</h1><img src=\"/pictures/sea.svg\" alt=\"Sea\"><p><em>{excerpt}</em></p>{body}{filed}"
            )
        };
        let saved = drawn("Summer &amp; sun", "In short &lt;b&gt;", "<p>At <em>noon</em>.</p>");
        let preview = async |mark: &str| {
            let address = format!("/admin/{screen}/{}/preview{mark}", entry.id);
            app.get(address).with_cookies_from(&session).await
        };

        // A draft has its page for whoever may edit it, and for no visitor.
        app.get(address).await.assert_not_found();
        assert_eq!(preview("").await.text(), saved);
        let kept = app
            .post(format!("/admin/{screen}/{}/autosave", entry.id))
            .json(json!({ "values": { "title": "Autumn", "body": "<p>At dusk.</p>", "excerpt": "Shorter" } }))
            .header("accept", "application/json")
            .with_cookies_from(&session)
            .await;
        let mark = format!("/{}", kept.json()["mark"].as_str().expect("a mark"));
        let typed = preview(&mark).await;
        assert_eq!(typed.text(), drawn("Autumn", "Shorter", "<p>At dusk.</p>"));
        for (name, value) in [
            ("cache-control", "no-store, private"),
            ("x-robots-tag", "noindex, nofollow"),
        ] {
            assert_eq!(typed.headers()[name], value);
        }

        // Published, a visitor's page is the same page, with what was saved.
        let mut entry = entry.clone();
        update!(entry {
            status: Status::Publish,
            slug: "summer-sun"
        })
        .await?;
        let visitor = app.get(address).await;
        assert_eq!(visitor.text(), saved);
        assert!(visitor.headers().get("x-robots-tag").is_none());
    }

    Ok(())
}

/// What somebody typed who may not write any HTML runs in nobody's browser by a preview: of an Editor who looks at what
/// a Contributor hands in, that is, with the scripts in every text there is.
#[laravel::test(app = create)]
async fn a_preview_runs_nothing_that_a_contributor_typed(app: Application) -> laravel::Result<()> {
    otwdesign_admin::install().await?;
    let enter = async |role: &str| {
        let email = format!("{role}@example.test");
        let account = create!(Account {
            name: role,
            email: email.as_str(),
            password: "only-for-this-test-1",
            staff: false,
        })
        .await?;
        account.assign_role(role).await?;
        let session = app
            .post("/admin/login")
            .form([("email", email.as_str()), ("password", "only-for-this-test-1")])
            .await;

        Ok::<_, laravel::Error>(session)
    };
    let (contributor, editor) = (enter("contributor").await?, enter("editor").await?);
    let script = "</p><script>steal()</script><img src=x onerror=steal()><a href=\"javascript:steal()\">x</a>";
    app.post("/admin/posts")
        .form([
            ("values[title]", script),
            ("values[body]", script),
            ("values[excerpt]", script),
            ("values[tags]", script),
            ("values[status]", "pending"),
        ])
        .with_cookies_from(&contributor)
        .await
        .assert_redirect();
    let id = Entry::query().first().await?.expect("handed in").id;

    let preview = app
        .get(format!("/admin/posts/{id}/preview"))
        .with_cookies_from(&editor)
        .await;
    preview.assert_ok();
    let page = preview.text();
    assert_eq!(page.matches("&lt;script&gt;").count(), 4, "as text, four times: {page}");
    for runs in ["<script", "onerror=steal()>", "href=\"javascript:"] {
        assert!(!page.contains(runs), "{runs}: {page}");
    }

    Ok(())
}

/// A page is at its path, under those above it that are public. By another address of it one is sent there, and nothing
/// says that there is a page which isn't public.
#[laravel::test(app = create)]
async fn a_page_is_at_its_path_and_in_the_menu(app: Application) -> laravel::Result<()> {
    let mut above = None;
    for (title, slug) in [("About <us>", "about"), ("Our team", "our team"), ("Ada", "ada")] {
        row(title, slug, &format!("<p>{slug}</p>")).await?;
        let page = db::table(TABLE).filter(db::col("slug").eq(slug));
        page.clone()
            .update(values! { "type": "page", parent_id: above })
            .await?;
        above = page.max::<i64>("id").await?;
    }
    row("Contact", "contact", "").await?;
    db::table(TABLE)
        .filter(db::col("slug").eq("contact"))
        .update(values! { "type": "page" })
        .await?;

    let home = app.get("/").await.text();
    let menu = "<nav><ul><li><a href=\"/about\">About &lt;us&gt;</a><ul><li><a href=\"/about/our%20team\">Our team</a>\
                <ul><li><a href=\"/about/our%20team/ada\">Ada</a></li></ul></li></ul></li>\
                <li><a href=\"/contact\">Contact</a></li></ul></nav>";
    assert!(home.starts_with(menu), "{home}");

    let ada = app.get("/about/our%20team/ada").await;
    ada.assert_ok();
    assert_eq!(ada.text(), "<h1>Ada</h1><p>ada</p>");
    // What isn't a page is served as before: the admin's own files among them.
    app.get("/vendor/admin/style.css").await.assert_ok();
    let sent_on = async |asked: &str| {
        let answer = app.get(asked).await;
        answer.assert_redirect();
        answer.headers()["location"].to_str().unwrap_or_default().to_owned()
    };
    for asked in ["/ada", "/contact/ada", "/our%20team/ada"] {
        let to = sent_on(asked).await;
        assert!(to.ends_with("/about/our%20team/ada"), "{asked} to {to}");
    }

    // Taken back, the page above is in no address and in no menu.
    db::table(TABLE)
        .filter(db::col("slug").eq("our team"))
        .update(values! { status: "draft", public_slug: None::<String> })
        .await?;
    for asked in ["/about/our%20team/ada", "/never/was/ada"] {
        let to = sent_on(asked).await;
        assert!(
            to.ends_with("/ada") && !to.contains("team") && !to.contains("never"),
            "{asked} to {to}"
        );
    }
    app.get("/ada").await.assert_ok();
    for nowhere in ["/about/our%20team", "/about/nobody", "/never/was"] {
        app.get(nowhere).await.assert_not_found();
    }
    let home = app.get("/").await.text();
    assert!(!home.contains("team"), "{home}");

    Ok(())
}

/// A menu that somebody has put together is on each page at its place, as text, and marks the one that is shown. What has no
/// address is a heading for what is below it.
#[laravel::test(app = create)]
async fn the_menus_of_the_site_are_on_every_page(app: Application) -> laravel::Result<()> {
    row("About", "about", "").await?;
    db::table(TABLE).update(values! { "type": "page" }).await?;
    row("Hello", "hello", "").await?;
    let about: i64 = db::table(TABLE)
        .filter(db::col("slug").eq("about"))
        .max("id")
        .await?
        .expect("the page");
    let menu = db::table("content_menus")
        .insert_get_id(values! { name: "Main", name_key: "0" }, "id")
        .await?;
    db::table("content_menu_places")
        .insert(values! { place: "top", menu_id: menu })
        .await?;
    let item = |position: i32, level: i32, leads_to: &str| {
        values! { menu_id: menu, position: position, level: level, leads_to: leads_to }
    };
    let items = [
        item(0, 0, "link").set("words", "More <b>"),
        item(1, 1, "entry").set("target_id", about),
        item(2, 0, "link")
            .set("words", "Out")
            .set("address", "https://example.org/?a=1&b=2")
            .set("new_tab", true),
    ];
    for item in items {
        db::table("content_menu_items").insert(item).await?;
    }
    let shown = |current: &str| {
        format!(
            "<nav aria-label=\"Top\"><ul><li><span>More &lt;b&gt;</span><ul><li><a href=\"/about\"{current}>About</a></li></ul>\
             </li><li><a href=\"https://example.org/?a=1&amp;b=2\" target=\"_blank\">Out</a></li></ul></nav>"
        )
    };

    for (path, current) in [("/", ""), ("/about", " aria-current=\"page\""), ("/blog/hello", "")] {
        let page = app.get(path).await;
        page.assert_ok();
        let page = page.text();
        assert!(page.starts_with(&shown(current)), "{path}: {page}");
        assert!(
            !page.contains("aria-label=\"Foot\""),
            "nobody has put a menu there: {page}"
        );
    }

    Ok(())
}

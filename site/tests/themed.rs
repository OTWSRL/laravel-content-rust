//! The example site with a theme in front: that its content is on it, and what two packages and the host itself put there.

mod common;

use app::docs::write_reference;
use app::models::Account;
use common::on_its_database;
use laravel::db::{self, values};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use otwdesign_content::{Entry, Kind, Status};

/// The site with a theme in front.
fn create() -> Application {
    on_its_database(app::themed::configure())
}

async fn author() -> laravel::Result<i64> {
    let author = create!(Account {
        name: "Ada",
        email: "ada@example.test",
        password: "a password that nobody types",
        staff: false,
    })
    .await?;

    Ok(author.id)
}

/// A public entry under `parent`.
async fn write(kind: Kind, title: &str, body: &str, parent: Option<i64>, author: i64) -> laravel::Result<i64> {
    let then: Timestamp = "2026-12-01T10:00:00Z".parse().expect("a moment in time");
    let entry = create!(Entry {
        kind: kind,
        title: title,
        slug: title.to_lowercase().replace(' ', "-"),
        body: body,
        excerpt: "",
        status: Status::Publish,
        author_id: author,
        parent_id: parent,
        published_at: then,
        month: 0,
    })
    .await?;

    Ok(entry.id)
}

async fn read(app: &Application, path: &str) -> String {
    let answered = app.get(path).await;
    answered.assert_ok();

    answered.text()
}

#[laravel::test(app = create)]
async fn what_is_written_is_on_the_site_without_a_route_for_it(app: Application) -> laravel::Result<()> {
    let author = author().await?;
    let long = format!("<p>{}</p>", "word ".repeat(500));
    write(Kind::Post, "First post", &long, None, author).await?;
    let about = write(Kind::Page, "About us", "<p>Four people.</p>", None, author).await?;
    write(Kind::Page, "Team", "<p>Who gets up first.</p>", Some(about), author).await?;

    let front = read(&app, "/").await;
    assert!(front.contains("<a href=\"/blog/first-post\">First post</a>"), "{front}");
    // However many lines the template takes for it.
    let in_one_line = front.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        in_one_line.contains("<a href=\"/about-us\" >About us</a>"),
        "the menu: {front}"
    );
    let team = read(&app, "/about-us/team").await;
    assert!(team.contains("<p>Who gets up first.</p>"), "{team}");
    assert!(!team.contains("min to read"), "a page isn't read like a post: {team}");

    // The host's own answer for an app, kept like a page.
    let listed = app.get("/pages.json").await;
    listed.assert_ok().assert_json_path("0.title", "About us");
    let url = listed.json()[1]["url"].clone();
    assert!(url.as_str().is_some_and(|url| url.ends_with("/about-us/team")), "{url}");
    assert!(listed.header("etag").is_some());

    // What one package puts before the text of a post, and behind it.
    let post = read(&app, "/blog/first-post").await;
    assert!(post.contains(">3 min to read</p>"), "{post}");
    let address = "mailto:?subject=First%20post&amp;body=http%3A%2F%2Flocalhost%2Fblog%2Ffirst-post";
    assert!(post.contains(address), "{post}");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_chapter_stands_among_the_others(app: Application) -> laravel::Result<()> {
    let author = author().await?;
    let docs = Kind::own("docs");
    let oven = write(docs, "The oven", "<p>At the back.</p>", None, author).await?;
    let heat = "<h2>Before you start</h2><p>Look up.</p><h3>In winter</h3><p>Earlier.</p>";
    let heat = write(docs, "Heat it up", heat, Some(oven), author).await?;
    write(docs, "When it smokes", "<p>Open the window.</p>", Some(heat), author).await?;
    let mixer = write(docs, "The mixer", "<p>Loud.</p>", None, author).await?;
    write(docs, "Its bowl", "<p>Steel.</p>", Some(mixer), author).await?;

    let chapter = read(&app, "/docs/the-oven/heat-it-up").await;
    for expected in [
        "<a href=\"/docs/the-oven/heat-it-up\" aria-current=\"page\">Heat it up</a>",
        "<a href=\"/docs/the-oven/heat-it-up/when-it-smokes\" >When it smokes</a>",
        "<a href=\"/docs/the-oven\">The oven</a> ›",
        "<li class=\"level-3\"><a href=\"#in-winter\">In winter</a></li>",
        "<h3 id=\"in-winter\">In winter</h3>",
        "<a href=\"/docs/the-oven\" rel=\"prev\">The oven</a>",
        "<a href=\"/docs/the-oven/heat-it-up/when-it-smokes\" rel=\"next\">When it smokes</a>",
    ] {
        assert!(chapter.contains(expected), "{expected}: {chapter}");
    }
    assert!(
        !chapter.contains("Its bowl"),
        "only the way to this one is open: {chapter}"
    );

    Ok(())
}

/// The package that brings them draws them itself on a site without a theme. Here nobody had to say where they are.
#[laravel::test(app = create)]
async fn the_types_of_a_package_are_drawn_by_the_theme(app: Application) -> laravel::Result<()> {
    let author = author().await?;
    write(Kind::own("docs"), "The oven", "<p>At the back.</p>", None, author).await?;
    write(Kind::own("faqs"), "Is it hot", "<p>It is.</p>", None, author).await?;
    write_reference().await?;
    let function = Entry::query()
        .filter(Entry::title.eq("tree_of"))
        .first_or_fail()
        .await?;
    db::table("seo_listings")
        .insert(values! { post_id: function.id, title: "", description: "What stands under what" })
        .await?;

    for (path, text) in [
        ("/docs/the-oven", "<p>At the back.</p>"),
        ("/docs/is-it-hot", "<p>It is.</p>"),
        ("/docs/tree-of", "<p>Every entry that is on the site, in order.</p>"),
    ] {
        let page = read(&app, path).await;
        assert!(page.contains("<a class=\"title\" href=\"/\">"), "{path}: {page}");
        assert!(page.contains(text), "{path}: {page}");
        let described = page.contains("<meta name=\"description\" content=\"What stands under what\">");
        assert_eq!(described, path == "/docs/tree-of", "{path}: {page}");
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn what_was_written_for_search_engines_is_in_the_head(app: Application) -> laravel::Result<()> {
    let author = author().await?;
    let post = write(Kind::Post, "Milk", "<p>It is white.</p>", None, author).await?;
    write(Kind::Post, "Tea", "<p>It is hot.</p>", None, author).await?;
    db::table("seo_listings")
        .insert(values! { post_id: post, title: "Milk & more", description: "All about milk" })
        .await?;

    let milk = read(&app, "/blog/milk").await;
    assert!(milk.contains("<title>Milk &amp; more</title>"), "{milk}");
    assert!(
        milk.contains("<meta name=\"description\" content=\"All about milk\">"),
        "{milk}"
    );
    assert_eq!(milk.matches("name=\"description\"").count(), 1, "{milk}");
    let tea = read(&app, "/blog/tea").await;
    assert!(
        tea.contains("<meta name=\"description\" content=\"It is hot.\">"),
        "{tea}"
    );

    Ok(())
}

/// Every page has it hidden: whether somebody has read it, their browser knows.
#[laravel::test(app = create)]
async fn a_notice_is_on_every_page_for_the_script_to_show(app: Application) -> laravel::Result<()> {
    for path in ["/", "/contact"] {
        let page = read(&app, path).await;
        assert!(page.contains("<aside class=\"notice\""), "{path}: {page}");
        assert!(page.contains(" hidden>\n<p>From June on"), "{path}: {page}");
    }

    Ok(())
}

/// What a form needs to be taken: the token on it, and the cookies that came with it.
fn token(page: &TestResponse) -> String {
    let page = page.text();
    let begins = page.find("name=\"_token\" value=\"").expect("a token") + 21;

    page[begins..].split('"').next().expect("its end").to_owned()
}

#[laravel::test(app = create)]
async fn a_form_of_the_hosts_own_stands_in_the_frame_of_the_theme(app: Application) -> laravel::Result<()> {
    let form = app.get("/contact").await;
    form.assert_ok();
    assert!(form.text().contains("<h1>Contact</h1>"), "{}", form.text());
    assert!(
        form.text().contains("<a class=\"title\" href=\"/\">"),
        "{}",
        form.text()
    );
    for (message, status, says) in [
        ("", 422, "Write a few words first."),
        ("Two rolls, please", 200, "<h1>Thank you</h1>"),
    ] {
        let answered = app
            .post("/contact")
            .form(&[("_token", token(&form)), ("message", message.to_owned())])
            .with_cookies_from(&form)
            .await;
        assert_eq!(answered.status(), status, "{message}");
        assert!(answered.text().contains(says), "{message}: {}", answered.text());
    }

    Ok(())
}

/// The form is on every page, and what is found is drawn by a template of the theme.
#[laravel::test(app = create)]
async fn a_visitor_finds_what_is_written(app: Application) -> laravel::Result<()> {
    for path in ["/", "/contact", "/search"] {
        let page = read(&app, path).await;
        assert!(
            page.contains("<form class=\"search-form\" action=\"/search\" role=\"search\">"),
            "{page}"
        );
    }
    let page = read(&app, "/search?s=rye+%22bread%22").await;
    assert!(page.contains("name=\"s\" value=\"rye &quot;bread&quot;\""), "{page}");
    assert!(page.contains("Nothing has all of these words."), "{page}");

    Ok(())
}

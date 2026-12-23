//! The example site's own pages: what they print of an entry that something else wrote.

use laravel::db::{self, values};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use otwdesign_content::TABLE;

/// The database the tests run on: SQLite in memory, or the server `CONTENT_TEST_DATABASE_URL`
/// names, as the package's own tests take it.
fn create() -> Application {
    let (connection, url) = match std::env::var("CONTENT_TEST_DATABASE_URL") {
        Ok(url) if !url.is_empty() => {
            let connection = match url.split("://").next().unwrap_or_default() {
                "postgresql" => "postgres",
                scheme => scheme,
            };
            (connection.to_owned(), url)
        }
        _ => ("sqlite".to_owned(), "sqlite::memory:".to_owned()),
    };

    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", &connection)
        .with_env("DATABASE_URL", &url)
        .refresh_database()
        .create()
}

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

/// What the reviewer showed: the home page printed a slug as it was stored, and a slug that
/// something else had planted put its own markup into the page. Everything but the body is
/// printed as text.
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
        "<h1>&lt;i&gt;Plain slug&lt;/i&gt;</h1><p>Body <em>kept</em></p>"
    );
    // A slug that no entry has finds nothing, and the one that something else planted has a
    // page under its own spelling, printed as text like the rest.
    app.get("/blog/%22%3E%3Cscript%3E").await.assert_not_found();
    let planted = app
        .get("/blog/%22%3E%3Cscript%3Ealert(1)%3C%2Fscript%3E%3Ca%20href%3D'")
        .await;
    planted.assert_ok();
    assert!(
        planted.text().starts_with("<h1>&lt;b&gt;Loud&lt;/b&gt;") && !planted.text().contains("<script>"),
        "{}",
        planted.text()
    );

    Ok(())
}

/// What the second review showed: one row without a date, which the table allows, answered every
/// visitor of the home page and of its own page with an error. A row the package can't read is
/// public nowhere, and the pages answer as if it weren't there.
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
        assert_eq!(page.text(), format!("<h1>{title}</h1><p>{title}</p>"), "{link}");
        // And the slug that is not its address leads nowhere.
        if slug != public {
            app.get(format!("/blog/{slug}")).await.assert_not_found();
        }
    }

    Ok(())
}

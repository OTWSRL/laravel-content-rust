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
    let at: Timestamp = "2026-12-01T00:00:00Z".parse().expect("a moment in time");
    db::table(TABLE)
        .insert(values! {
            "type": "post",
            title: title,
            slug: slug,
            public_slug: slug,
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
        "&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&lt;a href=&#39;",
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

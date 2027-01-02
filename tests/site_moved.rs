//! An address of the site that an entry had once: whoever has it still is sent to where the entry is now.

mod common;

use laravel::model::update;
use laravel::testing::prelude::*;

use common::site::{drawn_by, html, line, probe, said, shown};
use common::types::{doc, nested_docs, under};
use common::*;
use otwdesign_content::{Entry, Kind, Status};

/// When everything here was published.
const THEN: &str = "2026-12-01T10:00:00Z";

fn site() -> Application {
    drawn_by(probe()).create()
}

/// Gives `entry` the name `slug`, as a save in the admin does.
async fn renamed(entry: &mut Entry, slug: &str) -> laravel::Result<()> {
    update!(entry {
        slug: slug.to_owned(),
        public_slug: Some(slug.to_owned()),
    })
    .await
}

/// Where `path` sends whoever asks for it. They come back to ask again: an entry can have its old name again one day.
#[track_caller]
fn leads_to(app: &Application, path: &str, there: &str) -> impl Future<Output = ()> {
    let (asked, there) = (app.get(path), there.to_owned());

    async move {
        let answered = asked.await;
        answered.assert_status(301).assert_header("location", &there);
        answered.assert_header("cache-control", "public, no-cache");
    }
}

#[laravel::test(app = site)]
async fn a_post_that_was_renamed_is_found_by_its_old_name(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment(THEN);
    let mut post = plant(Kind::Post, &people.author, "Hello", Status::Publish, at).await?;
    assert_eq!(line(&html(&app, "/blog/hello").await, "taken"), "single");

    renamed(&mut post, "good-day").await?;
    leads_to(&app, "/blog/hello", "/blog/good-day").await;
    leads_to(&app, "/blog/hello?ref=mail", "/blog/good-day?ref=mail").await;
    html(&app, "/blog/good-day").await;

    // And back. Nobody is sent round in a circle.
    renamed(&mut post, "hello").await?;
    html(&app, "/blog/hello").await;
    leads_to(&app, "/blog/good-day", "/blog/hello").await;

    // What is at the address now comes first.
    renamed(&mut post, "good-day").await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, at).await?;
    let now = html(&app, "/blog/hello").await;
    assert!(line(&now, "entry").contains("| hello | Hello | /blog/hello |"), "{now}");

    Ok(())
}

#[laravel::test(app = site)]
async fn a_page_at_the_address_comes_before_the_post_that_was_there(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment(THEN);
    let mut post = plant(Kind::Post, &people.author, "Hello", Status::Publish, at).await?;
    renamed(&mut post, "good-day").await?;
    let blog = plant(Kind::Page, &people.author, "Blog", Status::Publish, at).await?;
    let mut page = plant(Kind::Page, &people.author, "Hello", Status::Publish, at).await?;
    leads_to(&app, "/blog/hello", "/blog/good-day").await;

    update!(page {
        parent_id: Some(blog.id)
    })
    .await?;
    assert_eq!(line(&html(&app, "/blog/hello").await, "taken"), "page");

    Ok(())
}

#[laravel::test(app = site)]
async fn nobody_is_told_of_an_entry_that_is_not_on_the_site(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let mut post = plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    renamed(&mut post, "good-day").await?;
    leads_to(&app, "/blog/hello", "/blog/good-day").await;
    let nowhere = html_of_nothing(&app, "/blog/nowhere").await;

    update!(post {
        status: Status::Draft,
        public_slug: None::<String>,
    })
    .await?;
    for path in ["/blog/hello", "/blog/good-day"] {
        assert_eq!(html_of_nothing(&app, path).await, nowhere, "{path}");
    }

    Ok(())
}

async fn html_of_nothing(app: &Application, path: &str) -> String {
    let answered = app.get(path).await;
    answered.assert_not_found();

    answered.text()
}

#[laravel::test]
async fn an_entry_of_a_nested_type_is_found_under_what_it_stood_under() -> laravel::Result<()> {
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
        html(&app, "/docs/guides/install").await;

        update!(install {
            parent_id: None::<i64>,
            public_slug: Some("install".to_owned()),
        })
        .await?;
        leads_to(&app, "/docs/guides/install", "/docs/install").await;

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// An address that was said with `{slug}` names a page alone. What it stands under is said on its page, and isn't in its address.
#[laravel::test]
async fn a_page_that_is_named_by_its_slug_alone_is_there_whatever_it_stands_under() -> laravel::Result<()> {
    let app = drawn_by(probe()).with_env("CONTENT_PAGE_ADDRESS", "/p/{slug}").create();
    app.scope(async || {
        let people = people().await?;
        let about = under(Kind::Page, &people.author, "About", None).await?;
        let mut team = under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
        menus::stored("Main", &["top"], &[menus::entry(about.id), menus::entry(team.id)]).await?;

        let page = html(&app, "/p/team").await;
        assert_eq!(line(&page, "here"), "entry | Team | /p/team");
        assert_eq!(said(&page, "crumb"), ["About > /p/about"]);
        assert_eq!(
            said(&page, "menu"),
            ["About > /p/about active 0", "Team > /p/team current active 0"]
        );
        assert_eq!(line(&html(&app, "/p/about").await, "children"), "[Team > /p/team]");
        app.get("/p/about/team").await.assert_not_found();
        app.get("/p/about%2Fteam").await.assert_not_found();

        renamed(&mut team, "people").await?;
        leads_to(&app, "/p/team", "/p/people").await;
        html(&app, "/p/people").await;

        Ok::<_, laravel::Error>(())
    })
    .await
}

//! The screens are there, and an entry goes in and comes out.

mod common;

use common::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};

#[laravel::test(app = create)]
async fn an_editor_adds_a_post_and_finds_it_in_the_list(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;

    add(
        &app,
        &eves,
        "posts",
        &[
            ("title", "Hello World"),
            ("body", "<p>First.</p>"),
            ("status", "publish"),
        ],
    )
    .await
    .assert_redirect_to("/admin/posts");
    let entry = titled("Hello World").await?;
    assert_eq!(
        (entry.kind, entry.status, entry.slug.as_str()),
        (Kind::Post, Status::Publish, "hello-world")
    );
    assert!(entry.is_public());

    let list = page(&app, &eves, "/admin/posts").await;
    assert_eq!(titles(&list), ["Hello World"]);
    assert_eq!(list["rows"][0]["cells"]["author"], "Eve");
    assert_eq!(counts(&list)["publish"], 1);
    let form = page(&app, &eves, &format!("/admin/posts/{}/edit", entry.id)).await;
    assert_eq!(form["values"]["title"], "Hello World");
    assert_eq!(form["values"]["author_id"], entry.author_id.to_string());

    Ok(())
}

/// Where each field of a screen stands, as the admin's page is told: its place, and its box.
async fn laid_out(app: &Application, session: &TestResponse, path: &str) -> Vec<(String, String, String)> {
    page(app, session, path).await["fields"]
        .as_array()
        .expect("the screen's fields")
        .iter()
        .map(|field| {
            (
                field["key"].as_str().unwrap_or_default().to_owned(),
                field["place"].as_str().unwrap_or_default().to_owned(),
                field["group"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[laravel::test(app = create)]
async fn the_screens_are_laid_out_as_wordpress_lays_out_a_post(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = |key: &str, place: &str, group: &str| (key.to_owned(), place.to_owned(), group.to_owned());

    // The title on top, its slug under it, the editor, and the boxes at the side. The last is for whoever edits what others
    // wrote; an author reads their own name there.
    let post = laid_out(&app, &eves, "/admin/posts/new").await;
    assert_eq!(
        post,
        [
            at("title", "title", ""),
            at("slug", "under", ""),
            at("body", "row", ""),
            at("excerpt", "row", ""),
            at("status", "side", "Publish"),
            at("published_at", "side", "Publish"),
            at("categories", "side", "Categories"),
            at("tags", "side", "Tags"),
            at("author_id", "side", "Author"),
        ]
    );
    // The status tells the Publish box which of its values a draft, a review and a publication are.
    let status = &page(&app, &eves, "/admin/posts/new").await["fields"][4]["status"];
    assert_eq!(
        (
            status["draft"].as_str(),
            status["pending"].as_str(),
            status["published"].as_str()
        ),
        (Some("draft"), Some("pending"), Some("publish"))
    );

    // A page has its parent and its order in a box of their own.
    let page = laid_out(&app, &eves, "/admin/pages/new").await;
    assert!(page.contains(&at("parent", "side", "Page Attributes")), "{page:?}");
    assert!(page.contains(&at("menu_order", "side", "Page Attributes")), "{page:?}");

    Ok(())
}

//! The screens are there, and an entry goes in and comes out.

mod common;

use common::*;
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
    assert_eq!(form["values"]["author"], "Eve");

    Ok(())
}

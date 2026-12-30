//! SQLite lets one change write at a time. A save waits for that for as long as it has, and is made once the other is
//! through, or is told that nothing was changed.

mod common;

use std::time::{Duration, Instant};

use common::server::{another, with_any_site};
use common::*;
use laravel::db;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};

#[laravel::test]
async fn a_save_waits_for_sqlites_writer_for_as_long_as_it_has() -> laravel::Result<()> {
    if driver() != "sqlite" {
        return Ok(());
    }
    with_any_site(
        "content_one_writer",
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let eves = enter(app, "Eve").await;
            let at = moment("2026-12-01T00:00:00Z");
            let entry = plant(Kind::Post, &eve, "As it was", Status::Draft, at).await?;
            let edit = format!("/admin/posts/{}/edit", entry.id);
            let beside = another(app, |app| app);
            // Longer than a connection waits by itself, and longer than a change may take.
            for (writes, title, is_made) in [(6, "Six seconds later", true), (10, "Never kept", false)] {
                let (has_begun, begins) = tokio::sync::oneshot::channel();
                let writer = beside.scope(async || {
                    let other = db::begin().await?;
                    has_begun.send(()).expect("somebody waits for it");
                    tokio::time::sleep(Duration::from_secs(writes)).await;

                    other.commit().await
                });
                let save = async {
                    begins.await.expect("the other writes");
                    let began = Instant::now();
                    let saved = app
                        .put(&edit)
                        .with_cookies_from(&eves)
                        .form(form(&[("title", title), ("status", "draft")]))
                        .await;

                    (saved, began.elapsed())
                };
                let (wrote, (saved, took)) = tokio::join!(writer, save);
                wrote?;
                saved.assert_redirect_to(&edit);
                assert_eq!(stored(entry.id).await?.unwrap().title == title, is_made, "{title}");
                if is_made {
                    assert!((5_500..7_500).contains(&took.as_millis()), "{took:?}");
                } else {
                    let said = errors(app, &saved, &edit).await["_form"].to_string();
                    assert!(said.contains("Nothing was changed: send it again."), "{said}");
                    assert!((7_000..9_500).contains(&took.as_millis()), "{took:?}");
                }
            }

            Ok(())
        },
    )
    .await
}

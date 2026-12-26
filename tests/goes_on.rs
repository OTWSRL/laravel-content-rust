//! The filing of posts that have no category goes on: past one that is refused, whoever's clock is ahead, and from
//! whichever screen is opened next.

mod common;

use std::time::{Duration, Instant};

use common::log::{keep_the_log, logged};
use common::*;
use laravel::db::{self, AssertSqlSafe, col, values};
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};
use serde_json::json;
use spatie_tags::{Tag, Taggable, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";

/// The posts without a category, in the order of their keys.
async fn unfiled() -> laravel::Result<Vec<i64>> {
    let filed = db::table("taggables")
        .join("tags", col("tags.id").eq(col("taggables.tag_id")))
        .filter(col("tags.type").eq("content_category"))
        .filter(col("taggable_type").eq("content_entry"))
        .select(["taggable_id"]);

    db::table("content_entries")
        .filter(col("type").eq("post") & col("id").is_not_in(filed))
        .order_by(col("id").asc())
        .pluck("id")
        .await
}

/// Waits until no more than `left` are without one, and what was written down of them is gone.
async fn until_it_has_ended(left: usize) -> laravel::Result<()> {
    for _ in 0..200 {
        let written_down = db::table("content_state")
            .value::<Option<i64>>("unfiled_at")
            .await?
            .flatten();
        if unfiled().await?.len() == left && written_down.is_none() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    Err(laravel::Error::msg(format!(
        "{} posts have no category",
        unfiled().await?.len()
    )))
}

/// Says that somebody last worked on posts without a category `ago` seconds ago.
async fn given_a_sign(ago: i64) -> laravel::Result<()> {
    let at = laravel::now().timestamp().as_microsecond() - ago * 1_000_000;
    db::table("content_state").update(values! { unfiled_at: at }).await?;

    Ok(())
}

/// Has the database refuse the post `id` anything of Spatie's. Only SQLite and PostgreSQL make a trigger in a test's
/// transaction.
async fn refuses(id: i64) -> laravel::Result<()> {
    let run = async |sql: String| {
        db::default_connection()?
            .query(AssertSqlSafe(sql))
            .unprepared()
            .await
            .map(drop)
    };
    if driver() == "sqlite" {
        return run(format!(
            "create trigger refuses before insert on taggables when new.taggable_id = {id} \
             begin select raise(abort, 'not this one'); end"
        ))
        .await;
    }
    run("create function refuses() returns trigger language plpgsql as \
         $$ begin raise exception 'not this one'; end $$"
        .to_owned())
    .await?;

    run(format!(
        "create trigger refuses before insert on taggables for each row when (new.taggable_id = {id}) \
         execute function refuses()"
    ))
    .await
}

#[laravel::test(app = create)]
async fn a_post_that_is_refused_keeps_no_other_from_its_category(app: Application) -> laravel::Result<()> {
    if !["sqlite", "postgres"].contains(&driver().as_str()) {
        return Ok(());
    }
    keep_the_log();
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let mut posts = Vec::new();
    for number in 0..130 {
        let title = format!("Post {number}");
        posts.push(plant(Kind::Post, &eve, &title, Status::Draft, moment(NOW)).await?.id);
    }
    add_category(&app, &eves, "News", None).await?;
    let refused = posts[60];
    refuses(refused).await?;
    logged();

    // As what follows a deletion does it.
    given_a_sign(61).await?;
    page(&app, &eves, "/admin/posts").await;
    until_it_has_ended(1).await?;
    assert_eq!(unfiled().await?, [refused]);
    let lines: Vec<String> = logged()
        .into_iter()
        .filter(|line| line.contains("couldn't be put under the default one"))
        .collect();
    assert!(
        lines.len() == 1 && lines[0].contains(&format!("[{refused}]")) && lines[0].contains("not this one"),
        "{lines:?}"
    );

    // And the command, which says so and fails.
    let ended = app.command("content:file-posts").await;
    ended.assert_exit_code(1);
    assert_eq!(unfiled().await?, [refused]);
    db::default_connection()?
        .query(if driver() == "sqlite" {
            "drop trigger refuses"
        } else {
            "drop trigger refuses on taggables"
        })
        .unprepared()
        .await?;
    app.command("content:file-posts").await.assert_exit_code(0);
    assert_eq!(unfiled().await?, Vec::<i64>::new());

    Ok(())
}

/// The category that was deleted was the only one there was, and none has been made since.
#[laravel::test(app = create)]
async fn a_site_without_a_category_has_it_go_on_too(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for path in ["/admin/posts", "/admin/categories"] {
        db::table("tags").delete().await?;
        plant(Kind::Post, &eve, path, Status::Draft, moment(NOW)).await?;
        given_a_sign(61).await?;
        assert_eq!(visit(&app, &eves, path).await.status().as_u16(), 200);
        until_it_has_ended(0).await?;
    }

    Ok(())
}

/// The application deletes a category through Spatie's model, or gives it a type of its own, and its posts had no
/// other. That is written down, and whoever opens the posts next has them put under the default one. A minute goes by
/// before: what the application does with them itself is through then.
#[laravel::test(app = create)]
async fn posts_whose_category_the_application_took_away_are_filed_again(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let is_written_down = async || {
        let row = db::table("content_state").value::<Option<i64>>("unfiled_at").await?;
        Ok::<_, laravel::Error>(row.flatten().is_some())
    };
    for (number, (is_deleted, name)) in [
        (true, "Uncategorized"),
        (false, "Uncategorized"),
        (true, "News"),
        (false, "News"),
    ]
    .into_iter()
    .enumerate()
    {
        let (one, two) = (format!("One {number}"), format!("Two {number}"));
        for title in [&one, &two] {
            plant(Kind::Post, &eve, title, Status::Draft, moment(NOW)).await?;
        }
        app.command("content:file-posts").await.assert_exit_code(0);
        if name == "News" {
            let news = add_category(&app, &eves, name, None).await?;
            for title in [&one, &two] {
                let post = Taggable::<Tag>::for_model("content_entry", titled(title).await?.id);
                post.sync_with_type(&[news], Some("content_category")).await?;
            }
        }
        assert_eq!(unfiled().await?.len(), 0);
        assert!(!is_written_down().await?);
        // One that has nothing to do with it.
        let paint = Tags::new("en")?
            .create(json!({ "en": "Paint" }), Some("content_tag"))
            .await?;
        paint.delete().await?;
        assert!(!is_written_down().await?, "a tag is no post's only category");

        let category = term("content_category", name).await?;
        let mut category = Tag::find(category).await?.expect("the category");
        if is_deleted {
            category.delete().await?;
        } else {
            category.update().r#type(Some("colour".to_owned())).await?;
        }
        assert!(unfiled().await?.len() >= 2);
        let begun = Instant::now();
        while !is_written_down().await? {
            assert!(
                begun.elapsed() < Duration::from_secs(5),
                "{name}, deleted: {is_deleted}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(visit(&app, &eves, "/admin/posts").await.status().as_u16(), 200);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(unfiled().await?.len() >= 2, "the application may be at them still");
        given_a_sign(61).await?;
        assert_eq!(visit(&app, &eves, "/admin/posts").await.status().as_u16(), 200);
        until_it_has_ended(0).await?;
    }
    // Deleted on its screen, it is this package that sees to its posts, in the change itself.
    let local = add_category(&app, &eves, "Local", None).await?;
    let post = Taggable::<Tag>::for_model("content_entry", titled("One 0").await?.id);
    post.sync_with_type(&[local], Some("content_category")).await?;
    bulk(&app, &eves, "categories", "delete", &[local])
        .await
        .assert_redirect();
    assert_eq!((unfiled().await?.len(), is_written_down().await?), (0, false));

    Ok(())
}

/// A sign from a clock that is ahead is nobody's once it is more than a minute off, and every screen that reads the
/// categories has the filing go on.
#[laravel::test(app = create)]
async fn whoever_opens_a_screen_has_it_go_on(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = plant(Kind::Post, &eve, "First", Status::Draft, moment(NOW)).await?;
    app.command("content:file-posts").await.assert_exit_code(0);
    for (number, path) in [
        "/admin/categories".to_owned(),
        "/admin/categories?s=nothing".to_owned(),
        "/admin/posts".to_owned(),
        "/admin/posts/new".to_owned(),
        format!("/admin/posts/{}/edit", post.id),
    ]
    .into_iter()
    .enumerate()
    {
        let title = format!("Post {number}");
        plant(Kind::Post, &eve, &title, Status::Draft, moment(NOW)).await?;
        // Somebody is at it, by a clock that is a little off.
        for ago in [50, 0, -50] {
            given_a_sign(ago).await?;
            assert_eq!(visit(&app, &eves, &path).await.status().as_u16(), 200);
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(unfiled().await?.len(), 1, "{path}: {ago}");
        }
        given_a_sign(if number % 2 == 0 { -7200 } else { 61 }).await?;
        assert_eq!(visit(&app, &eves, &path).await.status().as_u16(), 200);
        until_it_has_ended(0).await?;
    }

    Ok(())
}

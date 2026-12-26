//! What a program leaves that deletes categories and tags without looking after foreign keys, which half a backup looks
//! like as well: this package makes nothing in the place of what may be on its way back, says so, and takes what is left
//! away when it is told to, all of it.

mod common;

use common::*;
use laravel::db::{self, AssertSqlSafe, col};
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};
use spatie_tags::{Tag, Taggable};

const CATEGORY: &str = "content_category";
const TAG: &str = "content_tag";
const NOW: &str = "2026-12-22T10:00:00Z";

async fn run(sql: String) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql))
        .unprepared()
        .await
        .map(drop)
}

/// The table of the tags is put back last, and somebody saves a post before it is: the default category has its place
/// still, and none is made beside it.
#[laravel::test(app = create)]
async fn a_default_category_on_its_way_back_keeps_its_place(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let saves = async |title: &str| add(&app, &eves, "posts", &[("title", title), ("status", "draft")]).await;
    saves("One").await.assert_redirect_to("/admin/posts");
    let default = term(CATEGORY, "Uncategorized").await?;
    let is_marked = async || {
        let row = db::table("content_terms").filter(col("tag_id").eq(default) & col("default_of").eq(CATEGORY));

        row.count().await
    };
    plant(Kind::Post, &eve, "From before", Status::Draft, moment(NOW)).await?;
    let news = add_category(&app, &eves, "News", None).await?;
    let on_it = [
        ("title", "In the news"),
        ("status", "draft"),
        ("categories", &*news.to_string()),
    ];
    add(&app, &eves, "posts", &on_it)
        .await
        .assert_redirect_to("/admin/posts");
    run(format!(
        "create temporary table on_its_way as select * from tags where id = {default}"
    ))
    .await?;
    delete_past_the_keys("tags", &[default]).await?;

    let refused = saves("Two").await;
    refused.assert_redirect_to("/admin/posts/new");
    assert_eq!(errors(&app, &refused, "/admin/posts/new").await["_form"], LEFT_BEHIND);
    // Nor is a category deleted whose posts would need it.
    assert_eq!(carried(titled("In the news").await?.id).await?, [news]);
    let gone = bulk(&app, &eves, "categories", "delete", &[news]).await;
    let said = notice(&app, &gone, "/admin/categories").await;
    assert!(said.to_string().contains("content:mend-tags --forget"), "{said}");
    assert_eq!(term(CATEGORY, "News").await?, news);
    let command = app.command("content:file-posts").await;
    command.assert_exit_code(1);
    command.assert_error_output_contains("content:mend-tags --forget");
    assert_eq!(terms_called(CATEGORY, "Uncategorized").await?, Vec::<i64>::new());
    assert_eq!(is_marked().await?, 1, "it is the default one still");

    run("insert into tags select * from on_its_way".to_owned()).await?;
    saves("Three").await.assert_redirect_to("/admin/posts");
    assert_eq!(carried(titled("Three").await?.id).await?, [default]);
    assert_eq!(terms_called(CATEGORY, "Uncategorized").await?, [default]);

    // It isn't on its way back.
    delete_past_the_keys("tags", &[default]).await?;
    app.command("content:mend-tags --forget --most")
        .await
        .assert_exit_code(0);
    app.command("content:file-posts").await.assert_exit_code(0);
    let made = term(CATEGORY, "Uncategorized").await?;
    for title in ["From before", "One", "Three"] {
        assert_eq!(carried(titled(title).await?.id).await?, [made], "{title}");
    }

    Ok(())
}

/// A category with one under it and a tag that the application put on a record of its own are gone, the category's row
/// as well. The next with their numbers find nothing.
#[laravel::test(app = create)]
async fn what_is_forgotten_leaves_nothing_under_its_number(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let above = add_category(&app, &eves, "Above", None).await?;
    let below = add_category(&app, &eves, "Below", Some(above)).await?;
    for name in ["Rust", "Stays"] {
        add(&app, &eves, "tags", &[("name", name)]).await.assert_redirect();
    }
    let (rust, stays) = (term(TAG, "Rust").await?, term(TAG, "Stays").await?);
    // One more than are taken off at once.
    const FILMS: i64 = 201;
    for film in 1..=FILMS {
        Taggable::<Tag>::for_model("film", film).attach(&[rust, stays]).await?;
    }
    let is_under = async || {
        let row = db::table("content_terms").filter(col("tag_id").eq(below));

        Ok::<_, laravel::Error>(row.value::<Option<i64>>("parent_id").await?.flatten())
    };
    let films = async |tag: i64| db::table("taggables").filter(col("tag_id").eq(tag)).count().await;
    delete_past_the_keys("tags", &[above, rust]).await?;
    delete_past_the_keys("content_terms", &[above]).await?;
    assert_eq!((is_under().await?, films(rust).await?), (Some(above), FILMS as u64));

    let command = app.command("content:mend-tags").await;
    command.assert_exit_code(0);
    command.assert_error_output_contains("2 categories and tags that are gone");
    assert_eq!(
        (is_under().await?, films(rust).await?),
        (Some(above), FILMS as u64),
        "nothing is taken away unasked"
    );
    app.command("content:mend-tags --forget").await.assert_exit_code(0);
    assert_eq!((is_under().await?, films(rust).await?), (None, 0));
    assert_eq!(
        films(stays).await?,
        FILMS as u64,
        "one that is there is on all it was on"
    );
    app.command("content:mend-tags --forget").await.assert_exit_code(0);

    Ok(())
}

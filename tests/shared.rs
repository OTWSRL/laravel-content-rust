//! Spatie's tables are the application's too: what it keeps there is its own, and what it has put on
//! records of its own stays on them.

mod common;

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::prelude::*;
use otwdesign_content::Kind;
use serde_json::json;
use spatie_tags::{Tag, Taggable, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";

/// The types an application is likely to have given tags of its own: WordPress's two names.
const THEIRS: [(&str, &str, &str); 2] = [("Shoes", "category", "categories"), ("Summer Sale", "post_tag", "tags")];

/// How many of the products carry the tag `id`.
async fn products_with(id: i64) -> laravel::Result<u64> {
    db::table("taggables")
        .filter(col("tag_id").eq(id) & col("taggable_type").eq("product"))
        .count()
        .await
}

async fn on_products(ids: &[i64]) -> laravel::Result<()> {
    for product in 1..=3 {
        Taggable::<Tag>::for_model("product", product).attach(ids).await?;
    }

    Ok(())
}

/// The tags an application has already, under whatever names, are none of this package's: no screen
/// lists, opens, renames or deletes one, no box offers one, and a name typed on a post is not one.
#[laravel::test(app = create)]
async fn tags_of_the_applications_own_are_not_this_packages(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for (name, kind, screen) in THEIRS {
        let theirs = Tags::new("en")?.create(json!({ "en": name }), Some(kind)).await?;
        on_products(&[theirs.id]).await?;

        assert_eq!(
            page(&app, &eves, &format!("/admin/{screen}")).await["rows"],
            json!([]),
            "{screen}"
        );
        let edit = format!("/admin/{screen}/{}/edit", theirs.id);
        app.get(&edit).with_cookies_from(&eves).await.assert_not_found();
        save(&app, &eves, screen, theirs.id, &[("name", "Mine")])
            .await
            .assert_not_found();
        let deleted = bulk(&app, &eves, screen, "delete", &[theirs.id]).await;
        assert_eq!(
            notice(&app, &deleted, &format!("/admin/{screen}")).await,
            json!({ "kind": "error", "message": format!("No {screen} were deleted.") })
        );
        assert_eq!(
            Tag::find(theirs.id).await?.map(|tag| tag.name.0),
            Some(json!({ "en": name }))
        );
        assert_eq!(products_with(theirs.id).await?, 3, "{name}");
    }
    let suggested = app
        .get("/admin/tags/names?lookup=tags&s=summer")
        .with_cookies_from(&eves)
        .await;
    assert_eq!(suggested.json(), json!([]));

    // A post is given a tag and a category of the same names that are this package's.
    add(&app, &eves, "categories", &[("name", "Shoes")])
        .await
        .assert_redirect();
    add(
        &app,
        &eves,
        "posts",
        &[("title", "Filed"), ("status", "draft"), ("tags", "Summer Sale")],
    )
    .await
    .assert_redirect();
    let on_it = carried(titled("Filed").await?.id).await?;
    for (name, kind, _) in THEIRS {
        assert!(!on_it.contains(&term(kind, name).await?), "{name}");
    }

    Ok(())
}

/// An application may put this package's own categories and tags on records of its own. One that is
/// there is not deleted from the screens, where nobody would know of them, and whoever tried is told.
#[laravel::test(app = create)]
async fn what_the_application_has_put_on_its_own_records_is_left(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let sport = add_category(&app, &eves, "Sport", None).await?;
    let local = add_category(&app, &eves, "Local", Some(sport)).await?;
    let art = add_category(&app, &eves, "Art", None).await?;
    let post = plant(Kind::Post, &eve, "Filed", otwdesign_content::Status::Draft, moment(NOW)).await?;
    Taggable::<Tag>::for_model("content_entry", post.id)
        .attach(&[sport])
        .await?;
    on_products(&[sport]).await?;
    let left = "was left: this application has it on records of its own too, and would lose it there.";

    let deleted = bulk(&app, &eves, "categories", "delete", &[sport]).await;
    assert_eq!(
        notice(&app, &deleted, "/admin/categories").await,
        json!({ "kind": "error", "message": format!("No categories were deleted. “Sport” {left}") })
    );
    let deleted = bulk(&app, &eves, "categories", "delete", &[sport, art]).await;
    assert_eq!(
        notice(&app, &deleted, "/admin/categories").await,
        json!({ "kind": "success", "message": format!("1 category deleted. “Sport” {left}") })
    );
    // It stays as it was, with what is under it, on posts and on the application's records.
    assert_eq!(products_with(sport).await?, 3);
    assert_eq!(carried(post.id).await?, [sport]);
    let under: Option<i64> = db::table("content_terms")
        .filter(col("tag_id").eq(local))
        .value("parent_id")
        .await?;
    assert_eq!(under, Some(sport));

    let names = ["Red", "Green"];
    for name in names {
        add(&app, &eves, "tags", &[("name", name)]).await.assert_redirect();
    }
    let ids: Vec<i64> = db::table("content_terms")
        .filter(col("slug").is_in(["red", "green"]))
        .pluck("tag_id")
        .await?;
    on_products(&ids).await?;
    let deleted = bulk(&app, &eves, "tags", "delete", &ids).await;
    assert_eq!(
        notice(&app, &deleted, "/admin/tags").await["message"],
        "No tags were deleted. 2 were left: this application has them on records of its own too, and would lose them \
         there."
    );
    // Taken off those, they are deleted as any other.
    for product in 1..=3 {
        Taggable::<Tag>::for_model("product", product).detach_all().await?;
    }
    for (screen, ids) in [("tags", ids), ("categories", vec![sport])] {
        bulk(&app, &eves, screen, "delete", &ids).await;
        assert_eq!(db::table("tags").filter(col("id").is_in(ids)).count().await?, 0);
    }

    Ok(())
}

/// One of the application's own tags may have the last place there is in Spatie's order. That stops
/// no post and no category.
#[laravel::test(app = create)]
async fn a_tag_with_the_last_place_there_is_stops_nothing(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let first = Tags::new("en")?
        .create(json!({ "en": "First" }), Some("colour"))
        .await?;
    let place = |id: i64| db::table("tags").filter(col("id").eq(id));
    place(first.id).update(values! { order_column: i32::MAX }).await?;

    let filed = [("title", "Filed"), ("status", "draft"), ("tags", "Rust, Web")];
    add(&app, &eves, "posts", &filed).await.assert_redirect();
    assert_eq!(carried(titled("Filed").await?.id).await?.len(), 3);
    add_category(&app, &eves, "News", None).await?;

    // Where there is room, each is behind the last one, as Spatie's own call puts it.
    db::table("tags").update(values! { order_column: 7 }).await?;
    add(
        &app,
        &eves,
        "posts",
        &[("title", "Two"), ("status", "draft"), ("tags", "One, Two")],
    )
    .await
    .assert_redirect();
    let mut places: Vec<i32> = db::table("tags")
        .order_by(col("id").desc())
        .limit(2)
        .pluck("order_column")
        .await?;
    places.sort_unstable();
    assert_eq!(places, [8, 9]);

    Ok(())
}

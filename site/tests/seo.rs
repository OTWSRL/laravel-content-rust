//! A package that extends the content package's screens, from its box on a post's form to the head of the post's page:
//! the example of `src/seo.rs`.

mod common;

use common::{create, enter, page};
use laravel::db;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::Entry;
use serde_json::{Value, json};

/// Sends the form at `path` as its page holds it, with `changes` made to it. `listing` is what stands in the box.
async fn send(
    app: &Application,
    session: &TestResponse,
    path: &str,
    changes: Value,
    listing: Option<Value>,
) -> TestResponse {
    let drawn = page(app, session, path).await;
    let mut values = drawn["values"].clone();
    for (key, value) in changes.as_object().expect("the fields that change") {
        values[key] = value.clone();
    }
    if let Some(listing) = listing {
        values["box-seo"] = json!(listing.to_string());
    }
    let request = match path.strip_suffix("/new") {
        Some(list) => app.post(list),
        None => app.put(path),
    };

    request
        .json(json!({ "values": values, "seen": drawn["seen"] }))
        .header("accept", "text/html")
        .header("x-inertia", "true")
        .with_cookies_from(session)
        .await
}

async fn stored() -> laravel::Result<Vec<(String, String)>> {
    #[derive(db::FromRow)]
    struct Listing {
        title: String,
        description: String,
    }

    let all: Vec<Listing> = db::table("seo_listings")
        .order_by(db::col("post_id").asc())
        .get()
        .await?;

    Ok(all.into_iter().map(|it| (it.title, it.description)).collect())
}

async fn newest() -> laravel::Result<Entry> {
    Entry::query().order_by(Entry::id.desc()).first_or_fail().await
}

fn wrote(title: &str, description: &str) -> (String, String) {
    (title.to_owned(), description.to_owned())
}

#[laravel::test(app = create)]
async fn a_listing_is_written_on_the_posts_form_and_read_in_the_head_of_its_page(
    app: Application,
) -> laravel::Result<()> {
    let ada = enter(&app, "Ada", "administrator").await?;
    let new = page(&app, &ada, "/admin/posts/new").await;
    let boxes: Vec<&Value> = new["fields"]
        .as_array()
        .expect("the form has fields")
        .iter()
        .filter(|field| field["type"] == "box")
        .collect();
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0]["label"], "Search engine listing");
    assert_eq!(
        boxes[0]["apart"], true,
        "a post has revisions, and this is in none of them"
    );
    let written = json!({ "title": "Tea & more", "description": "What \"tea\" is." });
    let changes = json!({ "title": "Tea", "body": "<p>Leaves.</p>", "status": "publish" });
    let added = send(&app, &ada, "/admin/posts/new", changes, Some(written)).await;
    added.assert_redirect();
    let post = newest().await?;
    assert_eq!(stored().await?, [wrote("Tea & more", "What \"tea\" is.")]);

    let seen = app.get("/blog/tea").await.text();
    assert!(seen.contains("<title>Tea &amp; more</title>"), "{seen}");
    assert!(
        seen.contains("<meta name=\"description\" content=\"What &quot;tea&quot; is.\">"),
        "{seen}"
    );
    let list = page(&app, &ada, "/admin/posts").await;
    assert_eq!(list["rows"][0]["cells"]["seo-title"], "Tea & more");
    let columns = list["resource"]["columns"].as_array().expect("the list has columns");
    assert!(columns.iter().any(|column| column["label"] == "SEO title"));

    // Emptied, it is as if nobody had written any.
    let edit = format!("/admin/posts/{}/edit", post.id);
    let empty = json!({ "title": "", "description": "" });
    send(&app, &ada, &edit, json!({}), Some(empty)).await.assert_redirect();
    assert_eq!(stored().await?, []);
    let seen = app.get("/blog/tea").await.text();
    assert!(seen.contains("<title>Tea</title><h1>Tea</h1>"), "{seen}");

    // It is for posts alone.
    let new = page(&app, &ada, "/admin/pages/new").await;
    assert!(!new.to_string().contains("Search engine listing"));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_listing_stays_in_the_trash_and_goes_with_the_post(app: Application) -> laravel::Result<()> {
    let ada = enter(&app, "Ada", "administrator").await?;
    for title in ["Tea", "Milk", "Salt"] {
        let listing = json!({ "title": format!("About {title}"), "description": "" });
        let changes = json!({ "title": title, "status": "publish" });
        send(&app, &ada, "/admin/posts/new", changes, Some(listing))
            .await
            .assert_redirect();
    }
    let salt = newest().await?;
    let (tea, milk) = (salt.id - 2, salt.id - 1);
    let act = async |action: &str, ids: &[i64]| {
        let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
        let done = app
            .post("/admin/posts/bulk")
            .json(json!({ "action": action, "ids": ids }))
            .header("accept", "text/html")
            .with_cookies_from(&ada)
            .await;
        done.assert_redirect();
        let list = page(&app, &done, "/admin/posts").await;

        list["admin"]["notice"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(act("trash", &[tea, milk]).await, "2 posts moved to the Trash.");
    assert_eq!(act("restore", &[tea]).await, "1 post restored from the Trash.");
    assert_eq!(stored().await?.len(), 3);
    assert_eq!(act("delete", &[milk]).await, "1 post permanently deleted.");
    assert_eq!(stored().await?, [wrote("About Tea", ""), wrote("About Salt", "")]);

    // And where the application deletes one.
    salt.delete().await?;
    assert_eq!(stored().await?, [wrote("About Tea", "")]);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_post_that_is_refused_keeps_the_listing_it_had(app: Application) -> laravel::Result<()> {
    let ada = enter(&app, "Ada", "administrator").await?;
    let listing = |title: &str| Some(json!({ "title": title, "description": "" }));
    let changes = json!({ "title": "Tea", "slug": "tea", "status": "publish" });
    send(&app, &ada, "/admin/posts/new", changes, listing("One"))
        .await
        .assert_redirect();
    let edit = format!("/admin/posts/{}/edit", newest().await?.id);

    // The form is wrong, and the box isn't; and the other way round.
    for (changes, title, wrong) in [
        (json!({ "title": "" }), "Two".to_owned(), "title"),
        (json!({ "title": "Milk" }), "x".repeat(61), "box-seo-title"),
    ] {
        let refused = send(&app, &ada, &edit, changes, listing(&title)).await;
        let errors = page(&app, &refused, &edit).await["errors"].clone();
        assert_eq!(
            errors.as_object().map(|all| all.keys().collect::<Vec<_>>()),
            Some(vec![&wrong.to_owned()])
        );
        assert_eq!(newest().await?.title, "Tea");
        assert_eq!(stored().await?, [wrote("One", "")]);
    }

    Ok(())
}

//! Pages: a parent and an order, and nothing that makes a page its own ancestor.

mod common;

use common::*;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::{Value, json};

fn options(props: &Value, key: &str) -> Vec<String> {
    props["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == key)
        .unwrap_or_else(|| panic!("no field named {key}"))["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option[1].as_str().unwrap().to_owned())
        .collect()
}

fn keys(props: &Value) -> Vec<String> {
    props["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["key"].as_str().unwrap().to_owned())
        .collect()
}

#[laravel::test(app = create)]
async fn a_page_has_a_parent_and_an_order(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let company = plant(Kind::Page, &eve, "Company", Status::Publish, at).await?;
    let team = plant(Kind::Page, &eve, "Team", Status::Draft, at).await?;
    let binned = plant(Kind::Page, &eve, "Binned", Status::Draft, at).await?;
    let post = plant(Kind::Post, &eve, "A post", Status::Publish, at).await?;
    bulk(&app, &eves, "pages", "trash", &[binned.id]).await;

    // A page's form has a parent and an order, and a post's has neither.
    let new = page(&app, &eves, "/admin/pages/new").await;
    assert_eq!(
        keys(&new),
        [
            "title",
            "slug",
            "body",
            "excerpt",
            "status",
            "published_at",
            "parent",
            "menu_order",
            "author"
        ]
    );
    assert_eq!(
        keys(&page(&app, &eves, "/admin/posts/new").await),
        ["title", "slug", "body", "excerpt", "status", "published_at", "author"]
    );
    // The parents offered are the pages there are, by title: none from the Trash, and no post.
    assert_eq!(options(&new, "parent"), ["Company", "Team"]);
    assert_eq!(new["values"]["author"], "Eve");

    add(
        &app,
        &eves,
        "pages",
        &[
            ("title", "History"),
            ("status", "publish"),
            ("parent", &company.id.to_string()),
            ("menu_order", "20"),
        ],
    )
    .await
    .assert_redirect_to("/admin/pages");
    let history = titled("History").await?;
    assert_eq!(
        (history.kind, history.parent_id, history.menu_order),
        (Kind::Page, Some(company.id), 20)
    );
    let edit = format!("/admin/pages/{}/edit", history.id);
    let form = page(&app, &eves, &edit).await;
    assert_eq!(form["values"]["parent"], company.id.to_string());
    assert_eq!(form["values"]["menu_order"], "20");
    assert_eq!(options(&form, "parent"), ["Company", "Team"]);

    // Moved under another page, given another place, and then to the top.
    let with = |parent: &str, order: &str| {
        vec![
            ("title", "History".to_owned()),
            ("status", "publish".to_owned()),
            ("parent", parent.to_owned()),
            ("menu_order", order.to_owned()),
        ]
    };
    let send = async |pairs: Vec<(&str, String)>| {
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(key, value)| (*key, value.as_str())).collect();
        save(&app, &eves, "pages", history.id, &pairs).await
    };
    send(with(&team.id.to_string(), "-3")).await.assert_redirect_to(&edit);
    let now = stored(history.id).await?.unwrap();
    assert_eq!((now.parent_id, now.menu_order), (Some(team.id), -3));
    send(with("", "")).await.assert_redirect_to(&edit);
    let now = stored(history.id).await?.unwrap();
    assert_eq!((now.parent_id, now.menu_order), (None, 0));

    // An order that is no whole number, and a parent that is no page a person could choose,
    // are refused by name, at the admin's door and at the resource's own.
    let refused = send(with("", "first")).await;
    refused.assert_redirect_to(&edit);
    assert_eq!(
        errors(&app, &refused, &edit).await,
        json!({ "menu_order": "Order is a whole number, such as 0 or 10." })
    );
    for parent in [
        history.id.to_string(),
        binned.id.to_string(),
        post.id.to_string(),
        "999999".to_owned(),
        "0".to_owned(),
        format!("{} or 1=1", company.id),
    ] {
        let refused = send(with(&parent, "0")).await;
        refused.assert_redirect_to(&edit);
        assert_eq!(
            errors(&app, &refused, &edit).await,
            json!({ "parent": "Choose one of the options for Parent." }),
            "{parent:?}"
        );
        let direct = app
            .put(format!("/admin/direct/pages/{}", history.id))
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", "History"),
                ("status", "publish"),
                ("parent", &parent),
            ]))
            .await;
        assert!(direct.text().starts_with("refused"), "{parent:?}: {}", direct.text());
        assert!(direct.text().contains("parent"), "{parent:?}: {}", direct.text());
        assert_eq!(stored(history.id).await?.unwrap().parent_id, None, "{parent:?}");
    }
    // A new page under a post, or under a page in the Trash, is refused the same way.
    for parent in [post.id, binned.id] {
        let direct = app
            .post("/admin/direct/pages")
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", "Stray"),
                ("status", "draft"),
                ("parent", &parent.to_string()),
            ]))
            .await;
        assert!(direct.text().starts_with("refused"), "{}", direct.text());
    }
    assert_eq!(Entry::query().filter(Entry::title.eq("Stray")).count().await?, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_page_is_never_put_under_itself_or_under_what_is_under_it(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let mut made = Vec::new();
    for title in ["Top", "Middle", "Bottom", "Beside"] {
        made.push(plant(Kind::Page, &eve, title, Status::Publish, at).await?);
    }
    let (top, middle, bottom, beside) = (&made[0], &made[1], &made[2], &made[3]);
    let put_under = async |page: &Entry, parent: Option<&Entry>| {
        let parent = parent.map(|parent| parent.id.to_string()).unwrap_or_default();
        app.put(format!("/admin/direct/pages/{}", page.id))
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", page.title.as_str()),
                ("status", "publish"),
                ("parent", &parent),
            ]))
            .await
            .text()
    };
    assert_eq!(put_under(middle, Some(top)).await, "saved");
    assert_eq!(put_under(bottom, Some(middle)).await, "saved");

    // Top can't go under Middle or Bottom, nor Middle under Bottom, nor anything under itself.
    for (page, parent) in [
        (top, middle),
        (top, bottom),
        (middle, bottom),
        (top, top),
        (bottom, bottom),
    ] {
        let answer = put_under(page, Some(parent)).await;
        assert!(
            answer.starts_with("refused"),
            "{} under {}: {answer}",
            page.title,
            parent.title
        );
    }
    let parents = async || -> laravel::Result<Vec<Option<i64>>> {
        let mut parents = Vec::new();
        for page in &made {
            parents.push(stored(page.id).await?.unwrap().parent_id);
        }
        Ok(parents)
    };
    assert_eq!(parents().await?, [None, Some(top.id), Some(middle.id), None]);
    // The form doesn't offer what the save would refuse.
    let form = page(&app, &eves, &format!("/admin/pages/{}/edit", top.id)).await;
    assert_eq!(options(&form, "parent"), ["Beside"]);
    let form = page(&app, &eves, &format!("/admin/pages/{}/edit", middle.id)).await;
    assert_eq!(options(&form, "parent"), ["Beside", "Top"]);
    // What is allowed still goes through.
    assert_eq!(put_under(top, Some(beside)).await, "saved");
    assert_eq!(put_under(bottom, None).await, "saved");
    assert_eq!(put_under(top, Some(bottom)).await, "saved");
    assert_eq!(parents().await?, [Some(bottom.id), Some(top.id), None, None]);

    // Deleted for good, a page leaves its children as pages with no parent.
    bulk(&app, &eves, "pages", "trash", &[top.id]).await;
    assert_eq!(
        stored(middle.id).await?.unwrap().parent_id,
        Some(top.id),
        "the Trash changes nothing yet"
    );
    bulk(&app, &eves, "pages", "delete", &[top.id]).await;
    assert!(stored(top.id).await?.is_none());
    assert_eq!(stored(middle.id).await?.unwrap().parent_id, None);

    Ok(())
}

/// The parent picker is a read of the pages. It offers someone who may not edit other
/// people's pages their own and the public ones, and takes no other from them.
#[laravel::test(app = create)]
async fn the_parents_offered_are_pages_the_person_is_shown(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    role_with("page_writer", &["access_admin", "edit_pages", "publish_pages"]).await?;
    let pat = account_as("Pat", "page_writer").await?;
    let pats = enter(&app, "Pat").await;
    let at = moment("2026-12-01T00:00:00Z");
    plant(Kind::Page, &eve, "Eve's public", Status::Publish, at).await?;
    let secret = plant(Kind::Page, &eve, "Eve's secret plan", Status::Draft, at).await?;
    let later = plant(
        Kind::Page,
        &eve,
        "Eve's launch",
        Status::Publish,
        moment("2027-03-01T00:00:00Z"),
    )
    .await?;
    plant(Kind::Page, &pat, "Pat's own", Status::Draft, at).await?;

    let new = page(&app, &pats, "/admin/pages/new").await;
    assert_eq!(options(&new, "parent"), ["Eve's public", "Pat's own"]);
    for hidden in [&secret, &later] {
        let refused = add(
            &app,
            &pats,
            "pages",
            &[
                ("title", "Under it"),
                ("status", "draft"),
                ("parent", &hidden.id.to_string()),
            ],
        )
        .await;
        refused.assert_redirect_to("/admin/pages/new");
        let direct = app
            .post("/admin/direct/pages")
            .with_cookies_from(&pats)
            .form(common::form(&[
                ("title", "Under it"),
                ("status", "draft"),
                ("parent", &hidden.id.to_string()),
            ]))
            .await;
        assert!(direct.text().starts_with("refused"), "{}", direct.text());
    }
    assert_eq!(Entry::query().filter(Entry::title.eq("Under it")).count().await?, 0);

    Ok(())
}

//! A package that brings types of content of its own, and the pages that show them: the example of `src/docs.rs`.

mod common;

use app::docs::{chapters, functions, write};
use common::{create, enter, page};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::{Value, json};

/// A public entry of `kind`, as a program writes one.
async fn written(kind: Kind, title: &str, parent: Option<i64>) -> laravel::Result<Entry> {
    create!(Entry {
        kind: kind,
        title: title,
        slug: title.to_lowercase().replace(' ', "-"),
        body: format!("<p>About {title}</p>"),
        status: Status::Publish,
        author_id: 0,
        parent_id: parent,
        published_at: laravel::now().timestamp(),
    })
    .await
}

/// Saves the form at `path` as its page holds it, with `changes` made to it.
async fn save(app: &Application, session: &TestResponse, path: &str, changes: Value) -> TestResponse {
    let drawn = page(app, session, path).await;
    let mut values = drawn["values"].clone();
    for (key, value) in changes.as_object().expect("the fields that change") {
        values[key] = value.clone();
    }

    app.put(path)
        .json(json!({ "values": values, "seen": drawn["seen"] }))
        .header("accept", "text/html")
        .header("x-inertia", "true")
        .with_cookies_from(session)
        .await
}

#[laravel::test(app = create)]
async fn what_is_at_the_documentations_address_is_found_whatever_it_is(app: Application) -> laravel::Result<()> {
    let guides = written(chapters(), "Guides", None).await?;
    written(chapters(), "Install <it>", Some(guides.id)).await?;
    written(Kind::own("faqs"), "Why", None).await?;
    write(&[("find_page", "<p>Finds one.</p>")]).await?;

    for (address, title) in [
        ("/docs/guides", "Guides"),
        ("/docs/guides/install-%3Cit%3E", "Install &lt;it&gt;"),
        ("/docs/why", "Why"),
        ("/docs/find-page", "find_page"),
    ] {
        let shown = app.get(address).await;
        shown.assert_ok();
        let shown = shown.text();
        assert!(shown.contains(&format!("<h1>{title}</h1>")), "{address}: {shown}");
        // The handbook's own menu stands beside each of them.
        assert!(
            shown.contains(
                "<nav><ul><li><a href=\"/docs/guides\">Guides</a><ul>\
                 <li><a href=\"/docs/guides/install-%3Cit%3E\">Install &lt;it&gt;</a></li></ul></li></ul></nav>"
            ),
            "{shown}"
        );
        // Nobody is signed in, so nobody is shown the way to the form.
        assert!(!shown.contains("/edit\">"), "{shown}");
    }
    for address in [
        "/docs/install-%3Cit%3E",
        "/docs/why/guides",
        "/docs/guides/none",
        "/docs/",
    ] {
        app.get(address).await.assert_not_found();
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn who_may_edit_an_entry_is_shown_the_way_to_its_form_on_its_page(app: Application) -> laravel::Result<()> {
    let guides = written(chapters(), "Guides", None).await?;
    let eve = enter(&app, "Eve", "editor").await?;
    let sue = enter(&app, "Sue", "subscriber").await?;
    let form = format!("/admin/docs/{}/edit", guides.id);

    let shown = app.get("/docs/guides").with_cookies_from(&eve).await.text();
    assert!(shown.contains(&format!("<a href=\"{form}\">Edit</a>")), "{shown}");
    assert_eq!(page(&app, &eve, &form).await["values"]["title"], "Guides");
    let shown = app.get("/docs/guides").with_cookies_from(&sue).await.text();
    assert!(!shown.contains("Edit</a>"), "{shown}");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_chapter_with_a_link_that_leads_nowhere_is_not_saved(app: Application) -> laravel::Result<()> {
    let guides = written(chapters(), "Guides", None).await?;
    written(chapters(), "Install", Some(guides.id)).await?;
    written(Kind::own("faqs"), "Why", None).await?;
    let eve = enter(&app, "Eve", "editor").await?;
    let form = format!("/admin/docs/{}/edit", guides.id);

    let text = "<p><a href=\"/docs/why\">Why</a> and <a href=\"/docs/guides/instal#first\">how</a></p>";
    let refused = save(&app, &eve, &form, json!({ "body": text })).await;
    refused.assert_redirect_to(&form);
    let drawn = page(&app, &refused, &form).await;
    assert_eq!(
        drawn["errors"],
        json!({ "body": "The link to /docs/guides/instal leads nowhere." })
    );
    assert_eq!(drawn["values"]["body"], "<p>About Guides</p>");

    let text = text.replace("instal#", "install#");
    let saved = save(&app, &eve, &form, json!({ "body": text })).await;
    assert_eq!(page(&app, &saved, &form).await["values"]["body"], text);

    Ok(())
}

#[laravel::test(app = create)]
async fn an_address_that_an_entry_had_leads_on(app: Application) -> laravel::Result<()> {
    let guides = written(chapters(), "Guides", None).await?;
    written(chapters(), "Install", Some(guides.id)).await?;
    written(Kind::Post, "Tea", None).await?;
    written(Kind::Page, "About", None).await?;
    for (title, slug) in [("Guides", "handbook"), ("Tea", "green-tea"), ("About", "us")] {
        let mut entry = Entry::query().filter(Entry::title.eq(title)).first_or_fail().await?;
        update!(entry { slug: slug }).await?;
    }

    for (was, is) in [
        ("/docs/guides", "/docs/handbook"),
        ("/docs/guides/install", "/docs/handbook/install"),
        ("/blog/tea", "/blog/green-tea"),
        ("/about", "/us"),
    ] {
        let sent_on = app.get(was).await;
        sent_on.assert_redirect_to(is);
        // No browser keeps it: the entry may have its old name again tomorrow.
        assert_eq!(sent_on.status().as_u16(), 302, "{was}");
        app.get(is).await.assert_ok();
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn the_reference_is_what_the_program_says_of_its_functions(app: Application) -> laravel::Result<()> {
    let all = async || -> laravel::Result<Vec<(i64, String, String)>> {
        let all = Entry::query()
            .filter(Entry::kind.eq(functions()))
            .order_by(Entry::title.asc())
            .get()
            .await?;

        Ok(all
            .into_iter()
            .map(|entry| (entry.id, entry.title, entry.body))
            .collect())
    };
    app.command("docs:reference").await.assert_exit_code(0);
    let first = all().await?;
    assert_eq!(first.len(), 2);
    app.command("docs:reference").await.assert_exit_code(0);
    assert_eq!(all().await?, first, "the second time there is nothing to write");

    write(&[("tree_of", "<p>Another word.</p>"), ("links_to", "<p>New.</p>")]).await?;
    let now = all().await?;
    assert_eq!(
        now.iter().map(|(_, name, body)| (&**name, &**body)).collect::<Vec<_>>(),
        [("links_to", "<p>New.</p>"), ("tree_of", "<p>Another word.</p>")]
    );
    assert_eq!(now[1].0, first[1].0, "it is the entry it was");
    app.get("/docs/find-by-path").await.assert_not_found();

    // It is read in the admin, where nobody is offered a way to change it.
    let ada = enter(&app, "Ada", "administrator").await?;
    let list = page(&app, &ada, "/admin/functions").await;
    assert_eq!(
        (list["rows"].as_array().map(Vec::len), &list["resource"]["creatable"]),
        (Some(2), &json!(false))
    );
    let form = page(&app, &ada, &format!("/admin/functions/{}/edit", now[1].0)).await;
    assert!(
        form["fields"].as_array().is_some_and(|fields| fields
            .iter()
            .all(|field| field["disabled"] == json!(true) || field["type"] == "box")),
        "{}",
        form["fields"]
    );

    Ok(())
}

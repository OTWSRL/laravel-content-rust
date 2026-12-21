//! What every database holds, what a form may send, and what reaches the table of it.

mod common;

use common::*;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE, find_published};
use serde_json::json;
use spatie_permission::PermissionRegistrar;

/// The body holds half a million characters on every database, whatever the characters: here
/// each takes four bytes. One more is refused by name, and nothing is saved.
#[laravel::test(app = roomy)]
async fn the_body_holds_half_a_million_characters_on_every_database(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let body = |characters: usize| format!("<p>{}</p>", "😀".repeat(characters - 7));
    assert_eq!(body(500_000).chars().count(), 500_000);
    let title = "𝔗".repeat(255);
    let excerpt = "🙂".repeat(16_000);

    add(
        &app,
        &eves,
        "posts",
        &[
            ("title", &title),
            ("body", &body(500_000)),
            ("excerpt", &excerpt),
            ("status", "publish"),
        ],
    )
    .await
    .assert_redirect_to("/admin/posts");
    let entry = Entry::query().first().await?.expect("the entry was added");
    assert_eq!(entry.body, body(500_000));
    assert_eq!(
        (entry.title.as_str(), entry.excerpt.as_str()),
        (title.as_str(), excerpt.as_str())
    );
    // The list shows the row without reading the body, and the public read hands it out whole.
    assert_eq!(
        titles(&page(&app, &eves, "/admin/posts").await),
        std::slice::from_ref(&title)
    );
    assert_eq!(
        find_published(Kind::Post, &entry.slug).await?.unwrap().body.len(),
        entry.body.len()
    );

    for (sent, field, said) in [
        (
            vec![("title", "Long"), ("body", &body(500_001)[..]), ("status", "draft")],
            "body",
            "Body can be at most 500000 characters.",
        ),
        (
            vec![("title", &"𝔗".repeat(256)[..]), ("status", "draft")],
            "title",
            "Title can be at most 255 characters.",
        ),
        (
            vec![
                ("title", "Long"),
                ("excerpt", &"🙂".repeat(16_001)[..]),
                ("status", "draft"),
            ],
            "excerpt",
            "Excerpt can be at most 16000 characters.",
        ),
        (
            vec![("title", "Long"), ("slug", &"s".repeat(201)[..]), ("status", "draft")],
            "slug",
            "Slug can be at most 200 characters.",
        ),
        (vec![("title", ""), ("status", "draft")], "title", "Title is required."),
        (vec![("title", "No status")], "status", "Status is required."),
    ] {
        let refused = add(&app, &eves, "posts", &sent).await;
        refused.assert_redirect_to("/admin/posts/new");
        assert_eq!(errors(&app, &refused, "/admin/posts/new").await, json!({ field: said }));
    }
    assert_eq!(Entry::query().count().await?, 1);
    assert_eq!(TABLE, "otw_content_entries");

    Ok(())
}

/// The framework reads a request of up to two megabytes unless the application raises that for
/// its admin. Half a million plain letters fit with room to spare; in a script whose characters
/// take four bytes each, a body that long is turned away by the framework before the admin
/// sees it, and nothing is saved.
#[laravel::test(app = create)]
async fn a_request_is_as_large_as_the_framework_reads(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let plain = format!("<p>{}</p>", "a".repeat(499_993));
    assert_eq!(plain.chars().count(), 500_000);

    add(
        &app,
        &eves,
        "posts",
        &[("title", "Plain letters"), ("body", &plain), ("status", "draft")],
    )
    .await
    .assert_redirect_to("/admin/posts");
    assert_eq!(titled("Plain letters").await?.body.len(), 500_000);
    let wide = format!("<p>{}</p>", "😀".repeat(499_993));
    let turned_away = add(
        &app,
        &eves,
        "posts",
        &[("title", "Four bytes each"), ("body", &wide), ("status", "draft")],
    )
    .await;
    assert_eq!(turned_away.status().as_u16(), 413);
    assert_eq!(Entry::query().count().await?, 1);

    Ok(())
}

/// The body reaches the table clean, at every door that writes it, for an administrator as for
/// anyone; and everything else is stored as the text it is.
#[laravel::test(app = create)]
async fn what_is_written_is_stored_clean_and_as_text(app: Application) -> laravel::Result<()> {
    account_as("Ada", "administrator").await?;
    account_as("Cy", "contributor").await?;
    let hostile = "<p onclick=\"steal()\">Hello <script>steal()</script><img src=x onerror=steal()>\
                   <a href=\"javascript:steal()\">link</a><iframe src=\"https://example.com\"></iframe>\
                   <form action=\"/admin/logout\"><input name=x></form><style>p{position:fixed}</style></p>";
    // A form ends the paragraph it is written in, as a browser would read it: what is left of
    // the paragraph's end is an empty one.
    let clean = "<p>Hello <a rel=\"noopener noreferrer\">link</a></p><p></p>";
    let title = "<script>alert(1)</script> & \"quotes\" 'single'";

    for (name, status) in [("Ada", "publish"), ("Cy", "pending")] {
        let session = enter(&app, name).await;
        add(
            &app,
            &session,
            "posts",
            &[
                ("title", title),
                ("body", hostile),
                ("excerpt", "<b>not html</b>"),
                ("status", status),
            ],
        )
        .await
        .assert_redirect_to("/admin/posts");
        let entry = Entry::query().order_by(Entry::id.desc()).first().await?.unwrap();
        assert_eq!(entry.body, clean, "{name}");
        for gone in [
            "script",
            "onclick",
            "onerror",
            "javascript",
            "iframe",
            "form",
            "input",
            "style",
            "img",
        ] {
            assert!(!entry.body.contains(gone), "{name}: {gone} in {}", entry.body);
        }
        // A title and an excerpt are text: stored as typed, for the page to print as text.
        assert_eq!(
            (entry.title.as_str(), entry.excerpt.as_str()),
            (title, "<b>not html</b>"),
            "{name}"
        );
        assert!(otwdesign_content::Entry::find(entry.id).await?.is_some());
        // Saved again, it is cleaned again.
        save(
            &app,
            &session,
            "posts",
            entry.id,
            &[
                ("title", "Plain"),
                ("body", &format!("{hostile}<p>More</p>")),
                ("status", status),
            ],
        )
        .await
        .assert_redirect();
        assert_eq!(
            stored(entry.id).await?.unwrap().body,
            format!("{clean}<p>More</p>"),
            "{name}"
        );
    }
    let listed = find_published(Kind::Post, "plain").await?.expect("Ada's is public");
    assert!(
        !listed.body.contains("script") && !listed.body.contains("onerror"),
        "{}",
        listed.body
    );

    // Characters no line of text holds are refused by name: a NUL, which PostgreSQL would
    // refuse with an error of its own, and a line break in a title. (At the end of a value the
    // framework trims a NUL away with the spaces, before anything reads it.)
    let adas = enter(&app, "Ada").await;
    for (sent, field) in [
        (vec![("title", "a\u{0}b"), ("status", "draft")], "title"),
        (vec![("title", "a\nb"), ("status", "draft")], "title"),
        (vec![("title", "ok"), ("slug", "a\u{0}b"), ("status", "draft")], "slug"),
        (
            vec![("title", "ok"), ("excerpt", "a\u{0}b"), ("status", "draft")],
            "excerpt",
        ),
        (vec![("title", "ok"), ("status", "dra\u{0}ft")], "status"),
        (
            vec![
                ("title", "ok"),
                ("status", "publish"),
                ("published_at", "2026-12-22T10\u{0}:00"),
            ],
            "published_at",
        ),
    ] {
        let refused = add(&app, &adas, "posts", &sent).await;
        assert_eq!(refused.header("location"), Some("/admin/posts/new"), "{sent:?}");
        let said = errors(&app, &refused, "/admin/posts/new").await;
        assert!(said[field].is_string(), "{field}: {said}");
    }
    assert_eq!(Entry::query().count().await?, 2);

    Ok(())
}

/// An id is a key's own spelling, in an address and among the ticked rows; a view, a sort and
/// a search are what the screen offers. Whatever else is sent finds nothing and changes
/// nothing, on every database.
#[laravel::test(app = create)]
async fn an_id_a_view_and_a_search_are_taken_as_what_they_are(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let entry = plant(
        Kind::Post,
        &eve,
        "Only one",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let id = entry.id;

    for odd in [
        format!("0{id}"),
        format!("+{id}"),
        format!("{id}%20"),
        format!("%20{id}"),
        format!("{id}.0"),
        format!("{id}abc"),
        format!("{id}%00"),
        format!("{id}%20or%201=1"),
        format!("-{id}"),
        "0".to_owned(),
        "99999999999999999999".to_owned(),
        "first".to_owned(),
    ] {
        visit(&app, &eves, &format!("/admin/posts/{odd}/edit"))
            .await
            .assert_not_found();
        app.put(format!("/admin/posts/{odd}/edit"))
            .with_cookies_from(&eves)
            .form(form(&[("title", "Changed"), ("status", "publish")]))
            .await
            .assert_not_found();
    }
    for odd in [
        format!("0{id}"),
        format!("+{id}"),
        format!("{id} or 1=1"),
        format!("{id}.0"),
        "all".to_owned(),
        "-1".to_owned(),
    ] {
        let answered = app
            .post("/admin/posts/bulk")
            .with_cookies_from(&eves)
            .form([("action", "trash".to_owned()), ("ids[]", odd.clone())])
            .await;
        answered.assert_redirect_to("/admin/posts");
        assert_eq!(
            notice(&app, &answered, "/admin/posts").await["kind"],
            "error",
            "{odd:?}"
        );
    }
    let now = stored(id).await?.unwrap();
    assert_eq!((now.title.as_str(), now.status), ("Only one", Status::Draft));
    // The same entry ticked twice is one entry.
    let twice = app
        .post("/admin/posts/bulk")
        .with_cookies_from(&eves)
        .form([
            ("action", "trash".to_owned()),
            ("ids[]", id.to_string()),
            ("ids[]", id.to_string()),
        ])
        .await;
    assert_eq!(
        notice(&app, &twice, "/admin/posts").await["message"],
        "1 post moved to the Trash."
    );

    // The list opens whatever its address carries, and reads only what the screen offers.
    for query in [
        "s=%00",
        "s=%27%20or%201%3D1%20--",
        "s=%25%25%25",
        "view=trash%00",
        "view=%27",
        "orderby=title%3B%20drop%20table%20otw_content_entries&order=asc",
        "orderby=published_at&order=desc%00",
        "filter[month]=2026-12%00",
        "filter[month][]=2026-12",
        "paged=0",
        "paged=-1",
        "paged=99999999999999999999",
    ] {
        visit(&app, &eves, &format!("/admin/posts?{query}")).await.assert_ok();
    }
    assert_eq!(Entry::query().count().await?, 1);

    Ok(())
}

/// An entry under a status this package doesn't know, written by something else, is nobody's
/// to act on: no view shows it, it has no edit screen, and a bulk action that names it is refused.
#[laravel::test(app = create)]
async fn an_entry_in_a_status_nobody_knows_is_left_alone(app: Application) -> laravel::Result<()> {
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let known = plant(Kind::Post, &ada, "Known", Status::Draft, moment("2026-12-01T00:00:00Z")).await?;
    let at = moment("2026-12-01T00:00:00Z");
    let odd = laravel::db::table(TABLE)
        .insert_get_id(
            laravel::db::values! {
                "type": "post", title: "Archived elsewhere", slug: "archived-elsewhere", body: "", excerpt: "",
                status: "archived", author_id: ada.id, menu_order: 0, published_at: at, month: 202_612,
            },
            "id",
        )
        .await?;

    for view in ["", "?view=draft", "?view=publish", "?view=trash", "?s=Archived"] {
        let list = page(&app, &adas, &format!("/admin/posts{view}")).await;
        assert!(!titles(&list).contains(&"Archived elsewhere".to_owned()), "{view}");
    }
    assert_eq!(page(&app, &adas, "/admin/posts").await["shown"]["total"], 1);
    visit(&app, &adas, &format!("/admin/posts/{odd}/edit"))
        .await
        .assert_not_found();
    save(
        &app,
        &adas,
        "posts",
        odd,
        &[("title", "Revived"), ("status", "publish")],
    )
    .await
    .assert_not_found();
    let direct = app
        .put(format!("/admin/direct/posts/{odd}"))
        .with_cookies_from(&adas)
        .form(form(&[("title", "Revived"), ("status", "publish")]))
        .await;
    assert_eq!(direct.text(), "gone");
    for action in ["trash", "restore", "delete"] {
        bulk(&app, &adas, "posts", action, &[known.id, odd])
            .await
            .assert_forbidden();
    }
    assert_eq!(stored(known.id).await?.unwrap().status, Status::Draft);
    let status: Option<String> = laravel::db::table(TABLE)
        .filter(laravel::db::col("id").eq(odd))
        .value("status")
        .await?;
    assert_eq!(status.as_deref(), Some("archived"));

    Ok(())
}

/// A permission the application already has under a capability's name is not taken for this
/// package's: the admin's installer stops and names it.
#[laravel::test(app = create)]
async fn a_permission_the_application_already_has_stops_the_install(_app: Application) -> laravel::Result<()> {
    let registrar = laravel::resolve::<PermissionRegistrar>().await?;
    registrar.find_or_create_permission("publish_posts", "web").await?;

    let refused = otwdesign_admin::install().await.expect_err("the install stops");
    assert!(refused.to_string().contains("publish_posts"), "{refused}");

    Ok(())
}

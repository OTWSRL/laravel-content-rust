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
    assert_eq!(TABLE, "content_entries");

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

/// The body reaches the table as WordPress would store it. Whoever holds the admin's
/// `unfiltered_html` (an administrator, an editor) is trusted with the site's pages and saves the
/// HTML they wrote, scripts included. Everyone else's is filtered by the admin before this
/// package is handed it, at an add and at a save. Everything else of an entry is stored as the
/// text it is.
#[laravel::test(app = create)]
async fn a_body_is_stored_as_its_writer_may_write_it_and_the_rest_as_text(app: Application) -> laravel::Result<()> {
    account_as("Ada", "administrator").await?;
    account_as("Eve", "editor").await?;
    account_as("Art", "author").await?;
    account_as("Cy", "contributor").await?;
    let hostile = "<p onclick=\"steal()\">Hello <script>steal()</script><img src=x onerror=steal()>\
                   <a href=\"javascript:steal()\">link</a><iframe src=\"https://example.com\"></iframe>\
                   <form action=\"/admin/logout\"><input name=x></form><style>p{position:fixed}</style></p>";
    // What the admin's filter makes of it: the filter is the admin's, and its own tests hold what
    // it keeps. Here it has to have been through it.
    let filtered = otwdesign_admin::filter_html(hostile);
    for gone in [
        "<script",
        "onclick",
        "onerror",
        "javascript:",
        "<iframe",
        "<form",
        "<input",
        "<style",
    ] {
        assert!(hostile.contains(gone), "{gone}");
        assert!(!filtered.contains(gone), "{gone} in {filtered}");
    }
    let title = "<script>alert(1)</script> & \"quotes\" 'single'";

    for (name, status, trusted) in [
        ("Ada", "publish", true),
        ("Eve", "publish", true),
        ("Art", "publish", false),
        ("Cy", "pending", false),
    ] {
        let wanted = if trusted { hostile } else { filtered.as_str() };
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
        assert_eq!(entry.body, wanted, "{name}");
        // A title and an excerpt are text: stored as typed, for the page to print as text.
        assert_eq!(
            (entry.title.as_str(), entry.excerpt.as_str()),
            (title, "<b>not html</b>"),
            "{name}"
        );
        assert!(otwdesign_content::Entry::find(entry.id).await?.is_some());
        // Saved again, it is judged again.
        save(
            &app,
            &session,
            "posts",
            entry.id,
            &[
                ("title", &format!("Plain {name}")),
                ("body", &format!("{hostile}<p>More</p>")),
                ("status", status),
            ],
        )
        .await
        .assert_redirect();
        let saved = stored(entry.id).await?.unwrap().body;
        if trusted {
            assert_eq!(saved, format!("{hostile}<p>More</p>"), "{name}");
        } else {
            assert_eq!(
                saved,
                otwdesign_admin::filter_html(&format!("{hostile}<p>More</p>")),
                "{name}"
            );
            assert!(
                !saved.contains("<script") && !saved.contains("onerror"),
                "{name}: {saved}"
            );
        }
    }
    // The site is handed each body as it is stored: the author's filtered, the administrator's
    // as written.
    let listed = find_published(Kind::Post, "plain-art").await?.expect("Art's is public");
    assert!(
        !listed.body.contains("<script") && !listed.body.contains("onerror"),
        "{}",
        listed.body
    );
    let trusted = find_published(Kind::Post, "plain-ada").await?.expect("Ada's is public");
    assert!(trusted.body.contains("<script>steal()</script>"), "{}", trusted.body);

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
    assert_eq!(Entry::query().count().await?, 4);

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
    // A key is read as the admin's forms read every field: white space around it is the form's
    // and not the key's, so ` 7` is entry 7. Another spelling of the number (`07`, `+7`, above)
    // is nobody's key. Whoever is answered either way is asked the same rules of the same entry.
    for (action, spaced, said) in [
        ("restore", format!(" {id}"), "1 post restored from the Trash."),
        ("trash", format!("{id} "), "1 post moved to the Trash."),
    ] {
        let answered = app
            .post("/admin/posts/bulk")
            .with_cookies_from(&eves)
            .form([("action", action.to_owned()), ("ids[]", spaced.clone())])
            .await;
        assert_eq!(
            notice(&app, &answered, "/admin/posts").await["message"],
            said,
            "{spaced:?}"
        );
    }

    // The list opens whatever its address carries, and reads only what the screen offers.
    for query in [
        "s=%00",
        "s=%27%20or%201%3D1%20--",
        "s=%25%25%25",
        "view=trash%00",
        "view=%27",
        "orderby=title%3B%20drop%20table%20content_entries&order=asc",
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

/// A title has to hold something written: a letter, a digit, a punctuation mark or a symbol, as
/// Unicode files characters. One made of spaces, of format characters (the zero-width space and
/// joiners, the soft hyphen, the marks that change the direction of text) or of marks alone is
/// refused at the admin's door and at the resource's own, for an add and for a save. The rule is
/// Unicode's filing: a character it files as a letter or a symbol passes, whatever a font draws.
#[laravel::test(app = create)]
async fn a_title_needs_something_written(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let entry = plant(Kind::Post, &eve, "Seen", Status::Draft, moment("2026-12-01T00:00:00Z")).await?;
    let edit = format!("/admin/posts/{}/edit", entry.id);
    let said = "A title needs at least one letter, digit, punctuation mark or symbol.";

    for nothing in [
        "\u{200B}",
        "\u{200B}\u{200D}\u{FEFF}",
        "\u{AD}",
        "\u{2060}\u{2060}",
        "\u{301}",
    ] {
        let refused = add(&app, &eves, "posts", &[("title", nothing), ("status", "draft")]).await;
        refused.assert_redirect_to("/admin/posts/new");
        assert_eq!(
            errors(&app, &refused, "/admin/posts/new").await["title"],
            said,
            "{nothing:?}"
        );
        let refused = save(
            &app,
            &eves,
            "posts",
            entry.id,
            &[("title", nothing), ("status", "draft")],
        )
        .await;
        refused.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &refused, &edit).await["title"], said, "{nothing:?}");
        // Past the admin, the resource says the same.
        let direct = app
            .post("/admin/direct/posts")
            .with_cookies_from(&eves)
            .form(form(&[("title", nothing), ("status", "draft")]))
            .await;
        assert!(
            direct.text().starts_with("refused") && direct.text().contains(said),
            "{}",
            direct.text()
        );
        let direct = app
            .put(format!("/admin/direct/posts/{}", entry.id))
            .with_cookies_from(&eves)
            .form(form(&[("title", nothing), ("status", "draft")]))
            .await;
        assert!(
            direct.text().starts_with("refused") && direct.text().contains(said),
            "{}",
            direct.text()
        );
    }
    assert_eq!(Entry::query().count().await?, 1);
    assert_eq!(stored(entry.id).await?.unwrap().title, "Seen");
    // A title of signs alone, or with such a character beside a letter, is a title. So is one of
    // a character that Unicode files as a letter or a symbol and that draws as nothing: the rule
    // promises nothing about what shows.
    for title in ["!!!", "🎉", "a\u{200B}", "\u{3164}", "\u{1D159}"] {
        add(&app, &eves, "posts", &[("title", title), ("status", "draft")])
            .await
            .assert_redirect_to("/admin/posts");
    }
    assert_eq!(Entry::query().count().await?, 6);

    Ok(())
}

/// A body and an excerpt that are already stored and longer than their fields take, as an
/// import leaves them: the form opens with all of each, and a save that sends them back as they
/// are stored keeps them to the character, for an author whose own HTML is filtered too. A
/// changed one is typed text: held to its field's limit, with the limit said.
#[laravel::test(app = roomy)]
async fn a_stored_text_longer_than_its_field_takes_opens_and_is_saved_as_it_is(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let ann = account_as("Ann", "author").await?;
    let anns = enter(&app, "Ann").await;
    let entry = plant(
        Kind::Post,
        &ann,
        "Imported",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let body = format!("<p onclick=\"x()\">{}</p>", "a".repeat(500_100));
    let excerpt = "e".repeat(16_100);
    laravel::db::table(TABLE)
        .filter(laravel::db::col("id").eq(entry.id))
        .update(laravel::db::values! { body: body.as_str(), excerpt: excerpt.as_str() })
        .await?;
    let edit = format!("/admin/posts/{}/edit", entry.id);

    let shown = page(&app, &anns, &edit).await;
    assert_eq!(shown["values"]["body"], body.as_str());
    assert_eq!(shown["values"]["excerpt"], excerpt.as_str());

    let kept = [
        ("title", "Imported, renamed"),
        ("body", body.as_str()),
        ("excerpt", excerpt.as_str()),
        ("status", "draft"),
    ];
    save(&app, &anns, "posts", entry.id, &kept)
        .await
        .assert_redirect_to(&edit);
    let now = stored(entry.id).await?.unwrap();
    assert_eq!(now.title, "Imported, renamed");
    assert_eq!(now.body, body);
    assert_eq!(now.excerpt, excerpt);

    let longer_body = format!("{body}<p>more</p>");
    let longer_excerpt = format!("{excerpt} and more");
    let changed = [
        ("title", "Imported, again"),
        ("body", longer_body.as_str()),
        ("excerpt", longer_excerpt.as_str()),
        ("status", "draft"),
    ];
    let refused = save(&app, &anns, "posts", entry.id, &changed).await;
    refused.assert_redirect_to(&edit);
    assert_eq!(
        errors(&app, &refused, &edit).await,
        // The words name the rule that refused each: the entry holds more than the field takes.
        json!({
            "body": "Body is already longer than the 500000 characters this field takes. It can be saved shorter \
                     than it is now, in characters and in bytes, and not longer: a letter with an accent or an emoji \
                     takes more bytes than a plain letter.",
            "excerpt": "Excerpt is already longer than the 16000 characters this field takes. It can be saved \
                        shorter than it is now, in characters and in bytes, and not longer: a letter with an accent \
                        or an emoji takes more bytes than a plain letter.",
        })
    );
    let now = stored(entry.id).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.len()), ("Imported, renamed", body.len()));

    Ok(())
}

/// One row written by something else, straight into the table.
async fn odd_row(
    author: &Account,
    title: &str,
    kind: &str,
    status: &str,
    remembered: Option<&str>,
) -> laravel::Result<i64> {
    let at = moment("2026-12-01T00:00:00Z");
    let slug = title.to_lowercase().replace(' ', "-");

    laravel::db::table(TABLE)
        .insert_get_id(
            laravel::db::values! {
                "type": kind, title: title, slug: slug.as_str(), public_slug: slug.as_str(), body: "<p>Odd</p>",
                excerpt: "", status: status, trashed_status: remembered, author_id: author.id, menu_order: 0,
                published_at: at, month: 202_612, created_at: at, updated_at: at,
            },
            "id",
        )
        .await
}

async fn as_stored(id: i64) -> laravel::Result<(Option<String>, Option<String>)> {
    let table = || laravel::db::table(TABLE).filter(laravel::db::col("id").eq(id));

    Ok((table().value("status").await?, table().value("trashed_status").await?))
}

/// A row under a status, or with a remembered status, that this version doesn't know: written
/// by something else, or by a later version. It is never an error. It is not public, and the
/// admin reads it as a draft that only someone who may edit other people's entries is shown,
/// its own author included among those who aren't.
#[laravel::test(app = create)]
async fn a_row_this_version_does_not_know_is_a_draft_for_whoever_edits_other_peoples(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let people = people().await?;
    let art = &people.author;
    let known = plant(Kind::Post, art, "Known", Status::Draft, moment("2026-12-01T00:00:00Z")).await?;
    let odd = [
        odd_row(art, "Archived elsewhere", "post", "archived", None).await?,
        odd_row(art, "Capital status", "post", "Publish", None).await?,
        odd_row(art, "Published and odd", "post", "publish", Some("weird")).await?,
        odd_row(art, "Binned and odd", "post", "trash", Some("Publish")).await?,
        odd_row(art, "No status", "post", "", None).await?,
    ];
    let titles_of_odd = [
        "Archived elsewhere",
        "Binned and odd",
        "Capital status",
        "No status",
        "Published and odd",
    ];

    // Not public, by either reading, and reading them is no error.
    assert!(otwdesign_content::published(Kind::Post).get().await?.is_empty());
    assert_eq!(otwdesign_content::published(Kind::Post).count().await?, 0);
    for slug in [
        "archived-elsewhere",
        "capital-status",
        "published-and-odd",
        "binned-and-odd",
    ] {
        assert!(
            otwdesign_content::find_published(Kind::Post, slug).await?.is_none(),
            "{slug}"
        );
    }
    // The model reads such a row, and says it doesn't know the status.
    let read = stored(odd[0]).await?.expect("the row is read");
    assert_eq!((read.status, read.is_public()), (Status::Unknown, false));
    let read = stored(odd[2]).await?.expect("the row is read");
    assert_eq!(
        (read.status, read.trashed_status, read.is_public()),
        (Status::Publish, Some(Status::Unknown), false)
    );

    // The author, and a contributor, are not shown them, at any door: each answers as an entry
    // that isn't there answers.
    for name in ["Art", "Cy"] {
        let session = enter(&app, name).await;
        for view in [
            "",
            "?view=draft",
            "?view=publish",
            "?view=trash",
            "?s=odd",
            "?s=Archived",
        ] {
            let list = page(&app, &session, &format!("/admin/posts{view}")).await;
            for title in titles_of_odd {
                assert!(!titles(&list).contains(&title.to_owned()), "{name} {view} {title}");
            }
        }
        let list = page(&app, &session, "/admin/posts").await;
        let own = u64::from(name == "Art");
        assert_eq!(list["shown"]["total"], own, "{name}");
        assert_eq!(counts(&list)["draft"], own, "{name}");
        assert_eq!(counts(&list)["publish"], 0, "{name}");
        for id in odd.iter().copied().chain([999_999]) {
            visit(&app, &session, &format!("/admin/posts/{id}/edit"))
                .await
                .assert_not_found();
            save(
                &app,
                &session,
                "posts",
                id,
                &[("title", "Revived"), ("status", "draft")],
            )
            .await
            .assert_not_found();
            let direct = app
                .put(format!("/admin/direct/posts/{id}"))
                .with_cookies_from(&session)
                .form(form(&[("title", "Revived"), ("status", "draft")]))
                .await;
            assert_eq!(direct.text(), "gone", "{name} {id}");
            for action in ["trash", "restore", "delete"] {
                let answered = bulk(&app, &session, "posts", action, &[id]).await;
                answered.assert_redirect_to("/admin/posts");
                let said = notice(&app, &answered, "/admin/posts").await;
                assert!(
                    said["message"]
                        .as_str()
                        .is_some_and(|said| said.starts_with("No posts were")),
                    "{name} {action} {id}: {said}"
                );
            }
        }
    }
    for (id, (status, remembered)) in odd.iter().zip([
        ("archived", None),
        ("Publish", None),
        ("publish", Some("weird")),
        ("trash", Some("Publish")),
        ("", None),
    ]) {
        assert_eq!(
            as_stored(*id).await?,
            (Some(status.to_owned()), remembered.map(str::to_owned)),
            "untouched"
        );
    }

    // An editor is shown them as drafts: in "All" and among the drafts, counted, open.
    let eves = enter(&app, "Eve").await;
    for view in ["", "?view=draft"] {
        let list = page(&app, &eves, &format!("/admin/posts{view}")).await;
        let mut shown = titles(&list);
        shown.sort();
        let mut expected: Vec<&str> = titles_of_odd.to_vec();
        expected.push("Known");
        expected.sort_unstable();
        assert_eq!(shown, expected, "{view}");
        assert_eq!(list["shown"]["total"], 6, "{view}");
        assert_eq!(counts(&list)["draft"], 6);
        assert!(locked(&list).is_empty(), "{view}");
        for row in list["rows"].as_array().unwrap() {
            let date = row["cells"]["date"].as_str().unwrap();
            assert!(date.starts_with("Draft. Last Modified"), "{date}");
        }
    }
    for view in ["?view=publish", "?view=future", "?view=pending", "?view=trash"] {
        let list = page(&app, &eves, &format!("/admin/posts{view}")).await;
        assert!(titles(&list).is_empty(), "{view}");
    }
    assert_eq!(counts(&page(&app, &eves, "/admin/posts").await)["publish"], 0);
    assert_eq!(counts(&page(&app, &eves, "/admin/posts").await)["trash"], 0);
    // Its edit screen shows a draft, and saving it makes it a row this version knows.
    let edit = format!("/admin/posts/{}/edit", odd[2]);
    let opened = page(&app, &eves, &edit).await;
    assert_eq!(opened["values"]["status"], "draft");
    assert_eq!(opened["values"]["title"], "Published and odd");
    save(
        &app,
        &eves,
        "posts",
        odd[2],
        &[
            ("title", "Published and mended"),
            ("slug", "published-and-odd"),
            ("status", "publish"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(as_stored(odd[2]).await?, (Some("publish".to_owned()), None));
    assert!(
        otwdesign_content::find_published(Kind::Post, "published-and-odd")
            .await?
            .is_some()
    );
    // A bulk action takes it as the draft it is read as, the one from another's Trash included.
    let answered = bulk(&app, &eves, "posts", "trash", &[odd[0], odd[3], known.id]).await;
    assert_eq!(
        notice(&app, &answered, "/admin/posts").await["message"],
        "3 posts moved to the Trash."
    );
    for id in [odd[0], odd[3]] {
        assert_eq!(
            as_stored(id).await?,
            (Some("trash".to_owned()), Some("draft".to_owned()))
        );
    }

    Ok(())
}

/// A row of a type this version doesn't know is in neither screen and in nothing that is handed
/// out, and no door answers it with an error.
#[laravel::test(app = create)]
async fn a_row_of_another_type_is_in_neither_screen(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let other = [
        odd_row(&eve, "An attachment", "attachment", "publish", None).await?,
        odd_row(&eve, "A capital Post", "Post", "publish", None).await?,
        odd_row(&eve, "A capital Page", "PAGE", "draft", None).await?,
    ];

    for screen in ["posts", "pages"] {
        for view in ["", "?view=draft", "?view=publish", "?s=capital"] {
            let list = page(&app, &eves, &format!("/admin/{screen}{view}")).await;
            assert!(titles(&list).is_empty(), "{screen}{view}");
            assert_eq!(list["shown"]["total"], 0, "{screen}{view}");
        }
        visit(&app, &eves, &format!("/admin/{screen}/new")).await.assert_ok();
        for id in other {
            visit(&app, &eves, &format!("/admin/{screen}/{id}/edit"))
                .await
                .assert_not_found();
            save(&app, &eves, screen, id, &[("title", "Taken"), ("status", "draft")])
                .await
                .assert_not_found();
            for action in ["trash", "restore", "delete"] {
                bulk(&app, &eves, screen, action, &[id])
                    .await
                    .assert_redirect_to(format!("/admin/{screen}"));
            }
            // No page takes it for a parent.
            let direct = app
                .post("/admin/direct/pages")
                .with_cookies_from(&eves)
                .form(form(&[
                    ("title", "Under it"),
                    ("status", "draft"),
                    ("parent", &id.to_string()),
                ]))
                .await;
            assert!(direct.text().starts_with("refused"), "{}", direct.text());
        }
    }
    for kind in [Kind::Post, Kind::Page] {
        assert!(otwdesign_content::published(kind).get().await?.is_empty());
        assert_eq!(otwdesign_content::published(kind).count().await?, 0);
    }
    assert_eq!(Entry::query().filter(Entry::title.eq("Under it")).count().await?, 0);
    let left: Vec<String> = laravel::db::table(TABLE).order_by("id").pluck("type").await?;
    assert_eq!(left, ["attachment", "Post", "PAGE"]);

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

/// What a review showed: the limit this package's README says to raise for long bodies was
/// raised for every route of the admin, the sign-in page included, and a stranger's 7 MB
/// "password" was read whole. The admin now keeps its small forms small and takes a long change
/// only from someone signed in; the raised limit is for the forms that carry a body. This holds
/// the README's sentences on a host set up as it says.
#[laravel::test(app = roomy)]
async fn a_raised_limit_is_for_the_forms_that_carry_a_body(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let long = "p".repeat(7_000_000);

    // A stranger: at the sign-in page, and at the forms the limit was raised for.
    let stranger = app
        .post("/admin/login")
        .form([("email", "eve@example.test"), ("password", long.as_str())])
        .await;
    stranger.assert_status(413);
    for path in ["/admin/posts", "/admin/pages", "/admin/posts/bulk"] {
        app.post(path)
            .form(form(&[("title", "From nobody"), ("status", "draft"), ("body", &long)]))
            .await
            .assert_status(413);
    }
    // Someone signed in: the small forms stay small for them too.
    app.post("/admin/logout")
        .with_cookies_from(&eves)
        .form([("padding", long.as_str())])
        .await
        .assert_status(413);
    // And the form the limit was raised for takes a body of the full length in a script whose
    // characters take three bytes each, which is more than four megabytes as a form sends it.
    let body = format!("<p>{}</p>", "あ".repeat(499_990));
    let added = add(
        &app,
        &eves,
        "posts",
        &[("title", "A long one"), ("status", "draft"), ("body", &body)],
    )
    .await;
    added.assert_redirect_to("/admin/posts");
    let kept = titled("A long one").await?;
    assert_eq!(
        (kept.author_id, kept.body.chars().count()),
        (eve.id, body.chars().count())
    );
    assert_eq!(Entry::query().filter(Entry::title.eq("From nobody")).count().await?, 0);

    Ok(())
}

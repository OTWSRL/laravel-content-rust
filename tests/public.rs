//! What the application's own pages are handed: published entries whose date has come, and
//! nothing else.

mod common;

use common::*;
use laravel::db::{self, values};
use laravel::model::update;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status, TABLE, find_published, published};

const NOW: &str = "2026-12-22T10:00:00Z";

async fn shown(kind: Kind) -> laravel::Result<Vec<String>> {
    Ok(published(kind)
        .get()
        .await?
        .into_iter()
        .map(|entry| entry.title)
        .collect())
}

/// A draft, an entry waiting for review, one in the Trash and one scheduled for later never
/// come out, by the list or by their slug; and a page is no post.
#[laravel::test(app = create)]
async fn only_what_is_published_and_due_comes_out(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let past = moment("2026-12-20T08:00:00Z");
    plant(
        Kind::Post,
        &eve,
        "Older",
        Status::Publish,
        moment("2026-11-02T08:00:00Z"),
    )
    .await?;
    plant(Kind::Post, &eve, "Newer", Status::Publish, past).await?;
    plant(Kind::Post, &eve, "This instant", Status::Publish, moment(NOW)).await?;
    plant(
        Kind::Post,
        &eve,
        "In a second",
        Status::Publish,
        moment("2026-12-22T10:00:01Z"),
    )
    .await?;
    plant(Kind::Post, &eve, "A draft", Status::Draft, past).await?;
    plant(Kind::Post, &eve, "A pending", Status::Pending, past).await?;
    let mut trashed = plant(Kind::Post, &eve, "A trashed", Status::Publish, past).await?;
    update!(trashed {
        status: Status::Trash,
        trashed_status: Status::Publish
    })
    .await?;
    plant(Kind::Page, &eve, "A page", Status::Publish, past).await?;
    plant(Kind::Page, &eve, "A page draft", Status::Draft, past).await?;

    // Newest first.
    assert_eq!(shown(Kind::Post).await?, ["This instant", "Newer", "Older"]);
    assert_eq!(published(Kind::Post).offset(1).limit(1).get().await?[0].title, "Newer");
    assert_eq!(shown(Kind::Page).await?, ["A page"]);
    // The application narrows the query; it is handed nothing more by doing so.
    assert_eq!(published(Kind::Post).limit(2).get().await?.len(), 2);
    assert_eq!(published(Kind::Post).count().await?, 3);

    for (kind, slug, found) in [
        (Kind::Post, "older", true),
        (Kind::Post, "this-instant", true),
        (Kind::Post, "in-a-second", false),
        (Kind::Post, "a-draft", false),
        (Kind::Post, "a-pending", false),
        (Kind::Post, "a-trashed", false),
        (Kind::Post, "a-page", false),
        (Kind::Page, "a-page", true),
        (Kind::Page, "a-page-draft", false),
        (Kind::Page, "older", false),
        (Kind::Post, "nothing-here", false),
    ] {
        let entry = find_published(kind, slug).await?;
        assert_eq!(entry.is_some(), found, "{kind:?} {slug}");
        if let Some(entry) = entry {
            assert_eq!((entry.kind, entry.slug.as_str()), (kind, slug));
            assert!(entry.is_public());
        }
    }
    // A slug is asked for as it is stored. Capitals, an accent, a space or a pattern find
    // nothing, whatever the database would make of them.
    for other in [
        "Older", "OLDER", "older ", " older", "ölder", "old%", "old_r", "%", "", "older\0", "older/", "../older",
    ] {
        assert!(find_published(Kind::Post, other).await?.is_none(), "{other:?}");
    }
    // The body comes out as it is stored.
    let older = find_published(Kind::Post, "older").await?.unwrap();
    assert_eq!(older.body, "<p>Older</p>");

    // A second later, the entry published for then is out.
    app.travel_to(moment("2026-12-22T10:00:01Z"));
    assert_eq!(
        shown(Kind::Post).await?,
        ["In a second", "This instant", "Newer", "Older"]
    );
    assert!(find_published(Kind::Post, "in-a-second").await?.is_some());
    // And a second before, the one published at the instant is not yet.
    app.travel_to(moment("2026-12-22T09:59:59Z"));
    assert_eq!(shown(Kind::Post).await?, ["Newer", "Older"]);
    assert!(find_published(Kind::Post, "this-instant").await?.is_none());
    // The database's own count goes by the clock too, and by the status and the kind.
    assert_eq!(published(Kind::Post).count().await?, 2);
    assert_eq!(published(Kind::Page).count().await?, 1);

    Ok(())
}

/// A row that something else wrote, under a status or a kind of its own, is public on no
/// database: `Publish` is not `publish`, whatever MySQL makes of capitals.
#[laravel::test(app = create)]
async fn a_row_under_another_spelling_of_published_is_not_public(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    plant(
        Kind::Post,
        &eve,
        "Real",
        Status::Publish,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let at = moment("2026-12-01T00:00:00Z");
    for (number, (kind, status)) in [
        ("post", "Publish"),
        ("post", "PUBLISH"),
        ("post", "publish "),
        ("post", "published"),
        ("post", "private"),
        ("post", "future"),
        ("post", "auto-draft"),
        ("post", ""),
        ("Post", "publish"),
        ("post ", "publish"),
        ("attachment", "publish"),
    ]
    .into_iter()
    .enumerate()
    {
        db::table(TABLE)
            .insert(values! {
                "type": kind,
                title: format!("Odd {number}"),
                slug: format!("odd-{number}"),
                body: "<p>Odd</p>",
                excerpt: "",
                status: status,
                author_id: eve.id,
                menu_order: 0,
                published_at: at,
                month: 202_612,
                created_at: at,
                updated_at: at,
            })
            .await?;
    }

    assert_eq!(shown(Kind::Post).await?, ["Real"]);
    assert!(shown(Kind::Page).await?.is_empty());
    for number in 0..11 {
        for kind in [Kind::Post, Kind::Page] {
            assert!(
                find_published(kind, &format!("odd-{number}")).await?.is_none(),
                "odd-{number} as {kind:?}"
            );
        }
    }
    // The admin's list counts them nowhere and shows none as published.
    let eves = enter(&app, "Eve").await;
    let list = page(&app, &eves, "/admin/posts?view=publish").await;
    assert_eq!(titles(&list), ["Real"]);
    assert_eq!(counts(&list)["publish"], 1);

    Ok(())
}

/// What the reviewer showed on SQLite: a row dated an hour ahead in another spelling of the date
/// was public at once, because SQLite compares dates as text. Whatever wrote the row and however
/// its date is spelled, nothing comes out before its time, on any database.
#[laravel::test(app = create)]
async fn nothing_comes_out_before_its_date_however_the_date_is_spelled(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let people = people().await?;
    let eve = &people.editor;
    let past = moment("2026-12-01T00:00:00Z");
    let ahead = moment("2026-12-22T11:00:00Z");
    plant(Kind::Post, eve, "Due", Status::Publish, past).await?;
    // Rows planted as due, then dated an hour ahead by a statement of something else's.
    let mut later = Vec::new();
    for number in 0..6 {
        later.push(
            plant(Kind::Post, eve, &format!("Later {number}"), Status::Publish, past)
                .await?
                .id,
        );
    }
    let dated = |id: i64| db::table(TABLE).filter(db::col("id").eq(id));
    match driver().as_str() {
        "sqlite" => {
            // SQLite keeps what it is given: text in any spelling, a number of seconds, a day number.
            for (id, spelling) in later.iter().zip([
                "2026-12-22 11:00:00",
                "2026-12-22 11:00:00.000",
                "2026-12-22T09:00:00-02:00",
                "2026-12-22T11:00:00Z",
            ]) {
                dated(*id).update(values! { published_at: spelling }).await?;
            }
            dated(later[4])
                .update(values! { published_at: ahead.as_second() })
                .await?;
            // The same moment as a Julian day number, which SQLite's own date functions write.
            let day = 2_461_397.0 + 11.0 / 24.0 - 0.5;
            dated(later[5]).update(values! { published_at: day }).await?;
        }
        "postgres" => {
            db::query!(
                "UPDATE otw_content_entries SET published_at = '2026-12-22 12:00:00+01' WHERE title LIKE 'Later %'"
            )
            .update()
            .await?;
        }
        _ => {
            db::query!("UPDATE otw_content_entries SET published_at = '20261222110000' WHERE title LIKE 'Later %'")
                .update()
                .await?;
        }
    }

    assert_eq!(shown(Kind::Post).await?, ["Due"]);
    for number in 0..6 {
        let slug = format!("later-{number}");
        assert!(find_published(Kind::Post, &slug).await?.is_none(), "{slug}");
    }
    for id in &later {
        let entry = stored(*id).await?.unwrap();
        // To the second: a day number is a fraction, and comes back a few microseconds out.
        assert_eq!(
            entry.published_at.as_second(),
            ahead.as_second(),
            "read as the moment it names"
        );
        assert!(!entry.is_public() && entry.is_scheduled());
    }
    // In the admin they are scheduled, and someone who isn't shown other people's entries
    // isn't shown these before their time, in any view.
    let eves = enter(&app, "Eve").await;
    let list = page(&app, &eves, "/admin/posts?s=Later").await;
    for row in list["rows"].as_array().unwrap() {
        let date = row["cells"]["date"].as_str().unwrap();
        assert!(date.starts_with("Scheduled 2026/12/22 at 11:00 am"), "{date}");
    }
    let cys = enter(&app, "Cy").await;
    for view in ["", "?view=publish", "?view=future", "?s=Later"] {
        let list = page(&app, &cys, &format!("/admin/posts{view}")).await;
        assert!(
            titles(&list).iter().all(|title| title == "Due"),
            "{view}: {:?}",
            titles(&list)
        );
    }
    for id in &later {
        visit(&app, &cys, &format!("/admin/posts/{id}/edit"))
            .await
            .assert_not_found();
    }

    // Their time come, they are out.
    app.travel_to(moment("2026-12-22T11:00:01Z"));
    assert_eq!(shown(Kind::Post).await?.len(), 7);
    assert!(find_published(Kind::Post, "later-0").await?.is_some());

    Ok(())
}

/// What the reviewer showed: one published row with a remembered status of something else's
/// making answered every visitor with an error. It is not public, and nothing fails.
#[laravel::test(app = create)]
async fn a_published_row_with_a_remembered_status_nobody_knows_is_not_public(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let at = moment("2026-12-01T00:00:00Z");
    plant(Kind::Post, &eve, "Real", Status::Publish, at).await?;
    for (number, remembered) in ["weird", "Publish", "publish ", ""].into_iter().enumerate() {
        db::table(TABLE)
            .insert(values! {
                "type": "post",
                title: format!("Odd {number}"),
                slug: format!("odd-{number}"),
                public_slug: format!("odd-{number}"),
                body: "<p>Odd</p>",
                excerpt: "",
                status: "publish",
                trashed_status: remembered,
                author_id: eve.id,
                menu_order: 0,
                published_at: at,
                month: 202_612,
                created_at: at,
                updated_at: at,
            })
            .await?;
    }

    assert_eq!(shown(Kind::Post).await?, ["Real"]);
    assert_eq!(published(Kind::Post).count().await?, 1);
    for number in 0..4 {
        assert!(find_published(Kind::Post, &format!("odd-{number}")).await?.is_none());
    }
    // A remembered status this version knows changes nothing about a published row.
    db::table(TABLE)
        .filter(db::col("slug").eq("real"))
        .update(values! { trashed_status: "draft" })
        .await?;
    assert_eq!(shown(Kind::Post).await?, ["Real"]);

    Ok(())
}

/// MySQL and MariaDB read `Pub-Capital` and `pub-accént` as `pub-capital` and `pub-accent`. A
/// slug finds the entry that has exactly that slug, on every database.
#[laravel::test(app = create)]
async fn an_entry_is_found_by_its_slugs_exact_spelling(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let at = moment("2026-12-01T00:00:00Z");
    for (title, stored_as) in [
        ("Capital", "Pub-Capital"),
        ("Accent", "pub-accént"),
        ("Trailing", "pub-trailing "),
        ("Plain", "pub-plain"),
    ] {
        let entry = plant(Kind::Post, &eve, title, Status::Publish, at).await?;
        db::table(TABLE)
            .filter(db::col("id").eq(entry.id))
            .update(values! { slug: stored_as, public_slug: stored_as })
            .await?;
    }

    for asked in ["pub-capital", "pub-accent", "pub-trailing", "PUB-PLAIN", "pub-plain "] {
        assert!(find_published(Kind::Post, asked).await?.is_none(), "{asked:?}");
    }
    let found = find_published(Kind::Post, "pub-plain")
        .await?
        .expect("its own spelling finds it");
    assert_eq!(found.title, "Plain");
    // The slug asked for is the public one. A row whose two slugs differ, which only something
    // else could have written, is found by that and not by the other.
    let entry = plant(Kind::Post, &eve, "Two slugs", Status::Publish, at).await?;
    db::table(TABLE)
        .filter(db::col("id").eq(entry.id))
        .update(values! { slug: "asked-for", public_slug: "given" })
        .await?;
    assert!(find_published(Kind::Post, "asked-for").await?.is_none());
    assert!(find_published(Kind::Post, "given").await?.is_some());
    // An entry that has no public slug is found under no slug, its own included.
    db::table(TABLE)
        .filter(db::col("slug").eq("pub-plain"))
        .update(values! { public_slug: None::<String> })
        .await?;
    assert!(find_published(Kind::Post, "pub-plain").await?.is_none());
    assert_eq!(shown(Kind::Post).await?.len(), 4);
    assert_eq!(published(Kind::Post).count().await?, 4);
    assert!(!titled("Plain").await?.is_public(), "the model says the same");

    Ok(())
}

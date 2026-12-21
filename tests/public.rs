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

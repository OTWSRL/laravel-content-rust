//! Draft, Pending Review, Published, Scheduled and Trash: who may set which, what the date
//! does, and what the Trash remembers.

mod common;

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::json;

const NOW: &str = "2026-12-22T10:00:00Z";

fn field<'a>(props: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
    props["fields"]
        .as_array()
        .expect("a form has fields")
        .iter()
        .find(|field| field["key"] == key)
        .unwrap_or_else(|| panic!("no field named {key}"))
}

/// A contributor writes and hands in. Their form offers Draft and Pending Review; Published,
/// sent by hand, is refused by the admin's reading of the form and by the resource itself.
#[laravel::test(app = create)]
async fn a_contributor_submits_for_review_and_never_publishes(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Cy", "contributor").await?;
    account_as("Art", "author").await?;
    let (cys, arts) = (enter(&app, "Cy").await, enter(&app, "Art").await);
    let offered = json!([["draft", "Draft"], ["pending", "Pending Review"]]);

    let new = page(&app, &cys, "/admin/posts/new").await;
    assert_eq!(field(&new, "status")["options"], offered);
    assert_eq!(field(&new, "published_at")["disabled"], true);
    // An author's form offers Published too, and lets them choose the date.
    let authors = page(&app, &arts, "/admin/posts/new").await;
    assert_eq!(
        field(&authors, "status")["options"],
        json!([
            ["draft", "Draft"],
            ["pending", "Pending Review"],
            ["publish", "Published"]
        ])
    );
    assert_eq!(field(&authors, "published_at")["disabled"], false);

    // Published, sent by hand to the add screen: the form goes back with what is wrong.
    let refused = add(&app, &cys, "posts", &[("title", "Sneaky"), ("status", "publish")]).await;
    refused.assert_redirect_to("/admin/posts/new");
    assert_eq!(
        errors(&app, &refused, "/admin/posts/new").await,
        json!({ "status": "Choose one of the options for Status." })
    );
    // And sent straight to the resource, past the form: refused there too.
    for status in ["publish", "trash", "future", "Publish", ""] {
        app.post("/admin/direct/posts")
            .with_cookies_from(&cys)
            .form(form(&[("title", "Sneaky"), ("status", status)]))
            .await
            .assert_forbidden();
    }
    assert_eq!(Entry::query().count().await?, 0);

    // A draft, then handed in.
    add(&app, &cys, "posts", &[("title", "My piece"), ("status", "draft")])
        .await
        .assert_added("posts");
    let piece = titled("My piece").await?;
    let edit = format!("/admin/posts/{}/edit", piece.id);
    assert_eq!(field(&page(&app, &cys, &edit).await, "status")["options"], offered);
    save(
        &app,
        &cys,
        "posts",
        piece.id,
        &[("title", "My piece"), ("status", "pending")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(stored(piece.id).await?.unwrap().status, Status::Pending);

    // Publishing their own piece, by hand, at both doors.
    let refused = save(
        &app,
        &cys,
        "posts",
        piece.id,
        &[("title", "My piece"), ("status", "publish")],
    )
    .await;
    refused.assert_redirect_to(&edit);
    assert_eq!(
        errors(&app, &refused, &edit).await,
        json!({ "status": "Choose one of the options for Status." })
    );
    for status in ["publish", "trash", "nope"] {
        app.put(format!("/admin/direct/posts/{}", piece.id))
            .with_cookies_from(&cys)
            .form(form(&[("title", "Mine, live"), ("status", status)]))
            .await
            .assert_forbidden();
    }
    let now = stored(piece.id).await?.unwrap();
    assert_eq!((now.status, now.title.as_str()), (Status::Pending, "My piece"));
    assert!(!now.is_public());

    // A date sent by hand schedules nothing and back-dates nothing: it isn't theirs to choose.
    for typed in ["2020-01-01T00:00", "2031-01-01T00:00"] {
        let direct = app
            .put(format!("/admin/direct/posts/{}", piece.id))
            .with_cookies_from(&cys)
            .form(form(&[
                ("title", "My piece"),
                ("status", "pending"),
                ("published_at", typed),
            ]))
            .await;
        assert_eq!(direct.text(), "saved");
        assert_eq!(stored(piece.id).await?.unwrap().published_at, moment(NOW), "{typed}");
    }

    // An editor publishes it. From then on it is shut to the contributor who wrote it.
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    save(
        &app,
        &eves,
        "posts",
        piece.id,
        &[("title", "My piece"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(&edit);
    assert!(stored(piece.id).await?.unwrap().is_public());
    visit(&app, &cys, &edit).await.assert_forbidden();
    save(
        &app,
        &cys,
        "posts",
        piece.id,
        &[("title", "Changed live"), ("status", "draft")],
    )
    .await
    .assert_forbidden();
    bulk(&app, &cys, "posts", "trash", &[piece.id]).await.assert_forbidden();
    let now = stored(piece.id).await?.unwrap();
    assert_eq!((now.status, now.title.as_str()), (Status::Publish, "My piece"));

    Ok(())
}

/// An entry published for a later time is scheduled: it is not public until that time, and
/// then it is, with nothing run in between.
#[laravel::test(app = create)]
async fn an_entry_published_for_later_is_scheduled_until_its_time(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Art", "author").await?;
    let arts = enter(&app, "Art").await;

    add(&app, &arts, "posts", &[("title", "Out now"), ("status", "publish")])
        .await
        .assert_added("posts");
    add(
        &app,
        &arts,
        "posts",
        &[
            ("title", "Out later"),
            ("status", "publish"),
            ("published_at", "2026-12-22T10:30"),
        ],
    )
    .await
    .assert_added("posts");
    let (out_now, later) = (titled("Out now").await?, titled("Out later").await?);
    assert_eq!(out_now.published_at, moment(NOW));
    assert_eq!(later.published_at, moment("2026-12-22T10:30:00Z"));
    assert_eq!(
        (later.status, later.is_public(), later.is_scheduled()),
        (Status::Publish, false, true)
    );
    assert!(out_now.is_public() && !out_now.is_scheduled());

    // What the form says of the day goes by whether it is still to come.
    for (entry, says) in [
        (&out_now, "Left as it is, the post is published when you publish it."),
        (&later, "Once it is scheduled, the post is published then, by itself."),
    ] {
        let form = page(&app, &arts, &format!("/admin/posts/{}/edit", entry.id)).await;
        let help = field(&form, "published_at")["help"].as_str().unwrap();
        assert!(help.contains(says), "{}: {help}", entry.title);
    }

    let list = page(&app, &arts, "/admin/posts").await;
    assert_eq!(list["rows"][0]["cells"]["date"], "Scheduled 2026/12/22 at 10:30 am");
    assert_eq!(list["rows"][1]["cells"]["date"], "Published 2026/12/22 at 10:00 am");
    assert_eq!((counts(&list)["publish"], counts(&list)["future"]), (1, 1));
    assert_eq!(
        titles(&page(&app, &arts, "/admin/posts?view=future").await),
        ["Out later"]
    );
    assert_eq!(
        titles(&page(&app, &arts, "/admin/posts?view=publish").await),
        ["Out now"]
    );

    // One second before its time it is still scheduled; at its time, and after, it is public.
    for (at, public) in [
        ("2026-12-22T10:29:59Z", false),
        ("2026-12-22T10:30:00Z", true),
        ("2026-12-22T10:30:01Z", true),
    ] {
        app.travel_to(moment(at));
        let later = stored(later.id).await?.unwrap();
        assert_eq!(later.is_public(), public, "{at}");
        let names: Vec<String> = otwdesign_content::published(Kind::Post)
            .get()
            .await?
            .into_iter()
            .map(|entry| entry.title)
            .collect();
        let found = otwdesign_content::find_published(Kind::Post, "out-later").await?;
        if public {
            assert_eq!(names, ["Out later", "Out now"], "{at}");
            assert_eq!(found.map(|entry| entry.id), Some(later.id), "{at}");
        } else {
            assert_eq!(names, ["Out now"], "{at}");
            assert!(found.is_none(), "{at}");
        }
    }
    let arts = enter(&app, "Art").await;
    let list = page(&app, &arts, "/admin/posts").await;
    assert_eq!((counts(&list)["publish"], counts(&list)["future"]), (2, 0));
    assert_eq!(list["rows"][0]["cells"]["date"], "Published 2026/12/22 at 10:30 am");

    Ok(())
}

/// Until an entry is published its date follows its saves; published, it keeps its date; and a
/// date the person types is taken as typed.
#[laravel::test(app = create)]
async fn a_date_follows_the_saves_until_the_entry_is_published(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Art", "author").await?;
    let arts = enter(&app, "Art").await;
    add(&app, &arts, "posts", &[("title", "Piece"), ("status", "draft")])
        .await
        .assert_added("posts");
    let piece = titled("Piece").await?;
    let edit = format!("/admin/posts/{}/edit", piece.id);
    assert_eq!(piece.published_at, moment(NOW));
    let date = async || -> laravel::Result<String> { Ok(stored(piece.id).await?.unwrap().published_at.to_string()) };
    // What the form shows for the date, sent back as it is: the person chose nothing.
    let shown = async |session: &laravel::testing::TestResponse| -> String {
        page(&app, session, &edit).await["values"]["published_at"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    app.travel_to(moment("2026-12-22T10:10:00Z"));
    let arts = enter(&app, "Art").await;
    assert_eq!(shown(&arts).await, "2026-12-22T10:00");
    save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[
            ("title", "Piece"),
            ("status", "draft"),
            ("published_at", "2026-12-22T10:00"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(date().await?, "2026-12-22T10:10:00Z", "a draft saved again");

    app.travel_to(moment("2026-12-22T10:20:00Z"));
    save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[
            ("title", "Piece"),
            ("status", "publish"),
            ("published_at", "2026-12-22T10:10"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(
        date().await?,
        "2026-12-22T10:20:00Z",
        "published now, not when it was begun"
    );

    app.travel_to(moment("2026-12-22T10:30:00Z"));
    save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[
            ("title", "Piece, mended"),
            ("status", "publish"),
            ("published_at", "2026-12-22T10:20"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(
        date().await?,
        "2026-12-22T10:20:00Z",
        "a published entry keeps its date"
    );
    save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[("title", "Piece, mended"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(date().await?, "2026-12-22T10:20:00Z", "and with no date sent at all");

    // A date typed is the date: an earlier one back-dates, a later one schedules.
    save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[
            ("title", "Piece, mended"),
            ("status", "publish"),
            ("published_at", "2026-11-05T08:15"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(date().await?, "2026-11-05T08:15:00Z");
    assert_eq!(stored(piece.id).await?.unwrap().month, 202_611);
    save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[
            ("title", "Piece, mended"),
            ("status", "publish"),
            ("published_at", "2027-01-02T03:04"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(date().await?, "2027-01-02T03:04:00Z");
    assert!(stored(piece.id).await?.unwrap().is_scheduled());
    assert_eq!(stored(piece.id).await?.unwrap().month, 202_701);
    // Taken back to a draft with its later date, it keeps it: it is still planned for then.
    save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[
            ("title", "Piece, mended"),
            ("status", "draft"),
            ("published_at", "2027-01-02T03:04"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(date().await?, "2027-01-02T03:04:00Z");
    // What isn't a date is refused by name, and nothing of the form is saved.
    let refused = save(
        &app,
        &arts,
        "posts",
        piece.id,
        &[("title", "Other"), ("status", "draft"), ("published_at", "next week")],
    )
    .await;
    refused.assert_redirect_to(&edit);
    assert_eq!(
        errors(&app, &refused, &edit).await,
        json!({ "published_at": "Enter a date and a time for Publish on." })
    );
    assert_eq!(stored(piece.id).await?.unwrap().title, "Piece, mended");

    Ok(())
}

/// The Trash remembers what an entry was, and gives it back. In the Trash an entry has no edit
/// screen and is not public; outside it, nothing is deleted for good.
#[laravel::test(app = create)]
async fn the_trash_remembers_what_an_entry_was_and_restores_a_draft(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let earlier = moment("2026-12-01T09:00:00Z");
    let later = moment("2027-02-01T09:00:00Z");
    let mut entries = Vec::new();
    for (title, status, at) in [
        ("A draft", Status::Draft, earlier),
        ("A pending", Status::Pending, earlier),
        ("A published", Status::Publish, earlier),
        ("A scheduled", Status::Publish, later),
    ] {
        entries.push(plant(Kind::Post, &eve, title, status, at).await?);
    }
    let ids: Vec<i64> = entries.iter().map(|entry| entry.id).collect();
    let said = async |answered: &laravel::testing::TestResponse| -> String {
        notice(&app, answered, "/admin/posts").await["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };

    // Outside the Trash, "Restore" and "Delete Permanently" change nothing.
    for (action, nothing) in [
        ("restore", "No posts were restored."),
        ("delete", "No posts were deleted."),
    ] {
        let answered = bulk(&app, &eves, "posts", action, &ids).await;
        assert_eq!(
            said(&answered).await,
            format!("{nothing} 4 not in the Trash, and left as they are."),
        );
        for entry in &entries {
            let now = stored(entry.id).await?.expect("still there");
            assert_eq!((now.status, now.trashed_status), (entry.status, None), "{action}");
        }
    }

    let answered = bulk(&app, &eves, "posts", "trash", &ids).await;
    assert_eq!(said(&answered).await, "4 posts moved to the Trash.");
    for entry in &entries {
        let now = stored(entry.id).await?.unwrap();
        assert_eq!(
            (now.status, now.trashed_status),
            (Status::Trash, Some(entry.status)),
            "{}",
            entry.title
        );
        assert_eq!(now.published_at, entry.published_at, "{}", entry.title);
        assert!(!now.is_public() && !now.is_scheduled(), "{}", entry.title);
        // No edit screen, and no save, at either door.
        let edit = format!("/admin/posts/{}/edit", entry.id);
        visit(&app, &eves, &edit).await.assert_not_found();
        save(
            &app,
            &eves,
            "posts",
            entry.id,
            &[("title", "Out of the Trash"), ("status", "publish")],
        )
        .await
        .assert_not_found();
        let direct = app
            .put(format!("/admin/direct/posts/{}", entry.id))
            .with_cookies_from(&eves)
            .form(form(&[("title", "Out of the Trash"), ("status", "publish")]))
            .await;
        assert_eq!(direct.text(), "gone");
        assert_eq!(stored(entry.id).await?.unwrap().status, Status::Trash);
    }
    assert!(otwdesign_content::published(Kind::Post).get().await?.is_empty());
    let trash = page(&app, &eves, "/admin/posts?view=trash").await;
    assert_eq!(titles(&trash).len(), 4);
    assert_eq!(
        locked(&trash).len(),
        4,
        "an entry in the Trash has no way into an edit screen"
    );
    assert!(unticked(&trash).is_empty(), "it is ticked to be restored or deleted");
    assert!(
        titles(&page(&app, &eves, "/admin/posts").await).is_empty(),
        "All leaves the Trash out"
    );
    // Trashed again, they are already there.
    let answered = bulk(&app, &eves, "posts", "trash", &ids[..2]).await;
    assert_eq!(
        said(&answered).await,
        "No posts were moved to the Trash. 2 already in the Trash."
    );

    // Restored, each is a draft, whatever it was, with the date and the words it had.
    let answered = bulk(&app, &eves, "posts", "restore", &ids).await;
    assert_eq!(said(&answered).await, "4 posts restored from the Trash.");
    for entry in &entries {
        let now = stored(entry.id).await?.unwrap();
        assert_eq!(
            (now.status, now.trashed_status),
            (Status::Draft, None),
            "{}",
            entry.title
        );
        assert_eq!(
            (now.published_at, now.title.as_str()),
            (entry.published_at, entry.title.as_str())
        );
        assert!(!now.is_public() && !now.is_scheduled(), "{}", entry.title);
    }
    assert!(otwdesign_content::published(Kind::Post).get().await?.is_empty());
    assert_eq!(counts(&page(&app, &eves, "/admin/posts").await)["draft"], 4);

    // Deleted for good from the Trash only: one in it, one outside it, ticked together.
    bulk(&app, &eves, "posts", "trash", &ids[..1]).await;
    let answered = bulk(&app, &eves, "posts", "delete", &ids[..2]).await;
    assert_eq!(
        said(&answered).await,
        "1 post permanently deleted. 1 not in the Trash, and left as they are."
    );
    assert!(stored(ids[0]).await?.is_none());
    assert_eq!(stored(ids[1]).await?.unwrap().status, Status::Draft);
    // An action the screen doesn't have is refused, whoever asks.
    for action in ["publish", "destroy", "Trash"] {
        bulk(&app, &eves, "posts", action, &ids[1..]).await.assert_forbidden();
    }
    assert_eq!(Entry::query().count().await?, 3);

    Ok(())
}

/// Someone may be let delete published posts and not publish. Restoring from the Trash gives a draft,
/// so nothing becomes public by their hand that way.
#[laravel::test(app = create)]
async fn restoring_publishes_nothing_for_someone_who_may_not_publish(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    role_with(
        "tidier",
        &["access_admin", "edit_posts", "delete_posts", "delete_published_posts"],
    )
    .await?;
    let tia = account_as("Tia", "tidier").await?;
    let tias = enter(&app, "Tia").await;
    let at = moment("2026-12-01T00:00:00Z");
    let entry = plant(Kind::Post, &tia, "Once published", Status::Publish, at).await?;
    let later = plant(
        Kind::Post,
        &tia,
        "For later",
        Status::Publish,
        moment("2027-02-01T00:00:00Z"),
    )
    .await?;
    let public = async || otwdesign_content::find_published(Kind::Post, "once-published").await;
    assert!(public().await?.is_some());
    // The form is shut to them: they may not edit what is published, nor publish.
    save(
        &app,
        &tias,
        "posts",
        entry.id,
        &[("title", "Once published"), ("status", "publish")],
    )
    .await
    .assert_forbidden();

    bulk(&app, &tias, "posts", "trash", &[entry.id, later.id])
        .await
        .assert_redirect_to("/admin/posts");
    assert!(public().await?.is_none());
    bulk(&app, &tias, "posts", "restore", &[entry.id, later.id])
        .await
        .assert_redirect_to("/admin/posts");
    for id in [entry.id, later.id] {
        let now = stored(id).await?.unwrap();
        assert_eq!(
            (now.status, now.trashed_status, now.public_slug),
            (Status::Draft, None, None)
        );
    }
    assert!(public().await?.is_none());
    assert!(otwdesign_content::published(Kind::Post).get().await?.is_empty());
    // And the draft's form offers them no way to publish it.
    let direct = app
        .put(format!("/admin/direct/posts/{}", entry.id))
        .with_cookies_from(&tias)
        .form(form(&[("title", "Once published"), ("status", "publish")]))
        .await;
    direct.assert_forbidden();

    Ok(())
}

fn in_rome() -> Application {
    bare().with_env("CONTENT_TIMEZONE", "Europe/Rome").create()
}

/// An application that writes an entry through the model gets the same row the admin's save
/// writes: the month follows the date and the public slug follows the status and the slug, at an
/// add and at every later save, without the application setting either.
#[laravel::test(app = create)]
async fn the_model_keeps_the_month_and_the_public_slug_in_step(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    let mut entry = plant(
        Kind::Post,
        &eve,
        "By the model",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    assert_eq!((entry.month, entry.public_slug.as_deref()), (202_612, None));

    laravel::model::update!(entry {
        published_at: moment("2027-03-05T00:00:00Z")
    })
    .await?;
    let stored_now = stored(entry.id).await?.unwrap();
    assert_eq!((stored_now.month, stored_now.public_slug.as_deref()), (202_703, None));
    laravel::model::update!(entry {
        status: Status::Publish
    })
    .await?;
    let stored_now = stored(entry.id).await?.unwrap();
    assert_eq!(stored_now.public_slug.as_deref(), Some("by-the-model"));
    assert!(stored_now.is_scheduled() && !stored_now.is_public());
    laravel::model::update!(entry {
        status: Status::Pending,
        published_at: moment("2026-11-30T23:00:00Z")
    })
    .await?;
    let stored_now = stored(entry.id).await?.unwrap();
    assert_eq!((stored_now.month, stored_now.public_slug.as_deref()), (202_611, None));

    Ok(())
}

/// An entry's date lies between the first moment of the year 1000 and of 30 December 9999, in
/// UTC: what every database's column holds and the framework reads. A date typed outside is
/// refused with a message that says so, at the admin's door and at the resource's own. Stored, it
/// would make the entry a row this version can't read, hidden from its own author. The two ends
/// themselves are taken, and the entry stays its author's to see.
#[laravel::test(app = in_rome)]
async fn a_date_an_entry_cannot_carry_is_refused(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    account_as("Art", "author").await?;
    let arts = enter(&app, "Art").await;
    let said = "Publish on takes a date from 1 January 1000 to 30 December 9999, as the clock in UTC has it.";

    // Rome is an hour ahead of UTC in winter, and was fifty minutes ahead by its own sun in the
    // year 1000: half past midnight there, that New Year, was still the year 999 in UTC.
    for outside in ["1000-01-01T00:30", "9999-12-30T01:01", "9999-12-31T23:59"] {
        let refused = add(
            &app,
            &arts,
            "posts",
            &[
                ("title", "Out of time"),
                ("status", "publish"),
                ("published_at", outside),
            ],
        )
        .await;
        refused.assert_redirect_to("/admin/posts/new");
        assert_eq!(
            errors(&app, &refused, "/admin/posts/new").await["published_at"],
            said,
            "{outside}"
        );
        let direct = app
            .post("/admin/direct/posts")
            .with_cookies_from(&arts)
            .form(form(&[
                ("title", "Out of time"),
                ("status", "publish"),
                ("published_at", outside),
            ]))
            .await;
        assert!(
            direct.text().starts_with("refused") && direct.text().contains(said),
            "{outside}: {}",
            direct.text()
        );
    }
    assert_eq!(Entry::query().count().await?, 0);

    for (typed, no_earlier, no_later, cell) in [
        (
            "1000-01-01T01:00",
            "1000-01-01T00:00:00Z",
            "1000-01-01T00:59:59Z",
            "Published 1000/01/01 at 1:00 am",
        ),
        // The last moment an entry's date may be, to the second.
        (
            "9999-12-30T01:00",
            "9999-12-30T00:00:00Z",
            "9999-12-30T00:00:00Z",
            "Scheduled 9999/12/30 at 1:00 am",
        ),
    ] {
        add(
            &app,
            &arts,
            "posts",
            &[("title", typed), ("status", "publish"), ("published_at", typed)],
        )
        .await
        .assert_added("posts");
        let entry = titled(typed).await?;
        let stored_as = entry.published_at;
        assert!(
            (moment(no_earlier)..=moment(no_later)).contains(&stored_as),
            "{typed}: {stored_as}"
        );
        // Its author is still shown it, which nobody is of a row this version doesn't know.
        let list = page(&app, &arts, &format!("/admin/posts?s={typed}")).await;
        assert_eq!(list["rows"][0]["cells"]["date"], cell, "{typed}");
        let edit = format!("/admin/posts/{}/edit", entry.id);
        assert_eq!(page(&app, &arts, &edit).await["values"]["published_at"], typed);
        // And a save that types a date outside is refused, and leaves the date as it was.
        let refused = save(
            &app,
            &arts,
            "posts",
            entry.id,
            &[
                ("title", typed),
                ("status", "publish"),
                ("published_at", "9999-12-31T00:00"),
            ],
        )
        .await;
        assert_eq!(errors(&app, &refused, &edit).await["published_at"], said, "{typed}");
        assert_eq!(stored(entry.id).await?.unwrap().published_at, stored_as);
    }
    assert_eq!(otwdesign_content::published(Kind::Post).count().await?, 1);

    Ok(())
}

/// A date is typed and shown in the application's time zone, and stored as the moment it names.
#[laravel::test(app = in_rome)]
async fn a_date_is_typed_and_shown_in_the_applications_time_zone(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-31T22:00:00Z"));
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;

    add(
        &app,
        &eves,
        "posts",
        &[
            ("title", "New year"),
            ("status", "publish"),
            ("published_at", "2027-01-01T00:30"),
        ],
    )
    .await
    .assert_added("posts");
    let entry = titled("New year").await?;
    // Half past midnight in Rome is half past eleven the evening before in UTC.
    assert_eq!(entry.published_at, moment("2026-12-31T23:30:00Z"));
    assert_eq!(entry.month, 202_701);
    let form = page(&app, &eves, &format!("/admin/posts/{}/edit", entry.id)).await;
    assert_eq!(form["values"]["published_at"], "2027-01-01T00:30");
    assert!(
        field(&form, "published_at")["help"]
            .as_str()
            .unwrap()
            .contains("Europe/Rome")
    );
    let list = page(&app, &eves, "/admin/posts").await;
    assert_eq!(list["rows"][0]["cells"]["date"], "Scheduled 2027/01/01 at 12:30 am");
    assert_eq!(
        list["resource"]["filters"][0],
        json!({ "key": "month", "label": "All dates", "options": [["2027-01", "January 2027"]] })
    );
    // A draft added now is dated now, which is eleven in the evening in Rome, in December.
    add(&app, &eves, "posts", &[("title", "Old year"), ("status", "draft")])
        .await
        .assert_added("posts");
    assert_eq!(titled("Old year").await?.month, 202_612);
    assert_eq!(
        titles(&page(&app, &eves, "/admin/posts?filter[month]=2026-12").await),
        ["Old year"]
    );
    assert_eq!(
        titles(&page(&app, &eves, "/admin/posts?filter[month]=2027-01").await),
        ["New year"]
    );

    Ok(())
}

/// The site's zone, the admin's, is this package's too, unless it is set to one of its own.
#[laravel::test]
async fn a_date_is_in_the_sites_zone_unless_this_package_has_its_own() -> laravel::Result<()> {
    for (own, zone, stored_as) in [
        (None, "Europe/Rome", "2026-12-31T23:30:00Z"),
        (Some(""), "Europe/Rome", "2026-12-31T23:30:00Z"),
        (Some("America/New_York"), "America/New_York", "2027-01-01T05:30:00Z"),
    ] {
        let app = bare().with_env("ADMIN_TIMEZONE", "Europe/Rome");
        let app = match own {
            Some(own) => app.with_env("CONTENT_TIMEZONE", own),
            None => app,
        };
        let app = app.create();
        app.scope(async || {
            account_as("Eve", "editor").await?;
            let eves = enter(&app, "Eve").await;
            let typed = [
                ("title", "New year"),
                ("status", "publish"),
                ("published_at", "2027-01-01T00:30"),
            ];
            add(&app, &eves, "posts", &typed).await.assert_added("posts");
            let entry = titled("New year").await?;
            assert_eq!(entry.published_at, moment(stored_as), "{own:?}");
            let form = page(&app, &eves, &format!("/admin/posts/{}/edit", entry.id)).await;
            let date = field(&form, "published_at");
            assert_eq!(form["values"]["published_at"], "2027-01-01T00:30");
            assert_eq!(date["zone"], zone, "the page goes by it as well");
            assert!(date["help"].as_str().unwrap().contains(zone), "{date}");

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

/// A site gets another zone, and an address from before that lists a month still finds what it found.
#[laravel::test]
async fn a_month_holds_the_entries_it_held_before_the_zone_was_set() -> laravel::Result<()> {
    let app = bare().with_env("ADMIN_TIMEZONE", "Pacific/Auckland").create();
    app.scope(async || {
        app.travel_to(moment("2027-02-01T00:00:00Z"));
        let eve = account_as("Eve", "editor").await?;
        // Noon of the 31st in UTC, where the site was, is January already in Auckland.
        let at = moment("2026-12-31T12:00:00Z");
        let old = plant(Kind::Post, &eve, "Old year", Status::Publish, at).await?;
        db::table("content_entries")
            .filter(col("id").eq(old.id))
            .update(values! { month: 202_612 })
            .await?;
        let eves = enter(&app, "Eve").await;
        let list = page(&app, &eves, "/admin/posts?filter[month]=2026-12").await;
        assert_eq!(titles(&list), ["Old year"]);
        assert_eq!(
            list["resource"]["filters"][0]["options"],
            json!([["2026-12", "December 2026"]])
        );

        // Once it is saved it is filed where its date reads now.
        save(
            &app,
            &eves,
            "posts",
            old.id,
            &[("title", "Old year"), ("status", "publish")],
        )
        .await
        .assert_redirect();
        assert_eq!(stored(old.id).await?.unwrap().published_at, at);
        let list = page(&app, &eves, "/admin/posts?filter[month]=2027-01").await;
        assert_eq!(titles(&list), ["Old year"]);

        Ok(())
    })
    .await
}

/// A time zone nobody knows stops the application where its owner sees it.
#[laravel::test]
async fn an_unknown_time_zone_stops_the_application_from_starting() {
    // An empty setting is an unset one, which is the site's.
    for (zone, starts) in [
        ("Mars/Olympus", false),
        ("Europe/Rome; drop table", false),
        ("", true),
        ("UTC", true),
        ("America/Chicago", true),
    ] {
        let booted = bare().with_env("CONTENT_TIMEZONE", zone).create().boot().await;
        match (booted, starts) {
            (Ok(_), true) => {}
            (Err(error), false) => assert!(error.to_string().contains("CONTENT_TIMEZONE"), "{zone:?}: {error}"),
            (booted, _) => panic!("{zone:?}: started is {}, and should be {starts}", booted.is_ok()),
        }
    }
}

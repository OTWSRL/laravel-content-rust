//! A form opened before someone else's change saves nothing, and a change asks again who is
//! making it once it holds the entry.

mod common;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use common::*;
use laravel::db;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::json;
use spatie_permission::{PermissionConfig, PermissionRegistrar};

fn with_seen(pairs: &[(&str, &str)], seen: &str) -> Vec<(String, String)> {
    let mut sent = form(pairs);
    sent.push(("seen".to_owned(), seen.to_owned()));
    sent
}

/// What was typed is on the open page alone, so it stays there, and the Trash holds the post as it was.
#[laravel::test(app = create)]
async fn a_post_that_went_to_the_trash_meanwhile_leaves_the_open_form_as_it_stands(
    app: Application,
) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    account_as("Ada", "administrator").await?;
    let (eves, adas) = (enter(&app, "Eve").await, enter(&app, "Ada").await);
    let entry = plant(
        Kind::Post,
        &eve,
        "Minutes",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let edit = format!("/admin/posts/{}/edit", entry.id);
    let seen = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    bulk(&app, &adas, "posts", "trash", &[entry.id]).await;
    assert_eq!(stored(entry.id).await?.unwrap().status, Status::Trash);

    let late = app
        .put(&edit)
        .with_cookies_from(&eves)
        .header("x-inertia", "true")
        .header("x-inertia-version", admin_version(&app).await)
        .form(with_seen(&[("title", "Minutes, by Eve"), ("status", "draft")], &seen))
        .await;
    let words = "This post isn't there any more, so nothing was saved. What you typed is still here: copy it before you \
                 leave this page.";
    assert_eq!(told_in_place(&late), (404, words.to_owned()));
    let now = stored(entry.id).await?.unwrap();
    assert_eq!((now.title.as_str(), now.status), ("Minutes", Status::Trash));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_form_opened_before_someone_elses_change_saves_nothing(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    account_as("Ada", "administrator").await?;
    let (eves, adas) = (enter(&app, "Eve").await, enter(&app, "Ada").await);
    let entry = plant(
        Kind::Post,
        &eve,
        "Minutes",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let edit = format!("/admin/posts/{}/edit", entry.id);
    let seen_by = async |session: &laravel::testing::TestResponse| -> String {
        page(&app, session, &edit).await["seen"]
            .as_str()
            .expect("an edit form says what it shows")
            .to_owned()
    };

    // Both open the form. Ada saves first.
    let (eves_form, adas_form) = (seen_by(&eves).await, seen_by(&adas).await);
    assert_eq!(eves_form, adas_form);
    app.put(&edit)
        .with_cookies_from(&adas)
        .form(with_seen(
            &[("title", "Minutes, by Ada"), ("status", "pending")],
            &adas_form,
        ))
        .await
        .assert_redirect_to(&edit);
    // Eve's form shows the entry as it was. Saved, it would undo Ada's change: it saves nothing.
    let late = app
        .put(&edit)
        .with_cookies_from(&eves)
        .form(with_seen(
            &[("title", "Minutes, by Eve"), ("status", "draft")],
            &eves_form,
        ))
        .await;
    late.assert_redirect_to(&edit);
    let said = notice(&app, &late, &edit).await;
    assert_eq!(said["kind"], "error");
    assert!(
        said["message"]
            .as_str()
            .unwrap()
            .contains("after you opened it, so yours isn't saved yet"),
        "{said}"
    );
    let now = stored(entry.id).await?.unwrap();
    assert_eq!((now.title.as_str(), now.status), ("Minutes, by Ada", Status::Pending));

    // The form she is sent back to shows the entry as it is, and saves.
    let fresh = seen_by(&eves).await;
    assert_ne!(fresh, eves_form);
    // A fingerprint that is nearly the one issued is not it.
    let mut altered: Vec<char> = fresh.chars().collect();
    altered[8] = if altered[8] == '0' { '1' } else { '0' };
    for wrong in [
        altered.into_iter().collect::<String>(),
        fresh.to_uppercase() + "x",
        "0".repeat(16),
    ] {
        let refused = app
            .put(&edit)
            .with_cookies_from(&eves)
            .form(with_seen(&[("title", "Minutes, by Eve"), ("status", "draft")], &wrong))
            .await;
        refused.assert_redirect_to(&edit);
        assert_eq!(notice(&app, &refused, &edit).await["kind"], "error", "{wrong}");
        assert_eq!(stored(entry.id).await?.unwrap().title, "Minutes, by Ada", "{wrong}");
    }
    let saved = app
        .put(&edit)
        .with_cookies_from(&eves)
        .form(with_seen(
            &[("title", "Minutes, by Eve"), ("status", "pending")],
            &fresh,
        ))
        .await;
    saved.assert_redirect_to(&edit);
    assert_eq!(
        notice(&app, &saved, &edit).await,
        json!({ "kind": "success", "message": "Post submitted." })
    );
    assert_eq!(stored(entry.id).await?.unwrap().title, "Minutes, by Eve");

    // Every value the form shows is part of what it showed: a new slug, status or date makes
    // an open form an old one.
    let open = seen_by(&eves).await;
    for change in [
        vec![
            ("title", "Minutes, by Eve"),
            ("slug", "another-slug"),
            ("status", "pending"),
        ],
        vec![
            ("title", "Minutes, by Eve"),
            ("slug", "another-slug"),
            ("status", "publish"),
        ],
        vec![
            ("title", "Minutes, by Eve"),
            ("slug", "another-slug"),
            ("status", "publish"),
            ("published_at", "2031-05-06T07:08"),
        ],
        vec![
            ("title", "Minutes, by Eve"),
            ("slug", "another-slug"),
            ("status", "publish"),
            ("published_at", "2031-05-06T07:08"),
            ("excerpt", "Short."),
        ],
    ] {
        save(&app, &adas, "posts", entry.id, &change)
            .await
            .assert_redirect_to(&edit);
        let before = stored(entry.id).await?.unwrap();
        let late = app
            .put(&edit)
            .with_cookies_from(&eves)
            .form(with_seen(&[("title", "Late"), ("status", "draft")], &open))
            .await;
        assert_eq!(notice(&app, &late, &edit).await["kind"], "error", "{change:?}");
        let after = stored(entry.id).await?.unwrap();
        assert_eq!(
            (after.title, after.status, after.slug, after.published_at, after.excerpt),
            (
                before.title,
                before.status,
                before.slug,
                before.published_at,
                before.excerpt
            ),
        );
    }

    // Moved to the Trash while her form was open: there is no entry to save to any more.
    let open = seen_by(&eves).await;
    bulk(&app, &adas, "posts", "trash", &[entry.id]).await;
    app.put(&edit)
        .with_cookies_from(&eves)
        .form(with_seen(&[("title", "Late"), ("status", "draft")], &open))
        .await
        .assert_not_found();
    assert_eq!(stored(entry.id).await?.unwrap().status, Status::Trash);

    Ok(())
}

/// Whether the first account still passes every check through Spatie's `before` callback.
static PASSES: AtomicBool = AtomicBool::new(true);
/// How many times the accounts were read since the count was last set to nothing.
static READS: AtomicUsize = AtomicUsize::new(0);
/// The reading of the accounts at which the first account's standing goes. Zero is never.
static GOES_AT: AtomicUsize = AtomicUsize::new(0);
/// Whether the next check sets the first account a new password, as a manager's reset does.
static RESET: AtomicBool = AtomicBool::new(false);
/// Whether it ends its session, as somebody does who removes that where the sessions are kept.
static ENDS: AtomicBool = AtomicBool::new(false);
static ROOT: Mutex<String> = Mutex::new(String::new());

/// A host whose first account holds no role and no grant, and passes every check through
/// Spatie's `before` callback, until [`PASSES`] says it no longer does.
fn with_standing_that_goes() -> Application {
    bare()
        .with_env("SESSION_DRIVER", "database")
        .with_services(|app| {
            app.singleton(|app| async move {
                let config = app.config().section::<PermissionConfig>().clone();

                Ok(PermissionRegistrar::new(config)?.before(|subject| async move {
                    let root = ROOT.lock().unwrap().clone();
                    if subject.id == root && RESET.swap(false, Ordering::SeqCst) {
                        db::table("accounts")
                            .filter(db::col("id").eq(root.parse::<i64>().unwrap_or_default()))
                            .update(db::values! { password: "a-new-hash-set-by-a-manager" })
                            .await?;
                    }
                    if subject.id == root && ENDS.swap(false, Ordering::SeqCst) {
                        db::table("sessions")
                            .filter(db::col("user_id").eq(root.parse::<i64>().unwrap_or_default()))
                            .delete()
                            .await?;
                    }

                    Ok((subject.id == root && PASSES.load(Ordering::SeqCst)).then_some(true))
                }))
            });
        })
        .create()
}

/// Sends `sent` twice. The first time nothing changes under it, and it counts how often the
/// request reads the accounts: the last of those readings is the change's own, behind its
/// lock. The second time, made by `again`, the account's standing goes at exactly that reading.
async fn late(
    session: &laravel::testing::TestResponse,
    sent: laravel::testing::TestRequest,
    again: laravel::testing::TestRequest,
    what: &str,
) -> laravel::testing::TestResponse {
    PASSES.store(true, Ordering::SeqCst);
    GOES_AT.store(0, Ordering::SeqCst);
    READS.store(0, Ordering::SeqCst);
    let first = sent.with_cookies_from(session).await;
    assert!(
        first.status().is_success() || first.status().is_redirection(),
        "{what}: {}",
        first.status()
    );
    let readings = READS.swap(0, Ordering::SeqCst);
    assert!(
        readings >= 2,
        "{what}: the change reads the account again ({readings} readings)"
    );

    GOES_AT.store(readings, Ordering::SeqCst);
    let answered = again.with_cookies_from(session).await;
    GOES_AT.store(0, Ordering::SeqCst);
    let went = !PASSES.swap(true, Ordering::SeqCst);
    assert!(went, "{what}: the standing went while the request was under way");

    answered
}

/// What a person holds is read when their request arrives. A change reads it again once it
/// holds the entry, and is refused when the standing went in between.
#[laravel::test(app = with_standing_that_goes)]
async fn a_change_asks_again_who_is_making_it_once_it_holds_the_entry(app: Application) -> laravel::Result<()> {
    PASSES.store(true, Ordering::SeqCst);
    let root = account_as("Root", "").await?;
    *ROOT.lock().unwrap() = root.id.to_string();
    let session = enter(&app, "Root").await;
    db::listen(|query| {
        let sql = query.sql.to_lowercase();
        if sql.starts_with("select") && sql.contains("accounts") {
            let reading = READS.fetch_add(1, Ordering::SeqCst) + 1;
            if reading == GOES_AT.load(Ordering::SeqCst) {
                PASSES.store(false, Ordering::SeqCst);
            }
        }
    });
    let own = plant(
        Kind::Post,
        &root,
        "Root's draft",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let edit = format!("/admin/posts/{}/edit", own.id);
    let direct = format!("/admin/direct/posts/{}", own.id);
    let put = |path: &str, title: &str| app.put(path).form(form(&[("title", title), ("status", "draft")]));

    // Adding.
    let added = |title: &str| {
        app.post("/admin/posts")
            .form(form(&[("title", title), ("status", "publish")]))
    };
    late(&session, added("Added in time"), added("Added late"), "add")
        .await
        .assert_forbidden();
    assert_eq!(titled("Added in time").await?.status, Status::Publish);
    assert_eq!(Entry::query().filter(Entry::title.eq("Added late")).count().await?, 0);

    // Saving, through the admin and straight at the resource.
    late(&session, put(&edit, "Saved in time"), put(&edit, "Saved late"), "save")
        .await
        .assert_forbidden();
    assert_eq!(stored(own.id).await?.unwrap().title, "Saved in time");
    late(
        &session,
        put(&direct, "Direct in time"),
        put(&direct, "Direct late"),
        "direct save",
    )
    .await
    .assert_forbidden();
    assert_eq!(stored(own.id).await?.unwrap().title, "Direct in time");

    // The bulk actions.
    let trash = |id: i64| {
        app.post("/admin/posts/bulk")
            .form([("action", "trash".to_owned()), ("ids[]", id.to_string())])
    };
    let other = plant(
        Kind::Post,
        &root,
        "Another",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    late(&session, trash(other.id), trash(own.id), "bulk")
        .await
        .assert_forbidden();
    assert_eq!(stored(other.id).await?.unwrap().status, Status::Trash);
    assert_eq!(stored(own.id).await?.unwrap().status, Status::Draft);

    for goes in [&RESET, &ENDS] {
        a_change_let_in_before_its_session_went_is_refused(&app, &root, goes).await?;
    }

    Ok(())
}

/// A new password, or the end of a session, is how an account is taken back from whoever holds one of it. A change
/// that was let in before that, and reads the account after it, comes from such a session and is refused. (It follows
/// the test above in one function: the two share the host's super-user, and so can't run at the same moment.)
async fn a_change_let_in_before_its_session_went_is_refused(
    app: &Application,
    root: &Account,
    goes: &AtomicBool,
) -> laravel::Result<()> {
    PASSES.store(true, Ordering::SeqCst);
    let own = plant(
        Kind::Post,
        root,
        "Reset under",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let session = enter_again(app, root).await?;
    app.post("/admin/categories")
        .with_cookies_from(&session)
        .form([("values[name]", "World")])
        .await
        .assert_redirect_to("/admin/categories");
    let world: i64 = db::table("tags").max("id").await?.expect("the category");
    let there_is = async || {
        let entries = Entry::query().order_by(Entry::id.asc()).get().await?;
        let entries: Vec<_> = entries.into_iter().map(|entry| (entry.title, entry.status)).collect();
        let names: Vec<String> = db::table("tags").order_by(db::col("id").asc()).pluck("name").await?;
        let typed = db::table("content_autosaves").count().await?;

        Ok::<_, laravel::Error>((entries, names, typed))
    };
    let before = there_is().await?;

    for (number, sent) in [
        app.post("/admin/posts")
            .form(form(&[("title", "Added late"), ("status", "publish")])),
        app.put(format!("/admin/posts/{}/edit", own.id))
            .form(form(&[("title", "Saved late"), ("status", "draft")])),
        app.put(format!("/admin/direct/posts/{}", own.id))
            .form(form(&[("title", "Saved late"), ("status", "draft")])),
        app.post("/admin/posts/bulk")
            .form([("action", "trash".to_owned()), ("ids[]", own.id.to_string())]),
        app.post(format!("/admin/posts/{}/autosave", own.id))
            .header("accept", "application/json")
            .json(json!({ "values": { "title": "Typed late", "body": "", "excerpt": "" } })),
        app.post("/admin/categories").form([("values[name]", "Added late")]),
        app.put(format!("/admin/categories/{world}/edit"))
            .form([("values[name]", "Saved late")]),
        app.post("/admin/categories/bulk")
            .form([("action", "delete".to_owned()), ("ids[]", world.to_string())]),
    ]
    .into_iter()
    .enumerate()
    {
        // A fresh sign-in each time: the one before is over.
        let session = enter_again(app, root).await?;
        // It goes at the first check of the request: after the request was let in as the account, and before the
        // change reads the account again.
        goes.store(true, Ordering::SeqCst);
        let answered = sent.with_cookies_from(&session).await;
        assert!(!goes.load(Ordering::SeqCst), "request {number}: it went under it");
        answered.assert_forbidden();
        assert_eq!(there_is().await?, before, "request {number}");
    }

    Ok(())
}

async fn enter_again(app: &Application, root: &Account) -> laravel::Result<laravel::testing::TestResponse> {
    let mut account = Account::find(root.id).await?.unwrap();
    laravel::model::update!(account { password: PASSWORD }).await?;

    Ok(enter(app, "Root").await)
}

/// Whether the entry's author is given another name at the next asking of what an account holds.
static RENAMES: AtomicBool = AtomicBool::new(false);

/// A host whose Spatie registrar has a `before` callback that decides nothing. It is where a
/// test can act inside a save, between the save's hold on the entry and its look at what the
/// form showed: told to, the callback gives the entry's author another name there, as a
/// manager's save of that user would in that moment.
fn with_an_author_who_is_renamed() -> Application {
    bare()
        .with_services(|app| {
            app.singleton(|app| async move {
                let config = app.config().section::<PermissionConfig>().clone();

                Ok(PermissionRegistrar::new(config)?.before(|_| async move {
                    if RENAMES.swap(false, Ordering::SeqCst) {
                        db::table("accounts")
                            .filter(db::col("name").eq("Eve"))
                            .update(db::values! { name: "Evelyn" })
                            .await?;
                    }

                    Ok(None)
                }))
            });
        })
        .create()
}

/// The admin holds a save to the form it was drawn from before it hands the save on. The save
/// makes the check again itself, inside its transaction, once it holds the entry: between the
/// admin's look and the save's hold, someone else's change may have landed, and two saves of one
/// form that arrive together both pass the admin's look.
///
/// Here the change lands exactly there. The form shows the author's name, and the author is
/// renamed after the save has taken the entry's row: the admin's look, made before, found the
/// form as the entry was, and only the save's own look can find it old.
#[laravel::test(app = with_an_author_who_is_renamed)]
async fn the_save_itself_holds_a_form_to_what_it_showed(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let entry = plant(
        Kind::Post,
        &eve,
        "Minutes",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let edit = format!("/admin/posts/{}/edit", entry.id);
    let seen = async || -> String {
        page(&app, &eves, &edit).await["seen"]
            .as_str()
            .expect("an edit form says what it shows")
            .to_owned()
    };
    let saved = async |title: &str, seen: &str| {
        app.put(&edit)
            .with_cookies_from(&eves)
            .form(with_seen(&[("title", title), ("status", "draft")], seen))
            .await
    };
    // The save's hold on the entry: the one read of an entry, body and all, in the order of
    // the keys. The author is renamed at the first thing the save asks after it.
    let armed = std::sync::Arc::new(AtomicBool::new(false));
    let arm = std::sync::Arc::clone(&armed);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        if sql.starts_with("select")
            && sql.contains(" body")
            && sql.contains("order by content_entries.id asc")
            && arm.swap(false, Ordering::SeqCst)
        {
            RENAMES.store(true, Ordering::SeqCst);
        }
    });

    // With nothing changing under it, a save of the form as it was drawn is made.
    let fresh = seen().await;
    saved("Minutes, first", &fresh).await.assert_redirect_to(&edit);
    assert_eq!(stored(entry.id).await?.unwrap().title, "Minutes, first");

    // The author is renamed inside the save. The form showed the old name: nothing is saved.
    let fresh = seen().await;
    armed.store(true, Ordering::SeqCst);
    let late = saved("Minutes, second", &fresh).await;
    assert!(
        !armed.load(Ordering::SeqCst) && !RENAMES.load(Ordering::SeqCst),
        "the author was renamed while the save was under way"
    );
    late.assert_redirect_to(&edit);
    let said = notice(&app, &late, &edit).await;
    assert_eq!(said["kind"], "error", "{said}");
    assert!(
        said["message"]
            .as_str()
            .unwrap()
            .contains("after you opened it, so yours isn't saved yet"),
        "{said}"
    );
    assert_eq!(stored(entry.id).await?.unwrap().title, "Minutes, first");
    // The form she is sent back to shows the new name, and saves.
    let again = seen().await;
    assert_ne!(again, fresh);
    saved("Minutes, second", &again).await.assert_redirect_to(&edit);
    assert_eq!(stored(entry.id).await?.unwrap().title, "Minutes, second");

    Ok(())
}

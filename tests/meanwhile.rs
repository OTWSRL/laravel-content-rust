//! What someone else changed between a save's arrival and its hold on the entry's row is not
//! undone by the save: a body that was cleaned is not put back, and a page that was moved is
//! not moved back.

mod common;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use common::*;
use laravel::db::{self, values};
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status, TABLE};
use spatie_permission::{HasRoles, PermissionConfig, PermissionRegistrar};

/// Whether the next reading of an entry, body and all, arms the cleaning.
static WATCH: AtomicBool = AtomicBool::new(false);
/// Whether the entry in [`CLEANS`] is cleaned at the next asking of what an account holds.
static ARMED: AtomicBool = AtomicBool::new(false);
/// The entry that is cleaned then.
static CLEANS: Mutex<Option<i64>> = Mutex::new(None);
/// The page that is moved then, and the page it is put under.
static MOVES: Mutex<Option<(i64, i64)>> = Mutex::new(None);

/// The account whose role is changed then, and the role it is left with.
static DEMOTES: Mutex<Option<(i64, &'static str, &'static str)>> = Mutex::new(None);
/// How many times the accounts were read since the count was last set to nothing, and the
/// reading that is a change's own, behind its rows (as `tests/again.rs` counts them).
static READS: AtomicUsize = AtomicUsize::new(0);
static CHANGE_READS_AT: AtomicUsize = AtomicUsize::new(usize::MAX);

const SCRIPT: &str = "<p>Kept</p><script>run()</script>";
const CLEAN: &str = "<p>Kept</p>";

/// A host whose Spatie registrar has a `before` callback that decides nothing. It is the one
/// place a test can act inside a request: the callback runs each time the admin or the package
/// asks what an account holds, and here it writes a clean body into an entry, or puts a page
/// under another, when it is told to, as someone else's save of that entry would at that moment.
fn with_an_entry_that_is_changed_meanwhile() -> Application {
    bare()
        .with_services(|app| {
            app.singleton(|app| async move {
                let config = app.config().section::<PermissionConfig>().clone();

                Ok(PermissionRegistrar::new(config)?.before(|_| async move {
                    // Inside a change only, once it has read the account again behind its rows:
                    // the account's role is changed, as an administrator's save of it would.
                    if READS.load(Ordering::SeqCst) >= CHANGE_READS_AT.load(Ordering::SeqCst) {
                        let demoted = DEMOTES.lock().unwrap().take();
                        if let Some((account, from, to)) = demoted {
                            let account = Account::query().find(account).await?.expect("the account is there");
                            account.remove_role(from).await?;
                            account.assign_role(to).await?;
                        }
                    }
                    if ARMED.swap(false, Ordering::SeqCst) {
                        let entry = CLEANS.lock().unwrap().take();
                        if let Some(entry) = entry {
                            db::table(TABLE)
                                .filter(db::col("id").eq(entry))
                                .update(values! { body: CLEAN })
                                .await?;
                        }
                        let moved = MOVES.lock().unwrap().take();
                        if let Some((page, parent)) = moved {
                            db::table(TABLE)
                                .filter(db::col("id").eq(page))
                                .update(values! { parent_id: parent })
                                .await?;
                        }
                    }

                    Ok(None)
                }))
            });
        })
        .create()
}

async fn body_of(id: i64) -> laravel::Result<String> {
    Ok(stored(id).await?.expect("the entry is there").body)
}

/// A formatted text sent back exactly as it is stored is passed on unfiltered, whoever sends
/// it: the README says so. The admin decides that when the request arrives, from its reading of
/// the entry then. A review cleaned the entry between that reading and the save's hold on the
/// row: an author's waiting save of the old body, script and all, was stored again, 13 to 17
/// times of 20 on each server, by someone who may write no script. The save now holds such a
/// body against the row it holds, and is refused as out of date when they differ.
async fn a_body_kept_as_stored_is_not_put_back_once_the_entry_was_cleaned(app: &Application) -> laravel::Result<()> {
    role_with(
        "writer",
        &["access_admin", "edit_posts", "edit_published_posts", "publish_posts"],
    )
    .await?;
    let art = account_as("Art", "writer").await?;
    let arts = enter(app, "Art").await;
    let post = plant(
        Kind::Post,
        &art,
        "Art's post",
        Status::Publish,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let with_a_script = async || {
        db::table(TABLE)
            .filter(db::col("id").eq(post.id))
            .update(values! { body: SCRIPT })
            .await
    };
    with_a_script().await?;
    let edit = format!("/admin/posts/{}/edit", post.id);
    let saved = async |title: &str, body: &str| {
        app.put(&edit)
            .with_cookies_from(&arts)
            .form(form(&[("title", title), ("status", "publish"), ("body", body)]))
            .await
    };
    db::listen(|query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        if sql.starts_with("select")
            && sql.contains(" body")
            && sql.contains("content_entries")
            && WATCH.swap(false, Ordering::SeqCst)
        {
            ARMED.store(true, Ordering::SeqCst);
        }
    });

    // With nothing changing under it: the stored body, sent back as it is, stays as it is.
    saved("Art's post, mended", SCRIPT).await.assert_redirect_to(&edit);
    let kept = stored(post.id).await?.unwrap();
    assert_eq!(
        (kept.title.as_str(), kept.body.as_str()),
        ("Art's post, mended", SCRIPT)
    );

    // The entry is cleaned after the admin has read it for this save, and before the save holds
    // its row. The body that was "the stored one" is that no longer: nothing is saved.
    *CLEANS.lock().unwrap() = Some(post.id);
    WATCH.store(true, Ordering::SeqCst);
    let late = saved("Art's post, late", SCRIPT).await;
    assert!(
        !WATCH.load(Ordering::SeqCst) && !ARMED.load(Ordering::SeqCst),
        "the entry was cleaned while the save was under way"
    );
    late.assert_redirect_to(&edit);
    let said = notice(app, &late, &edit).await;
    assert_eq!(said["kind"], "error", "{said}");
    assert!(
        said["message"]
            .as_str()
            .unwrap()
            .contains("was changed after this form was opened, so nothing was saved"),
        "{said}"
    );
    let kept = stored(post.id).await?.unwrap();
    assert_eq!((kept.title.as_str(), kept.body.as_str()), ("Art's post, mended", CLEAN));

    // Sent again now, the old body is a text of Art's own like any other, and is filtered.
    saved("Art's post, again", SCRIPT).await.assert_redirect_to(&edit);
    let kept = stored(post.id).await?.unwrap();
    assert_eq!(kept.title, "Art's post, again");
    assert!(!kept.body.contains("script"), "{}", kept.body);

    // Someone who writes any HTML sends what they like: the same moment takes nothing from
    // them, and the body they sent is the one stored.
    role_with(
        "writer",
        &[
            "access_admin",
            "edit_posts",
            "edit_published_posts",
            "publish_posts",
            "unfiltered_html",
        ],
    )
    .await?;
    with_a_script().await?;
    *CLEANS.lock().unwrap() = Some(post.id);
    WATCH.store(true, Ordering::SeqCst);
    saved("Art's post, trusted", SCRIPT).await.assert_redirect_to(&edit);
    assert!(!WATCH.load(Ordering::SeqCst) && !ARMED.load(Ordering::SeqCst));
    assert_eq!(body_of(post.id).await?, SCRIPT);

    Ok(())
}

/// A form says what it showed, and a save is held to that once it holds the entry's row. For a
/// page that includes its parent, which the request read on its way in: where the held row
/// names another parent by then, someone moved the page meanwhile, and the parent is read
/// again for the comparison. A review took that second reading out and no test noticed: the
/// form, drawn before the move, was then found to be as the page still was, and the save put
/// the page back under its old parent.
async fn a_page_moved_meanwhile_is_not_moved_back_by_a_form_drawn_before(app: &Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let old = plant(Kind::Page, &eve, "Old parent", Status::Publish, at).await?;
    let new = plant(Kind::Page, &eve, "New parent", Status::Publish, at).await?;
    let page_of = plant(Kind::Page, &eve, "The page", Status::Publish, at).await?;
    db::table(TABLE)
        .filter(db::col("id").eq(page_of.id))
        .update(values! { parent_id: old.id })
        .await?;
    let edit = format!("/admin/pages/{}/edit", page_of.id);
    let seen = async || -> String {
        page(app, &eves, &edit).await["seen"]
            .as_str()
            .expect("an edit form says what it shows")
            .to_owned()
    };
    let saved = async |title: &str, parent: i64, seen: &str| {
        let mut sent = form(&[
            ("title", title),
            ("slug", "the-page"),
            ("status", "publish"),
            ("parent", &parent.to_string()),
        ]);
        sent.push(("seen".to_owned(), seen.to_owned()));
        app.put(&edit).with_cookies_from(&eves).form(sent).await
    };
    db::listen(|query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        if sql.starts_with("select")
            && sql.contains(" body")
            && sql.contains("content_entries")
            && WATCH.swap(false, Ordering::SeqCst)
        {
            ARMED.store(true, Ordering::SeqCst);
        }
    });

    // With nothing changing under it, the form as it was drawn is saved.
    let fresh = seen().await;
    saved("The page, renamed", old.id, &fresh)
        .await
        .assert_redirect_to(&edit);
    assert_eq!(stored(page_of.id).await?.unwrap().title, "The page, renamed");

    // Someone moves the page after the admin has read it for this save, and before the save
    // holds its row. The form showed the old parent: nothing is saved, and the move stands.
    let fresh = seen().await;
    *MOVES.lock().unwrap() = Some((page_of.id, new.id));
    WATCH.store(true, Ordering::SeqCst);
    let late = saved("The page, late", old.id, &fresh).await;
    assert!(
        !WATCH.load(Ordering::SeqCst) && !ARMED.load(Ordering::SeqCst) && MOVES.lock().unwrap().is_none(),
        "the page was moved while the save was under way"
    );
    late.assert_redirect_to(&edit);
    let said = notice(app, &late, &edit).await;
    assert_eq!(said["kind"], "error", "{said}");
    assert!(
        said["message"]
            .as_str()
            .unwrap()
            .contains("was changed after this form was opened, so nothing was saved"),
        "{said}"
    );
    let kept = stored(page_of.id).await?.unwrap();
    assert_eq!(
        (kept.title.as_str(), kept.parent_id),
        ("The page, renamed", Some(new.id))
    );

    // A save that carries no mark of what its form showed is its sender's own word for where
    // the page goes. It asks for the parent the page has, so it starts out as no move; someone
    // moves the page before the save holds its row. Behind the hold the row names another parent
    // than this try went by, so the save is tried again from its look, as the move it now is,
    // and is made: the page stands where it was asked to, with its line looked at and held.
    // (With that comparison gone the save went on as "no move" and was refused as moved
    // meanwhile: safe, and not what a retry is for. A check found no test held it.)
    let unmarked = form(&[
        ("title", "The page, sent with no mark"),
        ("slug", "the-page"),
        ("status", "publish"),
        ("parent", &new.id.to_string()),
    ]);
    *MOVES.lock().unwrap() = Some((page_of.id, old.id));
    WATCH.store(true, Ordering::SeqCst);
    let made = app.put(&edit).with_cookies_from(&eves).form(unmarked).await;
    assert!(
        !WATCH.load(Ordering::SeqCst) && !ARMED.load(Ordering::SeqCst) && MOVES.lock().unwrap().is_none(),
        "the page was moved while the save was under way"
    );
    made.assert_redirect_to(&edit);
    let said = errors(app, &made, &edit).await;
    assert!(
        said.get("parent").is_none(),
        "the save was tried again and made: {said}"
    );
    let kept = stored(page_of.id).await?.unwrap();
    assert_eq!(
        (kept.title.as_str(), kept.parent_id),
        ("The page, sent with no mark", Some(new.id))
    );

    Ok(())
}

/// A move asks whether its new parent is the person's to choose twice: at its look, with
/// nothing held, of the person as the request found them; and behind the hold, of the person
/// as they are read again there. Someone who was shown other people's pages when the request
/// arrived, and is not by the time the move holds its rows, is refused a parent they are no
/// longer shown, in the words anyone is. (A check took the second asking out and no test
/// noticed: the move was made on the standing the person had lost.)
async fn a_parent_the_person_is_no_longer_shown_once_the_move_holds_it_is_refused(
    app: &Application,
) -> laravel::Result<()> {
    role_with(
        "pages_of_all",
        &["access_admin", "edit_pages", "edit_others_pages", "publish_pages"],
    )
    .await?;
    role_with("pages_of_own", &["access_admin", "edit_pages", "publish_pages"]).await?;
    let uma = account_as("Uma", "editor").await?;
    let pat = account_as("Pat", "pages_of_all").await?;
    let pats = enter(app, "Pat").await;
    let at = moment("2026-12-01T00:00:00Z");
    let first = plant(Kind::Page, &uma, "Uma's first draft", Status::Draft, at).await?;
    let second = plant(Kind::Page, &uma, "Uma's second draft", Status::Draft, at).await?;
    let own = plant(Kind::Page, &pat, "Pat's page", Status::Draft, at).await?;
    let edit = format!("/admin/pages/{}/edit", own.id);
    let moved = async |parent: i64| {
        app.put(&edit)
            .with_cookies_from(&pats)
            .form(form(&[
                ("title", "Pat's page"),
                ("status", "draft"),
                ("parent", &parent.to_string()),
            ]))
            .await
    };
    db::listen(|query| {
        let sql = query.sql.to_lowercase();
        if sql.starts_with("select") && sql.contains("accounts") {
            READS.fetch_add(1, Ordering::SeqCst);
        }
    });

    // With nothing changing, the move is made, and its readings of the accounts are counted:
    // the last of them is the change's own, behind the rows it holds.
    READS.store(0, Ordering::SeqCst);
    moved(first.id).await.assert_redirect_to(&edit);
    assert_eq!(stored(own.id).await?.unwrap().parent_id, Some(first.id));
    let undisturbed = READS.swap(0, Ordering::SeqCst);

    // Pat's role is changed once the next move holds its rows: its look found the parent Pat's
    // to choose, and what it asks again behind the hold does not.
    *DEMOTES.lock().unwrap() = Some((pat.id, "pages_of_all", "pages_of_own"));
    CHANGE_READS_AT.store(undisturbed, Ordering::SeqCst);
    let refused = moved(second.id).await;
    CHANGE_READS_AT.store(usize::MAX, Ordering::SeqCst);
    assert!(
        DEMOTES.lock().unwrap().is_none(),
        "the role was changed while the move was under way"
    );
    refused.assert_redirect_to(&edit);
    assert_eq!(
        errors(app, &refused, &edit).await["parent"],
        "Choose one of the options for Parent."
    );
    assert_eq!(stored(own.id).await?.unwrap().parent_id, Some(first.id));

    Ok(())
}

/// The cases above, one after the other: they share the one place a test can act inside a
/// request, and what is armed for one must not go off in the other.
#[laravel::test(app = with_an_entry_that_is_changed_meanwhile)]
async fn what_changed_meanwhile_is_not_undone_by_a_save(app: Application) -> laravel::Result<()> {
    a_body_kept_as_stored_is_not_put_back_once_the_entry_was_cleaned(&app).await?;
    a_page_moved_meanwhile_is_not_moved_back_by_a_form_drawn_before(&app).await?;
    a_parent_the_person_is_no_longer_shown_once_the_move_holds_it_is_refused(&app).await
}

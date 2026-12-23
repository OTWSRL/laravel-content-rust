//! What lets a request into the admin and onto a screen is asked again by the change it makes,
//! once the change holds its rows: not only what the entry asks of its writer.

mod common;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use common::*;
use laravel::db;
use laravel::testing::prelude::*;
use laravel::testing::{TestRequest, TestResponse};
use otwdesign_content::{Entry, Kind, Status};
use spatie_permission::{PermissionConfig, PermissionRegistrar};

/// The role the test's account holds, and the capabilities it starts each round with.
const ROLE: &str = "desk";
const HELD: [&str; 4] = ["access_admin", "edit_posts", "delete_posts", "publish_posts"];

/// How many times the accounts were read since the count was last set to nothing.
static READS: AtomicUsize = AtomicUsize::new(0);
/// The reading of the accounts after which the capability in [`TAKE`] is taken. Zero is never.
static TAKES_AT: AtomicUsize = AtomicUsize::new(0);
/// Whether that reading has been made, and the capability is still to be taken.
static ARMED: AtomicBool = AtomicBool::new(false);
/// The capability the role loses then.
static TAKE: Mutex<Option<&'static str>> = Mutex::new(None);

/// A host whose Spatie registrar has a `before` callback that decides nothing. It is the one
/// place a test can act between a change's reading of the account and its asking what the
/// account holds: the callback runs at each asking, and takes a capability from the role when
/// it is told to, as a manager's save of the role would at that moment.
fn with_a_role_that_is_narrowed() -> Application {
    bare()
        .with_services(|app| {
            app.singleton(|app| async move {
                let config = app.config().section::<PermissionConfig>().clone();

                Ok(PermissionRegistrar::new(config)?.before(|_| async move {
                    if ARMED.swap(false, Ordering::SeqCst) {
                        let taken = TAKE.lock().unwrap().take();
                        if let Some(capability) = taken {
                            let registrar = laravel::resolve::<PermissionRegistrar>().await?;
                            let role = registrar.find_role(ROLE, "web", None).await?;
                            registrar.role(&role).await?.revoke_permission_to(capability).await?;
                        }
                    }

                    Ok(None)
                }))
            });
        })
        .create()
}

/// Sends `sent` with nothing changing under it, and counts how often it reads the accounts: the
/// last of those readings is the change's own, behind its rows. Then sends `again` with `taken`
/// taken from the role right after that reading, before the change asks what the account holds.
async fn narrowed(
    session: &TestResponse,
    sent: TestRequest,
    again: TestRequest,
    taken: &'static str,
    what: &str,
) -> laravel::Result<TestResponse> {
    role_with(ROLE, &HELD).await?;
    TAKES_AT.store(0, Ordering::SeqCst);
    READS.store(0, Ordering::SeqCst);
    let first = sent.with_cookies_from(session).await;
    assert!(
        first.status().is_success() || first.status().is_redirection(),
        "{what}: with nothing taken the change is made ({})",
        first.status()
    );
    let readings = READS.swap(0, Ordering::SeqCst);
    assert!(readings >= 2, "{what}: the change reads the account again ({readings})");

    *TAKE.lock().unwrap() = Some(taken);
    TAKES_AT.store(readings, Ordering::SeqCst);
    let answered = again.with_cookies_from(session).await;
    TAKES_AT.store(0, Ordering::SeqCst);
    assert!(
        TAKE.lock().unwrap().is_none() && !ARMED.load(Ordering::SeqCst),
        "{what}: {taken} was taken while the request was under way"
    );
    // The role as it was, for the next round. A refused change took the taking back with it.
    role_with(ROLE, &HELD).await?;

    Ok(answered)
}

/// The admin asks `access_admin` and the screen's capability when a request arrives. A change
/// that waited for its rows asks both again behind them, with the entry's own rules: a role
/// narrowed in between no longer changes anything through a request that was already in.
#[laravel::test(app = with_a_role_that_is_narrowed)]
async fn a_change_asks_again_what_let_it_into_the_admin_and_onto_the_screen(app: Application) -> laravel::Result<()> {
    role_with(ROLE, &HELD).await?;
    let pat = account_as("Pat", ROLE).await?;
    let session = enter(&app, "Pat").await;
    db::listen(|query| {
        let sql = query.sql.to_lowercase();
        if sql.starts_with("select") && sql.contains("accounts") {
            let reading = READS.fetch_add(1, Ordering::SeqCst) + 1;
            if reading == TAKES_AT.load(Ordering::SeqCst) {
                ARMED.store(true, Ordering::SeqCst);
            }
        }
    });
    let at = moment("2026-12-01T00:00:00Z");
    let own = plant(Kind::Post, &pat, "Pat's draft", Status::Draft, at).await?;
    let edit = format!("/admin/posts/{}/edit", own.id);
    let direct = format!("/admin/direct/posts/{}", own.id);
    let put = |path: &str, title: &str| app.put(path).form(form(&[("title", title), ("status", "draft")]));
    let added = |path: &str, title: &str| app.post(path).form(form(&[("title", title), ("status", "draft")]));
    let trash = |path: &str, id: i64| {
        app.post(path)
            .form([("action", "trash".to_owned()), ("ids[]", id.to_string())])
    };
    let count = async || Entry::query().count().await;

    // The door into the admin, at an add and at a save, through the admin and straight at the
    // resource.
    for (number, path) in ["/admin/posts", "/admin/direct/posts"].into_iter().enumerate() {
        let before = count().await? + 1;
        let (early, late) = (format!("Added in time {number}"), format!("Added late {number}"));
        narrowed(
            &session,
            added(path, &early),
            added(path, &late),
            "access_admin",
            "add",
        )
        .await?
        .assert_forbidden();
        assert_eq!(count().await?, before, "{path}");
        assert_eq!(Entry::query().filter(Entry::title.eq(late)).count().await?, 0);
    }
    for path in [&edit, &direct] {
        narrowed(
            &session,
            put(path, "Saved in time"),
            put(path, "Saved late"),
            "access_admin",
            "save",
        )
        .await?
        .assert_forbidden();
        assert_eq!(stored(own.id).await?.unwrap().title, "Saved in time", "{path}");
    }

    // The bulk actions sit on the list: they ask the door into the admin, the list's capability
    // and their own. Each one taken alone refuses the action, with the other two still held.
    for path in ["/admin/posts/bulk", "/admin/direct/posts/bulk"] {
        for taken in ["access_admin", "edit_posts", "delete_posts"] {
            let first = plant(Kind::Post, &pat, "Ticked in time", Status::Draft, at).await?;
            let second = plant(Kind::Post, &pat, "Ticked late", Status::Draft, at).await?;
            narrowed(
                &session,
                trash(path, first.id),
                trash(path, second.id),
                taken,
                "bulk",
            )
            .await?
            .assert_forbidden();
            assert_eq!(stored(first.id).await?.unwrap().status, Status::Trash, "{path} {taken}");
            assert_eq!(stored(second.id).await?.unwrap().status, Status::Draft, "{path} {taken}");
        }
    }

    // A capability the change doesn't ask for is taken at the same moment, and the change is
    // made: the refusals above are for what was taken, not for the taking.
    let answered = narrowed(
        &session,
        put(&edit, "Saved before"),
        put(&edit, "Saved though narrowed"),
        "publish_posts",
        "a save of a draft",
    )
    .await?;
    answered.assert_redirect_to(&edit);
    assert_eq!(stored(own.id).await?.unwrap().title, "Saved though narrowed");

    Ok(())
}

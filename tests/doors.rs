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
    // On the heap: a test that asks many of them holds each one's place on its stack.
    Box::pin(narrowed_from(session, sent, again, &HELD, taken, what)).await
}

/// The same, for a role that starts each round holding `held`.
async fn narrowed_from(
    session: &TestResponse,
    sent: TestRequest,
    again: TestRequest,
    held: &[&str],
    taken: &'static str,
    what: &str,
) -> laravel::Result<TestResponse> {
    role_with(ROLE, held).await?;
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
    role_with(ROLE, held).await?;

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
        narrowed(&session, added(path, &early), added(path, &late), "access_admin", "add")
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

    // What is kept of a form while somebody types: the same two doors, and the entry's own rule behind them.
    let typed = |title: &str, body: &str| {
        app.post(format!("/admin/posts/{}/autosave", own.id))
            .header("accept", "application/json")
            .form(form(&[("title", title), ("body", body), ("excerpt", "")]))
    };
    let kept = async || -> laravel::Result<Vec<String>> { db::table("content_autosaves").pluck("title").await };
    for taken in ["access_admin", "edit_posts"] {
        let answered = narrowed(
            &session,
            typed("Typed in time", ""),
            typed("Typed late", ""),
            taken,
            "autosave",
        );
        answered.await?.assert_forbidden();
        assert_eq!(kept().await?, ["Typed in time"], "{taken}");
    }
    // And what makes a draft of it.
    let typed_anew = |form: char, title: &str| {
        app.post("/admin/posts/autosave")
            .header("accept", "application/json")
            .json(serde_json::json!({
                "form": String::from(form).repeat(32),
                "values": { "title": title, "body": "", "excerpt": "" },
            }))
    };
    let (early, late) = (typed_anew('a', "Begun in time"), typed_anew('b', "Begun late"));
    narrowed(&session, early, late, "access_admin", "a new draft")
        .await?
        .assert_forbidden();
    for (title, there) in [("Begun in time", 1), ("Begun late", 0)] {
        assert_eq!(
            Entry::query().filter(Entry::title.eq(title)).count().await?,
            there,
            "{title}"
        );
    }

    // The bulk actions sit on the list: they ask the door into the admin, the list's capability
    // and their own. Each one taken alone refuses the action, with the other two still held.
    for path in ["/admin/posts/bulk", "/admin/direct/posts/bulk"] {
        for taken in ["access_admin", "edit_posts", "delete_posts"] {
            let first = plant(Kind::Post, &pat, "Ticked in time", Status::Draft, at).await?;
            let second = plant(Kind::Post, &pat, "Ticked late", Status::Draft, at).await?;
            narrowed(&session, trash(path, first.id), trash(path, second.id), taken, "bulk")
                .await?
                .assert_forbidden();
            assert_eq!(stored(first.id).await?.unwrap().status, Status::Trash, "{path} {taken}");
            assert_eq!(
                stored(second.id).await?.unwrap().status,
                Status::Draft,
                "{path} {taken}"
            );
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

    // What lets a body through as it was written is such a right too. The admin filters a body,
    // or doesn't, by what the account held when the request arrived, and a review showed the
    // change storing it by that: an editor made an author while their save waited still
    // published a script. A body that came through on `unfiltered_html` is not stored for an
    // account that no longer holds it, at an add or a save, through the admin or straight at
    // the resource.
    let trusted = [&HELD[..], &["unfiltered_html"]].concat();
    let script = "<p>Kept</p><script>run()</script>";
    let with_body = |title: &str| form(&[("title", title), ("status", "draft"), ("body", script)]);
    for path in [&edit, &direct] {
        let answered = narrowed_from(
            &session,
            app.put(path).form(with_body("Written while trusted")),
            app.put(path).form(with_body("Written as trust was taken")),
            &trusted,
            "unfiltered_html",
            "a save with a script in it",
        )
        .await?;
        answered.assert_forbidden();
        let kept = stored(own.id).await?.unwrap();
        // The first save, made while the account held the right, stands as it was written.
        assert_eq!(
            (kept.title.as_str(), kept.body.as_str()),
            ("Written while trusted", script),
            "{path}"
        );
    }
    for (number, path) in ["/admin/posts", "/admin/direct/posts"].into_iter().enumerate() {
        let (early, late) = (
            format!("Script added in time {number}"),
            format!("Script added late {number}"),
        );
        narrowed_from(
            &session,
            app.post(path).form(with_body(&early)),
            app.post(path).form(with_body(&late)),
            &trusted,
            "unfiltered_html",
            "an add with a script in it",
        )
        .await?
        .assert_forbidden();
        assert_eq!(
            Entry::query().filter(Entry::title.eq(early)).count().await?,
            1,
            "{path}"
        );
        assert_eq!(Entry::query().filter(Entry::title.eq(late)).count().await?, 0, "{path}");
    }
    // Kept beside the entry it would be restored from there: it is stored as it was written for nobody who may no
    // longer write it.
    Box::pin(narrowed_from(
        &session,
        typed("Typed while trusted", "<p>1</p><script>run()</script>"),
        typed("Typed as trust was taken", "<p>2</p><script>run()</script>"),
        &trusted,
        "unfiltered_html",
        "an autosave with a script in it",
    ))
    .await?
    .assert_forbidden();
    assert_eq!(kept().await?, ["Typed while trusted"]);
    // A bulk action stores no body, and is not refused for it.
    let ticked = plant(Kind::Post, &pat, "Ticked while trusted", Status::Draft, at).await?;
    let later = plant(Kind::Post, &pat, "Ticked as trust was taken", Status::Draft, at).await?;
    narrowed_from(
        &session,
        trash("/admin/posts/bulk", ticked.id),
        trash("/admin/posts/bulk", later.id),
        &trusted,
        "unfiltered_html",
        "a bulk action",
    )
    .await?
    .assert_redirect();
    assert_eq!(stored(later.id).await?.unwrap().status, Status::Trash);
    // The control: the same person, without the right from the start, sends the same body, and
    // it is stored filtered. And someone who never held it loses nothing when it is "taken".
    // (Another body than the one stored: a body sent back exactly as it is stored is passed on
    // as it is, whoever sends it, which the README says.)
    let registrar = laravel::resolve::<PermissionRegistrar>().await?;
    let role = registrar.find_role(ROLE, "web", None).await?;
    registrar
        .role(&role)
        .await?
        .revoke_permission_to("unfiltered_html")
        .await?;
    assert!(!held_by_role(ROLE).await?.contains(&"unfiltered_html".to_owned()));
    let other = |title: &str| {
        form(&[
            ("title", title),
            ("status", "draft"),
            ("body", "<p>Other</p><script>other()</script>"),
        ])
    };
    app.put(&edit)
        .with_cookies_from(&session)
        .form(other("Written without the right"))
        .await
        .assert_redirect_to(&edit);
    let kept = stored(own.id).await?.unwrap();
    assert_eq!(kept.title, "Written without the right");
    assert!(
        kept.body.contains("Other") && !kept.body.contains("script"),
        "{}",
        kept.body
    );
    let answered = narrowed(
        &session,
        app.put(&edit).form(other("Filtered before")),
        app.put(&edit).form(other("Filtered, nothing to lose")),
        "unfiltered_html",
        "a save that was filtered",
    )
    .await?;
    answered.assert_redirect_to(&edit);
    assert_eq!(stored(own.id).await?.unwrap().title, "Filtered, nothing to lose");

    Ok(())
}

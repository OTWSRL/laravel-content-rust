//! A change the database ends is run again from the start, up to three times, and a change the
//! database goes on ending has changed nothing, and its sender is told to send it again.

mod common;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::*;
use laravel::config::database::{ConnectionConfig, Database};
use laravel::db;
use laravel::testing::TestRequest;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use spatie_permission::{PermissionConfig, PermissionRegistrar};

/// How many tries of the change under way the database is still to end.
static ENDS: AtomicUsize = AtomicUsize::new(0);
/// How many times the accounts were read since the count was last set to nothing.
static READS: AtomicUsize = AtomicUsize::new(0);
/// The reading of the accounts that is a change's own, behind its rows: a request reads them
/// that many times when nothing ends it. Before that reading the request is still on its way
/// in, and nothing is ended.
static CHANGE_READS_AT: AtomicUsize = AtomicUsize::new(0);

/// The transaction that holds the right to write to the file the two extra connections share.
static WRITER: Mutex<Option<db::Transaction<'static>>> = Mutex::new(None);

/// The error SQLite gives a writer while another connection is writing: the kind of refusal a
/// database makes when it ends a change, and one the framework tries a transaction again for.
///
/// It is the database's own error and nothing made up here. The host has two more connections
/// to one file of its own. The first writes inside a transaction that is kept open, so it has
/// the right to write; the second asks for it, and is refused.
async fn ended_by_the_database() -> laravel::Error {
    let held = WRITER.lock().unwrap().is_some();
    if !held {
        let mut writer = db::connection("writes")
            .expect("the host has the connection")
            .begin()
            .await
            .expect("a transaction begins");
        writer
            .query("create table if not exists marks (mark integer)")
            .statement()
            .await
            .expect("the first connection writes");
        *WRITER.lock().unwrap() = Some(writer);
    }

    db::connection("waits")
        .expect("the host has the connection")
        .query("create table marks_of_another (mark integer)")
        .statement()
        .await
        .expect_err("the second connection is refused the right to write")
}

/// A host whose Spatie registrar has a `before` callback that decides nothing, and that the
/// database can be made to end: the callback runs inside a change, when the change asks what
/// the account holds, and hands the change the database's refusal as many times as it is told.
fn with_a_database_that_ends_changes() -> Application {
    // One file, in the folder cargo gives a crate's tests for such things: a run leaves it
    // there, and the next uses it again.
    let file = format!("{}/a-change-the-database-ends.sqlite", env!("CARGO_TARGET_TMPDIR"));

    bare()
        .with_config(move |config, _| {
            let database = config.section_mut::<Database>();
            for name in ["writes", "waits"] {
                database.add_connection(
                    name,
                    ConnectionConfig::new(format!("sqlite://{file}?mode=rwc&busy_timeout=1")),
                );
            }
        })
        .with_services(|app| {
            app.singleton(|app| async move {
                let config = app.config().section::<PermissionConfig>().clone();

                Ok(PermissionRegistrar::new(config)?.before(|_| async move {
                    // Inside the change only: once it has read the account again.
                    let in_the_change = READS.load(Ordering::SeqCst) >= CHANGE_READS_AT.load(Ordering::SeqCst);
                    let ends = ENDS.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                        left.checked_sub(usize::from(in_the_change)).filter(|_| in_the_change)
                    });
                    if ends.is_ok_and(|before| before > 0) {
                        return Err(ended_by_the_database().await);
                    }

                    Ok(None)
                }))
            });
        })
        .create()
}

/// The database ends a change to break a deadlock, having undone it whole. The change is then
/// run again from the start, reading everything again, and the person is answered by the try
/// that was kept. Three tries are made, and no more: after those the database's refusal is the
/// answer, and nothing was changed.
#[laravel::test(app = with_a_database_that_ends_changes)]
async fn a_change_the_database_ends_is_run_again_up_to_three_times(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        // The refusal handed over is SQLite's. On a server the database ends changes by itself:
        // `tests/concurrency.py` has it end a save and two bulk actions there.
        return Ok(());
    }
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    db::listen(|query| {
        let sql = query.sql.to_lowercase();
        if sql.starts_with("select") && sql.contains("accounts") {
            READS.fetch_add(1, Ordering::SeqCst);
        }
    });
    let at = moment("2026-12-01T00:00:00Z");
    let entry = plant(Kind::Post, &eve, "As it was", Status::Draft, at).await?;
    let other = plant(Kind::Post, &eve, "Another", Status::Draft, at).await?;
    let edit = format!("/admin/posts/{}/edit", entry.id);
    let saved = |title: &str| {
        app.put(&edit)
            .with_cookies_from(&eves)
            .form(form(&[("title", title), ("status", "draft")]))
    };
    let added = |title: &str| {
        app.post("/admin/posts")
            .with_cookies_from(&eves)
            .form(form(&[("title", title), ("status", "draft")]))
    };
    let binned = |id: i64| {
        app.post("/admin/posts/bulk")
            .with_cookies_from(&eves)
            .form([("action", "trash".to_owned()), ("ids[]", id.to_string())])
    };
    // Sends `first` with nothing ending it, and counts how often it reads the accounts: the last
    // of those readings is the change's own. Then sends `again`, of which the database ends
    // `ended` tries, and returns its answer and how many more times it read the accounts.
    let ended = async |ended: usize, first: TestRequest, again: TestRequest| {
        ENDS.store(0, Ordering::SeqCst);
        READS.store(0, Ordering::SeqCst);
        first.await.assert_redirect();
        let undisturbed = READS.swap(0, Ordering::SeqCst);
        CHANGE_READS_AT.store(undisturbed, Ordering::SeqCst);
        ENDS.store(ended, Ordering::SeqCst);
        let answered = again.await;
        let more = READS.swap(0, Ordering::SeqCst) - undisturbed;
        let left = ENDS.swap(0, Ordering::SeqCst);

        (answered, more, left)
    };

    // Ended once, and ended twice: the change is run again each time, and the last try is kept.
    for times in [1, 2] {
        let title = format!("Kept after {times}");
        let (answered, more, left) = ended(times, saved("Saved at once"), saved(&title)).await;
        answered.assert_redirect_to(&edit);
        assert_eq!(left, 0, "the database ended {times} tries");
        assert_eq!(more, times, "each try reads the account again");
        assert_eq!(stored(entry.id).await?.unwrap().title, title);
    }
    // Ended three times: there is no fourth try, and nothing was changed. The database said
    // "not now" each time, which is no error of the site's: the person is sent back to the form
    // and told so, in the words every door uses.
    let in_the_way = "Other changes to the same entries were in the way, and this one was not made. Nothing was \
                      changed: send it again.";
    let (answered, more, left) = ended(3, saved("Saved at once"), saved("Never kept")).await;
    answered.assert_redirect_to(&edit);
    assert_eq!(errors(&app, &answered, &edit).await["_form"], in_the_way);
    assert_eq!((left, more), (0, 2), "three tries were made, and no fourth");
    assert_eq!(stored(entry.id).await?.unwrap().title, "Saved at once");
    // And four would have been ended: the change gave up with one end still to come.
    let (answered, _, left) = ended(4, saved("Saved at once"), saved("Never kept")).await;
    answered.assert_redirect_to(&edit);
    assert_eq!(left, 1);
    assert_eq!(stored(entry.id).await?.unwrap().title, "Saved at once");

    // The same for an add and for a bulk action, which are run by the same rule.
    let (answered, more, left) = ended(2, added("Added at once"), added("Added on the third try")).await;
    answered.assert_redirect();
    assert_eq!((left, more), (0, 2));
    assert_eq!(
        Entry::query()
            .filter(Entry::title.eq("Added on the third try"))
            .count()
            .await?,
        1
    );
    let (answered, more, left) = ended(2, binned(other.id), binned(entry.id)).await;
    answered.assert_redirect();
    assert_eq!((left, more), (0, 2));
    assert_eq!(stored(entry.id).await?.unwrap().status, Status::Trash);
    let (answered, _, _) = ended(3, added("Added before"), added("Never added")).await;
    answered.assert_redirect_to("/admin/posts/new");
    assert_eq!(errors(&app, &answered, "/admin/posts/new").await["_form"], in_the_way);
    assert_eq!(Entry::query().filter(Entry::title.eq("Never added")).count().await?, 0);
    // A bulk action says it where its notices are said, and has moved nothing.
    let another = plant(Kind::Post, &eve, "Not moved", Status::Draft, at).await?;
    let (answered, more, left) = ended(3, binned(other.id), binned(another.id)).await;
    answered.assert_redirect_to("/admin/posts");
    assert_eq!((left, more), (0, 2));
    let said = notice(&app, &answered, "/admin/posts").await;
    assert_eq!(said["message"], in_the_way);
    assert_eq!(said["kind"], "error");
    assert_eq!(stored(another.id).await?.unwrap().status, Status::Draft);

    Ok(())
}

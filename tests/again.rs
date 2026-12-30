//! A change the database ends is run again from the start, up to five times, and a change the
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

/// The error SQLite gives a writer that shares its cache with another connection while that one is writing: a refusal it
/// makes at once, and one that a change is made again for.
///
/// It is the database's own error and nothing made up here. The host has more connections
/// to one file of its own. The first writes inside a transaction that is kept open, so it has
/// the right to write; the second asks for it, and is refused. One that shares nothing is refused as well, after it has
/// waited for as long as it is told to.
async fn ended_by_the_database() -> laravel::Error {
    let refusal = REFUSAL.load(Ordering::SeqCst);
    match (driver().as_str(), refusal) {
        ("postgres", OUT_OF_TIME) => return a_statement_out_of_time().await,
        ("postgres", _) => return a_lock_given_up_on().await,
        ("mysql" | "mariadb", OUT_OF_TIME) => return a_statement_out_of_time_there().await,
        _ => {}
    }
    let (asks, says) = if refusal == A_LOCK_WAIT {
        ("waits", "5")
    } else {
        ("shares", "262")
    };
    let asks = db::connection(asks).expect("the host has the connection");
    let held = WRITER.lock().unwrap().is_some();
    if !held {
        // Both that ask are there by the time somebody writes: to connect is refused as well.
        for name in ["waits", "shares"] {
            let other = db::connection(name).expect("the host has the connection");
            other.query("select 1").select().await.expect("nobody writes yet");
        }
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

    let refused = asks
        .query("create table marks_of_another (mark integer)")
        .statement()
        .await
        .expect_err("the second connection is refused the right to write");
    let said = refused
        .downcast_ref::<db::DatabaseError>()
        .and_then(db::DatabaseError::as_server_error);
    assert_eq!(said.and_then(|said| said.code.as_deref()), Some(says), "{refused}");
    if refusal == IN_ANOTHER {
        return OfALibrary(refused.into()).into();
    }

    refused
}

/// An error of a library's that sent the statement for the application, with the database's inside.
#[derive(Debug)]
struct OfALibrary(Box<dyn std::error::Error + Send + Sync>);

impl std::fmt::Display for OfALibrary {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the library's own words")
    }
}

impl std::error::Error for OfALibrary {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.0)
    }
}

/// A lock two sessions of PostgreSQL ask for by this number, and nothing else does.
const A_LOCK: i64 = 7_231_223_001;

/// The error PostgreSQL gives a statement that waited for a lock longer than `lock_timeout`
/// allows, which is its "not now" where an operator set that limit (SQLSTATE `55P03`).
///
/// It is the server's own error. The host has two more connections to the server's `postgres`
/// database. The first takes a lock by a number, in a transaction that is kept open; the
/// second allows itself fifty milliseconds to get the same lock, and is refused.
async fn a_lock_given_up_on() -> laravel::Error {
    let held = WRITER.lock().unwrap().is_some();
    if !held {
        let mut holder = db::connection("writes")
            .expect("the host has the connection")
            .begin()
            .await
            .expect("a transaction begins");
        holder
            .query("select pg_advisory_xact_lock($1)")
            .bind(A_LOCK)
            .select()
            .await
            .expect("the first session takes the lock");
        *WRITER.lock().unwrap() = Some(holder);
    }
    let mut waiter = db::connection("waits")
        .expect("the host has the connection")
        .begin()
        .await
        .expect("a transaction begins");
    waiter
        .query("set local lock_timeout = '50ms'")
        .statement()
        .await
        .expect("the second session sets its limit");

    let refused = waiter
        .query("select pg_advisory_xact_lock($1)")
        .bind(A_LOCK)
        .select()
        .await
        .expect_err("the second session gives up waiting for the lock");
    // Given back at once, for the next time it is asked.
    waiter.rollback().await.expect("the second session's transaction ends");

    refused
}

/// The error PostgreSQL gives a statement that ran longer than `statement_timeout` allows
/// (SQLSTATE `57014`): the limit an operator more often sets than the one on a lock's wait.
///
/// It is the server's own error: a session of its own allows itself fifty milliseconds and
/// asks the server to sleep for two seconds.
async fn a_statement_out_of_time() -> laravel::Error {
    let mut waiter = db::connection("waits")
        .expect("the host has the connection")
        .begin()
        .await
        .expect("a transaction begins");
    waiter
        .query("set local statement_timeout = '50ms'")
        .statement()
        .await
        .expect("the session sets its limit");
    let refused = waiter
        .query("select pg_sleep(2)")
        .select()
        .await
        .expect_err("the statement runs out of time");
    waiter.rollback().await.expect("the session's transaction ends");

    refused
}

/// Which of a database's refusals is handed over next: the lock it gave up waiting for, the statement that ran out of the
/// time allowed, or on SQLite one that it makes at once, as it is and inside the error of a library.
static REFUSAL: AtomicUsize = AtomicUsize::new(A_LOCK_WAIT);
const A_LOCK_WAIT: usize = 0;
const OUT_OF_TIME: usize = 1;
const AT_ONCE: usize = 2;
const IN_ANOTHER: usize = 3;

/// The error MySQL or MariaDB gives a statement that ran longer than an operator allows:
/// MySQL's `max_execution_time` (error 3024), MariaDB's `max_statement_time` (error 1969).
///
/// It is the server's own error. A session of its own, on the tests' server, allows itself
/// fifty milliseconds and asks for a count over the server's own catalogue that takes far
/// longer; the limit is taken off the session again before it goes back to its pool.
async fn a_statement_out_of_time_there() -> laravel::Error {
    let (limit, back) = if driver() == "mysql" {
        (
            "set session max_execution_time = 50",
            "set session max_execution_time = default",
        )
    } else {
        (
            "set session max_statement_time = 0.05",
            "set session max_statement_time = default",
        )
    };
    let mut waiter = db::connection("server")
        .expect("the host has the connection")
        .begin()
        .await
        .expect("a transaction begins");
    waiter
        .query(limit)
        .statement()
        .await
        .expect("the session sets its limit");
    let refused = waiter
        .query(
            "select count(*) from information_schema.columns a, information_schema.columns b, \
             information_schema.columns c, information_schema.columns d",
        )
        .select()
        .await
        .expect_err("the statement runs out of time");
    waiter
        .query(back)
        .statement()
        .await
        .expect("the session's limit is put back");
    waiter.rollback().await.expect("the session's transaction ends");

    refused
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
            // On PostgreSQL the two extra connections go to the server's own `postgres`
            // database: the same server the tests run on, and none of their tables.
            let address = match std::env::var("CONTENT_TEST_DATABASE_URL") {
                Ok(tests) if driver() == "postgres" => match tests.rsplit_once('/') {
                    Some((server, _)) => format!("{server}/postgres"),
                    None => tests,
                },
                _ => format!("sqlite://{file}?mode=rwc&busy_timeout=1"),
            };
            for name in ["writes", "waits", "shares"] {
                let shares = if address.starts_with("sqlite") && name != "waits" {
                    "&cache=shared"
                } else {
                    ""
                };
                database.add_connection(name, ConnectionConfig::new(format!("{address}{shares}")));
            }
            // On MySQL and MariaDB one more goes to the tests' server, by its
            // `information_schema`, which every server has and nothing is written to.
            if let Ok(tests) = std::env::var("CONTENT_TEST_DATABASE_URL")
                && ["mysql", "mariadb"].contains(&driver().as_str())
                && let Some((server, _)) = tests.rsplit_once('/')
            {
                database.add_connection("server", ConnectionConfig::new(format!("{server}/information_schema")));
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
/// that was kept. Five tries are made, and no more: after those the database's refusal is the
/// answer, and nothing was changed.
#[laravel::test(app = with_a_database_that_ends_changes)]
async fn a_change_the_database_ends_is_run_again_up_to_five_times(app: Application) -> laravel::Result<()> {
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
        let first = first.await.status().as_u16();
        assert!([200, 302].contains(&first), "{first}");
        let undisturbed = READS.swap(0, Ordering::SeqCst);
        CHANGE_READS_AT.store(undisturbed, Ordering::SeqCst);
        ENDS.store(ended, Ordering::SeqCst);
        let answered = again.await;
        let more = READS.swap(0, Ordering::SeqCst) - undisturbed;
        let left = ENDS.swap(0, Ordering::SeqCst);

        (answered, more, left)
    };

    let in_the_way = "Other changes to the same entries were in the way, and this one was not made. Nothing was \
                      changed: send it again.";
    if ["mysql", "mariadb"].contains(&driver().as_str()) {
        // A statement that ran out of the time an operator allows (MySQL's `max_execution_time`,
        // MariaDB's `max_statement_time`): told as the "not now" it is, at each door, and not
        // tried again: the time allowed was spent once. (A deadlock and a lock given up on are these servers' own to make:
        // `tests/concurrency.py` has them end a save and two bulk actions for real.)
        REFUSAL.store(OUT_OF_TIME, Ordering::SeqCst);
        let (answered, more, left) = ended(1, saved("Saved at once"), saved("Never kept")).await;
        answered.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &answered, &edit).await["_form"], in_the_way);
        assert_eq!((left, more), (0, 0), "one try was made, and no second");
        assert_eq!(stored(entry.id).await?.unwrap().title, "Saved at once");
        let (answered, _, _) = ended(1, added("Added before"), added("Never added")).await;
        answered.assert_redirect_to("/admin/posts/new");
        assert_eq!(errors(&app, &answered, "/admin/posts/new").await["_form"], in_the_way);
        assert_eq!(Entry::query().filter(Entry::title.eq("Never added")).count().await?, 0);
        let (answered, _, _) = ended(1, binned(other.id), binned(entry.id)).await;
        answered.assert_redirect_to("/admin/posts");
        assert_eq!(notice(&app, &answered, "/admin/posts").await["message"], in_the_way);
        assert_eq!(stored(entry.id).await?.unwrap().status, Status::Draft);

        return Ok(());
    }
    if driver() == "postgres" {
        // A statement that ran out of the time `statement_timeout` allows: told as "not now", and
        // not tried again.
        REFUSAL.store(OUT_OF_TIME, Ordering::SeqCst);
        let (answered, more, left) = ended(1, saved("Saved at once"), saved("Never kept")).await;
        answered.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &answered, &edit).await["_form"], in_the_way);
        assert_eq!((left, more), (0, 0), "one try was made, and no second");
        assert_eq!(stored(entry.id).await?.unwrap().title, "Saved at once");
        REFUSAL.store(A_LOCK_WAIT, Ordering::SeqCst);
        // PostgreSQL's word for a lock it gave up waiting for, which it says only where an
        // operator set `lock_timeout`. It is told as the "not now" it is, at each door, and it is
        // not tried again, since the wait the operator allowed has been spent once.
        let (answered, more, left) = ended(1, saved("Saved at once"), saved("Never kept")).await;
        answered.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &answered, &edit).await["_form"], in_the_way);
        assert_eq!((left, more), (0, 0), "one try was made, and no second");
        assert_eq!(stored(entry.id).await?.unwrap().title, "Saved at once");
        let (answered, _, _) = ended(1, added("Added before"), added("Never added")).await;
        answered.assert_redirect_to("/admin/posts/new");
        assert_eq!(errors(&app, &answered, "/admin/posts/new").await["_form"], in_the_way);
        assert_eq!(Entry::query().filter(Entry::title.eq("Never added")).count().await?, 0);
        let (answered, _, _) = ended(1, binned(other.id), binned(entry.id)).await;
        answered.assert_redirect_to("/admin/posts");
        assert_eq!(notice(&app, &answered, "/admin/posts").await["message"], in_the_way);
        assert_eq!(stored(entry.id).await?.unwrap().status, Status::Draft);
        WRITER.lock().unwrap().take();

        return Ok(());
    }

    // A writer that SQLite had wait for as long as it may, and then refused, isn't made to wait once more.
    let (answered, more, left) = ended(1, saved("Saved at once"), saved("Never kept")).await;
    answered.assert_redirect_to(&edit);
    assert_eq!(errors(&app, &answered, &edit).await["_form"], in_the_way);
    assert_eq!((left, more), (0, 0), "one try was made, and no second");
    assert_eq!(stored(entry.id).await?.unwrap().title, "Saved at once");
    // What it refuses at once is another matter, also where a library sent the statement and has an error of its own.
    REFUSAL.store(IN_ANOTHER, Ordering::SeqCst);
    let (answered, more, left) = ended(1, saved("Saved at once"), saved("Kept behind a library")).await;
    answered.assert_redirect_to(&edit);
    assert_eq!((left, more), (0, 1));
    assert_eq!(stored(entry.id).await?.unwrap().title, "Kept behind a library");
    REFUSAL.store(AT_ONCE, Ordering::SeqCst);

    // Ended once, and ended four times: the change is run again each time, and the last try is kept.
    for times in [1, 4] {
        let title = format!("Kept after {times}");
        let (answered, more, left) = ended(times, saved("Saved at once"), saved(&title)).await;
        answered.assert_redirect_to(&edit);
        assert_eq!(left, 0, "the database ended {times} tries");
        assert_eq!(more, times, "each try reads the account again");
        assert_eq!(stored(entry.id).await?.unwrap().title, title);
    }
    // Ended five times: there is no sixth try, and nothing was changed. The database said
    // "not now" each time, which is no error of the site's: the person is sent back to the form
    // and told so, in the words every door uses.
    let (answered, more, left) = ended(5, saved("Saved at once"), saved("Never kept")).await;
    answered.assert_redirect_to(&edit);
    assert_eq!(errors(&app, &answered, &edit).await["_form"], in_the_way);
    assert_eq!((left, more), (0, 4), "five tries were made, and no sixth");
    assert_eq!(stored(entry.id).await?.unwrap().title, "Saved at once");
    // And six would have been ended: the change gave up with one end still to come.
    let (answered, _, left) = ended(6, saved("Saved at once"), saved("Never kept")).await;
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
    let (answered, _, _) = ended(5, added("Added before"), added("Never added")).await;
    answered.assert_redirect_to("/admin/posts/new");
    assert_eq!(errors(&app, &answered, "/admin/posts/new").await["_form"], in_the_way);
    assert_eq!(Entry::query().filter(Entry::title.eq("Never added")).count().await?, 0);
    // What is typed is kept by a change of its own, which is run again by the same rule: nobody sends it a second time.
    let typed = |title: &str| {
        app.post(format!("/admin/posts/{}/autosave", other.id))
            .with_cookies_from(&eves)
            .header("accept", "application/json")
            .json(serde_json::json!({ "values": { "title": title, "body": "", "excerpt": "" } }))
    };
    let kept = async || db::table("content_autosaves").value::<String>("title").await;
    db::table("content_entries")
        .filter(db::col("id").eq(other.id))
        .update(db::values! { status: "draft", trashed_status: None::<String> })
        .await?;
    for times in [1, 2] {
        let title = format!("Typed, and kept after {times}");
        let (answered, more, left) = ended(times, typed("Typed at once"), typed(&title)).await;
        answered.assert_ok();
        assert_eq!(left, 0, "the database ended {times} tries");
        assert!(more >= times, "each try reads the account again");
        assert_eq!(kept().await?.as_deref(), Some(&*title));
    }
    let (answered, _, left) = ended(5, typed("Typed at once"), typed("Never kept")).await;
    assert_eq!((answered.status().as_u16(), left), (422, 0));
    assert_eq!(kept().await?.as_deref(), Some("Typed at once"));
    // A bulk action says it where its notices are said, and has moved nothing.
    let another = plant(Kind::Post, &eve, "Not moved", Status::Draft, at).await?;
    let (answered, more, left) = ended(5, binned(other.id), binned(another.id)).await;
    answered.assert_redirect_to("/admin/posts");
    assert_eq!((left, more), (0, 4));
    let said = notice(&app, &answered, "/admin/posts").await;
    assert_eq!(said["message"], in_the_way);
    assert_eq!(said["kind"], "error");
    assert_eq!(stored(another.id).await?.unwrap().status, Status::Draft);

    Ok(())
}

//! A body the admin's filter wrote is safe only as the filter wrote it: cut inside a tag, the
//! tag is left open, and the same person's next text finishes it with a handler of their own.
//! A database can store something else than it was sent. So an add and a save read the body
//! back from the row, inside their own transaction, and are undone where the row holds
//! anything else.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::config::database::Database;
use laravel::db::{self, SqlSafeStr, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};

/// Whether the tests run on MySQL or MariaDB.
fn mysql_or_mariadb() -> bool {
    matches!(driver().as_str(), "mysql" | "mariadb")
}

/// The host with `first` run on every connection of its pool as it opens, on MySQL and MariaDB.
fn opened_with(first: &'static [&'static str]) -> Application {
    bare()
        .with_config(move |config, _| {
            for connection in config.section_mut::<Database>().connections.values_mut() {
                for statement in first.iter().filter(|_| mysql_or_mariadb()) {
                    connection.init_sql.push(statement.into_sql_str());
                }
            }
        })
        .create()
}

/// Every connection outside strict mode, as a server whose owner switched it off hands them out.
fn loose() -> Application {
    opened_with(&["set session sql_mode = ''"])
}

/// Every connection says it speaks `latin1`, in strict mode: the server then keeps other
/// characters than it was sent for every letter that is not plain, without an error.
fn in_latin1() -> Application {
    opened_with(&["set names latin1"])
}

/// Every connection speaks `utf8mb3`, outside strict mode: it can't carry an emoji, and MariaDB
/// stores the text up to it.
fn in_utf8mb3() -> Application {
    opened_with(&["set names utf8mb3", "set session sql_mode = ''"])
}

const NOT_AS_WRITTEN: &str = "Body was not saved: the database could not store this text as it was written. It is \
                              too long for where it is kept, or has a character that can't be kept there, and \
                              formatted text that is cut short or changed isn't safe to show.";

/// Every statement run since the last look.
#[derive(Clone, Default)]
struct Statements(Arc<Mutex<Vec<String>>>);

impl Statements {
    fn listen() -> Self {
        let statements = Self::default();
        let seen = statements.clone();
        db::listen(move |query| {
            seen.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(query.sql.clone());
        });

        statements
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// How many of the statements since the last look read a body's checksum back.
    fn read_back(&self) -> usize {
        self.take()
            .iter()
            .filter(|sql| sql.contains("sha2(") || sql.contains("sha256("))
            .count()
    }
}

/// How many statements read one body back: one on every server, none on SQLite.
fn reads_back() -> usize {
    usize::from(driver() != "sqlite")
}

/// A body the filter passes as it is written, so that what is stored can be compared with it.
const WRITTEN: &str = "<p>Read <strong>more</strong></p>";
const KEPT: &str = "<p>As it was</p>";
/// A body with a letter that is not plain: what a connection in `latin1` hands on as two others.
const ACCENTED: &str = "<p>Caf\u{e9} <a href=\"/menu\" rel=\"noopener noreferrer\">menu</a></p>";
/// A body with an emoji inside a tag: where a connection in `utf8mb3` ends it.
const EMOJI: &str = "<p><a href=\"/x\" title=\"more \u{1f600} here\" rel=\"noopener noreferrer\">on</a></p>";

async fn add(app: &Application, session: &TestResponse, title: &str, body: &str) -> TestResponse {
    app.post("/admin/posts")
        .with_cookies_from(session)
        .form(form(&[("title", title), ("status", "draft"), ("body", body)]))
        .await
}

async fn save(app: &Application, session: &TestResponse, id: i64, title: &str, body: &str) -> TestResponse {
    app.put(format!("/admin/posts/{id}/edit"))
        .with_cookies_from(session)
        .form(form(&[("title", title), ("status", "draft"), ("body", body)]))
        .await
}

/// A draft of `author`'s whose body is [`KEPT`].
async fn with_a_body(author: &Account, title: &str) -> laravel::Result<i64> {
    let entry = plant(Kind::Post, author, title, Status::Draft, moment("2026-12-01T00:00:00Z")).await?;
    db::table(TABLE)
        .filter(db::col("id").eq(entry.id))
        .update(values! { body: KEPT })
        .await?;

    Ok(entry.id)
}

async fn titled(title: &str) -> laravel::Result<Option<Entry>> {
    Entry::query().filter(Entry::title.eq(title)).first().await
}

/// A body the filter wrote is read back once, on the transaction that wrote it; what the filter
/// did not write is not. And outside strict mode a body that fits is stored like anywhere else:
/// nothing is refused for what a server might do.
#[laravel::test(app = loose)]
async fn a_filtered_body_is_read_back_where_it_was_written(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let own = with_a_body(&people.author, "Art's draft").await?;
    let edit = format!("/admin/posts/{own}/edit");
    let statements = Statements::listen();

    // An author's HTML is filtered: an add and a save each read the body back once.
    for round in 0..2 {
        let title = format!("Art adds {round}");
        statements.take();
        add(&app, &arts, &title, WRITTEN).await.assert_redirect();
        assert_eq!(statements.read_back(), reads_back(), "round {round}");
        assert_eq!(titled(&title).await?.expect("the add is stored").body, WRITTEN);
    }
    statements.take();
    save(&app, &arts, own, "Art saves", WRITTEN)
        .await
        .assert_redirect_to(&edit);
    assert_eq!(statements.read_back(), reads_back());
    let now = stored(own).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Art saves", WRITTEN));

    // What the filter did not write is stored as ever, and nothing is read back for it: a body
    // sent back as the entry holds it, no body at all, and an editor's own HTML.
    let kept = with_a_body(&people.author, "Art's other draft").await?;
    statements.take();
    save(&app, &arts, kept, "Only the title", KEPT)
        .await
        .assert_redirect_to(format!("/admin/posts/{kept}/edit"));
    let now = stored(kept).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Only the title", KEPT));
    add(&app, &arts, "Art adds nothing", "").await;
    assert!(titled("Art adds nothing").await?.is_some());
    add(&app, &eves, "Eve adds", WRITTEN).await;
    assert_eq!(titled("Eve adds").await?.expect("the editor's add").body, WRITTEN);
    save(&app, &eves, kept, "Eve saves", WRITTEN).await;
    let now = stored(kept).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Eve saves", WRITTEN));
    assert_eq!(statements.read_back(), 0, "none of the four was read back");

    Ok(())
}

/// A connection that hands the server other characters than the body's: the row then holds
/// something else than was written, in strict mode and with no error. The add is undone and the
/// row removed; the save is undone, title and all, and the body the row held is put back.
///
/// On MySQL. MariaDB refuses this package's own comparisons on such a connection (`utf8mb4_bin`
/// is no collation of `latin1`), so nothing of Posts and Pages works there to begin with; its
/// turn is the test after this one.
#[laravel::test(app = in_latin1)]
async fn a_body_the_row_does_not_hold_as_written_is_not_kept(app: Application) -> laravel::Result<()> {
    if driver() == "mariadb" {
        return Ok(());
    }
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let own = with_a_body(&people.author, "Art's draft").await?;
    let edit = format!("/admin/posts/{own}/edit");
    let statements = Statements::listen();

    statements.take();
    let answered = add(&app, &arts, "Art adds", ACCENTED).await;
    let ran = statements.take();
    if mysql_or_mariadb() {
        answered.assert_redirect_to("/admin/posts/new");
        assert_eq!(
            errors(&app, &answered, "/admin/posts/new").await["body"],
            NOT_AS_WRITTEN
        );
        assert!(titled("Art adds").await?.is_none(), "nothing of the add is stored");
        // The row is removed by its key before the transaction is ended: a table whose engine
        // undoes nothing would keep it otherwise.
        assert!(
            ran.iter().any(|sql| sql.to_lowercase().starts_with("delete from")),
            "{ran:?}"
        );
    } else {
        assert_eq!(titled("Art adds").await?.expect("the add is stored").body, ACCENTED);
    }

    statements.take();
    let answered = save(&app, &arts, own, "Art saves", ACCENTED).await;
    let ran = statements.take();
    let now = stored(own).await?.unwrap();
    if mysql_or_mariadb() {
        answered.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &answered, &edit).await["body"], NOT_AS_WRITTEN);
        assert_eq!((now.title.as_str(), now.body.as_str()), ("Art's draft", KEPT));
        // The body the row held is written back before the transaction is ended.
        let updates = ran
            .iter()
            .filter(|sql| sql.to_lowercase().starts_with("update"))
            .count();
        assert_eq!(updates, 2, "{ran:?}");
        // That the connection does change the text: an editor's, which nobody reads back.
        // Read through the same connection it comes back as it went in, so the row is asked
        // for its length: the accented letter is kept as two characters.
        add(&app, &eves, "Eve adds", ACCENTED).await.assert_redirect();
        let held: Option<i64> = db::default_connection()?
            .query("select char_length(body) from content_entries where title = 'Eve adds'")
            .scalar()
            .await?;
        assert_eq!(held, i64::try_from(ACCENTED.chars().count() + 1).ok());
    } else {
        assert_eq!((now.title.as_str(), now.body.as_str()), ("Art saves", ACCENTED));
    }
    // A body of plain letters is the same in both character sets, and is stored.
    add(&app, &arts, "Art adds plainly", WRITTEN).await.assert_redirect();
    assert_eq!(titled("Art adds plainly").await?.expect("the add").body, WRITTEN);

    Ok(())
}

/// A connection in `utf8mb3`, outside strict mode, can't carry an emoji: MariaDB stores a `?`
/// for each of its four bytes and says nothing, and MySQL refuses the statement. Neither keeps
/// anything of a filtered body: on MariaDB the add is undone, and its row removed first.
#[laravel::test(app = in_utf8mb3)]
async fn a_body_the_connection_cannot_carry_is_not_kept(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let own = with_a_body(&people.author, "Art's draft").await?;
    let statements = Statements::listen();

    statements.take();
    let answered = add(&app, &arts, "Art adds", EMOJI).await;
    let ran = statements.take();
    match driver().as_str() {
        "mariadb" => {
            answered.assert_redirect_to("/admin/posts/new");
            assert_eq!(
                errors(&app, &answered, "/admin/posts/new").await["body"],
                NOT_AS_WRITTEN
            );
            assert!(
                ran.iter().any(|sql| sql.to_lowercase().starts_with("delete from")),
                "the row is removed by its key before the transaction is ended: {ran:?}"
            );
            // That the connection does change the text: an editor's body, which nobody reads back.
            add(&app, &eves, "Eve adds", EMOJI).await.assert_redirect();
            let held = titled("Eve adds").await?.expect("the editor's add").body;
            assert_eq!(held, EMOJI.replace('\u{1f600}', "????"));
        }
        "mysql" => {
            answered.assert_server_error();
        }
        _ => {
            answered.assert_redirect();
            return Ok(());
        }
    }
    assert!(titled("Art adds").await?.is_none(), "nothing of the add is stored");
    // A save is answered with the form or with the server's error; the entry is as it was.
    save(&app, &arts, own, "Art saves", EMOJI).await;
    let now = stored(own).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Art's draft", KEPT));

    Ok(())
}

/// Every connection speaks `utf8mb3`, in strict mode.
fn in_strict_utf8mb3() -> Application {
    opened_with(&["set names utf8mb3", "set session sql_mode = 'STRICT_TRANS_TABLES'"])
}

/// The same connection in strict mode: whatever each server answers, nothing of the body is kept.
#[laravel::test(app = in_strict_utf8mb3)]
async fn in_strict_mode_too_nothing_of_such_a_body_is_kept(app: Application) -> laravel::Result<()> {
    if !mysql_or_mariadb() {
        return Ok(());
    }
    let people = people().await?;
    let arts = enter(&app, "Art").await;
    let own = with_a_body(&people.author, "Art's draft").await?;
    add(&app, &arts, "Art adds", EMOJI).await;
    save(&app, &arts, own, "Art saves", EMOJI).await;
    assert!(titled("Art adds").await?.is_none(), "nothing of the add is stored");
    let now = stored(own).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Art's draft", KEPT));

    Ok(())
}

/// The command for the bodies that were stored before anything checked: it lists the entries
/// whose body ends inside a tag, changes nothing, and says by its exit code whether it found any.
#[laravel::test(app = create)]
async fn the_command_lists_the_entries_whose_body_ends_inside_a_tag(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let none = app.command("content:cut-bodies").await;
    none.assert_exit_code(0);
    none.assert_error_output_contains("0 entries read: no body ends inside a tag.");
    assert_eq!(none.output(), "", "nothing is listed");

    // Fifty entries, so that more than one read is made; three of them were cut.
    let mut cut = Vec::new();
    for at in 0..50 {
        let id = with_a_body(&people.author, &format!("Entry {at}")).await?;
        if at % 20 == 7 {
            db::table(TABLE)
                .filter(db::col("id").eq(id))
                .update(values! { body: "<p>One</p><p><a href=\"/some", title: format!("Cut \u{1b}[31m{at}") })
                .await?;
            cut.push(id);
        }
    }
    let before: Vec<(i64, String, String)> = db::table(TABLE)
        .select(["id", "title", "body"])
        .order_by(db::col("id").asc())
        .get()
        .await?;
    let statements = Statements::listen();
    let found = app.command("content:cut-bodies").await;
    found.assert_exit_code(1);
    for id in &cut {
        found.assert_output_contains(&format!("{id}\tpost\tdraft\t\"Cut \\u{{1b}}[31m"));
    }
    found.assert_error_output_contains("3 of 50 entries have a body that ends inside a tag");
    assert_eq!(found.output().lines().count(), 3, "{}", found.output());
    let ran = statements.take();
    assert_eq!(ran.len(), 4, "fifty entries are read twenty at a time: {ran:?}");
    assert!(
        ran.iter().all(|sql| sql.to_lowercase().starts_with("select")),
        "{ran:?}"
    );
    let after: Vec<(i64, String, String)> = db::table(TABLE)
        .select(["id", "title", "body"])
        .order_by(db::col("id").asc())
        .get()
        .await?;
    assert_eq!(before, after, "it changes nothing");

    Ok(())
}

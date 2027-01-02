//! A body the admin's filter wrote is safe only as the filter wrote it: cut inside a tag, the
//! tag is left open, and the same person's next text finishes it with a handler of their own.
//! A database can store something else than it was sent. So an add and a save read the body
//! back from the row, inside their own transaction, and are undone where the row holds
//! anything else.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::config::database::Database;
use laravel::db::{self, AssertSqlSafe, SqlSafeStr, values};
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

/// Every connection speaks `utf8mb3`, outside strict mode: it can't carry an emoji ([`stored_instead`]).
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

/// Whether a save ran this update. What the history notes in the background, how many versions are kept, is no part of
/// one.
fn is_an_update(sql: &str) -> bool {
    sql.to_lowercase().starts_with("update") && !sql.contains("revisions_kept")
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

/// What the server makes of `body` on a connection that can't carry it, sent by a statement nobody reads back: what it stored
/// instead, or `None` where it refused the statement. The entry holds again what it held.
///
/// MariaDB and MySQL 8.0.19 store a `?` for each byte of an emoji and say nothing, and MySQL 8.4 refuses. What a test expects
/// goes by this answer, so each of them is held to its own here.
async fn stored_instead(id: i64, body: &str) -> laravel::Result<Option<String>> {
    let held = stored(id).await?.unwrap().body;
    let write = async |body: &str| {
        db::table(TABLE)
            .filter(db::col("id").eq(id))
            .update(values! { body: body })
            .await
    };
    let instead = match write(body).await {
        Ok(_) => Some(stored(id).await?.unwrap().body),
        Err(refused) => {
            assert!(
                refused.to_string().contains("utf8mb"),
                "refused for another reason: {refused}"
            );
            None
        }
    };
    write(&held).await?;
    assert_eq!(stored(id).await?.unwrap().body, held);

    let version: Option<String> = db::default_connection()?.query("select version()").scalar().await?;
    let version = version.expect("a server has a version");
    if driver() == "mariadb" || version.starts_with("8.0.19") {
        let without = body.replace('\u{1f600}', "????");
        assert_ne!(without, body, "a body with an emoji is asked about");
        assert_eq!(instead.as_deref(), Some(without.as_str()), "{version}");
    } else if version.starts_with("8.4") {
        assert_eq!(instead, None, "{version}");
    }
    // Another version may do either, and carries the emoji no more than these.
    assert_ne!(instead.as_deref(), Some(body), "{version} carried it");

    Ok(instead)
}

/// A body a change writes is read back once, on the transaction that wrote it, whoever wrote
/// it; a body the change leaves as the row holds it is not, and neither is no body. And outside
/// strict mode a body that fits is stored like anywhere else: nothing is refused for what a
/// server might do.
#[laravel::test(app = loose)]
async fn a_body_is_read_back_where_it_was_written(app: Application) -> laravel::Result<()> {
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

    // Nothing is read back where no body is written: one sent back as the entry holds it, and
    // no body at all.
    let kept = with_a_body(&people.author, "Art's other draft").await?;
    statements.take();
    save(&app, &arts, kept, "Only the title", KEPT)
        .await
        .assert_redirect_to(format!("/admin/posts/{kept}/edit"));
    let now = stored(kept).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Only the title", KEPT));
    add(&app, &arts, "Art adds nothing", "").await;
    assert!(titled("Art adds nothing").await?.is_some());
    assert_eq!(statements.read_back(), 0, "neither was read back");

    // An editor's own HTML is read back like anyone's: at an add, and at a save that changes
    // the body. A save of theirs that leaves the body as the row holds it reads nothing.
    add(&app, &eves, "Eve adds", WRITTEN).await;
    assert_eq!(titled("Eve adds").await?.expect("the editor's add").body, WRITTEN);
    assert_eq!(statements.read_back(), reads_back(), "an editor's add");
    save(&app, &eves, kept, "Eve saves", WRITTEN).await;
    let now = stored(kept).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Eve saves", WRITTEN));
    assert_eq!(
        statements.read_back(),
        reads_back(),
        "an editor's save that changes the body"
    );
    save(&app, &eves, kept, "Eve saves the title", WRITTEN).await;
    assert_eq!(stored(kept).await?.unwrap().title, "Eve saves the title");
    assert_eq!(statements.read_back(), 0, "an editor's save that leaves the body");
    add(&app, &eves, "Eve adds nothing", "").await;
    assert_eq!(statements.read_back(), 0, "an editor's add with no body");

    Ok(())
}

/// A connection that hands the server other characters than the body's: the row then holds
/// something else than was written, in strict mode and with no error. The add is undone and the
/// row removed; the save is undone, title and all, and the body the row held is put back.
#[laravel::test(app = in_latin1)]
async fn a_body_the_row_does_not_hold_as_written_is_not_kept(app: Application) -> laravel::Result<()> {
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
        let updates = ran.iter().filter(|sql| is_an_update(sql)).count();
        assert_eq!(updates, 2, "{ran:?}");
        // An editor's body is read back like anyone's, and refused the same way.
        let answered = add(&app, &eves, "Eve adds", ACCENTED).await;
        answered.assert_redirect_to("/admin/posts/new");
        assert_eq!(
            errors(&app, &answered, "/admin/posts/new").await["body"],
            NOT_AS_WRITTEN
        );
        assert!(
            titled("Eve adds").await?.is_none(),
            "nothing of the editor's add is stored"
        );
        // That the connection does change the text: written by a statement nobody reads back.
        // Read through the same connection it comes back as it went in, so the row is asked
        // for its length: the accented letter is kept as two characters.
        db::table(TABLE)
            .filter(db::col("id").eq(own))
            .update(values! { body: ACCENTED })
            .await?;
        let held: Option<i64> = db::default_connection()?
            .query("select char_length(body) from content_entries where title = 'Art''s draft'")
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

/// The connection that changes what it is sent and says nothing, on the server the tests run on.
fn changing() -> Application {
    if driver() == "mariadb" {
        reads_utf8mb3()
    } else {
        in_latin1()
    }
}

/// What somebody types is kept as they typed it, or it isn't kept, and they hear why: beside an entry, where what was
/// kept before stays, and as the draft a new form becomes.
#[laravel::test(app = changing)]
async fn what_is_typed_is_kept_as_it_was_written_or_not_at_all(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let arts = enter(&app, "Art").await;
    let own = with_a_body(&people.author, "Art's draft").await?;
    let types = async |path: &str, title: &str, body: &str| {
        app.post(path)
            .json(serde_json::json!({
                "form": "0123456789abcdef0123456789abcdef",
                "values": { "title": title, "body": body, "excerpt": "" },
            }))
            .header("accept", "application/json")
            .with_cookies_from(&arts)
            .await
    };
    let beside = format!("/admin/posts/{own}/autosave");
    let odd = if driver() == "mariadb" { EMOJI } else { ACCENTED };
    types(&beside, "Typed", WRITTEN).await.assert_ok();

    let answered = [
        types(&beside, "Typed on", odd).await,
        types("/admin/posts/autosave", "A new one", odd).await,
    ];
    let kept: Vec<String> = db::table("content_autosaves").pluck("title").await?;
    if mysql_or_mariadb() {
        for answer in &answered {
            assert_eq!(answer.status().as_u16(), 422, "{}", answer.text());
            assert_eq!(answer.json()["errors"]["body"][0], NOT_AS_WRITTEN);
        }
        assert_eq!(kept, ["Typed"]);
        assert!(titled("A new one").await?.is_none());
    } else {
        for answer in &answered {
            answer.assert_ok();
        }
        assert_eq!(kept, ["Typed on"]);
        assert_eq!(titled("A new one").await?.expect("the draft").body, odd);
    }

    Ok(())
}

/// A connection in `utf8mb3`, outside strict mode, can't carry an emoji: the server stores something else
/// and says nothing, or refuses the statement ([`stored_instead`]). Either way nothing of such a body is kept,
/// whoever wrote it. Where the server said nothing the add is undone, and its row removed
/// first; a save is undone, and the body the row held put back first.
///
/// The last part is an Editor's change to an Author's stored body: a body that holds what the Author
/// wrote, and is read back like the Author's own.
#[laravel::test(app = in_utf8mb3)]
async fn a_body_the_connection_cannot_carry_is_not_kept(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let own = with_a_body(&people.author, "Art's draft").await?;
    if !mysql_or_mariadb() {
        add(&app, &arts, "Art adds", EMOJI).await.assert_redirect();
        let body = titled("Art adds").await?.expect("the add").body;
        assert!(body.contains('\u{1f600}'), "{body}");
        return Ok(());
    }
    let says_nothing = stored_instead(own, EMOJI).await?.is_some();
    let statements = Statements::listen();

    // An editor's body is read back like anyone's: nothing of it is kept either.
    for (session, title) in [(&arts, "Art adds"), (&eves, "Eve adds")] {
        statements.take();
        let answered = add(&app, session, title, EMOJI).await;
        let ran = statements.take();
        if says_nothing {
            answered.assert_redirect_to("/admin/posts/new");
            assert_eq!(
                errors(&app, &answered, "/admin/posts/new").await["body"],
                NOT_AS_WRITTEN,
                "{title}"
            );
            assert!(
                ran.iter().any(|sql| sql.to_lowercase().starts_with("delete from")),
                "{title}: the row is removed by its key before the transaction is ended: {ran:?}"
            );
        } else {
            answered.assert_server_error();
        }
        assert!(titled(title).await?.is_none(), "{title}: nothing of the add is stored");
    }
    // A save is answered with the form, or with the server's error; the entry is as it was.
    let answered = save(&app, &arts, own, "Art saves", EMOJI).await;
    if says_nothing {
        let edit = format!("/admin/posts/{own}/edit");
        answered.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &answered, &edit).await["body"], NOT_AS_WRITTEN);
    } else {
        answered.assert_server_error();
    }
    let now = stored(own).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Art's draft", KEPT));

    Ok(())
}

/// Every connection reads the statements it is sent as `utf8mb3`, outside strict mode, and
/// is `utf8mb4` otherwise: the package's own statements work, and an emoji in a body is not
/// carried.
fn reads_utf8mb3() -> Application {
    opened_with(&["set character_set_client = utf8mb3", "set session sql_mode = ''"])
}

/// The same through the form of a post: an Editor's change to an Author's stored body is a body that
/// holds what the Author wrote. Whoever saves, a body
/// the save changes is read back, the save undone where the row holds anything else, and the
/// body the row held put back first.
///
/// That is on a server which stores something else for the emoji and says nothing. One that refuses a
/// statement with such a text on such a connection ([`stored_instead`]) answers the save with its error, and
/// nothing is kept; what a save that is undone puts back is counted on every MySQL by
/// `a_body_the_row_does_not_hold_as_written_is_not_kept`.
#[laravel::test(app = reads_utf8mb3)]
async fn an_editors_change_to_an_authors_body_is_read_back_too(app: Application) -> laravel::Result<()> {
    if !mysql_or_mariadb() {
        return Ok(());
    }
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let own = with_a_body(&people.author, "Art's draft").await?;
    let edit = format!("/admin/posts/{own}/edit");
    let statements = Statements::listen();

    // The author's own body, which the connection carries.
    let authors = "<p>Mine <a href=\"/x\" rel=\"noopener noreferrer\" title=\"more here\">on</a></p>";
    save(&app, &arts, own, "Art's own", authors)
        .await
        .assert_redirect_to(&edit);
    assert_eq!(stored(own).await?.unwrap().body, authors);
    let reviewed = authors.replace("more here", "more \u{1f600} here");
    let says_nothing = stored_instead(own, &reviewed).await?.is_some();

    // The editor's change to it, and then the author's own: refused, and the entry as it was.
    for (session, title) in [(&eves, "Reviewed by Eve"), (&arts, "Art again")] {
        statements.take();
        let answered = save(&app, session, own, title, &reviewed).await;
        let ran = statements.take();
        if says_nothing {
            answered.assert_redirect_to(&edit);
            assert_eq!(errors(&app, &answered, &edit).await["body"], NOT_AS_WRITTEN, "{title}");
            // The body the row held is written back before the transaction is ended: a table
            // whose engine undoes nothing would keep the new one otherwise.
            let updates = ran.iter().filter(|sql| is_an_update(sql)).count();
            assert_eq!(updates, 2, "{title}: {ran:?}");
        } else {
            answered.assert_server_error();
        }
        let now = stored(own).await?.unwrap();
        assert_eq!(
            (now.title.as_str(), now.body.as_str()),
            ("Art's own", authors),
            "{title}"
        );
    }
    // An editor's add of such a body is undone too, and its row removed first.
    statements.take();
    let answered = add(&app, &eves, "Eve adds", &reviewed).await;
    let ran = statements.take();
    if says_nothing {
        answered.assert_redirect_to("/admin/posts/new");
        assert_eq!(
            errors(&app, &answered, "/admin/posts/new").await["body"],
            NOT_AS_WRITTEN
        );
        assert!(
            ran.iter().any(|sql| sql.to_lowercase().starts_with("delete from")),
            "{ran:?}"
        );
    } else {
        answered.assert_server_error();
    }
    assert!(titled("Eve adds").await?.is_none());

    Ok(())
}

/// A save that leaves the body as the row holds it does not write it: the statement names no
/// body. Written again it would be read again by the connection of the moment, and nobody
/// reads such a body back. The row here holds an emoji, whole; these connections don't carry
/// one in a statement ([`stored_instead`]).
#[laravel::test(app = reads_utf8mb3)]
async fn a_body_a_save_leaves_alone_is_not_written(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let own = with_a_body(&people.author, "Art's draft").await?;
    let whole = "<p>Mine \u{1f600} <a href=\"/x\" rel=\"noopener noreferrer\">on</a></p>";
    let emoji = match driver().as_str() {
        "mysql" | "mariadb" => "convert(0xF09F9880 using utf8mb4)",
        "postgres" => "convert_from('\\xF09F9880', 'UTF8')",
        _ => "char(128512)",
    };
    let body = db::raw!(AssertSqlSafe(format!(
        "replace('{}', '@', {emoji})",
        whole.replace('\u{1f600}', "@")
    )));
    db::table(TABLE)
        .filter(db::col("id").eq(own))
        .update(values! { body: body })
        .await?;
    assert_eq!(
        stored(own).await?.unwrap().body,
        whole,
        "the row holds the emoji before the save"
    );

    let statements = Statements::listen();
    for (name, title) in [("Art", "Art's title"), ("Eve", "Eve's title"), ("Ada", "Ada's title")] {
        let session = enter(&app, name).await;
        statements.take();
        save(&app, &session, own, title, whole)
            .await
            .assert_redirect_to(format!("/admin/posts/{own}/edit"));
        let ran = statements.take();
        let now = stored(own).await?.unwrap();
        assert_eq!((now.title.as_str(), now.body.as_str()), (title, whole), "{name}");
        let updates: Vec<&String> = ran.iter().filter(|sql| is_an_update(sql)).collect();
        assert_eq!(updates.len(), 1, "{name}: {ran:?}");
        assert!(
            updates[0].contains("title") && !updates[0].contains("body"),
            "{name}: {updates:?}"
        );
    }

    Ok(())
}

/// A row that something else wrote, here with a status of its own, is saved as one this version
/// knows: every column is written, a body that was sent back as it stood too, and that body is
/// read back like any that is written.
#[laravel::test(app = create)]
async fn a_row_this_version_does_not_know_has_its_body_written_and_read_back(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let own = with_a_body(&people.author, "Art's draft").await?;
    db::table(TABLE)
        .filter(db::col("id").eq(own))
        .update(values! { status: "odd" })
        .await?;
    let statements = Statements::listen();

    for (written, title) in [(true, "Eve's title"), (false, "Eve's next title")] {
        statements.take();
        save(&app, &eves, own, title, KEPT)
            .await
            .assert_redirect_to(format!("/admin/posts/{own}/edit"));
        let ran = statements.take();
        let now = stored(own).await?.unwrap();
        assert_eq!((now.title.as_str(), now.body.as_str()), (title, KEPT));
        let names_the_body = |sql: &&String| sql.to_lowercase().starts_with("update") && sql.contains("body");
        assert_eq!(
            ran.iter().filter(names_the_body).count(),
            usize::from(written),
            "{title}: {ran:?}"
        );
        assert_eq!(
            ran.iter()
                .filter(|sql| sql.contains("sha2(") || sql.contains("sha256("))
                .count(),
            if written { reads_back() } else { 0 },
            "{title}: {ran:?}"
        );
    }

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
/// whose body ends unfinished, changes nothing, and says by its exit code whether it found any.
#[laravel::test(app = create)]
async fn the_command_lists_the_entries_whose_body_ends_unfinished(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let none = app.command("content:cut-bodies").await;
    none.assert_exit_code(0);
    none.assert_error_output_contains("0 entries read: no body ends unfinished.");
    assert_eq!(none.output(), "", "nothing is listed");

    // Fifty entries, so that more than one read is made; three of them were cut inside a tag,
    // and one inside a style, which a browser reads the next text into as well.
    let mut cut = Vec::new();
    let mut styled = 0;
    for at in 0..50 {
        let id = with_a_body(&people.author, &format!("Entry {at}")).await?;
        if at % 20 == 7 {
            db::table(TABLE)
                .filter(db::col("id").eq(id))
                .update(values! { body: "<p>One</p><p><a href=\"/some", title: format!("Cut \u{1b}[31m{at}") })
                .await?;
            cut.push(id);
        }
        if at == 30 {
            db::table(TABLE)
                .filter(db::col("id").eq(id))
                .update(values! { body: "<p>An editor wrote this</p><style>.lead{color:red}" })
                .await?;
            styled = id;
        }
        // Whole, whatever stands inside its script and its comment.
        if at == 31 {
            db::table(TABLE)
                .filter(db::col("id").eq(id))
                .update(values! { body: "<script>var a = \"<!--\";</script><!-- <p --><p>y</p>" })
                .await?;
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
        found.assert_output_contains(&format!("{id}\t\"post\"\t\"draft\"\t\"Cut \\u{{1b}}[31m"));
        found.assert_output_contains("\topen it");
    }
    found.assert_output_contains(&format!("{styled}\t\"post\"\t\"draft\"\t\"Entry 30\""));
    found.assert_error_output_contains("4 of 50 entries have a body that may end unfinished");
    assert_eq!(found.output().lines().count(), 4, "{}", found.output());
    let ran = statements.take();
    // Fifty entries' sizes are asked twenty at a time (three reads and the one that finds no
    // more), and each read's bodies, which are small, are read together.
    assert_eq!(ran.len(), 7, "{ran:?}");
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

/// What the command tells its reader to do can be done, by whoever may save the entry: its end
/// finished by hand, it is listed no more. Until then a save of its title leaves the body as it
/// stands, and the entry on the list; and a change that leaves the end open is refused.
#[laravel::test(app = create)]
async fn a_listed_entry_stands_until_a_person_finishes_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    for name in ["Ada", "Eve", "Art"] {
        let session = enter(&app, name).await;
        for (cut, finished) in [
            (
                "<p>One</p><p><a href=\"/somewhere",
                "<p>One</p><p><a href=\"/somewhere\" rel=\"noopener noreferrer\">on</a></p>",
            ),
            ("<p>One</p><!-- to do", "<p>One</p>"),
        ] {
            let id = with_a_body(&people.author, &format!("{name}'s to finish")).await?;
            db::table(TABLE)
                .filter(db::col("id").eq(id))
                .update(values! { body: cut })
                .await?;
            let edit = format!("/admin/posts/{id}/edit");
            save(&app, &session, id, "Only the title", cut)
                .await
                .assert_redirect_to(&edit);
            let now = stored(id).await?.unwrap();
            assert_eq!(
                (now.title.as_str(), now.body.as_str()),
                ("Only the title", cut),
                "{name}"
            );
            app.command("content:cut-bodies").await.assert_exit_code(1);
            let answered = save(&app, &session, id, "A word changed", &cut.replace("One", "Two")).await;
            assert_eq!(
                errors(&app, &answered, &edit).await["body"],
                format!(
                    "Body was not saved: the HTML that begins with “{}” is never finished. Find it on the Text \
                     tab, finish it or take it out, and save again.",
                    &cut[cut.rfind('<').unwrap()..]
                ),
                "{name}"
            );
            assert_eq!(stored(id).await?.unwrap().body, cut);
            save(&app, &session, id, "Finished", finished)
                .await
                .assert_redirect_to(&edit);
            assert_eq!(stored(id).await?.unwrap().body, finished, "{name}");
            app.command("content:cut-bodies").await.assert_exit_code(0);
        }
    }

    Ok(())
}

/// Every field the command prints is whatever a row holds: a type and a status written by
/// another program are quoted as the title is, so that no control character reaches the
/// terminal and no field makes a line of its own.
#[laravel::test(app = create)]
async fn the_command_quotes_every_field_it_prints(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let id = with_a_body(&people.author, "Odd").await?;
    db::table(TABLE)
        .filter(db::col("id").eq(id))
        .update(values! {
            body: "<p>One</p><p><a href=\"/some",
            r#type: "po\u{1b}[2J\n99\tpost",
            status: "dra\n1000\tpage",
        })
        .await?;
    let found = app.command("content:cut-bodies").await;
    found.assert_exit_code(1);
    let listed = found.output();
    assert_eq!(listed.lines().count(), 1, "{listed:?}");
    assert_eq!(
        listed.trim_end(),
        format!(
            "{id}\t\"po\\u{{1b}}[2J\\n99\\tpost\"\t\"dra\\n1000\\tpage\"\t\"Odd\"\tin the database: no screen opens \
             an entry of this type"
        )
    );
    assert!(!listed.contains('\u{1b}'), "{listed:?}");

    Ok(())
}

/// Each line says what can be done about it, by where the entry stands, and what it says can be
/// done: a form opens an entry of a type there is, outside the Trash, whose body a request has
/// room for.
#[laravel::test(app = create)]
async fn the_command_says_what_to_do_with_each_entry(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let cut = "<p>One</p><p><a href=\"/some";
    let long = format!("<p>{}</p><p><a href=\"/some", "a".repeat(2_000_000));
    // Fewer bytes than that in the table, and more in the request: each quote is sent as two.
    let quoted = format!("<p>{}</p><p><a href=\"/some", "\"".repeat(1_100_000));
    let mut lines = Vec::new();
    for (title, body, kind, status, what, opens) in [
        ("A draft", cut, "post", "draft", "open it", true),
        (
            "In the Trash",
            cut,
            "post",
            "trash",
            "restore it from the Trash first, or delete it for good",
            false,
        ),
        (
            "Of a type of its own",
            cut,
            "recipe",
            "draft",
            "in the database: no screen opens an entry of this type",
            false,
        ),
        (
            "Long",
            long.as_str(),
            "post",
            "draft",
            "in the database: larger than a form sends back",
            true,
        ),
        (
            "Full of quotes",
            quoted.as_str(),
            "post",
            "draft",
            "in the database: larger than a form sends back",
            true,
        ),
    ] {
        let id = with_a_body(&people.author, title).await?;
        db::table(TABLE)
            .filter(db::col("id").eq(id))
            .update(values! { body: body, r#type: kind, status: status })
            .await?;
        lines.push(format!("{id}\t{kind:?}\t{status:?}\t{title:?}\t{what}"));
        let form = app
            .get(format!("/admin/posts/{id}/edit"))
            .with_cookies_from(&eves)
            .await;
        assert_eq!(form.status().as_u16() == 200, opens, "{title}: {}", form.status());
    }
    let found = app.command("content:cut-bodies").await;
    found.assert_exit_code(1);
    assert_eq!(found.output().lines().collect::<Vec<_>>(), lines);

    Ok(())
}

/// The command reads every row there is: one whose key is nought or less, and on SQLite, where
/// a column takes a value of any kind, one whose title or body is no text, which used to end
/// the command before anything was listed.
#[laravel::test(app = create)]
async fn the_command_passes_over_no_row_and_ends_at_none(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let cut = "<p>One</p><p><a href=\"/some";
    let mut listed = Vec::new();
    // MySQL's and MariaDB's key is unsigned, and neither keeps a nought it is given for one.
    let keys: &[i64] = if mysql_or_mariadb() { &[] } else { &[-3, 0] };
    for key in keys {
        let id = with_a_body(&people.author, &format!("Key {key}")).await?;
        db::table(TABLE)
            .filter(db::col("id").eq(id))
            .update(values! { id: *key, body: cut })
            .await?;
        listed.push(format!(
            "{key}\t\"post\"\t\"draft\"\t\"Key {key}\"\tin the database: no screen opens an entry of this number"
        ));
    }
    if driver() == "sqlite" {
        for (column, title, what) in [
            ("body", "\"No body\"", "in the database: its body is no text"),
            ("title", "\"\"", "open it"),
        ] {
            let id = with_a_body(&people.author, "No body").await?;
            let row = db::table(TABLE).filter(db::col("id").eq(id));
            row.update(values! { body: cut }).await?;
            row.update(db::Values::new().set(column, db::raw!("x'00FF'"))).await?;
            listed.push(format!("{id}\t\"post\"\t\"draft\"\t{title}\t{what}"));
        }
    }
    let last = with_a_body(&people.author, "Last").await?;
    db::table(TABLE)
        .filter(db::col("id").eq(last))
        .update(values! { body: cut })
        .await?;
    listed.push(format!("{last}\t\"post\"\t\"draft\"\t\"Last\"\topen it"));

    let found = app.command("content:cut-bodies").await;
    found.assert_exit_code(1);
    assert_eq!(found.output().lines().collect::<Vec<_>>(), listed);

    Ok(())
}

/// The command never holds more of bodies than it says: it asks the sizes first, reads the
/// bodies in groups under that bound, and lists a body larger than the bound as too large to
/// read, without reading it.
#[laravel::test(app = create)]
async fn the_command_reads_bodies_under_a_bound(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    // Three bodies of three megabytes: no two of them are read together with a third.
    let large = format!("<p>{}</p>", "a".repeat(3 * 1024 * 1024));
    let mut ids = Vec::new();
    for at in 0..3 {
        let id = with_a_body(&people.author, &format!("Large {at}")).await?;
        db::table(TABLE)
            .filter(db::col("id").eq(id))
            .update(values! { body: large.clone() })
            .await?;
        ids.push(id);
    }
    // One past the bound, and cut: listed by its size alone.
    let huge = format!("<p>{}", "b".repeat(8 * 1024 * 1024));
    let over = with_a_body(&people.author, "Huge").await?;
    db::table(TABLE)
        .filter(db::col("id").eq(over))
        .update(values! { body: huge.clone() })
        .await?;
    let statements = Statements::listen();
    let found = app.command("content:cut-bodies").await;
    found.assert_exit_code(1);
    assert_eq!(
        found.output().trim_end(),
        format!(
            "{over}\t\"post\"\t\"draft\"\t\"Huge\"\tin the database: too large to read here, {} bytes",
            huge.len()
        )
    );
    let ran = statements.take();
    // The sizes, twice (the four entries, and no more); the bodies of the first two together
    // (six megabytes), and the third's by itself; never the one past the bound.
    assert_eq!(ran.len(), 4, "{ran:?}");

    Ok(())
}

/// A connection that speaks another character set than the tables are in is one the panel works on: its lists, its forms,
/// a save, what is typed, and what the site reads. What the package compares to the letter it compares there too, whatever
/// collations the connection has.
#[laravel::test]
async fn the_panel_works_on_a_connection_in_another_character_set() -> laravel::Result<()> {
    for (connection, app) in [("latin1", in_latin1()), ("utf8mb3", in_utf8mb3())] {
        app.scope(async || {
            let people = people().await?;
            let eves = enter(&app, "Eve").await;
            let own = with_a_body(&people.author, "Art's draft").await?;
            let edit = format!("/admin/posts/{own}/edit");

            for path in [
                "/admin",
                "/admin/posts",
                "/admin/posts?view=publish&s=art&author=1&month=2026-12",
                "/admin/posts?view=trash",
                "/admin/posts/new",
                &edit,
                "/admin/pages",
                "/admin/pages/new",
                "/admin/categories",
                "/admin/tags",
            ] {
                let answer = visit(&app, &eves, path).await;
                assert_eq!(
                    answer.status().as_u16(),
                    200,
                    "{path} in {connection}: {}",
                    answer.text()
                );
            }
            save(&app, &eves, own, "Saved", WRITTEN).await.assert_redirect_to(&edit);
            assert_eq!(stored(own).await?.unwrap().title, "Saved");
            app.post(format!("/admin/posts/{own}/autosave"))
                .json(serde_json::json!({ "values": { "title": "Typed", "body": WRITTEN, "excerpt": "" } }))
                .header("accept", "application/json")
                .with_cookies_from(&eves)
                .await
                .assert_ok();
            visit(&app, &eves, &edit).await.assert_ok();
            bulk(&app, &eves, "posts", "trash", &[own]).await.assert_redirect();
            assert_eq!(stored(own).await?.unwrap().status, Status::Trash);
            assert_eq!(otwdesign_content::published(Kind::Post).get().await?.len(), 0);

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

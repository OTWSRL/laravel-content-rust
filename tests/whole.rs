//! A body the admin's filter wrote is safe only whole: cut inside a tag, the tag is left open,
//! and the same person's next text finishes it with a handler of their own. MySQL and MariaDB
//! outside strict mode shorten a text that doesn't fit. So an add and a save ask the connection
//! they write on, inside their own transaction, and such a body is not stored where the answer
//! is no.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::config::database::Database;
use laravel::db::{self, SqlSafeStr, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};

/// Whether the tests run on a server that can shorten a text: MySQL or MariaDB.
fn can_shorten() -> bool {
    matches!(driver().as_str(), "mysql" | "mariadb")
}

/// Puts a connection outside strict mode, as a server whose owner switched it off hands them
/// out.
const LOOSE: &str = "set session sql_mode = ''";

/// The host with every connection of its pool outside strict mode.
fn loose() -> Application {
    bare()
        .with_config(|config, _| {
            for connection in config.section_mut::<Database>().connections.values_mut() {
                if can_shorten() {
                    connection.init_sql.push(LOOSE.into_sql_str());
                }
            }
        })
        .create()
}

const SHORTENED: &str = "Body can't be saved as formatted text on this site yet: its database shortens a text that \
                         doesn't fit, and formatted text that is cut short isn't safe to show. The site's owner has to \
                         switch the database's strict mode on.";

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

    /// How many of the statements since the last look asked for the connection's mode.
    fn asked_the_mode(&self) -> usize {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
            .iter()
            .filter(|sql| sql.to_lowercase().contains("sql_mode"))
            .count()
    }
}

/// A body the filter passes as it is written, so that what is stored can be compared with it.
const WRITTEN: &str = "<p>Read <strong>more</strong></p>";
const KEPT: &str = "<p>As it was</p>";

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

#[laravel::test(app = loose)]
async fn a_filtered_body_is_not_stored_on_a_connection_that_would_shorten_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let own = with_a_body(&people.author, "Art's draft").await?;
    let edit = format!("/admin/posts/{own}/edit");
    let statements = Statements::listen();
    let asked = usize::from(can_shorten());

    // An author's HTML is filtered. An add with a body: asked once on the transaction that
    // would write it, refused with the body's own error, and nothing is stored.
    statements.asked_the_mode();
    let answered = add(&app, &arts, "Art adds", WRITTEN).await;
    assert_eq!(statements.asked_the_mode(), asked);
    if can_shorten() {
        answered.assert_redirect_to("/admin/posts/new");
        assert_eq!(errors(&app, &answered, "/admin/posts/new").await["body"], SHORTENED);
        assert!(titled("Art adds").await?.is_none(), "nothing of the add is stored");
    } else {
        assert_eq!(titled("Art adds").await?.expect("the add is stored").body, WRITTEN);
    }

    // A save that changes the body: the same, and the entry is as it was, title and all.
    statements.asked_the_mode();
    let answered = save(&app, &arts, own, "Art saves", WRITTEN).await;
    assert_eq!(statements.asked_the_mode(), asked);
    let now = stored(own).await?.unwrap();
    if can_shorten() {
        answered.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &answered, &edit).await["body"], SHORTENED);
        assert_eq!((now.title.as_str(), now.body.as_str()), ("Art's draft", KEPT));
    } else {
        assert_eq!((now.title.as_str(), now.body.as_str()), ("Art saves", WRITTEN));
    }

    // What the filter did not write is stored as ever, and nothing is asked for it: a body
    // sent back as the entry holds it, no body at all, and an editor's own HTML.
    let kept = with_a_body(&people.author, "Art's other draft").await?;
    statements.asked_the_mode();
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
    assert_eq!(statements.asked_the_mode(), 0, "none of the four asked for the mode");

    Ok(())
}

/// Strict mode is what both servers start with: there a text that doesn't fit is the server's
/// error and nothing of it is stored, so the filtered body is written. The connection is asked
/// each time, once: nothing is remembered from one save to the next.
#[laravel::test(app = create)]
async fn in_strict_mode_a_filtered_body_is_stored_and_the_connection_asked_once(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    let arts = enter(&app, "Art").await;
    let own = with_a_body(&people.author, "Art's draft").await?;
    let statements = Statements::listen();
    let asked = usize::from(can_shorten());

    for round in 0..2 {
        let title = format!("Art adds {round}");
        statements.asked_the_mode();
        add(&app, &arts, &title, WRITTEN).await;
        assert_eq!(statements.asked_the_mode(), asked, "round {round}");
        assert_eq!(titled(&title).await?.expect("the add is stored").body, WRITTEN);
    }
    statements.asked_the_mode();
    save(&app, &arts, own, "Art saves", WRITTEN).await;
    assert_eq!(statements.asked_the_mode(), asked);
    let now = stored(own).await?.unwrap();
    assert_eq!((now.title.as_str(), now.body.as_str()), ("Art saves", WRITTEN));

    Ok(())
}

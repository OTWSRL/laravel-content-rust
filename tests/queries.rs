//! How many queries each screen and each change runs, and that the number doesn't grow with
//! the number of entries.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};

/// Every query run since the last `take`.
#[derive(Clone, Default)]
struct Queries(Arc<Mutex<Vec<String>>>);

impl Queries {
    fn listen() -> Self {
        let queries = Self::default();
        let seen = queries.clone();
        db::listen(move |query| {
            seen.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(query.sql.clone());
        });

        queries
    }

    /// The statements that read or write rows. Opening and closing a transaction is not
    /// counted: each database does it in its own words, and a test's own transaction turns the
    /// application's into savepoints.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
            .into_iter()
            .filter(|sql| {
                let sql = sql.trim_start().to_lowercase();
                ["select", "insert", "update", "delete"]
                    .iter()
                    .any(|verb| sql.starts_with(verb))
            })
            .collect()
    }
}

/// What each page may run. The admin's own two come first on every page: the signed-in user,
/// and everything they hold. Raising a number here is a decision, not a fix.
const PAGES: [(&str, usize); 10] = [
    // The counts and months: one. The page of rows: one. Their authors' names: one.
    ("/admin/posts", 5),
    ("/admin/posts?view=draft", 5),
    ("/admin/posts?filter[month]=2026-12&orderby=title&order=asc", 5),
    // A search has to be counted: one more.
    ("/admin/posts?s=entry", 6),
    ("/admin/pages", 5),
    // The add screen of a post reads nothing of its own.
    ("/admin/posts/new", 2),
    // The entry: one. Its author's name: one.
    ("/admin/posts/{post}/edit", 4),
    // A page's forms read one page of parents to choose from, the page's own first: one more.
    ("/admin/pages/new", 3),
    ("/admin/pages/{page}/edit", 5),
    ("/admin/posts?paged=2", 5),
];

async fn assert_within_budget(app: &Application, session: &TestResponse, queries: &Queries, post: i64, a_page: i64) {
    for (path, budget) in PAGES {
        let path = path
            .replace("{post}", &post.to_string())
            .replace("{page}", &a_page.to_string());
        queries.take();
        visit(app, session, &path).await.assert_ok();
        let ran = queries.take();
        assert_eq!(ran.len(), budget, "{path} ran:\n  {}", ran.join("\n  "));
    }
}

#[laravel::test(app = create)]
async fn a_page_runs_a_fixed_number_of_queries_however_much_there_is(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment("2026-12-01T00:00:00Z");
    for number in 0..22 {
        plant(
            Kind::Post,
            &people.editor,
            &format!("Entry {number}"),
            Status::Publish,
            at,
        )
        .await?;
    }
    plant(Kind::Post, &people.author, "Entry in the making", Status::Draft, at).await?;
    let post = titled("Entry 0").await?;
    let a_page = plant(Kind::Page, &people.editor, "A page", Status::Publish, at).await?;
    // An author is shown less, by one more condition in the same queries.
    for name in ["Eve", "Art"] {
        let session = enter(&app, name).await;
        let queries = Queries::listen();
        if name == "Eve" {
            assert_within_budget(&app, &session, &queries, post.id, a_page.id).await;
        } else {
            for (path, budget) in [
                ("/admin/posts", 5),
                ("/admin/posts?s=entry", 6),
                ("/admin/posts/new", 2),
            ] {
                queries.take();
                visit(&app, &session, path).await.assert_ok();
                let ran = queries.take();
                assert_eq!(ran.len(), budget, "{name} at {path} ran:\n  {}", ran.join("\n  "));
            }
        }
    }

    // Two hundred more posts by ten more authors, in every status, and sixty more pages, some
    // under others: the same numbers.
    let mut authors = Vec::new();
    for number in 0..10 {
        authors.push(account_as(&format!("Writer{number}"), "author").await?);
    }
    for number in 0..200 {
        let status = [Status::Draft, Status::Pending, Status::Publish][number % 3];
        let at = at + laravel::time::SignedDuration::from_hours(i64::try_from(number * 30).unwrap_or_default());
        plant(Kind::Post, &authors[number % 10], &format!("More {number}"), status, at).await?;
    }
    let mut parent = None;
    for number in 0..60 {
        let mut made = plant(
            Kind::Page,
            &people.editor,
            &format!("Page {number}"),
            Status::Publish,
            at,
        )
        .await?;
        if let Some(parent) = parent.filter(|_| number % 4 != 0) {
            laravel::model::update!(made { parent_id: parent }).await?;
        }
        parent = Some(made.id);
    }
    let session = enter(&app, "Eve").await;
    let queries = Queries::listen();
    assert_within_budget(&app, &session, &queries, post.id, a_page.id).await;

    Ok(())
}

/// What each change may run, the queries that let the request in included, and the admin's
/// own reading of the form before it hands a save on. A change reads again, inside its
/// transaction, everything that decides it: so these are larger than a page's. What is pinned
/// is that they stay what they are, whatever is sent and however much there is.
#[laravel::test(app = create)]
async fn a_change_runs_a_fixed_number_of_queries(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = moment("2026-12-01T00:00:00Z");
    let eves = enter(&app, "Eve").await;
    let queries = Queries::listen();
    let mut measured: Vec<(String, usize)> = Vec::new();
    for round in 0..2 {
        let mut ids = Vec::new();
        // Six at least: three that the saves below change, and three more in the three statuses
        // to trash and restore. Restored, those are drafts, so each round's entries are again
        // in every status when all of them are trashed.
        for number in 0..(6 + round * 40) {
            // Every status there is, so that a bulk action runs as many statements as it ever does.
            let status = [Status::Draft, Status::Pending, Status::Publish][number % 3];
            ids.push(
                plant(
                    Kind::Post,
                    &people.author,
                    &format!("Round {round} entry {number}"),
                    status,
                    at,
                )
                .await?
                .id,
            );
        }
        let parent = plant(
            Kind::Page,
            &people.editor,
            &format!("Parent {round}"),
            Status::Publish,
            at,
        )
        .await?;
        let child = plant(
            Kind::Page,
            &people.editor,
            &format!("Child {round}"),
            Status::Publish,
            at,
        )
        .await?;
        let alone = plant(Kind::Page, &people.editor, &format!("Alone {round}"), Status::Draft, at).await?;
        let edit = format!("/admin/posts/{}/edit", ids[0]);
        // Another entry's form, so that what it showed is still what the entry is.
        let other = format!("/admin/posts/{}/edit", ids[1]);
        let seen = page(&app, &eves, &other).await["seen"].as_str().unwrap().to_owned();
        let title = format!("Added in round {round}");
        let published = format!("Published in round {round}");
        let mut with_seen = form(&[("title", "Saved"), ("status", "pending")]);
        with_seen.push(("seen".to_owned(), seen));
        let changes: Vec<(&str, laravel::testing::TestRequest)> = vec![
            (
                "add a post",
                app.post("/admin/posts")
                    .form(form(&[("title", &title), ("status", "draft")])),
            ),
            (
                "publish a new post",
                app.post("/admin/posts")
                    .form(form(&[("title", &published), ("status", "publish")])),
            ),
            (
                "save a post, its slug kept",
                app.put(&edit).form(form(&[
                    ("title", "Saved"),
                    ("slug", &format!("round-{round}-entry-0")),
                    ("status", "draft"),
                ])),
            ),
            (
                "save a post, its slug made again",
                app.put(&edit)
                    .form(form(&[("title", "Saved again"), ("status", "draft")])),
            ),
            (
                "save a post from a form that says what it showed",
                app.put(&other).form(with_seen),
            ),
            (
                "publish a post that was a draft",
                app.put(&edit)
                    .form(form(&[("title", "Saved again"), ("status", "publish")])),
            ),
            (
                "add a page under another",
                app.post("/admin/pages").form(form(&[
                    ("title", &title),
                    ("status", "draft"),
                    ("parent", &parent.id.to_string()),
                ])),
            ),
            (
                "move a page",
                app.put(format!("/admin/pages/{}/edit", child.id)).form(form(&[
                    ("title", "Child"),
                    ("status", "publish"),
                    ("parent", &parent.id.to_string()),
                ])),
            ),
            (
                "save a page where it is",
                app.put(format!("/admin/pages/{}/edit", child.id)).form(form(&[
                    ("title", "Child, renamed"),
                    ("slug", &format!("child-{round}")),
                    ("status", "publish"),
                    ("parent", &parent.id.to_string()),
                ])),
            ),
            (
                "trash three posts",
                app.post("/admin/posts/bulk").form(bulk_form("trash", &ids[3..6])),
            ),
            (
                "restore three posts",
                app.post("/admin/posts/bulk").form(bulk_form("restore", &ids[3..6])),
            ),
            (
                "trash every post of the round",
                app.post("/admin/posts/bulk").form(bulk_form("trash", &ids)),
            ),
            (
                "delete every post of the round",
                app.post("/admin/posts/bulk").form(bulk_form("delete", &ids)),
            ),
            (
                "trash a page",
                app.post("/admin/pages/bulk").form(bulk_form("trash", &[parent.id])),
            ),
            (
                "delete a page that has a child",
                app.post("/admin/pages/bulk").form(bulk_form("delete", &[parent.id])),
            ),
            (
                "trash a page that has no child",
                app.post("/admin/pages/bulk").form(bulk_form("trash", &[alone.id])),
            ),
            (
                "delete a page that has no child",
                app.post("/admin/pages/bulk").form(bulk_form("delete", &[alone.id])),
            ),
        ];
        for (what, sent) in changes {
            queries.take();
            let answered = sent.with_cookies_from(&eves).await;
            let ran = queries.take();
            answered.assert_redirect();
            if round == 0 {
                if std::env::var("CONTENT_SHOW_QUERIES").is_ok() {
                    println!("== {what}: {}\n  {}", ran.len(), ran.join("\n  "));
                }
                measured.push((what.to_owned(), ran.len()));
            } else {
                let (_, first) = measured.iter().find(|(name, _)| name == what).unwrap();
                assert_eq!(
                    ran.len(),
                    *first,
                    "{what} ran, with more there:\n  {}",
                    ran.join("\n  ")
                );
            }
        }
    }
    let budget: Vec<(&str, usize)> = measured.iter().map(|(what, ran)| (what.as_str(), *ran)).collect();
    assert_eq!(budget, changes(), "what each change runs");
    assert_eq!(Entry::query().filter(Entry::title.like("Round %")).count().await?, 0);
    assert_eq!(Entry::query().filter(Entry::title.like("Alone %")).count().await?, 0);

    Ok(())
}

fn bulk_form(action: &str, ids: &[i64]) -> Vec<(String, String)> {
    let mut sent = vec![("action".to_owned(), action.to_owned())];
    sent.extend(ids.iter().map(|id| ("ids[]".to_owned(), id.to_string())));
    sent
}

/// What each change runs. Raising a number here is a decision, not a fix.
///
/// The admin's own two let the request in. Before it hands a save on, the admin reads the form
/// as `find` and `fields` give it: the entry and its author's name, and for a page that has a
/// parent, whether that is a page. A save looks at that same reading of the entry, and asks nothing more, to see that
/// the entry is the person's to save before it holds it. The change then reads, inside its
/// transaction: the entry, held; the account and what it holds now, two; the slugs that are
/// taken, when the entry is to be public under a slug it doesn't have yet; and writes.
///
/// A bulk action reads the ticked entries twice: once with nothing held, to find the ones that
/// are the person's to act on, and once more to hold those. That first reading is the one query
/// each bulk action has more than it had before the second review (F1): it is what keeps
/// anyone from holding a row by ticking it. It then writes once for each status among the
/// entries it sends to the Trash, three at most, and once to restore or to delete, and is
/// followed by the counts the list is sent back with.
///
/// MySQL can't hand back the row it inserted, so the framework reads it: one more for an add.
/// MariaDB can, as PostgreSQL and SQLite do.
fn changes() -> [(&'static str, usize); 17] {
    let read_back = usize::from(driver() == "mysql");

    [
        // A draft has no address yet, and asks nothing about slugs.
        ("add a post", 5 + read_back),
        ("publish a new post", 6 + read_back),
        ("save a post, its slug kept", 8),
        ("save a post, its slug made again", 8),
        // The author's name again, for what the form showed.
        ("save a post from a form that says what it showed", 9),
        // The slugs that are taken among what is published.
        ("publish a post that was a draft", 9),
        // The line of pages above the parent asked for, read once with nothing held, to judge
        // whether the parent is the person's to choose and has room: one statement, where
        // 0.1.0 read the whole tree of pages in one. An add holds no row of any page.
        ("add a page under another", 6 + read_back),
        // The same look, with the levels of pages under the moved page, before anything is
        // held; then the page and the line above its new parent, held in one statement by
        // their keys, in place of the one that held the page alone; then the levels under the
        // page once more, behind the hold. Eleven, as in 0.1.0, which read the tree of pages
        // twice.
        ("move a page", 11),
        // Whether the parent the page has is a page that is there: one, by its key, on the
        // request's way in, where the tree of pages used to be read. Nothing of any other page
        // is read. The slugs that are taken: one, as for a post that is published.
        ("save a page where it is", 10),
        ("trash three posts", 10),
        // Restored, every entry is a draft: one statement.
        ("restore three posts", 8),
        ("trash every post of the round", 10),
        ("delete every post of the round", 8),
        // One status among the ticked: one statement.
        ("trash a page", 8),
        // The children of the deleted page are read, and given to its parent: two more than
        // for a post.
        ("delete a page that has a child", 10),
        ("trash a page that has no child", 8),
        // The children are asked for, and there are none to write.
        ("delete a page that has no child", 9),
    ]
}

/// One number is above 0.1.0's, on three of the four databases and for one kind of change: one
/// that WRITES A BODY (an add with a body, and a save whose body is not the one the row holds)
/// costs one statement more on MySQL, MariaDB and PostgreSQL, whoever makes it.
///
/// The statement reads the body back from the row, inside the change's own transaction, as a
/// checksum the server makes of what it stored (`otwdesign_admin::stored_as_written`). A
/// database can store something else than it was sent: MySQL and MariaDB a text cut where it
/// doesn't fit, outside strict mode and for some statements in it, or another character where a
/// column's character set holds none for it; PostgreSQL another character in a database of a
/// Japanese encoding. A body cut inside a tag is finished by someone's next text with a handler
/// of their own: a script on the site (the fifth review ran it through the admin's own form).
///
/// The history of the number, so that nobody takes it for a slip: until the fourth review of
/// 0.1.1, MySQL and MariaDB were asked for the connection's `sql_mode` on a save of a body the
/// filter wrote, one statement; the read-back took its place there and came to PostgreSQL (an
/// author's add 5 to 6, a save 8 to 9). The sixth review showed that reading back only what
/// the filter wrote left a door: an Editor's change to a Contributor's stored body holds the
/// Contributor's markup and was written unread. So since then an Editor's and an
/// Administrator's change that writes a body costs the same ONE STATEMENT MORE on the three
/// servers (an add with a body 5 to 6; a save that changes the body 8 to 9).
///
/// What does not cost it, and is pinned here so that it stays so: a save that leaves the body
/// as the row holds it, for ANY role (the same text is written again; there is nothing a
/// database could cut that it has not kept already); a change with no body; and ANY change on
/// SQLite, which keeps what it is handed. No page view runs it.
#[laravel::test(app = create)]
async fn a_body_a_change_writes_costs_one_statement_where_it_is_read_back(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let own = plant(
        Kind::Post,
        &people.author,
        "Art's draft",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let edit = format!("/admin/posts/{}/edit", own.id);
    let queries = Queries::listen();
    let asks = usize::from(driver() != "sqlite");
    let read_back = usize::from(driver() == "mysql");
    let count = async |request: laravel::testing::TestRequest, session: &TestResponse| {
        queries.take();
        request.with_cookies_from(session).await.assert_redirect();
        queries.take().len()
    };
    let add = |title: &str, body: &str| {
        app.post("/admin/posts")
            .form(form(&[("title", title), ("status", "draft"), ("body", body)]))
    };
    let save = |title: &str, body: &str| {
        app.put(&edit)
            .form(form(&[("title", title), ("status", "draft"), ("body", body)]))
    };

    // An add: five statements (six on MySQL, which reads the row it inserted), and the one
    // that reads a body back where there is a body, for an author and for an editor alike.
    let plain = count(add("No body", ""), &arts).await;
    assert_eq!(plain, 5 + read_back, "an author's add with no body");
    assert_eq!(count(add("A body", "<p>Text</p>"), &arts).await, plain + asks);
    assert_eq!(count(add("An editor's, no body", ""), &eves).await, plain);
    assert_eq!(count(add("An editor's body", "<p>Text</p>"), &eves).await, plain + asks);
    // A save: the first writes the body; the second sends it back as it is stored.
    let changed = count(save("Saved", "<p>Text</p>"), &arts).await;
    let kept = count(save("Saved again", "<p>Text</p>"), &arts).await;
    assert_eq!(
        kept, 8,
        "an author's save with the body kept: nothing more, on any database"
    );
    assert_eq!(changed, 8 + asks, "an author's save that changes the body");
    // An editor's: the same two numbers.
    assert_eq!(
        count(save("An editor's", "<p>Other text</p>"), &eves).await,
        8 + asks,
        "an editor's save that changes the body"
    );
    assert_eq!(
        count(save("An editor's again", "<p>Other text</p>"), &eves).await,
        8,
        "an editor's save with the body kept: nothing more, on any database"
    );
    assert_eq!(
        count(save("An editor empties it", ""), &eves).await,
        8,
        "a save that empties the body writes nothing a database could cut"
    );

    Ok(())
}

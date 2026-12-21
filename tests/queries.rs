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
    // A page's forms read the tree of pages for the parent picker: one more.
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
        for number in 0..(3 + round * 40) {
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
        let edit = format!("/admin/posts/{}/edit", ids[0]);
        // Another entry's form, so that what it showed is still what the entry is.
        let other = format!("/admin/posts/{}/edit", ids[1]);
        let seen = page(&app, &eves, &other).await["seen"].as_str().unwrap().to_owned();
        let title = format!("Added in round {round}");
        let mut with_seen = form(&[("title", "Saved"), ("status", "pending")]);
        with_seen.push(("seen".to_owned(), seen));
        let changes: Vec<(&str, laravel::testing::TestRequest)> = vec![
            (
                "add a post",
                app.post("/admin/posts")
                    .form(form(&[("title", &title), ("status", "draft")])),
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
                "trash three posts",
                app.post("/admin/posts/bulk").form(bulk_form("trash", &ids[..3])),
            ),
            (
                "restore three posts",
                app.post("/admin/posts/bulk").form(bulk_form("restore", &ids[..3])),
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
/// as `find` and `fields` give it: the entry and its author's name, and for a page the tree of
/// pages. The change then reads, inside its transaction: the entry, held (a bulk action: the
/// ticked entries, held); the account and what it holds now, two; the slugs that are taken,
/// when the slug is to be made; and writes. A bulk action writes once for each status among the
/// ticked entries, three at most, and is followed by the counts the list is sent back with.
///
/// MySQL can't hand back the row it inserted, so the framework reads it: one more for an add.
/// MariaDB can, as PostgreSQL and SQLite do.
fn changes() -> [(&'static str, usize); 12] {
    let read_back = usize::from(driver() == "mysql");

    [
        ("add a post", 6 + read_back),
        ("save a post, its slug kept", 8),
        ("save a post, its slug made again", 9),
        // The author's name again, for what the form showed.
        ("save a post from a form that says what it showed", 10),
        ("add a page under another", 7 + read_back),
        // The tree of pages, held, and the slug made again as the test's form leaves it empty.
        ("move a page", 11),
        ("trash three posts", 9),
        ("restore three posts", 9),
        ("trash every post of the round", 9),
        ("delete every post of the round", 7),
        // One status among the ticked: one statement.
        ("trash a page", 7),
        // Every page is held first, as a save that moves a page holds them, and the children
        // of the deleted page are left as pages with no parent: two more than for a post.
        ("delete a page that has a child", 9),
    ]
}

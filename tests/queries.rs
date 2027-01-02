//! How many queries each screen and each change runs, and that the number doesn't grow with
//! the number of entries.

mod common;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::pictures::{HILLS, with_pictures};
use common::*;
use laravel::db;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use spatie_tags::{Tag, Taggable};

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
    /// application's into savepoints. Nor is a server told in one how long a change has: the admin's tests have
    /// what that costs. And neither is the look for versions beyond the setting, which nobody waits for: it comes
    /// after the answer. Their deletion is counted, so a test that has as many waits for it ([`settled`]).
    fn take(&self) -> Vec<String> {
        self.all()
            .into_iter()
            .filter(|sql| {
                let sql = sql.trim_start().to_lowercase();
                !comes_after_the_answer(&sql)
                    && ["select", "insert", "update", "delete"]
                        .iter()
                        .any(|verb| sql.starts_with(verb))
            })
            .collect()
    }

    fn all(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// What `prune` runs whether or not there is something to delete: which versions an entry has beyond the setting, and
/// the look at every entry there is, once for a process.
fn comes_after_the_answer(sql: &str) -> bool {
    let sql = sql.replace(['`', '"'], "");

    sql.contains("revisions_kept")
        || sql.starts_with("select id from content_revisions where entry_id")
        || sql.starts_with("select entry_id, count(*)")
}

/// How many versions of an entry are kept where the application says nothing.
const KEPT: u64 = 25;

/// Waits until the entry `id` has `versions` earlier versions, and no more. Those beyond the setting are deleted a moment
/// after the save that added one: before that is over, its statements would be counted as the next request's.
async fn settled(id: i64, versions: u64) -> laravel::Result<()> {
    let there = db::table("content_revisions").filter(db::col("entry_id").eq(id));
    for _ in 0..400 {
        if there.clone().count().await? == versions {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    panic!("the versions are {}, and should be {versions}", there.count().await?);
}

/// A category with one under it, and two tags, as the screens make them.
struct Shelf {
    category: i64,
    under: i64,
    tags: [i64; 2],
}

impl Shelf {
    async fn build(app: &Application, session: &TestResponse, name: &str) -> laravel::Result<Self> {
        let category = add_category(app, session, name, None).await?;
        let under = add_category(app, session, &format!("Under {name}"), Some(category)).await?;
        let mut tags = [0; 2];
        for (number, tag) in tags.iter_mut().enumerate() {
            let named = format!("{name} {number}");
            add(app, session, "tags", &[("name", &named)]).await.assert_redirect();
            *tag = term("content_tag", &named).await?;
        }

        Ok(Self { category, under, tags })
    }

    /// Files the post `id` under the category and with both tags.
    async fn hold(&self, id: i64) -> laravel::Result<()> {
        let [one, two] = self.tags;
        Taggable::<Tag>::for_model("content_entry", id)
            .attach(&[self.category, one, two])
            .await
    }
}

/// What each page may run. The admin's own two come first on every page: the signed-in user,
/// and everything they hold. Raising a number here is a decision, not a fix.
///
/// Categories and tags cost the list of posts two (the tree of categories for its filter, and
/// what the page's posts are filed under), a new post one (the tree) and an edit form two. A page
/// of the Pages screens runs what it ran before there were any.
const PAGES: [(&str, usize); 17] = [
    // The counts and months: one. The page of rows: one. Their authors' names: one. The
    // categories: one. What the rows are filed under: one.
    ("/admin/posts", 7),
    ("/admin/posts?view=draft", 7),
    ("/admin/posts?filter[month]=2026-12&orderby=title&order=asc", 7),
    // A search has to be counted: one more. So has a category.
    ("/admin/posts?s=entry", 8),
    ("/admin/posts?filter[category]={category}", 8),
    ("/admin/posts?filter[category]={category}&s=entry", 8),
    // A tree reads where every page stands: one more, once they don't fit on one page of the list. See
    // `tests/in_a_tree.rs`.
    ("/admin/pages", 5),
    // The categories to choose from: one.
    ("/admin/posts/new", 3),
    // The entry: one. Its author's name: one. The categories, and what it is filed under: two. How many
    // versions it has, and the person's own autosave: one for both.
    ("/admin/posts/{post}/edit", 7),
    // A search in the Author box: who holds the capability, and those who are found. The author's name is
    // the entry's own.
    ("/admin/posts/{post}/edit?lookup=author_id&s=writer", 9),
    // The categories, which the form beside the list offers too: one. How many posts each of the
    // page has: one.
    ("/admin/categories", 4),
    // The tags are counted, and a page of them read: two. Their posts: one.
    ("/admin/tags", 5),
    ("/admin/categories/{category}/edit", 4),
    ("/admin/tags/{tag}/edit", 3),
    // A page's forms read one page of parents to choose from, the page's own first: one more.
    ("/admin/pages/new", 3),
    ("/admin/pages/{page}/edit", 6),
    ("/admin/posts?paged=2", 7),
];

async fn assert_within_budget(
    app: &Application,
    session: &TestResponse,
    queries: &Queries,
    post: i64,
    a_page: i64,
    shelf: &Shelf,
    pages_fit: bool,
) {
    for (path, budget) in PAGES {
        let budget = budget + usize::from(path == "/admin/pages" && !pages_fit);
        let path = path
            .replace("{post}", &post.to_string())
            .replace("{page}", &a_page.to_string())
            .replace("{category}", &shelf.category.to_string())
            .replace("{tag}", &shelf.tags[0].to_string());
        queries.take();
        visit(app, session, &path).await.assert_ok();
        let ran = queries.take();
        assert_eq!(ran.len(), budget, "{path} ran:\n  {}", ran.join("\n  "));
    }
    // The names the Tags box suggests: one.
    for (query, budget) in [("lookup=tags&s=sh", 3), ("", 3)] {
        queries.take();
        app.get(format!("/admin/tags/names?{query}"))
            .with_cookies_from(session)
            .await
            .assert_ok();
        let ran = queries.take();
        assert_eq!(
            ran.len(),
            budget,
            "suggestions for {query:?} ran:\n  {}",
            ran.join("\n  ")
        );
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
    let shelf = Shelf::build(&app, &enter(&app, "Eve").await, "Shelf").await?;
    shelf.hold(post.id).await?;
    let a_page = plant(Kind::Page, &people.editor, "A page", Status::Publish, at).await?;
    // An author is shown less, by one more condition in the same queries.
    for name in ["Eve", "Art"] {
        let session = enter(&app, name).await;
        let queries = Queries::listen();
        if name == "Eve" {
            assert_within_budget(&app, &session, &queries, post.id, a_page.id, &shelf, true).await;
        } else {
            for (path, budget) in [
                ("/admin/posts", 7),
                ("/admin/posts?s=entry", 8),
                ("/admin/posts/new", 3),
            ] {
                queries.take();
                visit(&app, &session, path).await.assert_ok();
                let ran = queries.take();
                assert_eq!(ran.len(), budget, "{name} at {path} ran:\n  {}", ran.join("\n  "));
            }
        }
    }

    // Two hundred more posts by ten more authors, in every status, and sixty more pages, some
    // under others, and sixty more categories and tags with two hundred posts on them: the same
    // numbers. The list of pages runs the one more that it runs with more than one page of them.
    let mut authors = Vec::new();
    for number in 0..10 {
        authors.push(account_as(&format!("Writer{number}"), "author").await?);
    }
    for number in 0..200 {
        let status = [Status::Draft, Status::Pending, Status::Publish][number % 3];
        let at = at + laravel::time::SignedDuration::from_hours(i64::try_from(number * 30).unwrap_or_default());
        let more = plant(Kind::Post, &authors[number % 10], &format!("More {number}"), status, at).await?;
        shelf.hold(more.id).await?;
    }
    let eves = enter(&app, "Eve").await;
    for number in 0..60 {
        let named = format!("Shelf of more {number}");
        add_category(&app, &eves, &named, Some(shelf.category)).await?;
        add(&app, &eves, "tags", &[("name", &named)]).await.assert_redirect();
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
    assert_within_budget(&app, &session, &queries, post.id, a_page.id, &shelf, false).await;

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
    let shelf = Shelf::build(&app, &eves, "Shelf").await?;
    let (category, under) = (shelf.category.to_string(), shelf.under.to_string());
    // What a post's form holds of it: the category and the two tags every post here has.
    let filed = [("categories", &*category), ("tags", "Shelf 0, Shelf 1")];
    let of_a_post = |pairs: &[(&str, &str)]| form(&[pairs, &filed].concat());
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
            shelf.hold(ids[number]).await?;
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
        let whose = people.contributor.id.to_string();
        let published = format!("Published in round {round}");
        let mut with_seen = of_a_post(&[("title", "Saved"), ("status", "pending")]);
        with_seen.push(("seen".to_owned(), seen));
        let changes: Vec<(&str, laravel::testing::TestRequest)> = vec![
            (
                "add a post",
                app.post("/admin/posts")
                    .form(of_a_post(&[("title", &title), ("status", "draft")])),
            ),
            (
                "publish a new post",
                app.post("/admin/posts")
                    .form(of_a_post(&[("title", &published), ("status", "publish")])),
            ),
            (
                "add a post under no category",
                app.post("/admin/posts")
                    .form(form(&[("title", &format!("{title}, unfiled")), ("status", "draft")])),
            ),
            (
                "save a post, its slug kept",
                app.put(&edit).form(of_a_post(&[
                    ("title", "Saved"),
                    ("slug", &format!("round-{round}-entry-0")),
                    ("status", "draft"),
                ])),
            ),
            (
                "save a post, its slug made again",
                app.put(&edit)
                    .form(of_a_post(&[("title", "Saved again"), ("status", "draft")])),
            ),
            (
                "save a post with another category",
                app.put(&edit).form(form(&[
                    ("title", "Saved again"),
                    ("status", "draft"),
                    ("categories", &format!("{category},{under}")),
                    ("tags", "Shelf 0, Shelf 1"),
                ])),
            ),
            (
                "save a post with a tag that is new",
                app.put(&edit).form(form(&[
                    ("title", "Saved again"),
                    ("status", "draft"),
                    ("categories", &format!("{category},{under}")),
                    ("tags", &format!("Shelf 0, Shelf 1, New in round {round}")),
                ])),
            ),
            (
                "save a post with less than it had",
                app.put(&edit)
                    .form(of_a_post(&[("title", "Saved again"), ("status", "draft")])),
            ),
            (
                "save a post from a form that says what it showed",
                app.put(&other).form(with_seen),
            ),
            (
                "give a post to somebody else",
                app.put(&edit).form(of_a_post(&[
                    ("title", "Saved again"),
                    ("status", "draft"),
                    ("author_id", &whose),
                ])),
            ),
            (
                "publish a post that was a draft",
                app.put(&edit)
                    .form(of_a_post(&[("title", "Saved again"), ("status", "publish")])),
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
                // Spatie has no call that takes the tags off several posts: a statement for each
                // that is deleted for good, and two hundred at most.
                let each = if what == "delete every post of the round" {
                    ids.len() - 6
                } else {
                    0
                };
                assert_eq!(
                    ran.len(),
                    *first + each,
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

/// A featured image costs this package's screens no query: neither the lists, nor a form without
/// one, nor a save. A form that has one asks the library for the file, once, and so does the save
/// that brings another; a save that leaves it as it was, or takes it off, asks nothing. What the
/// answer costs is the library's to say: Media's is two queries.
#[laravel::test]
async fn a_featured_image_costs_one_question_to_the_library() -> laravel::Result<()> {
    let (app, pictures) = with_pictures();
    let app = app.create();
    app.scope(async || {
        let people = people().await?;
        let at = moment("2026-12-01T00:00:00Z");
        let eves = enter(&app, "Eve").await;
        let post = plant(Kind::Post, &people.editor, "A post", Status::Draft, at).await?;
        let a_page = plant(Kind::Page, &people.editor, "A page", Status::Draft, at).await?;
        let queries = Queries::listen();
        // A post under no category is put under the default one by its first save, and what either says is changed
        // by it: the ones below change no text.
        for (screen, id, title) in [("posts", post.id, "A post"), ("pages", a_page.id, "A page")] {
            save(&app, &eves, screen, id, &[("title", title), ("status", "draft")])
                .await
                .assert_redirect();
        }
        let read_back = usize::from(driver() == "mysql");
        for (picture, asked) in [("", 0), (HILLS, 1)] {
            let held: Option<i64> = picture.parse().ok();
            db::table(otwdesign_content::TABLE)
                .update(db::values! { featured_media: held })
                .await?;
            for (path, budget, asked) in [
                ("/admin/posts".to_owned(), 7, 0),
                ("/admin/pages".to_owned(), 5, 0),
                ("/admin/posts/new".to_owned(), 3, 0),
                ("/admin/pages/new".to_owned(), 3, 0),
                (format!("/admin/posts/{}/edit", post.id), 7, asked),
                (format!("/admin/pages/{}/edit", a_page.id), 6, asked),
            ] {
                queries.take();
                pictures.asked();
                visit(&app, &eves, &path).await.assert_ok();
                let ran = queries.take();
                assert_eq!(
                    ran.len(),
                    budget,
                    "{path} with {picture:?} ran:\n  {}",
                    ran.join("\n  ")
                );
                assert_eq!(pictures.asked().len(), asked, "{path} with {picture:?}");
            }

            // Brought, kept and taken off again; and with a new entry.
            for (sent, asked) in [
                (HILLS, usize::from(picture.is_empty())),
                (HILLS, 0),
                ("", 0),
                (picture, asked),
            ] {
                queries.take();
                pictures.asked();
                for (screen, id, title, budget) in [("posts", post.id, "A post", 12), ("pages", a_page.id, "A page", 8)]
                {
                    save(
                        &app,
                        &eves,
                        screen,
                        id,
                        &[("title", title), ("status", "draft"), ("featured_media", sent)],
                    )
                    .await
                    .assert_redirect();
                    let ran = queries.take();
                    assert_eq!(
                        ran.len(),
                        budget,
                        "a save on {screen} with {sent:?} ran:\n  {}",
                        ran.join("\n  ")
                    );
                    assert_eq!(pictures.asked().len(), asked, "a save on {screen} with {sent:?}");
                }
            }
            let title = format!("With {picture:?}");
            queries.take();
            add(
                &app,
                &eves,
                "posts",
                &[("title", &title), ("status", "draft"), ("featured_media", picture)],
            )
            .await
            .assert_redirect();
            let ran = queries.take();
            assert_eq!(
                ran.len(),
                9 + read_back,
                "an add with {picture:?} ran:\n  {}",
                ran.join("\n  ")
            );
            assert_eq!(pictures.asked().len(), asked);
        }

        Ok(())
    })
    .await
}

/// What a change of the two screens runs, whatever there is beside what it changes. Every change of
/// a category reads the tree twice, for its form and again behind what it holds.
#[laravel::test(app = create)]
async fn a_change_of_a_category_or_a_tag_runs_a_fixed_number_of_queries(app: Application) -> laravel::Result<()> {
    let queries = Queries::listen();
    let read_back = usize::from(driver() == "mysql");
    let people = people().await?;
    let at = moment("2026-12-01T00:00:00Z");
    let eves = enter(&app, "Eve").await;
    for round in 0..2 {
        // The second round finds a wood where the first found a tree or two.
        for number in 0..round * 15 {
            Shelf::build(&app, &eves, &format!("Wood {number}")).await?;
        }
        let shelf = Shelf::build(&app, &eves, &format!("Shelf {round}")).await?;
        for number in 0..3 {
            let post = plant(
                Kind::Post,
                &people.editor,
                &format!("Post {round} {number}"),
                Status::Publish,
                at,
            )
            .await?;
            shelf.hold(post.id).await?;
        }
        let category = shelf.category.to_string();
        let named = format!("Added in round {round}");
        let on_a_post = format!("Added from a post in round {round}");
        let renamed = format!("Renamed in round {round}");
        let new_tag = format!("New tag {round}");
        let changes = [
            (
                "add a category",
                app.post("/admin/categories")
                    .form(form(&[("name", &named), ("parent", &category)])),
            ),
            // The box on a post's form sends the same to the same address, and is answered in JSON.
            (
                "add a category from a post's form",
                app.post("/admin/categories")
                    .header("accept", "application/json")
                    .form(form(&[("name", &on_a_post), ("parent", &category)])),
            ),
            (
                "rename a category and move it to the top",
                app.put(format!("/admin/categories/{}/edit", shelf.under))
                    .form(form(&[("name", &renamed)])),
            ),
            (
                "delete a category that three posts and a category are under",
                app.post("/admin/categories/bulk")
                    .form(bulk_form("delete", &[shelf.category])),
            ),
            ("add a tag", app.post("/admin/tags").form(form(&[("name", &new_tag)]))),
            (
                "rename a tag",
                app.put(format!("/admin/tags/{}/edit", shelf.tags[0]))
                    .form(form(&[("name", &renamed)])),
            ),
            (
                "delete two tags",
                app.post("/admin/tags/bulk").form(bulk_form("delete", &shelf.tags)),
            ),
        ];
        let mut now = Vec::new();
        for (what, sent) in changes {
            queries.take();
            let answered = sent.with_cookies_from(&eves).await;
            let ran = queries.take();
            assert!(
                [201, 302, 303].contains(&answered.status().as_u16()),
                "{what}: {}",
                answered.text()
            );
            if std::env::var("CONTENT_SHOW_QUERIES").is_ok() {
                println!("== {what}: {}\n  {}", ran.len(), ran.join("\n  "));
            }
            now.push((what, ran.len()));
        }
        assert_eq!(
            now,
            [
                ("add a category", 12 + read_back),
                ("add a category from a post's form", 12 + read_back),
                ("rename a category and move it to the top", 14),
                // Fourteen, and two of Spatie's for each post that had no other.
                ("delete a category that three posts and a category are under", 20),
                ("add a tag", 9 + read_back),
                ("rename a tag", 12),
                ("delete two tags", 9),
            ],
            "what each change runs, in round {round}"
        );
    }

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
/// as `find` and `fields` give it: the entry and its author's name; for a post what it is filed
/// under and the categories there are; and for a page that has a parent, whether that is a page. A
/// save looks at that same reading of the entry, and asks nothing more, to see that
/// the entry is the person's to save before it holds it. The change then reads, inside its
/// transaction: the entry, held; the account and what it holds now, two; for a post, what it is
/// filed under now; the slugs that are taken, when the entry is to be public under a slug it
/// doesn't have yet; and writes.
///
/// Of a post's categories and tags a save writes what it changes. The two tables they are in are
/// Spatie's and are written through its calls: to give a post some it counts them, one, and
/// writes a row for each; to take some off is one, and so is a tag that is made, with the
/// highest number in Spatie's own order read before it.
///
/// A bulk action reads the ticked entries twice: once with nothing held, to find the ones that
/// are the person's to act on, and once more to hold those. That first reading is a query of
/// its own because it is what keeps anyone from holding a row by ticking it. It then writes once
/// for each status among the entries it sends to the Trash, three at most, and once to restore or to delete, and is
/// followed by the counts the list is sent back with, and for posts by the categories of its
/// filter.
///
/// MySQL can't hand back the row it inserted, so the framework reads it: one more for an add.
/// MariaDB can, as PostgreSQL and SQLite do.
fn changes() -> [(&'static str, usize); 22] {
    let read_back = usize::from(driver() == "mysql");
    let by_its_key = usize::from(matches!(driver().as_str(), "mysql" | "mariadb"));

    [
        // A draft has no address yet, and asks nothing about slugs. Five are the post's own. The
        // categories to choose from: one. The tags its two names stand for: one. What it is
        // given, held: one, counted: one, and written: three.
        ("add a post", 12 + read_back),
        ("publish a new post", 13 + read_back),
        // The categories to choose from, the default one, and that one counted and written.
        ("add a post under no category", 9 + read_back),
        // Three more than a page's: what the post is filed under, for its form and again behind
        // its row, and the categories there are. Nothing of them is written.
        // This one, the next and three below change the title: what the entry said before goes into its history,
        // one more. A save that changes no text runs what it ran.
        ("save a post, its slug kept", 12),
        ("save a post, its slug made again", 12),
        // The categories it had and has, held: one. The new one counted, and written: two.
        ("save a post with another category", 14),
        // The tag of the name typed is looked for by its slug and by its name: two. It is made:
        // whether nobody told this package of one, the highest number, Spatie's row, this package's row. It is
        // counted and written: two.
        ("save a post with a tag that is new", 19 + read_back),
        // A category and a tag less, held: one. Taken off: one, and one for each on MySQL and MariaDB.
        ("save a post with less than it had", 13 + by_its_key),
        // The author's name again, for what the form showed.
        ("save a post from a form that says what it showed", 13),
        // Who is to have it, read, and held: two. Whether they may write, behind the holds: two.
        ("give a post to somebody else", 15),
        // The slugs that are taken among what is published.
        ("publish a post that was a draft", 12),
        // The line of pages above the parent asked for, read once with nothing held, to judge
        // whether the parent is the person's to choose and has room: one statement, where
        // 0.1.0 read the whole tree of pages in one. An add holds no row of any page.
        ("add a page under another", 6 + read_back),
        // The same look, with the levels of pages under the moved page, before anything is
        // held; then the page and the line above its new parent, held in one statement by
        // their keys, in place of the one that held the page alone; then the levels under the
        // page once more, behind the hold. Its title is another, too: one. And so is its slug: the
        // address that visitors knew is kept, one more.
        ("move a page", 13),
        // Whether the parent the page has is a page that is there: one, by its key, on the
        // request's way in, where the tree of pages used to be read. Nothing of any other page
        // is read. The slugs that are taken: one, as for a post that is published. It has another
        // slug again, and its address is kept.
        ("save a page where it is", 12),
        ("trash three posts", 11),
        // Restored, every entry is a draft: one statement.
        ("restore three posts", 9),
        ("trash every post of the round", 11),
        // What the six are filed under, that held, and it taken off each: eight.
        ("delete every post of the round", 17),
        // One status among the ticked: one statement.
        ("trash a page", 8),
        // The children of the deleted page are read, and given to its parent: two more than
        // for a page that has none to give. MySQL and MariaDB read their keys first, one more,
        // so that no new entry waits for them.
        ("delete a page that has a child", 10 + by_its_key),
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
/// of their own: a script on the site.
///
/// It is read back whoever saves, so that nobody takes the number for a slip: an Editor's change
/// to a Contributor's stored body holds the Contributor's markup. So an Editor's and an
/// Administrator's change that writes a body costs the same ONE STATEMENT MORE on the three
/// servers as an author's (an add with a body 5 to 6; a save that changes the body 8 to 9).
///
/// What does not cost it, and is pinned here so that it stays so: a save that leaves the body
/// as the row holds it, for ANY role (the statement then names no body: the row keeps the
/// one it has); a change with no body; and ANY change on
/// SQLite, which keeps what it is handed. No page view runs it.
///
/// (The numbers below are of a post, which costs more than those of the history above by what it
/// is filed under: four for an add, three for a save. See [`changes`]. And each save below changes
/// a text, and leaves what was there before: one more, by which no text leaves the database.)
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
    // As every post is, it is under a category, which each save below sends as it is.
    let category = add_category(&app, &eves, "News", None).await?;
    Taggable::<Tag>::for_model("content_entry", own.id)
        .attach(&[category])
        .await?;
    let category = category.to_string();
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
        app.put(&edit).form(form(&[
            ("title", title),
            ("status", "draft"),
            ("body", body),
            ("categories", &category),
        ]))
    };

    // An add under no category: nine statements (ten on MySQL, which reads the row it inserted),
    // and the one that reads a body back where there is a body, for an author and for an editor
    // alike.
    let plain = count(add("No body", ""), &arts).await;
    assert_eq!(plain, 9 + read_back, "an author's add with no body");
    assert_eq!(count(add("A body", "<p>Text</p>"), &arts).await, plain + asks);
    assert_eq!(count(add("An editor's, no body", ""), &eves).await, plain);
    assert_eq!(count(add("An editor's body", "<p>Text</p>"), &eves).await, plain + asks);
    // A save: the first writes the body; the second sends it back as it is stored.
    let changed = count(save("Saved", "<p>Text</p>"), &arts).await;
    let kept = count(save("Saved again", "<p>Text</p>"), &arts).await;
    assert_eq!(
        kept, 12,
        "an author's save with the body kept: nothing more, on any database"
    );
    assert_eq!(changed, 12 + asks, "an author's save that changes the body");
    // An editor's: the same two numbers.
    assert_eq!(
        count(save("An editor's", "<p>Other text</p>"), &eves).await,
        12 + asks,
        "an editor's save that changes the body"
    );
    assert_eq!(
        count(save("An editor's again", "<p>Other text</p>"), &eves).await,
        12,
        "an editor's save with the body kept: nothing more, on any database"
    );
    assert_eq!(
        count(save("An editor empties it", ""), &eves).await,
        12,
        "a save that empties the body writes nothing a database could cut"
    );

    Ok(())
}

/// What an entry's history and its autosave cost, pinned like the rest. The admin's own two come first, and every
/// address asks for the entry, its author's name, and for a post the categories and what it is filed under, before
/// it asks for its history: six, as the edit screen does.
#[laravel::test(app = create)]
async fn the_history_of_an_entry_costs_a_fixed_number_of_queries(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let post = plant(Kind::Post, &people.author, "First", Status::Draft, at).await?.id;
    let queries = Queries::listen();
    let read_back = usize::from(driver() != "sqlite");
    let screen = format!("/admin/posts/{post}/revisions");
    let sent = |values: [&str; 3]| {
        let [title, body, excerpt] = values;
        serde_json::json!({
            "form": "0123456789abcdef0123456789abcdef",
            "values": { "title": title, "body": body, "excerpt": excerpt },
        })
    };
    // By a few, and then by twenty-five more: the same.
    for (round, (versions, kept)) in [(2, 2), (25, KEPT)].into_iter().enumerate() {
        for number in 0..versions {
            let title = format!("Version {round}, {number}");
            let session = if number % 2 == 0 {
                &eves
            } else {
                &enter(&app, "Art").await
            };
            save(
                &app,
                session,
                "posts",
                post,
                &[("title", &title), ("body", "<p>x</p>"), ("status", "draft")],
            )
            .await
            .assert_redirect();
        }
        settled(post, kept).await?;
        let first: i64 = db::table("content_revisions")
            .filter(db::col("entry_id").eq(post))
            .max("id")
            .await?
            .expect("a version is there");
        let count = |what: &str, budget: usize| {
            let ran = queries.take();
            assert_eq!(ran.len(), budget, "{what}, round {round}, ran:\n  {}", ran.join("\n  "));
        };
        let json = async |request: laravel::testing::TestRequest| {
            queries.take();
            request
                .header("accept", "application/json")
                .with_cookies_from(&eves)
                .await
                .assert_ok();
        };
        // The entry is read, and the person, and what they hold, again behind the entry's row: three. The autosave
        // is written: one. Its text is read back: one where a server could change it.
        for (what, title) in [("the first autosave", "Typed"), ("the next", "Typed on")] {
            json(
                app.post(format!("/admin/posts/{post}/autosave"))
                    .json(sent([title, "<p>y</p>", ""])),
            )
            .await;
            count(what, 10 + read_back);
        }
        // The earlier versions, the autosave, and the names of whoever wrote them: three.
        queries.take();
        visit(&app, &eves, &screen).await.assert_ok();
        count("the compare screen", 9);
        for version in ["autosave".to_owned(), first.to_string()] {
            json(app.get(format!("{screen}/{version}"))).await;
            count("the words of a version", 7);
        }
        json(app.get(format!("{screen}/current"))).await;
        count("the words the entry has", 6);

        // What was typed is what the entry says: it is let go of, and nothing is written.
        let entry = stored(post).await?.expect("the entry is there");
        json(
            app.post(format!("/admin/posts/{post}/autosave"))
                .json(sent([&entry.title, &entry.body, &entry.excerpt])),
        )
        .await;
        count("an autosave of what the entry says", 10);

        // The version, and a save. There is room for the version it adds, so nothing is deleted after it.
        let oldest = db::table("content_revisions").filter(db::col("entry_id").eq(post));
        let oldest = oldest.min::<i64>("id").await?.expect("a version is there");
        db::table("content_revisions")
            .filter(db::col("id").eq(oldest))
            .delete()
            .await?;
        let seen = page(&app, &eves, &screen).await["options"]["seen"].clone();
        let words = app
            .get(format!("{screen}/{first}"))
            .header("accept", "application/json")
            .with_cookies_from(&eves)
            .await;
        let mark = words.json()["mark"].clone();
        queries.take();
        app.post(format!("{screen}/{first}/restore"))
            .json(serde_json::json!({ "seen": seen, "mark": mark }))
            .with_cookies_from(&eves)
            .await
            .assert_redirect_to(format!("/admin/posts/{post}/edit"));
        count("restoring a version", 14);
    }

    // A page asks for no categories and for nothing it is filed under, and for its parents where the screen shows them.
    let id = plant(Kind::Page, &people.editor, "A page", Status::Draft, at).await?.id;
    queries.take();
    app.post(format!("/admin/pages/{id}/autosave"))
        .json(sent(["Typed", "<p>x</p>", ""]))
        .header("accept", "application/json")
        .with_cookies_from(&eves)
        .await
        .assert_ok();
    let kept = queries.take().len();
    visit(&app, &eves, &format!("/admin/pages/{id}/revisions"))
        .await
        .assert_ok();
    assert_eq!(
        (kept, queries.take().len()),
        (8 + read_back, 8),
        "a page's autosave, and its compare screen"
    );

    // A draft made of what is typed: as an add of a post under no category, which is given the default one.
    queries.take();
    app.post("/admin/posts/autosave")
        .json(sent(["A new post", "<p>x</p>", ""]))
        .header("accept", "application/json")
        .with_cookies_from(&eves)
        .await
        .assert_ok();
    let ran = queries.take();
    let own_key = usize::from(driver() == "mysql");
    assert_eq!(
        ran.len(),
        9 + read_back + own_key,
        "a draft of what is typed ran:\n  {}",
        ran.join("\n  ")
    );

    Ok(())
}

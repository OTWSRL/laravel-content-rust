//! No request reads every page: a page's form is sent one page of parents to choose from, a
//! search narrows it, and a move reads the line above the parent it asks for and nothing else.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, values};
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};
use serde_json::Value;

/// The choices of a form's parent picker: each one's key and its name.
fn choices(props: &Value) -> Vec<(String, String)> {
    let field = props["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == "parent")
        .expect("a page's form has a parent");
    assert_eq!(field["type"], "lookup", "the parent is found by searching");

    field["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| {
            (
                option[0].as_str().unwrap().to_owned(),
                option[1].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn names(props: &Value) -> Vec<String> {
    choices(props).into_iter().map(|(_, name)| name).collect()
}

/// Plants `count` pages of `author`, a few hundred rows to a statement: `Bulk 0000`, `Bulk
/// 0001` and so on, each with a title two hundred characters long, as the review's were.
async fn many_pages(author: &Account, count: usize, status: &str) -> laravel::Result<()> {
    many_pages_named(author, count, status, "Bulk").await
}

/// The same, with titles that begin with `name`.
async fn many_pages_named(author: &Account, count: usize, status: &str, name: &str) -> laravel::Result<()> {
    let at = moment("2026-12-01T00:00:00Z");
    let numbers: Vec<usize> = (0..count).collect();
    for some in numbers.chunks(500) {
        let rows: Vec<_> = some
            .iter()
            .map(|number| {
                let public = (status == "publish").then(|| format!("bulk-{number}"));
                let remembered = (status == "trash").then_some("draft");
                values! {
                    "type": "page",
                    title: format!("{name} {number:04} {}", "x".repeat(190)),
                    slug: format!("bulk-{number}"),
                    public_slug: public,
                    body: "",
                    excerpt: "",
                    status: status,
                    trashed_status: remembered,
                    author_id: author.id,
                    menu_order: 0,
                    published_at: at,
                    month: 202_612,
                    created_at: at,
                    updated_at: at,
                }
            })
            .collect();
        db::table(TABLE).insert(rows).await?;
    }

    Ok(())
}

/// Every statement run since the last `take`, with how many rows it gave back.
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

/// What three reviews showed: every form of a page read every page and sent every title, 21 MB
/// a form with a hundred thousand pages, and a few forms asked at once held the site up for
/// everyone. A form is now sent the page's own parent and at most a hundred pages to choose
/// from, whatever the number of pages, in as many statements as it ran with three pages.
#[laravel::test(app = create)]
async fn a_pages_form_does_not_grow_with_the_number_of_pages(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let parent = plant(Kind::Page, &eve, "Zebra crossing", Status::Publish, at).await?;
    let child = plant(Kind::Page, &eve, "Zebra stripes", Status::Draft, at).await?;
    db::table(TABLE)
        .filter(Entry::id.eq(child.id))
        .update(values! { parent_id: parent.id })
        .await?;
    let edit = format!("/admin/pages/{}/edit", child.id);
    let statements = Statements::listen();
    let mut measured = Vec::new();
    for round in 0..2 {
        if round == 1 {
            many_pages(&eve, 3_000, "draft").await?;
        }
        for path in ["/admin/pages/new", edit.as_str()] {
            statements.take();
            let answer = visit(&app, &eves, path).await;
            answer.assert_ok();
            let ran = statements.take();
            // The database is asked for a hundred pages and no more: the admin would cut a longer
            // answer to a hundred too, after every row of it had been read into the process.
            let asked: Vec<&String> = ran
                .iter()
                .filter(|sql| sql.to_lowercase().contains("order by") && sql.contains("title"))
                .collect();
            assert_eq!(asked.len(), 1, "{path} asks for its choices once: {asked:?}");
            assert!(
                asked[0].trim_end().to_lowercase().ends_with("limit 100"),
                "{path} asked for: …{}",
                &asked[0][asked[0].len().saturating_sub(120)..]
            );
            let ran = ran.len();
            let (size, props) = (answer.text().len(), answer.json()["props"].clone());
            let offered = choices(&props);
            assert!(
                offered.len() <= 100,
                "{path} sent {} pages to choose from",
                offered.len()
            );
            // A form with a body and nine fields, and a hundred titles of two hundred characters.
            assert!(size < 60_000, "{path} is {size} bytes long");
            measured.push((path, ran));
            if path == edit {
                // The page's own parent comes first, whatever else there is to choose from, and
                // the form shows it as chosen.
                assert_eq!(offered[0], (parent.id.to_string(), "Zebra crossing".to_owned()));
                assert_eq!(props["values"]["parent"], parent.id.to_string());
                // The page itself is never among its own choices.
                assert!(offered.iter().all(|(key, _)| *key != child.id.to_string()));
            }
        }
    }
    // The same statements with three pages and with three thousand.
    assert_eq!(measured[..2], measured[2..], "what each form ran");

    Ok(())
}

/// A search narrows the choices by title, and what was typed is matched as text.
#[laravel::test(app = create)]
async fn the_parent_picker_is_searched_by_title(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    many_pages(&eve, 300, "draft").await?;
    for title in [
        "Needle in the hay",
        "Another needle",
        "100% wool",
        "100 percent",
        "a_b",
        "aXb",
    ] {
        plant(Kind::Page, &eve, title, Status::Draft, at).await?;
    }
    let binned = plant(Kind::Page, &eve, "Needle thrown away", Status::Draft, at).await?;
    bulk(&app, &eves, "pages", "trash", &[binned.id]).await;
    plant(Kind::Post, &eve, "Needle of a post", Status::Publish, at).await?;
    let found = async |search: &str| {
        let path = format!(
            "/admin/pages/new?lookup=parent&s={}",
            search.replace('%', "%25").replace(' ', "%20")
        );
        names(&page(&app, &eves, &path).await)
    };

    // Without a search: the first hundred by title.
    let first = names(&page(&app, &eves, "/admin/pages/new").await);
    assert_eq!(first.len(), 100);
    // By title, in the database's own order of text, and the same pages each time.
    assert_eq!(names(&page(&app, &eves, "/admin/pages/new").await), first);
    assert!(
        first.iter().filter(|name| name.starts_with("Bulk ")).count() >= 94,
        "{first:?}"
    );
    assert!(
        !first.contains(&"Needle in the hay".to_owned()),
        "it is past the first hundred"
    );
    // With one: the pages whose title holds the text, and neither the one in the Trash nor the
    // post. PostgreSQL, MySQL and MariaDB read capitals alike here, and SQLite does for ASCII.
    assert_eq!(found("needle").await, ["Another needle", "Needle in the hay"]);
    assert_eq!(found("Needle in").await, ["Needle in the hay"]);
    // `%` and `_` are characters of a title, and match themselves alone.
    assert_eq!(found("100%").await, ["100% wool"]);
    assert_eq!(found("a_b").await, ["a_b"]);
    assert_eq!(found("%").await, ["100% wool"]);
    assert!(found("no such page anywhere").await.is_empty());
    // Pages in the Trash take none of the hundred places: a hundred and fifty of them, each
    // before "Another needle" by its title and each with the word in it, and the two are found.
    many_pages_named(&eve, 150, "trash", "A needle long gone").await?;
    assert_eq!(found("needle").await, ["Another needle", "Needle in the hay"]);
    // A search for another field, and one too long to have been typed, are no search.
    assert_eq!(
        names(&page(&app, &eves, "/admin/pages/new?lookup=title&s=needle").await),
        first
    );
    let long = format!("/admin/pages/new?lookup=parent&s={}", "n".repeat(101));
    assert_eq!(names(&page(&app, &eves, &long).await), first);

    Ok(())
}

/// The picker is a read of the pages, and a search is one too: someone who may not edit other
/// people's pages finds their own and the public ones, by any text, and none of the others by
/// title, by key or by number.
#[laravel::test(app = create)]
async fn a_search_finds_nobody_a_page_they_are_not_shown(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    role_with("page_writer", &["access_admin", "edit_pages", "publish_pages"]).await?;
    let pat = account_as("Pat", "page_writer").await?;
    let pats = enter(&app, "Pat").await;
    let at = moment("2026-12-01T00:00:00Z");
    plant(Kind::Page, &eve, "Plan in the open", Status::Publish, at).await?;
    let secret = plant(Kind::Page, &eve, "Plan kept secret", Status::Draft, at).await?;
    let waiting = plant(Kind::Page, &eve, "Plan waiting", Status::Pending, at).await?;
    let later = plant(
        Kind::Page,
        &eve,
        "Plan for the launch",
        Status::Publish,
        moment("2027-03-01T00:00:00Z"),
    )
    .await?;
    let own = plant(Kind::Page, &pat, "Plan of Pat's own", Status::Draft, at).await?;
    let hidden = [&secret, &waiting, &later];

    for search in ["Plan", "plan kept", "secret", "launch", "waiting", "a", "e"] {
        let path = format!("/admin/pages/new?lookup=parent&s={}", search.replace(' ', "%20"));
        let found = choices(&page(&app, &pats, &path).await);
        for entry in hidden {
            assert!(
                found
                    .iter()
                    .all(|(key, name)| *key != entry.id.to_string() && *name != entry.title),
                "{search} found {found:?}"
            );
        }
    }
    let found = names(&page(&app, &pats, "/admin/pages/new?lookup=parent&s=Plan").await);
    assert_eq!(found, ["Plan in the open", "Plan of Pat's own"]);
    // From the form of a page of their own too, which is not among its own choices.
    let edit = format!("/admin/pages/{}/edit?lookup=parent&s=Plan", own.id);
    assert_eq!(names(&page(&app, &pats, &edit).await), ["Plan in the open"]);
    // An editor is shown them all.
    let eves = enter(&app, "Eve").await;
    assert_eq!(
        names(&page(&app, &eves, "/admin/pages/new?lookup=parent&s=Plan").await).len(),
        5
    );

    // The pages a person isn't shown take none of the places among their choices either: it is
    // the database that is asked for the pages they are shown, and not a page of all pages that
    // is then gone through. Three hundred of Eve's drafts, each before "Plan" by its title, and
    // Pat is still offered the two.
    many_pages(&eve, 300, "draft").await?;
    assert_eq!(
        names(&page(&app, &pats, "/admin/pages/new").await),
        ["Plan in the open", "Plan of Pat's own"]
    );
    assert_eq!(names(&page(&app, &eves, "/admin/pages/new").await).len(), 100);

    Ok(())
}

/// How many of the statements `ran` hold rows.
fn holds(ran: &[String]) -> usize {
    ran.iter()
        .filter(|sql| {
            let sql = sql.to_lowercase();
            sql.contains("for update") || sql.contains("for share") || sql.contains("lock in share mode")
        })
        .count()
}

/// A parent typed by hand that the person isn't shown, one that isn't there, one in the Trash
/// and a post's key are told apart by nothing: one message, and as many statements. And each is
/// refused with nothing held: a review found that the line of pages above such a parent was
/// held before the sender was asked whether the parent was theirs to choose, so that someone
/// with the least a page's screen asks for held other people's rows by naming their keys.
#[laravel::test(app = create)]
async fn a_parent_the_person_is_not_shown_answers_as_one_that_is_not_there(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    role_with("page_writer", &["access_admin", "edit_pages", "publish_pages"]).await?;
    let pat = account_as("Pat", "page_writer").await?;
    let pats = enter(&app, "Pat").await;
    let at = moment("2026-12-01T00:00:00Z");
    let secret = plant(Kind::Page, &eve, "Eve's secret plan", Status::Draft, at).await?;
    let post = plant(Kind::Post, &eve, "A post", Status::Publish, at).await?;
    let own = plant(Kind::Page, &pat, "Pat's own", Status::Draft, at).await?;
    // A page of Eve's under her secret one, so that the hidden parent has a line above it, and
    // one of Pat's own that is in the Trash.
    let deeper = plant(Kind::Page, &eve, "Under the secret plan", Status::Draft, at).await?;
    db::table(TABLE)
        .filter(db::col("id").eq(deeper.id))
        .update(values! { parent_id: secret.id })
        .await?;
    let binned = plant(Kind::Page, &pat, "Pat's, in the Trash", Status::Draft, at).await?;
    db::table(TABLE)
        .filter(db::col("id").eq(binned.id))
        .update(values! { status: "trash", trashed_status: "draft" })
        .await?;
    let edit = format!("/admin/pages/{}/edit", own.id);
    let statements = Statements::listen();
    let mut answers = Vec::new();
    for parent in [secret.id, post.id, 999_999, deeper.id, binned.id] {
        let parent = parent.to_string();
        statements.take();
        let refused = save(
            &app,
            &pats,
            "pages",
            own.id,
            &[("title", "Pat's own"), ("status", "draft"), ("parent", &parent)],
        )
        .await;
        let ran = statements.take();
        refused.assert_redirect_to(&edit);
        let said = errors(&app, &refused, &edit).await;
        answers.push((said["parent"].clone(), ran.len(), holds(&ran)));
        statements.take();
        let refused = add(
            &app,
            &pats,
            "pages",
            &[("title", "Under it"), ("status", "draft"), ("parent", &parent)],
        )
        .await;
        let ran = statements.take();
        refused.assert_redirect_to("/admin/pages/new");
        let said = errors(&app, &refused, "/admin/pages/new").await;
        // Of the pages, a refused add reads the line above the parent it names, once, and
        // nothing more: it never comes to the statement that holds that line.
        let of_the_pages = ran.iter().filter(|sql| sql.contains(TABLE)).count();
        assert_eq!(
            of_the_pages,
            1,
            "a refused add under {parent} ran:\n  {}",
            ran.join("\n  ")
        );
        answers.push((said["parent"].clone(), ran.len(), holds(&ran)));
    }
    assert_eq!(answers[0].0, "Choose one of the options for Parent.");
    assert_eq!(answers[0], answers[2], "a save: a hidden page and a post's key");
    assert_eq!(answers[0], answers[4], "a save: a hidden page and no page");
    assert_eq!(
        answers[0], answers[6],
        "a save: a hidden page and one with a line above it"
    );
    assert_eq!(answers[0], answers[8], "a save: a hidden page and one in the Trash");
    assert_eq!(answers[1], answers[3], "an add: a hidden page and a post's key");
    assert_eq!(answers[1], answers[5], "an add: a hidden page and no page");
    assert_eq!(
        answers[1], answers[7],
        "an add: a hidden page and one with a line above it"
    );
    assert_eq!(answers[1], answers[9], "an add: a hidden page and one in the Trash");
    // A refused add holds nothing at all, and neither does a refused move: whether the parent
    // is the person's to choose is asked with nothing held, the page's own row included.
    // (SQLite has no rows to hold: one writer works at a time.)
    let held_rows = usize::from(driver() != "sqlite");
    assert_eq!(answers[1].2, 0, "a refused add holds nothing");
    assert_eq!(answers[0].2, 0, "a refused move holds nothing");
    assert_eq!(stored(own.id).await?.unwrap().parent_id, None);
    assert_eq!(Entry::query().filter(Entry::title.eq("Under it")).count().await?, 0);

    // The admin asks the package whether a parent is a choice before it saves, and the package
    // passes a page's parent on to its own look behind the rows. So that look is the one that
    // refuses, also what is no page's key at all, and a key in another spelling.
    let public = plant(Kind::Page, &eve, "Eve's public page", Status::Publish, at).await?;
    for parent in [
        "abc",
        &format!("0{}", public.id),
        &format!("+{}", public.id),
        "1 or 1=1",
    ] {
        let refused = save(
            &app,
            &pats,
            "pages",
            own.id,
            &[("title", "Pat's own"), ("status", "draft"), ("parent", parent)],
        )
        .await;
        refused.assert_redirect_to(&edit);
        assert_eq!(errors(&app, &refused, &edit).await["parent"], answers[0].0, "{parent}");
        assert_eq!(stored(own.id).await?.unwrap().parent_id, None, "{parent}");
    }
    // An add that IS made holds nothing either: it looks at the line above its parent once and
    // writes the page. A review found that adds which held that line, lowest key first, ended
    // an editor's moves of the pages in it, which hold their own page first.
    statements.take();
    add(
        &app,
        &pats,
        "pages",
        &[
            ("title", "Under Eve's public page"),
            ("status", "draft"),
            ("parent", &public.id.to_string()),
        ],
    )
    .await
    .assert_redirect();
    let ran = statements.take();
    assert_eq!(
        Entry::query()
            .filter(Entry::title.eq("Under Eve's public page"))
            .filter(Entry::parent_id.eq(public.id))
            .count()
            .await?,
        1
    );
    assert_eq!(holds(&ran), 0, "an add holds no row:\n  {}", ran.join("\n  "));
    // Before it writes the page. (MySQL can't hand back the row it inserted, so the framework
    // reads that one row afterwards.)
    let before_the_write = ran
        .iter()
        .take_while(|sql| !sql.trim_start().to_lowercase().starts_with("insert"))
        .filter(|sql| sql.contains(TABLE))
        .count();
    assert_eq!(
        before_the_write,
        1,
        "an add reads the pages once:\n  {}",
        ran.join("\n  ")
    );
    // The control: the page Pat is offered is taken by a move, which holds its own page and the
    // line above the parent in ONE statement, by their keys: a change holds the rows of this
    // table in one order, its first row included.
    statements.take();
    save(
        &app,
        &pats,
        "pages",
        own.id,
        &[
            ("title", "Pat's own"),
            ("status", "draft"),
            ("parent", &public.id.to_string()),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    let ran = statements.take();
    assert_eq!(
        holds(&ran),
        held_rows,
        "a move holds its page and the line in one statement:\n  {}",
        ran.join("\n  ")
    );
    if held_rows == 1 {
        let hold = ran
            .iter()
            .find(|sql| sql.to_lowercase().contains("for update"))
            .expect("a statement that holds");
        assert!(
            hold.to_lowercase().contains(" in (") && hold.to_lowercase().contains("order by"),
            "by the keys, in their order: {hold}"
        );
    }
    assert_eq!(stored(own.id).await?.unwrap().parent_id, Some(public.id));

    Ok(())
}

/// A save that leaves a page where it is asks nothing about any other page: it runs what the
/// save of a post runs, however many pages there are and whatever is above the page.
#[laravel::test(app = create)]
async fn a_save_that_moves_nothing_reads_no_other_page(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    many_pages(&eve, 1_000, "draft").await?;
    let top = plant(Kind::Page, &eve, "Top", Status::Draft, at).await?;
    let under = plant(Kind::Page, &eve, "Under", Status::Draft, at).await?;
    db::table(TABLE)
        .filter(Entry::id.eq(under.id))
        .update(values! { parent_id: top.id })
        .await?;
    let statements = Statements::listen();
    let edit = format!("/admin/pages/{}/edit", under.id);
    let top_id = top.id.to_string();
    let saved = save(
        &app,
        &eves,
        "pages",
        under.id,
        &[("title", "Under, renamed"), ("status", "draft"), ("parent", &top_id)],
    )
    .await;
    saved.assert_redirect_to(&edit);
    let ran = statements.take();
    assert_eq!(stored(under.id).await?.unwrap().title, "Under, renamed");
    assert_eq!(stored(under.id).await?.unwrap().parent_id, Some(top.id));
    // None of them is a read of the pages as a whole: each names the page, its parent, or the
    // account by a key.
    for sql in &ran {
        let sql = sql.to_lowercase();
        if sql.contains("content_entries") && sql.trim_start().starts_with("select") {
            assert!(
                sql.contains("\"id\" =") || sql.contains("`id` =") || sql.contains("id = "),
                "a save that moves nothing ran: {sql}"
            );
        }
    }

    Ok(())
}

/// A move that would put a page too deep is refused where a parent that isn't there is refused:
/// at the look, with nothing held and before the save holds anything of its own. What is under
/// the moved page is counted in that look. (It is counted a second time behind the hold, and a
/// check found that with the first count gone no test noticed: the move was still refused, but
/// only once it held its page and the line above the parent.)
#[laravel::test(app = create)]
async fn a_move_that_would_go_too_deep_is_refused_at_the_look(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    // A line of nine pages, each under the one before: under the ninth there is room for one
    // level and no more.
    let mut above: Option<i64> = None;
    for level in 1..=9 {
        let page = plant(Kind::Page, &eve, &format!("Level {level}"), Status::Publish, at).await?;
        if let Some(parent) = above {
            db::table(TABLE)
                .filter(Entry::id.eq(page.id))
                .update(values! { parent_id: parent })
                .await?;
        }
        above = Some(page.id);
    }
    let ninth = above.expect("the line was planted");
    // A page with one page under it takes two levels.
    let moved = plant(Kind::Page, &eve, "With a child", Status::Publish, at).await?;
    let child = plant(Kind::Page, &eve, "The child", Status::Publish, at).await?;
    db::table(TABLE)
        .filter(Entry::id.eq(child.id))
        .update(values! { parent_id: moved.id })
        .await?;
    let edit = format!("/admin/pages/{}/edit", moved.id);
    let statements = Statements::listen();
    let mut refusals = Vec::new();
    for parent in [999_999, ninth] {
        let parent = parent.to_string();
        statements.take();
        let refused = save(
            &app,
            &eves,
            "pages",
            moved.id,
            &[("title", "With a child"), ("status", "publish"), ("parent", &parent)],
        )
        .await;
        let ran = statements.take();
        refused.assert_redirect_to(&edit);
        let said = errors(&app, &refused, &edit).await;
        let of_the_pages = ran.iter().filter(|sql| sql.contains(TABLE)).count();
        refusals.push((
            said["parent"].as_str().unwrap_or_default().to_owned(),
            of_the_pages,
            holds(&ran),
        ));
    }
    assert_eq!(refusals[0].0, "Choose one of the options for Parent.");
    assert!(
        refusals[1].0.starts_with("Pages go 10 levels deep at most"),
        "{refusals:?}"
    );
    assert_eq!(
        (refusals[1].1, refusals[1].2),
        (refusals[0].1, 0),
        "too deep is refused with what a parent that isn't there is refused with, and nothing held: {refusals:?}"
    );
    assert_eq!(stored(moved.id).await?.unwrap().parent_id, None);
    // The control: the child alone takes one level, fits under the ninth, and is moved.
    let ninth_id = ninth.to_string();
    save(
        &app,
        &eves,
        "pages",
        child.id,
        &[("title", "The child"), ("status", "publish"), ("parent", &ninth_id)],
    )
    .await
    .assert_redirect_to(format!("/admin/pages/{}/edit", child.id));
    assert_eq!(stored(child.id).await?.unwrap().parent_id, Some(ninth));

    Ok(())
}

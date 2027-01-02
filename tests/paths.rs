//! Pages under others: the path a page is found at, the page at a path, and every page as a tree. No path names a page
//! that isn't public.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, values};
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{
    Entry, Found, FoundPage, Kind, Status, TABLE, find_by_path, find_page, find_published, page_tree, path_of,
};
use serde_json::{Value, json};

const NOW: &str = "2026-12-22T10:00:00Z";
const LATER: &str = "2099-01-01T00:00:00Z";
/// No entry has this key.
const NOBODY: i64 = 987_654;

/// The statements that ran, without the marks each database puts around a name.
fn heard() -> impl Fn() -> Vec<String> {
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        seen.lock().unwrap_or_else(PoisonError::into_inner).push(sql);
    });

    move || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner))
}

/// A public page titled `title` under `parent`.
async fn under(author: &Account, title: &str, parent: Option<i64>) -> laravel::Result<Entry> {
    let page = plant(Kind::Page, author, title, Status::Publish, moment(NOW)).await?;
    set(page.id, values! { parent_id: parent }).await?;

    Ok(stored(page.id).await?.expect("the page is there"))
}

/// Writes to the row `id` past the model, as something else may.
async fn set(id: i64, values: db::Values) -> laravel::Result<()> {
    db::table(TABLE).filter(Entry::id.eq(id)).update(values).await?;

    Ok(())
}

async fn found(asked: &str) -> laravel::Result<Option<(String, String)>> {
    let Some(FoundPage { page, path, moved }) = find_page(asked).await? else {
        return Ok(None);
    };
    // Whoever is sent on is there: nobody is sent twice.
    assert_ne!(moved, asked == path, "{asked}");
    let there = find_page(&path).await?.expect("the page is at its path");
    assert_eq!(
        (there.page.id, &there.path, there.moved),
        (page.id, &path, false),
        "{asked}"
    );

    Ok(Some((page.title, path)))
}

/// Each page of the tree as `path` with its level in front.
async fn tree() -> laravel::Result<Vec<String>> {
    let tree = page_tree().await?;
    for page in &tree {
        assert_eq!(page.path.split('/').count(), page.level + 1, "{}", page.path);
        assert!(page.path.ends_with(&page.public_slug), "{}", page.path);
        // The three of them say the same.
        let entry = stored(page.id).await?.expect("the page is there");
        assert_eq!(path_of(&entry).await?.as_ref(), Some(&page.path));
        assert_eq!(found(&page.path).await?, Some((page.title.clone(), page.path.clone())));
    }

    Ok(tree
        .into_iter()
        .map(|page| format!("{} {}", page.level, page.path))
        .collect())
}

fn some(title: &str, path: &str) -> Option<(String, String)> {
    Some((title.to_owned(), path.to_owned()))
}

/// Who a form's or a list's page is asked for by, and what it says of where the page is seen.
async fn linked(app: &Application, session: &TestResponse, page: &Entry) -> (Value, Value) {
    let list = common::page(app, session, "/admin/pages").await;
    let row = list["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["cells"]["title"] == page.title)
        .unwrap_or_else(|| panic!("no row titled {}", page.title))
        .clone();
    let form = common::page(app, session, &format!("/admin/pages/{}/edit", page.id)).await;

    (row["at"].clone(), form["site"]["at"].clone())
}

/// The site whose pages are found by their path, as the README has it.
fn by_path() -> Application {
    seen_at(
        "/blog/{slug}",
        "/{path}",
        otwdesign_content::service_provider().previews(Kind::Page, show),
    )
    .create()
}

#[laravel::test(app = create)]
async fn a_page_is_found_under_those_above_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let about = under(&eve, "About", None).await?;
    let team = under(&eve, "Team", Some(about.id)).await?;
    let people = under(&eve, "People", Some(team.id)).await?;
    let post = plant(Kind::Post, &eve, "News", Status::Publish, moment(NOW)).await?;

    assert_eq!(path_of(&about).await?.as_deref(), Some("about"));
    assert_eq!(path_of(&people).await?.as_deref(), Some("about/team/people"));
    assert_eq!(path_of(&post).await?, None, "a post stands under none");

    // By its last part, whatever stands before it: at its old address and at one that never was.
    for asked in [
        "about/team/people",
        "people",
        "team/people",
        "elsewhere/people",
        "about//people",
    ] {
        assert_eq!(found(asked).await?, some("People", "about/team/people"), "{asked}");
    }
    for asked in [
        "",
        "/",
        "//",
        "about/nobody",
        "news",
        "people/nobody",
        "..",
        "about/team//",
        "about%2Fteam",
        "people%00",
        "%FF",
        "%",
    ] {
        assert_eq!(found(asked).await?, None, "{asked}");
    }

    // As an address has it: from its first `/`, with one at its end or none, and percent-encoded.
    set(team.id, values! { public_slug: "té am 100%" }).await?;
    for (asked, moved) in [
        ("/about/t%C3%A9%20am%20100%25/people", false),
        ("/about/t%c3%a9%20am%20100%25/people/", false),
        ("/about/té am 100%/people", false),
        ("/about/%74%C3%A9%20am%20100%25/people", false),
        ("//about/t%C3%A9%20am%20100%25/people", true),
        ("/about%2Ft%C3%A9%20am%20100%25/people", true),
        ("/team/people", true),
    ] {
        let found = find_page(asked).await?.expect(asked);
        assert_eq!(
            (found.path.as_str(), found.moved),
            ("about/té am 100%/people", moved),
            "{asked}"
        );
    }

    Ok(())
}

/// A page that no visitor finds is named in no path, and its name in an address changes no answer.
#[laravel::test]
async fn a_page_above_that_is_not_public_is_never_named() -> laravel::Result<()> {
    let app = by_path();
    app.scope(async || {
        app.travel_to(moment(NOW));
        let people = people().await?;
        // She writes pages and is shown nobody else's that isn't public.
        role_with(
            "page-writer",
            &["access_admin", "edit_pages", "edit_published_pages", "publish_pages"],
        )
        .await?;
        let writer = account_as("Pia", "page-writer").await?;
        let pias = enter(&app, "Pia").await;
        let eves = enter(&app, "Eve").await;

        let top = under(&people.editor, "Company", None).await?;
        let above = under(&people.editor, "Hidden plans", Some(top.id)).await?;
        let page = under(&writer, "Team", Some(above.id)).await?;
        let below = under(&writer, "People", Some(page.id)).await?;
        let whole = "company/hidden-plans/team/people";
        assert_eq!(path_of(&below).await?.as_deref(), Some(whole));
        assert_eq!(
            linked(&app, &pias, &below).await,
            (json!(whole), json!(format!("/{whole}")))
        );

        for (which, status, at, kind) in [
            ("draft", Status::Draft, NOW, Kind::Page),
            ("planned", Status::Publish, LATER, Kind::Page),
            ("pending", Status::Pending, NOW, Kind::Page),
            ("in the Trash", Status::Trash, NOW, Kind::Page),
            ("no page", Status::Publish, NOW, Kind::Post),
        ] {
            let mut hidden = stored(above.id).await?.expect("the page is there");
            update!(hidden {
                status: status,
                published_at: moment(at),
                kind: kind
            })
            .await?;

            assert_eq!(path_of(&page).await?.as_deref(), Some("team"), "{which}");
            assert_eq!(path_of(&below).await?.as_deref(), Some("team/people"), "{which}");
            assert_eq!(path_of(&hidden).await?, None, "{which}");
            // Asked by a name that is hidden and by one that never was: the same answer, which names neither.
            for before in ["hidden-plans", "company/hidden-plans", "never-was", "company/never-was"] {
                assert_eq!(
                    found(&format!("{before}/team/people")).await?,
                    some("People", "team/people"),
                    "{which}, {before}"
                );
                assert_eq!(found(&format!("{before}/nobody")).await?, None, "{which}, {before}");
            }
            assert_eq!(found("company/hidden-plans").await?, None, "{which}");
            assert_eq!(tree().await?, ["0 company", "0 team", "1 team/people"], "{which}");
            // Nor in the admin, for her who may not see it and for somebody who may: it is the visitor's address.
            for session in [&pias, &eves] {
                let (row, form) = linked(&app, session, &below).await;
                assert_eq!((row, form), (json!("team/people"), json!("/team/people")), "{which}");
            }
            let list = common::page(&app, &pias, "/admin/pages").await.to_string();
            assert!(!list.to_lowercase().contains("hidden"), "{which}: {list}");
        }

        // Deleted by something else, and its pages left where they were.
        set(page.id, values! { parent_id: Some(NOBODY) }).await?;
        let page = stored(page.id).await?.expect("the page is there");
        assert_eq!(path_of(&page).await?.as_deref(), Some("team"));
        assert_eq!(found("team/people").await?, some("People", "team/people"));

        Ok(())
    })
    .await
}

/// What something else stored makes no path that leads nowhere, and none without an end.
#[laravel::test(app = create)]
async fn what_is_stored_otherwise_has_an_end_and_a_path_that_is_found(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let itself = under(&eve, "Itself", None).await?;
    set(itself.id, values! { parent_id: Some(itself.id) }).await?;
    let one = under(&eve, "One", None).await?;
    let two = under(&eve, "Two", Some(one.id)).await?;
    set(one.id, values! { parent_id: Some(two.id) }).await?;
    let slash = under(&eve, "Slash", None).await?;
    let dots = under(&eve, "Dots", None).await?;
    under(&eve, "Under a slash", Some(slash.id)).await?;
    under(&eve, "Under dots", Some(dots.id)).await?;
    set(slash.id, values! { public_slug: "a/b" }).await?;
    set(dots.id, values! { public_slug: ".." }).await?;

    assert_eq!(
        tree().await?,
        ["0 itself", "0 one", "0 two", "0 under-a-slash", "0 under-dots"]
    );
    // No address leads to these: a path's parts are its pages', and a browser takes the dots for a way up.
    for asked in ["a/b", "b", "..", "x/.."] {
        assert_eq!(found(asked).await?, None, "{asked}");
    }
    for title in ["Slash", "Dots"] {
        assert_eq!(path_of(&titled(title).await?).await?, None, "{title}");
    }

    // Fifteen under each other, where the admin allows ten: those further down stand at the top.
    let mut above = None;
    for number in 0..15 {
        above = Some(under(&eve, &format!("Deep {number:02}"), above).await?.id);
    }
    let path = path_of(&titled("Deep 09").await?).await?.expect("a path");
    assert_eq!(path.split('/').count(), 10, "{path}");
    assert!(path.starts_with("deep-00/deep-01/"), "{path}");
    for title in ["Deep 10", "Deep 14"] {
        let page = titled(title).await?;
        assert_eq!(path_of(&page).await?, page.public_slug, "{title}");
    }
    assert_eq!(tree().await?.len(), 20);

    Ok(())
}

/// Siblings stand by their place and then by their titles, each page after the one it is under.
#[laravel::test(app = create)]
async fn the_tree_is_in_the_order_of_a_menu(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let zoo = under(&eve, "Zoo", None).await?;
    let art = under(&eve, "art", None).await?;
    under(&eve, "Birds", None).await?;
    let last = under(&eve, "Aardvark", None).await?;
    set(last.id, values! { menu_order: 5 }).await?;
    set(zoo.id, values! { menu_order: -1 }).await?;
    under(&eve, "Lions", Some(zoo.id)).await?;
    let bears = under(&eve, "Bears", Some(zoo.id)).await?;
    under(&eve, "Polar", Some(bears.id)).await?;
    under(&eve, "Prints", Some(art.id)).await?;
    plant(Kind::Page, &eve, "Draft", Status::Draft, moment(NOW)).await?;
    plant(Kind::Post, &eve, "Post", Status::Publish, moment(NOW)).await?;

    let heard = heard();
    let pages = page_tree().await?;
    let ran = heard();
    assert_eq!(ran.len(), 1, "{ran:?}");
    let read = ran[0].split(" from ").next().unwrap_or_default();
    assert!(!read.contains("body") && !read.contains("excerpt"), "{read}");
    assert_eq!(
        tree().await?,
        [
            "0 zoo",
            "1 zoo/bears",
            "2 zoo/bears/polar",
            "1 zoo/lions",
            "0 art",
            "1 art/prints",
            "0 birds",
            "0 aardvark"
        ]
    );
    let polar = &pages[2];
    assert_eq!((polar.title.as_str(), polar.parent_id), ("Polar", Some(bears.id)));
    assert_eq!((pages[0].menu_order, pages[0].parent_id), (-1, None));

    Ok(())
}

/// A page at the top costs no statement more than its slug alone, and one under others a single one, by the keys of
/// the pages above it, however many of them there are. Where the address takes a slug, nothing is asked at all.
#[laravel::test]
async fn a_path_costs_one_statement_and_only_a_page_that_has_one_above_it() -> laravel::Result<()> {
    let mut costs = Vec::new();
    for app in [on_site().create(), by_path()] {
        let cost = app
            .scope(async || {
                app.travel_to(moment(NOW));
                let people = people().await?;
                let eves = enter(&app, "Eve").await;
                let about = under(&people.editor, "About", None).await?;
                let draft = plant(Kind::Page, &people.editor, "Draft", Status::Draft, moment(NOW)).await?;
                set(draft.id, values! { parent_id: Some(about.id) }).await?;
                let heard = heard();
                let mut counted = Vec::new();
                let ask = async |path: String| {
                    heard();
                    common::page(&app, &eves, &path).await;
                    heard().len()
                };
                for path in [
                    "/admin/pages".to_owned(),
                    format!("/admin/pages/{}/edit", about.id),
                    format!("/admin/pages/{}/edit", draft.id),
                ] {
                    counted.push(ask(path).await);
                }
                let mut team = about.id;
                for title in ["Team", "People", "Eve", "Garden"] {
                    team = under(&people.editor, title, Some(team)).await?.id;
                }
                counted.push(ask("/admin/pages".to_owned()).await);
                counted.push(ask(format!("/admin/pages/{team}/edit")).await);
                heard();
                assert_eq!(path_of(&about).await?.as_deref(), Some("about"));
                assert_eq!(heard().len(), 0);
                find_page("about").await?;
                assert_eq!(heard().len(), 1);
                let found = find_page("garden").await?.expect("the page is found");
                assert_eq!(found.path, "about/team/people/eve/garden");
                let ran = heard();
                assert_eq!(ran.len(), 2, "{ran:?}");
                assert!(
                    ran[1].starts_with(
                        "select content_entries.id, content_entries.parent_id, content_entries.public_slug from"
                    ),
                    "{ran:?}"
                );
                // By the keys of those above, and never by an index that every page is in: with 5,000 pages that took
                // PostgreSQL 2.6 ms in place of 0.08, and SQLite 0.33 in place of 0.04.
                let by_key = match driver().as_str() {
                    "sqlite" => "from content_entries not indexed where",
                    "postgres" => "lateral (select * from content_entries where id = line.id offset 0)",
                    _ => "from content_entries where content_entries.id in (select line.id from",
                };
                assert!(ran[1].contains(by_key), "{ran:?}");

                Ok::<_, laravel::Error>(counted)
            })
            .await?;
        costs.push(cost);
    }
    let more: Vec<usize> = costs[1].iter().zip(&costs[0]).map(|(path, slug)| path - slug).collect();
    assert_eq!(more, [0, 0, 0, 1, 1], "{costs:?}");

    Ok(())
}

/// Whether a page is asked for by its slug alone or with something before it, the answer is the same page, whole, at the
/// same path, for every page there is: under others, below one that is hidden, in a ring, deeper than pages go, and stored
/// otherwise. With something before it that is one statement, and none reads the body of a page above.
#[laravel::test(app = create)]
async fn whatever_stands_before_it_a_page_is_the_same_one(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let mut above = None;
    for number in 0..13 {
        above = Some(under(&eve, &format!("Deep {number:02}"), above).await?.id);
    }
    let hidden = under(&eve, "Hidden", Some(titled("Deep 01").await?.id)).await?;
    under(&eve, "Below the hidden", Some(hidden.id)).await?;
    set(hidden.id, values! { status: "draft", public_slug: None::<String> }).await?;
    let planned = under(&eve, "Planned", None).await?;
    set(planned.id, values! { published_at: moment(LATER) }).await?;
    let itself = under(&eve, "Itself", None).await?;
    set(itself.id, values! { parent_id: Some(itself.id) }).await?;
    let one = under(&eve, "One", None).await?;
    let two = under(&eve, "Two", Some(one.id)).await?;
    under(&eve, "Below the ring", Some(two.id)).await?;
    set(one.id, values! { parent_id: Some(two.id) }).await?;
    let slash = under(&eve, "Slash", None).await?;
    under(&eve, "Below a slash", Some(slash.id)).await?;
    set(slash.id, values! { public_slug: "a/b" }).await?;
    let old = under(&eve, "Old", None).await?;
    under(&eve, "Below an old date", Some(old.id)).await?;
    set(old.id, values! { created_at: moment("0999-12-31T00:00:00Z") }).await?;
    let accented = under(&eve, "Accented", Some(titled("Deep 02").await?.id)).await?;
    set(accented.id, values! { public_slug: "été" }).await?;
    let post = plant(Kind::Post, &eve, "A post", Status::Publish, moment(NOW)).await?;
    under(&eve, "Below a post", Some(post.id)).await?;

    let slugs: Vec<Option<String>> = db::table(TABLE).order_by("id").pluck("public_slug").await?;
    let mut slugs: Vec<String> = slugs.into_iter().flatten().collect();
    slugs.extend(
        [
            "hidden",
            "Été",
            "ete",
            "DEEP-03",
            "deep-03 ",
            "deep-0%",
            "nobody",
            "\u{1F600}",
        ]
        .map(str::to_owned),
    );
    let mut there = 0;
    let heard = heard();
    for slug in &slugs {
        let whole = |found: Option<FoundPage>| {
            found.map(|FoundPage { page, path, .. }| (serde_json::to_value(page).expect("it is serialized"), path))
        };
        let slug = slug.replace('%', "%25").replace('/', "%2F");
        let alone = whole(find_page(&slug).await?);
        for before in ["elsewhere", "deep-00", "hidden", "deep-00/deep-01", "%00", ""] {
            heard();
            let asked = format!("/{before}/{slug}");
            assert_eq!(whole(find_page(&asked).await?), alone, "{asked}");
            let ran = heard();
            // Where there is none, one more asks who had the address before, and reads no body.
            assert!(ran.len() <= if alone.is_some() { 1 } else { 2 }, "{asked}: {ran:?}");
            for (place, sql) in ran.iter().enumerate() {
                assert!(!sql.contains("content_entries.body,"), "{asked}: {sql}");
                assert_eq!(
                    sql.contains("case when content_entries.public_slug = "),
                    place == 0,
                    "{asked}: {sql}"
                );
            }
        }
        if let Some((page, path)) = alone {
            there += 1;
            assert_eq!(
                page["body"],
                format!("<p>{}</p>", page["title"].as_str().expect("a title"))
            );
            let there = find_page(&path).await?.expect("the page is at its path");
            assert!(!there.moved && there.path == path, "{path}");
        }
    }
    // Thirteen deep ones, five below something, the three of the rings and the accented one.
    assert_eq!(there, 22);

    Ok(())
}

/// A post stands alone, and something else may have given it any slug. It is at its path wherever `find_published` has it.
#[laravel::test(app = create)]
async fn a_post_is_at_its_path_under_whatever_slug_it_has(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    for slug in [
        "plain",
        "two words",
        "what?x=1#top",
        "50%+1&more",
        "Crème-Brûlée",
        "a/b",
        "/",
        "below/",
        ".",
        "..",
        "\"><script>alert(1)</script>",
    ] {
        let post = plant(Kind::Post, &eve, "A post", Status::Publish, moment(NOW)).await?;
        let page = plant(Kind::Page, &eve, "A page", Status::Publish, moment(NOW)).await?;
        set(post.id, values! { slug: "asked-for", public_slug: slug }).await?;
        set(page.id, values! { slug: "asked-for", public_slug: slug }).await?;

        let whole = find_published(Kind::Post, slug).await?.expect("the post is there");
        let asked: String = slug.bytes().map(|byte| format!("%{byte:02X}")).collect();
        for kinds in [[Kind::Post, Kind::Page], [Kind::Post, Kind::own("docs")]] {
            let found = find_by_path(&kinds, &asked).await?;
            let Some(Found { entry, path, moved, .. }) = found else {
                panic!("{slug} is found");
            };
            assert_eq!((entry.id, &*path, moved), (whole.id, slug, false), "{slug}");
            assert_eq!(entry.id, post.id, "{slug}");
        }
        // Written as it is, a `/` parts two of them, and no post is under anything.
        assert_eq!(
            find_by_path(&[Kind::Post], &format!("/elsewhere/{asked}"))
                .await?
                .map(|found| found.entry.id),
            None,
            "{slug}"
        );
        // A page with such a slug is at no path, as before.
        let its_own = find_by_path(&[Kind::Page], &asked).await?.map(|found| found.entry.id);
        let can_be_a_part = !slug.contains('/') && !matches!(slug, "." | "..");
        assert_eq!(its_own, can_be_a_part.then_some(page.id), "{slug}");
    }
    for nothing in ["", "/", "//", "a/b", "%00", "plain%00"] {
        assert!(find_by_path(&[Kind::Post], nothing).await?.is_none(), "{nothing}");
    }

    Ok(())
}

/// The preview of a page, the link after a save and the pattern the browser fills in are what they were.
#[laravel::test]
async fn the_admin_links_to_a_page_by_its_path_and_previews_it_as_before() -> laravel::Result<()> {
    let app = by_path();
    app.scope(async || {
        app.travel_to(moment(NOW));
        let people = people().await?;
        let eves = enter(&app, "Eve").await;
        let about = under(&people.editor, "About", None).await?;
        let team = under(&people.editor, "Team", Some(about.id)).await?;
        set(team.id, values! { public_slug: "té am?" }).await?;
        let list = common::page(&app, &eves, "/admin/pages").await;
        assert_eq!(list["resource"]["site"], "/{slug}");
        let team = stored(team.id).await?.expect("the page is there");
        assert_eq!(
            linked(&app, &eves, &team).await,
            (json!("about/t%C3%A9%20am%3F"), json!("/about/t%C3%A9%20am%3F"))
        );
        assert_eq!(linked(&app, &eves, &about).await, (json!("about"), json!("/about")));
        let preview = app
            .get(format!("/admin/pages/{}/preview", team.id))
            .with_cookies_from(&eves)
            .await;
        preview.assert_ok();
        assert!(preview.text().contains("<h1>Team</h1>"));

        let form = common::page(&app, &eves, &format!("/admin/pages/{}/edit", team.id)).await;
        assert_eq!(form["site"]["previews"], true, "{}", form["site"]);

        Ok(())
    })
    .await
}

/// A post stands under none: an address that asks for the pages above it stops the start.
#[laravel::test]
async fn an_address_of_a_post_takes_no_path() {
    let content = otwdesign_content::service_provider();
    let failed = seen_at("/blog/{path}", "/{path}", content)
        .create()
        .boot()
        .await
        .expect_err("a post has no path");
    let said = "CONTENT_POST_ADDRESS has `{path}` in it, the slugs of the pages above one, and a post stands under none. \
                Write `{slug}` in its place.";
    assert!(failed.to_string().ends_with(said), "{failed}");
}

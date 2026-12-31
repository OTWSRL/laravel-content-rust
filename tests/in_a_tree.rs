//! The list of pages shows each page after the one it is under, up to the number of pages whose places a request may
//! read. A page that somebody may not see is named to them nowhere, neither as a row nor as what another is under.

mod common;

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};
use serde_json::Value;

const AT: &str = "2026-12-01T00:00:00Z";
const NOW: &str = "2026-12-22T10:00:00Z";
/// The most pages whose list is a tree.
const MOST: usize = 2_000;
/// What a list of pages runs beside its rows: who asks, what they may do, the counts, and the names of the authors.
const BESIDE: usize = 4;

fn heard() -> impl Fn() -> Vec<String> {
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        seen.lock().unwrap_or_else(PoisonError::into_inner).push(sql);
    });

    move || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner))
}

/// A page titled `title` under `parent`, at `place` among those beside it.
async fn stands(
    author: &Account,
    title: &str,
    status: Status,
    parent: Option<i64>,
    place: i32,
) -> laravel::Result<Entry> {
    let page = plant(Kind::Page, author, title, status, moment(AT)).await?;
    set(page.id, values! { parent_id: parent, menu_order: place }).await?;

    Ok(page)
}

/// Writes to the row `id` past the model, as something else may.
async fn set(id: i64, values: db::Values) -> laravel::Result<()> {
    db::table(TABLE).filter(Entry::id.eq(id)).update(values).await?;

    Ok(())
}

/// Plants public pages of `author` at the top, a few hundred rows to a statement: `Bulk 0000`, `Bulk 0001` and so on.
async fn many(author: &Account, numbers: Range<usize>) -> laravel::Result<()> {
    let at = moment("2026-11-01T00:00:00Z");
    let numbers: Vec<usize> = numbers.collect();
    for some in numbers.chunks(500) {
        let rows: Vec<_> = some
            .iter()
            .map(|number| {
                values! {
                    "type": "page", title: format!("Bulk {number:04}"), slug: format!("bulk-{number}"), body: "",
                    excerpt: "", status: "publish", public_slug: format!("bulk-{number}"), author_id: author.id,
                    menu_order: 1, published_at: at, month: 202_611, created_at: at, updated_at: at,
                }
            })
            .collect();
        db::table(TABLE).insert(rows).await?;
    }

    Ok(())
}

/// The rows of a list as they stand: a dash for each step below the top, and brackets around one of an earlier page.
fn drawn(props: &Value) -> Vec<String> {
    let rows = props["rows"].as_array().expect("a list has rows");

    rows.iter()
        .map(|row| {
            let level = usize::try_from(row["level"].as_u64().unwrap_or_default()).unwrap();
            let title = row["cells"]["title"].as_str().unwrap_or_default();
            let title = if row["again"] == true {
                format!("({title})")
            } else {
                title.to_owned()
            };

            format!("{}{title}", "- ".repeat(level))
        })
        .collect()
}

async fn shown(app: &Application, session: &TestResponse, query: &str) -> Vec<String> {
    drawn(&page(app, session, &format!("/admin/pages{query}")).await)
}

/// As WordPress has it: by the order number and then by title, each after the one it is under. A search, an order by a
/// column, and the views of drafts and of what waits are in a line, and a month is not.
#[laravel::test(app = create)]
async fn each_page_stands_after_the_one_it_is_under(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let company = stands(&eve, "Company", Status::Publish, None, 0).await?;
    let team = stands(&eve, "Team", Status::Publish, Some(company.id), 0).await?;
    stands(&eve, "Jobs", Status::Draft, Some(company.id), 0).await?;
    stands(&eve, "Ada", Status::Publish, Some(team.id), 0).await?;
    stands(&eve, "zebra", Status::Pending, None, 0).await?;
    stands(&eve, "About", Status::Publish, None, 0).await?;
    stands(&eve, "First of all", Status::Publish, None, -1).await?;
    let older = stands(&eve, "Older", Status::Publish, Some(company.id), 5).await?;
    set(
        older.id,
        values! { published_at: moment("2026-10-01T00:00:00Z"), month: 202_610 },
    )
    .await?;
    let tree = [
        "First of all",
        "About",
        "Company",
        "- Jobs",
        "- Team",
        "- - Ada",
        "- Older",
        "zebra",
    ];
    assert_eq!(shown(&app, &eves, "").await, tree);
    // The titles themselves are as they were typed.
    let listed = page(&app, &eves, "/admin/pages").await;
    assert_eq!(titles(&listed)[4], "Team");
    assert_eq!(listed["shown"]["total"], 8);

    assert_eq!(
        shown(&app, &eves, "?view=publish").await,
        ["First of all", "About", "Company", "- Team", "- - Ada", "- Older"]
    );
    // In a view that a page's own parent isn't in, it is at the top.
    assert_eq!(shown(&app, &eves, "?filter[month]=2026-10").await, ["Older"]);
    for (query, expected) in [
        ("?view=draft", vec!["Jobs"]),
        ("?view=pending", vec!["zebra"]),
        ("?s=team", vec!["Team"]),
        (
            "?s=a&view=publish&orderby=title&order=desc",
            vec!["Team", "First of all", "Company", "Ada", "About"],
        ),
    ] {
        assert_eq!(shown(&app, &eves, query).await, expected, "{query}");
    }
    let sorted = page(&app, &eves, "/admin/pages?orderby=title&order=asc").await;
    assert_eq!(levels(&sorted), [0; 8]);

    // The Trash is a tree too, of what is in it.
    bulk(&app, &eves, "pages", "trash", &[company.id, team.id]).await;
    assert_eq!(shown(&app, &eves, "?view=trash").await, ["Company", "- Team"]);

    Ok(())
}

/// A branch that goes over the end of a page goes on under those it stands under, shown once more. Every page is a row of
/// its own on one page of the list and one only, and the count is of those.
#[laravel::test(app = create)]
async fn a_branch_goes_over_the_end_of_a_page(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let company = stands(&eve, "Company", Status::Publish, None, 0).await?;
    let team = stands(&eve, "Team", Status::Publish, Some(company.id), 0).await?;
    for number in 0..45 {
        stands(&eve, &format!("Person {number:02}"), Status::Publish, Some(team.id), 0).await?;
    }
    stands(&eve, "Zoo", Status::Publish, None, 0).await?;

    let mut own: BTreeMap<String, usize> = BTreeMap::new();
    for paged in 1..=3 {
        let listed = page(&app, &eves, &format!("/admin/pages?paged={paged}")).await;
        assert_eq!(
            (&listed["shown"]["total"], &listed["shown"]["pages"]),
            (&48.into(), &3.into())
        );
        let rows = drawn(&listed);
        let above = usize::from(paged > 1) * 2;
        assert_eq!(rows.len(), above + if paged == 3 { 8 } else { 20 }, "{rows:?}");
        if paged > 1 {
            assert_eq!(rows[..2], ["(Company)", "- (Team)"]);
            assert!(rows[2].starts_with("- - Person "), "{rows:?}");
        }
        // Those shown again have no box, so nothing ticks them: they are rows of another page.
        assert_eq!(unticked(&listed).len(), above);
        for row in rows.into_iter().skip(above) {
            *own.entry(row.trim_start_matches("- ").to_owned()).or_default() += 1;
        }
    }
    assert_eq!(own.len(), 48);
    assert!(own.values().all(|times| *times == 1), "{own:?}");
    // A page past the last one leads to the last, as in every list.
    let past = visit(&app, &eves, "/admin/pages?paged=9").await;
    past.assert_redirect_to("/admin/pages?paged=3");

    // Sent twice all the same, a page is one page.
    let sent = bulk(&app, &eves, "pages", "trash", &[company.id, company.id]).await;
    let told = notice(&app, &sent, "/admin/pages").await;
    assert_eq!(told["message"], "1 page moved to the Trash.");

    Ok(())
}

/// Somebody who may not see a page learns nothing of it from those under it: they are at the top, and neither the answer nor
/// the row says that there is one, however it is kept from them.
#[laravel::test(app = create)]
async fn a_parent_that_somebody_may_not_see_is_not_named(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    role_with("page_writer", &["access_admin", "edit_pages", "publish_pages"]).await?;
    let pat = account_as("Pat", "page_writer").await?;
    let (eves, pats) = (enter(&app, "Eve").await, enter(&app, "Pat").await);
    let mut kept = Vec::new();
    for (title, status) in [
        ("Hidden draft", Status::Draft),
        ("Hidden review", Status::Pending),
        ("Hidden plan", Status::Publish),
        ("Hidden waste", Status::Draft),
    ] {
        let parent = stands(&eve, title, status, None, 0).await?;
        let called = title.replace("Hidden", "Pat under");
        let child = stands(&pat, &called, Status::Publish, Some(parent.id), 0).await?;
        stands(&pat, &format!("Below {}", child.id), Status::Publish, Some(child.id), 0).await?;
        kept.push((parent, child));
    }
    set(
        kept[2].0.id,
        values! { published_at: moment("2099-01-01T00:00:00Z"), month: 209_901 },
    )
    .await?;
    bulk(&app, &eves, "pages", "trash", &[kept[3].0.id]).await;

    let mut expected: Vec<String> = Vec::new();
    for (_, child) in [&kept[0], &kept[2], &kept[1], &kept[3]] {
        expected.push(child.title.clone());
        expected.push(format!("- Below {}", child.id));
    }
    let listed = page(&app, &pats, "/admin/pages").await;
    assert_eq!(drawn(&listed), expected);
    // Nor is it counted.
    assert_eq!(listed["shown"]["total"], 8);
    // With more than one page of them, of which each is read by itself.
    for number in 0..15 {
        stands(&pat, &format!("Zebra {number:02}"), Status::Publish, None, 0).await?;
    }
    let listed = page(&app, &pats, "/admin/pages").await;
    assert_eq!(drawn(&listed)[..8], expected);
    assert_eq!((drawn(&listed).len(), &listed["shown"]["total"]), (20, &23.into()));
    for query in ["", "?view=publish", "?view=trash", "?s=Pat", "?filter[month]=2099-01"] {
        let answer = visit(&app, &pats, &format!("/admin/pages{query}")).await;
        answer.assert_ok();
        assert!(!answer.text().contains("Hidden"), "{query} names it: {}", answer.text());
        for row in answer.json()["props"]["rows"].as_array().unwrap() {
            let id = row["id"].as_str().unwrap_or_default().to_owned();
            assert!(
                kept.iter().all(|(parent, _)| parent.id.to_string() != id),
                "{query}: {row}"
            );
            // Nor does the row say that there is something above.
            assert!(
                row.get("parent").is_none() && row.get("parent_id").is_none(),
                "{query}: {row}"
            );
        }
    }
    // Whoever may see them has each under its own, and what is in the Trash above nothing.
    let all = shown(&app, &eves, "").await;
    assert_eq!(
        all[..3],
        [
            "Hidden draft",
            "- Pat under draft",
            &format!("- - Below {}", kept[0].1.id)
        ]
    );
    assert!(all.contains(&"Pat under waste".to_owned()), "{all:?}");
    assert!(!all.contains(&"Hidden waste".to_owned()), "{all:?}");

    Ok(())
}

/// Two pages under one another, which only something else can have stored, and one under a page that is gone, are shown.
#[laravel::test(app = create)]
async fn no_page_is_lost(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let one = stands(&eve, "One", Status::Publish, None, 0).await?;
    let two = stands(&eve, "Two", Status::Publish, Some(one.id), 0).await?;
    set(one.id, values! { parent_id: two.id }).await?;
    let own = stands(&eve, "Under itself", Status::Publish, None, 0).await?;
    set(own.id, values! { parent_id: own.id }).await?;
    stands(&eve, "Under a post", Status::Publish, None, 0).await?;
    let post = plant(Kind::Post, &eve, "A post", Status::Publish, moment(AT)).await?;
    set(titled("Under a post").await?.id, values! { parent_id: post.id }).await?;
    assert_eq!(
        shown(&app, &eves, "").await,
        ["Under a post", "One", "- Two", "Under itself"]
    );

    Ok(())
}

/// A page that something else stored in a way this version doesn't know is a draft, so it is among all pages and in no view but
/// "Drafts", also where there is more than one page of the list. The count finds such a row out; where it finds none, the
/// reading of the places goes through that rule for no page a second time.
#[laravel::test(app = create)]
async fn a_page_this_version_does_not_know_is_a_draft_in_the_tree_too(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let parent = stands(&eve, "Parent", Status::Publish, None, 0).await?;
    let odd = stands(&eve, "Odd", Status::Publish, Some(parent.id), 0).await?;
    stands(&eve, "Under it", Status::Publish, Some(odd.id), 0).await?;
    many(&eve, 0..22).await?;
    let queries = heard();
    let places = async |query: &str| {
        queries();
        let listed = page(&app, &eves, &format!("/admin/pages{query}")).await;
        let ran = queries();
        let places = ran
            .iter()
            .find(|sql| sql.contains("select id, parent_id, menu_order, title from"));

        (
            drawn(&listed),
            listed["shown"]["total"].clone(),
            places.expect("they are read").contains("created_at"),
        )
    };
    for query in ["", "?view=publish"] {
        let (rows, total, again) = places(query).await;
        assert_eq!(
            (&rows[..3], total, again),
            (
                &["Parent", "- Odd", "- - Under it"].map(str::to_owned)[..],
                25.into(),
                false
            ),
            "{query}"
        );
    }

    // Published, and without the slug that the public finds it by: no form leaves a row like that.
    set(odd.id, values! { public_slug: None::<String> }).await?;
    let (rows, total, again) = places("?view=publish").await;
    assert_eq!(
        (rows[..2].to_vec(), total, again),
        (vec!["Parent".to_owned(), "Under it".to_owned()], 24.into(), true)
    );
    let (rows, total, _) = places("").await;
    assert_eq!(
        (rows[..3].to_vec(), total),
        (
            ["Parent", "- Odd", "- - Under it"].map(str::to_owned).to_vec(),
            25.into()
        )
    );
    assert_eq!(shown(&app, &eves, "?view=draft").await, ["Odd"]);

    Ok(())
}

/// The rows of a page of the tree are looked up by their keys, and by nothing that goes through every page of the view.
#[laravel::test(app = create)]
async fn the_rows_are_looked_up_by_their_keys(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    many(&eve, 0..60).await?;
    let queries = heard();
    for query in ["", "?view=publish", "?filter[month]=2026-11"] {
        queries();
        assert_eq!(shown(&app, &eves, query).await.len(), 20);
        let ran = queries();
        let rows: Vec<&String> = ran
            .iter()
            .filter(|sql| sql.contains("trashed_status, author_id"))
            .collect();
        assert_eq!(rows.len(), 1, "{ran:?}");
        let by_keys = match driver().as_str() {
            "sqlite" => "from content_entries not indexed where",
            "postgres" => "(select * from content_entries where id in",
            _ => "content_entries.id in (",
        };
        assert!(rows[0].contains(by_keys), "{query}: {}", rows[0]);
    }

    Ok(())
}

/// What the tree costs: one statement, that reads where each page stands. None where the list fits on a page, for its rows
/// say it. Above [`MOST`] pages the list is what it is without a tree: the latest first, and as many statements.
#[laravel::test(app = create)]
async fn the_tree_has_a_limit_and_costs_nothing_above_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let queries = heard();
    let asked = async |query: &str| {
        queries();
        let rows = shown(&app, &eves, query).await;
        let ran = queries();
        let places = |sql: &&String| sql.contains("select id, parent_id, menu_order, title from");

        (rows, ran.len() - BESIDE, ran.iter().filter(places).count())
    };
    let parent = stands(&eve, "Parent", Status::Publish, None, 0).await?;
    stands(&eve, "Child", Status::Publish, Some(parent.id), 0).await?;
    let small = asked("").await;
    assert_eq!(small, (vec!["Parent".to_owned(), "- Child".to_owned()], 1, 0));

    many(&eve, 0..18).await?;
    let (rows, ran, places) = asked("").await;
    assert_eq!((rows.len(), ran, places), (20, 1, 0), "a list that fits is read once");
    many(&eve, 18..19).await?;
    let (rows, ran, places) = asked("").await;
    assert_eq!((rows.len(), ran, places), (20, 2, 1), "a longer one twice");
    assert_eq!(asked("?paged=2").await.0, ["Bulk 0018"]);

    many(&eve, 19..MOST - 2).await?;
    let (rows, ran, places) = asked("").await;
    assert_eq!((ran, places), (2, 1), "at the limit");
    assert_eq!(rows[..2], ["Parent", "- Child"]);
    assert_eq!(asked("?paged=100").await.0.len(), 20);

    // One more, the oldest of all.
    let last = stands(&eve, "One more", Status::Publish, Some(parent.id), 0).await?;
    set(
        last.id,
        values! { published_at: moment("2020-01-01T00:00:00Z"), month: 202_001 },
    )
    .await?;
    let draft = titled("Bulk 0001").await?.id;
    set(draft, values! { status: "draft", public_slug: None::<String> }).await?;
    // It is the list of all that says so, not the view: one with fewer than that has the same form.
    for query in ["", "?view=publish", "?filter[month]=2026-12", "?paged=101"] {
        let (rows, ran, places) = asked(query).await;
        assert_eq!((ran, places), (1, 0), "{query}: {rows:?}");
        assert!(rows.iter().all(|row| !row.starts_with('-')), "{query}: {rows:?}");
    }
    assert_eq!(asked("").await.0[..2], ["Child", "Parent"], "the latest first");
    assert_eq!(asked("?paged=101").await.0, ["One more"]);
    // One is thrown away, and it is a tree again: the Trash has a list of its own.
    bulk(&app, &eves, "pages", "trash", &[last.id]).await;
    assert_eq!(asked("").await.0[..2], ["Parent", "- Child"]);

    Ok(())
}

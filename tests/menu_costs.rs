//! How many statements the menus cost: each page of their screen, each change of one, and a deletion for good because of them.
//! Raising a number here is a decision, not a fix. None of them grows with what is in a menu, nor with how many there are.

mod common;

use common::menus::{entry, id_in, link, send, stored, term};
use common::site::Statements;
use common::types::under;
use common::{add_category, bulk, enter, moment, people, plant};
use laravel::foundation::ApplicationBuilder;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, NewMenu, NewMenuItem, RegistersContent, Status, menu};
use serde_json::{Value, json};

const THEN: &str = "2026-12-01T10:00:00Z";

fn plain() -> ApplicationBuilder {
    common::with(otwdesign_content::service_provider())
        .with_env("CONTENT_POST_ADDRESS", "/blog/{slug}")
        .with_env("CONTENT_PAGE_ADDRESS", "/{path}")
        .with_env("CONTENT_CATEGORY_ADDRESS", "/news/{slug}")
}

/// A site that shows a menu at two places.
fn create() -> Application {
    plain()
        .with_services(|app| {
            app.content()
                .menu_place("top", "At the top")
                .menu_place("foot", "At the foot");
        })
        .create()
}

/// A site that shows none.
fn without_menus() -> Application {
    plain().create()
}

/// How many statements `asks` runs.
async fn counted(asks: impl Future<Output = TestResponse>) -> (usize, TestResponse) {
    let statements = Statements::listen();
    let answered = asks.await;
    let ran = statements.take();
    if std::env::var("CONTENT_SHOW_QUERIES").is_ok() {
        println!("== {}\n  {}", ran.len(), ran.join("\n  "));
    }

    (ran.len(), answered)
}

/// Each page of the screen, and each list of its boxes. Two statements of each are the admin's own: who is signed in, and what
/// they may do.
const PAGES: [(&str, usize); 9] = [
    // All menus, their places, the items, and then what they lead to: entries, the pages above those, categories and tags.
    ("?menu={menu}", 8),
    ("?menu=0", 4),
    ("/locations", 4),
    ("/choices?of=post", 3),
    // How many there are, and the pages above the ones that are shown, for their addresses.
    ("/choices?of=page&show=all", 5),
    ("/choices?of=page&lookup=choices&s=below", 4),
    // And how many posts each has.
    ("/choices?terms=category", 4),
    ("/choices?terms=category&show=all", 3),
    ("/choices?terms=tag&show=all", 4),
];

#[laravel::test(app = create)]
async fn a_page_of_the_screen_runs_as_many_statements_however_long_the_menu_is(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    let adas = enter(&app, "Ada").await;
    let news = add_category(&app, &adas, "News", None).await?;
    let mut items = Vec::new();
    for number in 0..40 {
        let post = plant(
            Kind::Post,
            &people.author,
            &format!("Post {number}"),
            Status::Publish,
            moment(THEN),
        )
        .await?;
        let page = under(Kind::Page, &people.author, &format!("Page {number}"), None).await?;
        let below = under(
            Kind::Page,
            &people.author,
            &format!("Page below {number}"),
            Some(page.id),
        )
        .await?;
        items.extend([
            entry(post.id),
            entry(page.id),
            entry(below.id).below(1),
            term(news).below(2),
            link("Out", "/out"),
        ]);
    }
    let short = stored("Short", &["foot"], &items[..5]).await?;
    let long = stored("Long", &["top"], &items).await?;
    let mut ran = Vec::new();
    for (page, _) in PAGES {
        let mut of_each = Vec::new();
        for menu in [short, long] {
            let path = format!("/admin/nav-menus{}", page.replace("{menu}", &menu.to_string()));
            let (count, answered) = counted(app.get(path).with_cookies_from(&adas).into_future()).await;
            answered.assert_ok();
            of_each.push(count);
        }
        assert_eq!(of_each[0], of_each[1], "{page}");
        ran.push((page, of_each[0]));
    }
    assert_eq!(ran, PAGES);

    Ok(())
}

/// A menu of `items`, as the screen sends it.
fn sent(menu: Option<(i64, i64)>, name: &str, items: Vec<Value>, places: Value) -> Value {
    json!({
        "id": menu.map(|(id, _)| id),
        "version": menu.map(|(_, version)| version),
        "name": name,
        "items": items,
        "places": places,
    })
}

/// What each change of a menu runs, for one with four items and for one with two hundred. Who is signed in and what they may do
/// is asked twice: at the door, and behind the holds of the change.
const CHANGES: [(&str, usize); 5] = [
    ("a new menu, shown at a place", 12),
    ("a menu as it was", 11),
    ("a menu with fewer items", 12),
    ("the menu of a place", 8),
    // One of them for each place that it was shown at, and here it was at two.
    ("a menu, deleted", 12),
];

#[laravel::test(app = create)]
async fn a_change_of_a_menu_runs_as_many_statements_however_long_it_is(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let adas = enter(&app, "Ada").await;
    let news = add_category(&app, &adas, "News", None).await?;
    let mut items = Vec::new();
    for number in 0..50 {
        let post = plant(
            Kind::Post,
            &people.author,
            &format!("Post {number}"),
            Status::Publish,
            moment(THEN),
        )
        .await?;
        items.extend([
            json!({ "leads_to": "entry", "id": post.id }),
            json!({ "leads_to": "term", "id": news, "level": 1 }),
            json!({ "leads_to": "front", "level": 2 }),
            json!({ "leads_to": "link", "address": "/out", "words": "Out" }),
        ]);
    }
    let mut ran = Vec::new();
    for (round, some) in [(0, &items[..4]), (1, &items[..])] {
        let name = format!("Menu {round}");
        let places = json!({ "top": { "ticked": true } });
        let mut of_this = Vec::new();

        let (count, new) = counted(send(&app, &adas, sent(None, &name, some.to_vec(), places))).await;
        let id = id_in(&new);
        of_this.push(("a new menu, shown at a place", count));

        let same = sent(Some((id, 1)), &name, some.to_vec(), json!({}));
        let (count, saved) = counted(send(&app, &adas, same)).await;
        saved.assert_ok();
        of_this.push(("a menu as it was", count));

        let shorter = sent(Some((id, 2)), &name, some[..2].to_vec(), json!({}));
        let (count, saved) = counted(send(&app, &adas, shorter)).await;
        saved.assert_ok();
        of_this.push(("a menu with fewer items", count));

        let chosen = app
            .post("/admin/nav-menus/locations")
            .with_cookies_from(&adas)
            .form([("place[foot]", id.to_string()), ("was[foot]", "0".to_owned())]);
        let (count, chosen) = counted(chosen.into_future()).await;
        chosen.assert_redirect();
        of_this.push(("the menu of a place", count));

        let (count, deleted) = counted(
            app.post(format!("/admin/nav-menus/{id}/delete"))
                .with_cookies_from(&adas)
                .into_future(),
        )
        .await;
        deleted.assert_redirect();
        of_this.push(("a menu, deleted", count));
        ran.push(of_this);
    }
    assert_eq!(ran, [CHANGES, CHANGES]);

    Ok(())
}

/// A deletion for good asks once for all that goes together whether a menu has some of it, and only on a site that shows menus.
/// Where one has, its items are read, taken out and moved up.
#[laravel::test]
async fn a_deletion_for_good_asks_once_whether_a_menu_has_it() -> laravel::Result<()> {
    let mut ran = Vec::new();
    for shows_menus in [false, true] {
        let app = if shows_menus { create() } else { without_menus() };
        let of_this = app
            .scope(async || {
                let people = people().await?;
                let eves = enter(&app, "Eve").await;
                let mut ids = Vec::new();
                for number in 0..53 {
                    let post = plant(
                        Kind::Page,
                        &people.editor,
                        &format!("Page {number}"),
                        Status::Trash,
                        moment(THEN),
                    )
                    .await?;
                    ids.push(post.id);
                }
                let mut of_this = Vec::new();
                for those in [&ids[..1], &ids[1..51]] {
                    let (count, deleted) = counted(bulk(&app, &eves, "pages", "delete", those)).await;
                    deleted.assert_redirect();
                    of_this.push(count);
                }
                if shows_menus {
                    stored("Main", &["top"], &[entry(ids[51]), link("Out", "/out").below(1)]).await?;
                    let (count, deleted) = counted(bulk(&app, &eves, "pages", "delete", &ids[51..52])).await;
                    deleted.assert_redirect();
                    of_this.push(count);
                    assert_eq!(menu("top").await?.len(), 1);

                    for name in ["Second", "Third"] {
                        stored(name, &[], &[entry(ids[52]), link("Out", "/out").below(1)]).await?;
                    }
                    let (count, deleted) = counted(bulk(&app, &eves, "pages", "delete", &ids[52..])).await;
                    deleted.assert_redirect();
                    of_this.push(count);
                }

                Ok::<_, laravel::Error>(of_this)
            })
            .await?;
        ran.push(of_this);
    }
    // Three more where a menu has it, and two for each such menu: its items, and the level of what stood below.
    assert_eq!(ran, [vec![9, 9], vec![10, 10, 15, 17]]);

    Ok(())
}

/// What a program runs for a menu: one that it makes, and one that it makes the first time alone, as it is asked for again at each
/// start. The one that is there by its name costs one statement, and the one whose places have had a menu two.
#[laravel::test(app = create)]
async fn a_menu_of_a_program_runs_as_many_statements_however_long_it_is(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let adas = enter(&app, "Ada").await;
    let news = add_category(&app, &adas, "News", None).await?;
    let mut entries = Vec::new();
    for number in 0..40 {
        let page = under(Kind::Page, &people.author, &format!("Page {number}"), None).await?;
        entries.push(page.id);
    }
    let mut ran = Vec::new();
    for (round, some) in [(0, &entries[..1]), (1, &entries[..])] {
        let named = |name: &str| {
            let items = some
                .iter()
                .map(|id| NewMenuItem::entry(*id).children([NewMenuItem::term(news), NewMenuItem::front()]));

            NewMenu::called(format!("{name} {round}")).items(items)
        };
        let mut of_this = Vec::new();
        for (menu, is_made) in [
            (named("First").shown_at(["top", "foot"][round]), true),
            (named("First"), false),
            (named("Second").shown_at(["top", "foot"][round]), false),
        ] {
            let statements = Statements::listen();
            assert_eq!(menu.create_once().await?.is_some(), is_made);
            of_this.push(statements.take().len());
        }
        let statements = Statements::listen();
        named("Third").create().await?;
        of_this.push(statements.take().len());
        ran.push(of_this);
    }
    assert_eq!(ran[0], ran[1]);
    // The name, the places, what the items lead to in two, the place held, the menu, its items, and the place given to it.
    assert_eq!(ran[0], [8, 1, 2, 5]);

    Ok(())
}

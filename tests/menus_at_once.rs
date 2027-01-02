//! Two people at the menus of a site at one moment, on a server. Whoever comes second waits for the first, and goes by what is so
//! then. Of each two the first stops when all of its change is done and nothing is kept yet, the second is sent, and the server
//! says that it waits before the first goes on.

mod common;

use std::time::{Duration, Instant};

use common::menus::{Item, at_the_places, entry, id_in, kept, link, send, shown_at, stored, term};
use common::proxy::Stop;
use common::server::{waiting, with_a_site};
use common::types::under;
use common::{Account, account_as, add, add_category, bulk, enter, moment, notice, plant};
use laravel::db::{self, col, values};
use laravel::foundation::ApplicationBuilder;
use laravel::prelude::Application;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, NewMenu, NewMenuItem, RegistersContent, Status};
use serde_json::{Value, json};
use spatie_permission::HasRoles;

const THEN: &str = "2026-12-01T10:00:00Z";

/// A site that shows a menu at four places.
fn site(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_services(|app| {
        app.content()
            .menu_place("top", "At the top")
            .menu_place("foot", "At the foot")
            .menu_place("aside", "Beside the text")
            .menu_place("bar", "In the bar");
    })
}

/// Runs `test` for two administrators who are signed in, on a database of its own.
async fn two_at(
    name: &str,
    test: impl AsyncFn(&Application, &Stop, [&TestResponse; 2]) -> laravel::Result<()>,
) -> laravel::Result<()> {
    let stop = Stop::default();
    let server = |server: &str| stop.in_front_of(server);

    with_a_site(name, server, site, async |app| {
        account_as("Ada", "administrator").await?;
        account_as("Abe", "administrator").await?;
        let (adas, abes) = (enter(app, "Ada").await, enter(app, "Abe").await);

        test(app, &stop, [&adas, &abes]).await
    })
    .await
}

/// Sends `first` and, as it is about to be kept, `second`, which waits for it.
async fn meet<First, Second>(
    stop: &Stop,
    first: impl Future<Output = First>,
    second: impl Future<Output = Second>,
) -> laravel::Result<(First, Second)> {
    meet_as(stop, first, second, async { Ok(()) }).await
}

/// As [`meet`], with `meanwhile` done while the second one waits.
async fn meet_as<First, Second>(
    stop: &Stop,
    first: impl Future<Output = First>,
    second: impl Future<Output = Second>,
    meanwhile: impl Future<Output = laravel::Result<()>>,
) -> laravel::Result<(First, Second)> {
    stop.the_next();
    let second = async {
        stop.stands().await;
        let goes_on = async {
            somebody_waits().await?;
            meanwhile.await?;
            stop.goes_on();

            Ok::<_, laravel::Error>(())
        };
        let (second, waited) = tokio::join!(second, goes_on);

        waited.map(|()| second)
    };
    let (first, second) = tokio::join!(first, second);

    Ok((first, second?))
}

/// Returns once a change waits for a row.
async fn somebody_waits() -> laravel::Result<()> {
    so_many_wait(1).await
}

async fn so_many_wait(many: i64) -> laravel::Result<()> {
    let begun = Instant::now();
    loop {
        let waits = waiting().await?;
        if waits >= many {
            return Ok(());
        }
        assert!(
            begun.elapsed() < Duration::from_secs(5),
            "{waits} wait for something, and not {many}"
        );
    }
}

/// A menu that is there, as somebody sends it who saw it after `version` saves.
fn menu(id: i64, version: i64, name: &str, items: &Value) -> Value {
    json!({ "id": id, "version": version, "name": name, "items": items })
}

fn links(many: usize, words: &str) -> Value {
    (0..many)
        .map(|_| json!({ "leads_to": "link", "address": "/", "words": words }))
        .collect()
}

async fn delete(app: &Application, session: &TestResponse, menu: i64) -> TestResponse {
    app.post(format!("/admin/nav-menus/{menu}/delete"))
        .with_cookies_from(session)
        .await
}

/// Chooses a menu for each of `places`: its name, the menu that the page said is there, and the one that is to be.
async fn choose(app: &Application, session: &TestResponse, places: &[(&str, i64, i64)]) -> TestResponse {
    let form: Vec<(String, String)> = places
        .iter()
        .flat_map(|(place, was, menu)| {
            [
                (format!("was[{place}]"), was.to_string()),
                (format!("place[{place}]"), menu.to_string()),
            ]
        })
        .collect();

    app.post("/admin/nav-menus/locations")
        .with_cookies_from(session)
        .form(form)
        .await
}

/// Two people save one menu that both opened as it was. Nothing of the first one's is lost unseen.
#[laravel::test]
async fn of_two_who_save_one_menu_the_second_is_told() -> laravel::Result<()> {
    two_at("content_menus_one", async |app, stop, [ada, abe]| {
        let id = stored("Main", &["top"], &[link("Old", "/")]).await?;
        let (first, second) = meet(
            stop,
            send(app, ada, menu(id, 1, "Main", &links(3, "Ada's"))),
            send(app, abe, menu(id, 1, "Main", &links(1, "Abe's"))),
        )
        .await?;

        assert_eq!(id_in(&first), id);
        assert_eq!((second.status().as_u16(), &second.json()["version"]), (409, &json!(2)));
        assert_eq!(kept(id).await?, ["0 link / \"Ada's\""; 3]);

        // Two who were both told of it: the third of them is told again.
        let (first, second) = meet(
            stop,
            send(app, abe, menu(id, 2, "Main", &links(1, "Abe's"))),
            send(app, ada, menu(id, 2, "Main", &links(2, "Ada's"))),
        )
        .await?;
        assert_eq!(id_in(&first), id);
        assert_eq!((second.status().as_u16(), &second.json()["version"]), (409, &json!(3)));
        assert_eq!(kept(id).await?, ["0 link / \"Abe's\""]);

        Ok(())
    })
    .await
}

/// A place that never had a menu has no row yet that one of them could hold. Once its menu is deleted it has a row without one.
#[laravel::test]
async fn a_place_goes_to_the_first_of_two_new_menus() -> laravel::Result<()> {
    two_at("content_menus_place", async |app, stop, [ada, abe]| {
        let new = |name: &str| json!({ "name": name, "items": links(1, name), "places": { "top": { "ticked": true } } });
        for had_one in [false, true] {
            let (first, second) = meet(stop, send(app, ada, new("One")), send(app, abe, new("Two"))).await?;

            let one = id_in(&first);
            assert_eq!(second.status(), 409, "it had a menu: {had_one}");
            assert_eq!(
                second.json(),
                json!({
                    "message": "“At the top” shows “One” now, which somebody else chose after you opened this page. So yours isn't saved yet.",
                    "places": { "top": one },
                })
            );
            assert_eq!(at_the_places().await?, [("top".to_owned(), one)]);
            assert_eq!(db::table("content_menus").count().await?, 1);
            delete(app, ada, one).await.assert_redirect();
        }

        Ok(())
    })
    .await
}

/// What a save has read of a place is so until its menu is kept: whoever takes the place meanwhile waits for it, also where the
/// place has its row already.
#[laravel::test]
async fn a_place_that_was_read_is_nobody_elses_until_the_menu_is_kept() -> laravel::Result<()> {
    two_at("content_menus_place_read", async |app, _, [ada, abe]| {
        let first_of_all = id_in(&send(app, ada, json!({ "name": "One", "items": [] })).await);
        let of_one = db::table("content_menus").filter(col("id").eq(first_of_all));
        let its_key: Option<String> = of_one.value("name_key").await?;
        delete(app, ada, first_of_all).await.assert_redirect();
        let new =
            |name: &str| json!({ "name": name, "items": links(1, name), "places": { "top": { "ticked": true } } });
        for had_one in [false, true] {
            // Somebody else has added a menu of that name and hasn't kept it: the first one has read the place, and waits for this.
            let mut in_its_way = db::begin().await?;
            in_its_way
                .scope(async |_| {
                    let row = values! { name: "One", name_key: its_key.clone() };

                    db::table("content_menus").insert(row).await
                })
                .await?;
            let second = async {
                so_many_wait(1).await?;
                let goes_on = async {
                    so_many_wait(2).await?;
                    in_its_way.rollback().await
                };
                let (second, waited) = tokio::join!(send(app, abe, new("Two")), goes_on);

                waited.map(|()| second)
            };
            let (first, second) = tokio::join!(send(app, ada, new("One")), second);

            let one = id_in(&first);
            assert_eq!(second?.status(), 409, "it had a menu: {had_one}");
            assert_eq!(at_the_places().await?, [("top".to_owned(), one)]);
            delete(app, ada, one).await.assert_redirect();
        }

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_name_goes_to_the_first_of_two_new_menus() -> laravel::Result<()> {
    two_at("content_menus_name", async |app, stop, [ada, abe]| {
        let new = |name: &str| json!({ "name": name, "items": links(2, name) });
        let (first, second) = meet(stop, send(app, ada, new("Main")), send(app, abe, new("MAIN"))).await?;

        let id = id_in(&first);
        assert_eq!(second.status(), 422);
        assert_eq!(
            second.json()["errors"],
            json!({ "name": ["Another menu has this name. Give this one another."] })
        );
        assert_eq!(kept(id).await?.len(), 2);
        assert_eq!(db::table("content_menus").count().await?, 1);

        Ok(())
    })
    .await
}

/// Adds something called `name` to the admin's `list`, to be deleted there for good.
async fn add_to(
    app: &Application,
    session: &TestResponse,
    eve: &Account,
    list: &str,
    name: &str,
) -> laravel::Result<i64> {
    match list {
        "pages" => Ok(plant(Kind::Page, eve, name, Status::Trash, moment(THEN)).await?.id),
        "categories" => add_category(app, session, name, None).await,
        _ => {
            add(app, session, list, &[("name", name)]).await.assert_redirect();
            let tags = db::table("content_terms").filter(col("kind").eq("content_tag"));

            Ok(tags.max("tag_id").await?.expect("a tag is there"))
        }
    }
}

/// A page, a category or a tag is deleted for good while somebody saves a menu that it is in, that it is new in, or that it is
/// taken out of. Whoever is first: the menu has what was sent, without it.
#[laravel::test]
async fn what_is_deleted_as_a_menu_is_saved_is_not_in_it() -> laravel::Result<()> {
    two_at("content_menus_deletion", async |app, stop, [ada, abe]| {
        let eve = account_as("Eve", "editor").await?;
        let stays = under(Kind::Page, &eve, "Stays", None).await?.id;
        for (list, table) in [("pages", "content_entries"), ("categories", "tags"), ("tags", "tags")] {
            let (leads_to, item): (_, fn(i64) -> Item) = match list {
                "pages" => ("entry", entry),
                _ => ("term", term),
            };
            for (was_in_it, is_sent, saves_first) in [
                (true, true, true),
                (true, true, false),
                (true, false, true),
                (true, false, false),
                // What comes second sees what was kept while it waited.
                (false, true, true),
                (false, true, false),
            ] {
                let name = format!("{list}: was in it {was_in_it} is sent {is_sent} saved first {saves_first}");
                let goes = add_to(app, ada, &eve, list, &name).await?;
                let mut had = vec![
                    link("First", "/"),
                    entry(stays).below(u8::from(was_in_it).into()),
                    link("Last", "/"),
                ];
                if was_in_it {
                    had.insert(1, item(goes));
                }
                let id = stored(&name, &[], &had).await?;
                let mut items = vec![
                    json!({ "leads_to": "entry", "id": stays, "level": u8::from(is_sent) }),
                    json!({ "leads_to": "link", "address": "/", "words": "New" }),
                ];
                if is_sent {
                    items.insert(0, json!({ "leads_to": leads_to, "id": goes }));
                }
                let saves = send(app, ada, menu(id, 1, &name, &json!(items)));
                let goes = [goes];
                let deletes = bulk(app, abe, list, "delete", &goes);

                let (saved, deleted) = if saves_first {
                    let (saved, deleted) = meet(stop, saves, deletes).await?;
                    (saved, deleted)
                } else {
                    let (deleted, saved) = meet(stop, deletes, saves).await?;
                    (saved, deleted)
                };
                deleted.assert_redirect();
                assert_eq!(id_in(&saved), id, "{name}");
                let said = notice(app, &saved, "/admin/nav-menus").await;
                let left_out = if is_sent && !saves_first {
                    " One item was left out: what it led to isn't there any more."
                } else {
                    ""
                };
                assert_eq!(said["message"], format!("“{name}” has been updated.{left_out}"));
                assert_eq!(
                    kept(id).await?,
                    [format!("0 entry {stays}"), "0 link / \"New\"".to_owned()],
                    "{name}"
                );
                assert!(
                    !db::table(table).filter(col("id").is_in(goes)).exists().await?,
                    "{name}"
                );
            }
        }

        Ok(())
    })
    .await
}

/// A menu is deleted while somebody gives a place to it. Whoever is first: no place shows what isn't there.
#[laravel::test]
async fn a_menu_that_is_deleted_as_it_is_chosen_is_shown_nowhere() -> laravel::Result<()> {
    two_at("content_menus_chosen", async |app, stop, [ada, abe]| {
        let id = stored("Main", &[], &[link("One", "/")]).await?;
        let (_, chosen) = meet(stop, delete(app, abe, id), choose(app, ada, &[("top", 0, id)])).await?;
        assert_eq!(
            notice(app, &chosen, "/admin/nav-menus/locations").await,
            json!({ "kind": "error", "message": "A menu that you chose isn't there any more. Nothing was changed: choose again." })
        );
        assert_eq!(at_the_places().await?, []);

        let id = stored("Main", &[], &[link("One", "/")]).await?;
        let (chosen, deleted) = meet(stop, choose(app, ada, &[("top", 0, id)]), delete(app, abe, id)).await?;
        assert_eq!(
            notice(app, &chosen, "/admin/nav-menus/locations").await["message"],
            "Menu locations updated."
        );
        assert_eq!(
            notice(app, &deleted, "/admin/nav-menus").await["message"],
            "“Main” has been deleted."
        );
        assert_eq!(at_the_places().await?, []);
        assert_eq!(db::table("content_menus").count().await?, 0);
        assert_eq!(db::table("content_menu_items").count().await?, 0);

        Ok(())
    })
    .await
}

/// Two copies of the application start at one moment, and each makes the menu that the site begins with. It is there once, for a
/// place and for none, and neither of the two stops for the other.
#[laravel::test]
async fn of_two_copies_that_start_at_once_one_makes_the_menu() -> laravel::Result<()> {
    two_at("content_menus_copies", async |_, stop, _| {
        for places in [&["top", "foot"][..], &[]] {
            let starts = || {
                let menu = NewMenu::called(format!("For {}", places.len())).items([NewMenuItem::front()]);

                places
                    .iter()
                    .fold(menu, |menu, place| menu.shown_at(*place))
                    .create_once()
            };
            let (first, second) = meet(stop, starts(), starts()).await?;
            let made = first?.expect("nobody has made it before");
            assert_eq!(second?, None, "{places:?}");

            assert_eq!(kept(made).await?, ["0 front"]);
            let shown: Vec<String> = at_the_places().await?.into_iter().map(|(place, _)| place).collect();
            assert_eq!(shown, ["foot", "top"]);
        }
        assert_eq!(db::table("content_menus").count().await?, 2);

        Ok(())
    })
    .await
}

/// A program's change has read something before, and on MySQL and MariaDB it reads everything as it was at that moment. A menu that
/// somebody has given a place since is there all the same, and stays.
#[laravel::test]
async fn a_place_that_was_given_a_menu_since_a_change_began_is_not_taken_from_it() -> laravel::Result<()> {
    two_at("content_menus_since", async |app, _, [ada, _]| {
        for (place, had_one) in [("top", false), ("foot", true)] {
            if had_one {
                let first = NewMenu::called("First").shown_at(place).create().await?;
                delete(app, ada, first).await.assert_redirect();
            }
            let mut change = db::begin().await?;
            change.scope(async |_| db::table("content_menus").count().await).await?;
            let name = format!("Ada's at {place}");
            let theirs = json!({ "name": name, "items": [], "places": { place: { "ticked": true } } });
            let theirs = id_in(&send(app, ada, theirs).await);

            let ours = || NewMenu::called("Ours").shown_at(place).items([NewMenuItem::front()]);
            let (at_once, made) = change
                .scope(async |_| Ok::<_, laravel::Error>((ours().create_once().await?, ours().create().await)))
                .await?;
            change.commit().await?;

            assert_eq!(at_once, None, "{place}");
            let said = made.expect_err("the place has a menu").to_string();
            assert!(said.contains(&format!("`{place}` shows the menu “")), "{said}");
            assert!(at_the_places().await?.contains(&(place.to_owned(), theirs)));
        }
        assert_eq!(db::table("content_menus").count().await?, 2);

        Ok(())
    })
    .await
}

/// What an item leads to is deleted for good while a program makes its menu. Whoever is first: no item leads to what isn't there.
#[laravel::test]
async fn what_is_deleted_as_a_program_makes_a_menu_is_not_in_it() -> laravel::Result<()> {
    two_at("content_menus_program", async |app, stop, [ada, _]| {
        let eve = account_as("Eve", "editor").await?;
        for (list, item) in [
            ("pages", NewMenuItem::entry as fn(i64) -> NewMenuItem),
            ("categories", NewMenuItem::term),
            ("tags", NewMenuItem::term),
        ] {
            let of = |id: i64| NewMenu::called(list).items([item(id), NewMenuItem::front()]).create();
            let goes = [add_to(app, ada, &eve, list, "Goes first").await?];
            let (deleted, made) = meet(stop, bulk(app, ada, list, "delete", &goes), of(goes[0])).await?;
            deleted.assert_redirect();
            let said = made.expect_err("there is no such thing any more").to_string();
            assert!(said.contains("Item 1: there is no "), "{list}: {said}");
            assert_eq!(
                db::table("content_menus").filter(col("name").eq(list)).count().await?,
                0
            );

            let goes = [add_to(app, ada, &eve, list, "Goes second").await?];
            let (made, deleted) = meet(stop, of(goes[0]), bulk(app, ada, list, "delete", &goes)).await?;
            deleted.assert_redirect();
            assert_eq!(kept(made?).await?, ["0 front"], "{list}");
        }

        Ok(())
    })
    .await
}

/// MySQL and MariaDB hold the place behind the rows of a statement that finds them by anything but their whole keys, and that is
/// where the next items of the menu before belong. Whoever saves a menu, longer or shorter than it was, stops nobody at another.
#[laravel::test]
async fn whoever_saves_a_menu_stops_nobody_at_the_ones_beside_it() -> laravel::Result<()> {
    two_at("content_menus_beside", async |app, stop, [ada, abe]| {
        let ten: Vec<_> = (0..10).map(|_| link("Old", "/")).collect();
        let before = stored("Before", &[], &ten).await?;
        let id = stored("Main", &["top"], &ten).await?;
        let behind = stored("Behind", &[], &ten).await?;
        for (version, many) in [(1, 3), (2, 20)] {
            let main = json!({
                "id": id, "version": version, "name": "Main", "items": links(many, "New"),
                "places": { "top": { "shown": if version == 1 { json!(id) } else { Value::Null }, "ticked": version != 1 } },
            });
            stop.the_next();
            let beside = async {
                stop.stands().await;
                let begun = Instant::now();
                let longer = menu(before, version, "Before", &links(10 + many, "New"));
                assert_eq!(id_in(&send(app, abe, longer).await), before);
                let shorter = menu(behind, version, "Behind", &links(5, "New"));
                assert_eq!(id_in(&send(app, abe, shorter).await), behind);
                // A new one, at a place that never had a menu: the next time it is taken from that one.
                let other = at_the_places().await?.into_iter().find(|(place, _)| place == "foot");
                let foot = json!({ "shown": other.map(|(_, menu)| menu), "ticked": true });
                let new = json!({ "name": format!("New {many}"), "items": links(4, "New"), "places": { "foot": foot } });
                let new = id_in(&send(app, abe, new).await);
                let took = begun.elapsed();
                stop.goes_on();
                assert!(took < Duration::from_secs(3), "they waited: {took:?}");

                Ok::<_, laravel::Error>(new)
            };
            let (saved, new) = tokio::join!(send(app, ada, main), beside);
            assert_eq!(id_in(&saved), id);
            for (menu, many) in [(before, 10 + many), (id, many), (behind, 5), (new?, 4)] {
                assert_eq!(kept(menu).await?.len(), many);
            }
        }

        Ok(())
    })
    .await
}

/// Something of the application's deletes an entry in a transaction that then goes on. Its item leaves the menu in that one, and
/// whoever saves another menu meanwhile, or a page, isn't stopped.
#[laravel::test]
async fn a_deletion_that_goes_on_stops_nobody_at_another_menu() -> laravel::Result<()> {
    two_at("content_menus_goes_on", async |app, _, [ada, _]| {
        let eve = account_as("Eve", "editor").await?;
        let goes = plant(Kind::Page, &eve, "Goes", Status::Draft, moment(THEN)).await?;
        let before = stored("Before", &[], &[link("Old", "/")]).await?;
        let id = stored("Main", &[], &[entry(goes.id), link("Old", "/").below(1)]).await?;
        let behind = stored("Behind", &[], &[link("Old", "/")]).await?;

        let mut goes_on = db::begin().await?;
        goes_on.scope(async |_| goes.delete().await).await?;
        let begun = Instant::now();
        for menu_id in [before, behind] {
            let name = if menu_id == before { "Before" } else { "Behind" };
            let saved = send(app, ada, menu(menu_id, 1, name, &links(1, "New"))).await;
            assert_eq!(id_in(&saved), menu_id);
        }
        let longer = menu(behind, 2, "Behind", &links(5, "New"));
        assert_eq!(id_in(&send(app, ada, longer).await), behind);
        assert!(
            begun.elapsed() < Duration::from_secs(3),
            "they waited: {:?}",
            begun.elapsed()
        );
        assert_eq!(kept(id).await?.len(), 2, "nothing is kept yet");
        goes_on.commit().await?;
        assert_eq!(kept(id).await?, ["0 link / \"Old\""]);

        // One that is undone takes nothing out.
        let goes = plant(Kind::Page, &eve, "Goes", Status::Draft, moment(THEN)).await?;
        let item = values! { menu_id: id, position: 7, level: 1, leads_to: "entry", target_id: goes.id };
        db::table("content_menu_items").insert(item).await?;
        let kept_key = goes.id;
        let mut undone = db::begin().await?;
        undone.scope(async |_| goes.delete().await).await?;
        undone.rollback().await?;
        assert_eq!(
            kept(id).await?,
            ["0 link / \"Old\"".to_owned(), format!("1 entry {kept_key}")]
        );

        Ok(())
    })
    .await
}

/// Whoever sent a change loses the right to menus while it waits for another one. What they may is asked once more behind all
/// that it waited for.
#[laravel::test]
async fn whoever_loses_the_right_while_their_change_waits_changes_nothing() -> laravel::Result<()> {
    two_at("content_menus_right", async |app, stop, [ada, _]| {
        let bea = account_as("Bea", "administrator").await?;
        let beas = enter(app, "Bea").await;
        let id = stored("Main", &["top"], &[link("Old", "/")]).await?;
        for (version, change) in (1..).zip(["save", "delete", "choose"]) {
            let waits = async {
                match change {
                    "save" => send(app, &beas, menu(id, version, "Bea's", &links(1, "Bea's"))).await,
                    "delete" => delete(app, &beas, id).await,
                    _ => choose(app, &beas, &[("top", id, 0), ("foot", 0, id)]).await,
                }
            };
            let loses = async { bea.remove_role("administrator").await.map(drop) };
            let saves = send(app, ada, menu(id, version, "Main", &links(2, change)));
            let (saved, refused) = meet_as(stop, saves, waits, loses).await?;

            assert_eq!(id_in(&saved), id);
            assert_eq!(refused.status(), 403, "{change}");
            assert_eq!(kept(id).await?, vec![format!("0 link / \"{change}\""); 2]);
            assert_eq!(at_the_places().await?, [("top".to_owned(), id)], "{change}");
            bea.assign_role("administrator").await?;
        }

        Ok(())
    })
    .await
}

/// The numbers in `column` of the rows of `table` that nobody holds.
async fn free(table: &'static str, column: &'static str) -> laravel::Result<Vec<i64>> {
    let rows = db::table(table).skip_locked();

    db::transaction(async move |_| rows.pluck::<i64>(column).await).await
}

/// The places that nobody holds.
async fn free_places() -> laravel::Result<Vec<String>> {
    let rows = db::table("content_menu_places").order_by(col("place").asc());
    let rows = rows.skip_locked();

    db::transaction(async move |_| rows.pluck::<String>("place").await).await
}

/// Each change as it is about to be kept: it holds the rows it names, and none beside them. MySQL and MariaDB read the whole of a
/// small table for some statements that name many of its rows, or go by another index than the key, and hold all that they pass.
/// So there is one long menu here among short ones, and a deletion and a choice name all menus but one.
#[laravel::test]
async fn a_change_holds_the_rows_it_names_and_no_others() -> laravel::Result<()> {
    two_at("content_menus_held", async |app, stop, [ada, _]| {
        let eve = account_as("Eve", "editor").await?;
        for act in ["save", "delete for good", "choose", "delete"] {
            let goes = plant(Kind::Page, &eve, act, Status::Trash, moment(THEN)).await?.id;
            let pair = [entry(goes), link("Below", "/").below(1)];
            let long: Vec<_> = pair.iter().cycle().take(150).cloned().collect();
            let mut menus = Vec::new();
            for items in [&pair[..], &long, &pair, &pair, &[link("Stays", "/")]] {
                menus.push(stored(&format!("{act} {}", menus.len()), &[], items).await?);
            }
            let (a, b, c, d) = (menus[0], menus[1], menus[2], menus[3]);
            for (place, menu) in [("top", Some(b)), ("foot", Some(b)), ("aside", Some(a)), ("bar", None)] {
                shown_at(place, menu).await?;
            }

            stop.the_next();
            let acts = async {
                match act {
                    "save" => {
                        let mut shorter = menu(b, 1, "Shorter", &links(3, "New"));
                        let gone = json!({ "shown": b, "ticked": false });
                        shorter["places"] = json!({ "top": gone, "foot": gone });

                        send(app, ada, shorter).await
                    }
                    "delete for good" => bulk(app, ada, "pages", "delete", &[goes]).await,
                    "choose" => {
                        let places = [("aside", a, d), ("bar", 0, b), ("foot", b, c), ("top", b, a)];

                        choose(app, ada, &places).await
                    }
                    _ => delete(app, ada, b).await,
                }
            };
            let looks = async {
                stop.stands().await;
                let of_menus = free("content_menus", "id").await;
                let of_items = free("content_menu_items", "menu_id").await;
                let of_places = free_places().await;
                stop.goes_on();

                Ok::<_, laravel::Error>((of_menus?, of_items?, of_places?))
            };
            let (acted, looked) = tokio::join!(acts, looks);
            assert!(
                matches!(acted.status().as_u16(), 200 | 302),
                "{act}: {}",
                acted.status()
            );
            let (of_menus, of_items, of_places) = looked?;
            let free_ones = |free: &[i64]| -> Vec<usize> {
                let of = |menu: &i64| free.iter().filter(|free| *free == menu).count();

                menus.iter().map(of).collect()
            };
            let (its_menus, its_items, its_places) = match act {
                "save" => ([1, 0, 1, 1, 1], [2, 0, 2, 2, 1], vec!["aside", "bar"]),
                "delete for good" => ([0, 0, 0, 0, 1], [0, 0, 0, 0, 1], vec!["aside", "bar", "foot", "top"]),
                "choose" => ([0, 0, 0, 0, 1], [2, 150, 2, 2, 1], vec![]),
                _ => ([1, 0, 1, 1, 1], [2, 0, 2, 2, 1], vec![]),
            };
            assert_eq!(free_ones(&of_menus), its_menus, "{act}: which menus are free");
            assert_eq!(
                free_ones(&of_items),
                its_items,
                "{act}: how many items of each menu are free"
            );
            assert_eq!(of_places, its_places, "{act}: which places are free");
            db::table("content_menus")
                .filter(col("id").is_in(menus))
                .delete()
                .await?;
        }

        Ok(())
    })
    .await
}

/// A change that waits for a place, or for a menu, has those before it in the order of their names and keys, and none behind. So no
/// two changes each have what the other one waits for. PostgreSQL puts `aa` before `a_b` where it goes by a language.
#[laravel::test]
async fn every_change_holds_places_and_menus_in_one_order() -> laravel::Result<()> {
    let of_a_theme = |app: ApplicationBuilder| {
        app.with_services(|app| {
            for place in ["a_b", "aa", "ab"] {
                app.content().menu_place(place, place);
            }
        })
    };
    with_a_site("content_menus_order", str::to_owned, of_a_theme, async |app| {
        account_as("Ada", "administrator").await?;
        let ada = enter(app, "Ada").await;
        let eve = account_as("Eve", "editor").await?;
        let goes = plant(Kind::Page, &eve, "Goes", Status::Trash, moment(THEN)).await?.id;
        let one = stored("One", &[], &[entry(goes), link("One", "/")]).await?;
        let two = stored("Two", &[], &[entry(goes), link("Two", "/")]).await?;
        let three = stored("Three", &[], &[entry(goes), link("Three", "/")]).await?;
        let four = stored("Four", &[], &[link("Four", "/")]).await?;
        // By the index on the menu they come the other way round.
        for (place, menu) in [("a_b", three), ("aa", two), ("ab", one)] {
            shown_at(place, Some(menu)).await?;
        }

        for (act, waits_for_a_place) in [
            ("save", true),
            ("choose none", true),
            ("delete", true),
            ("delete for good", false),
            ("choose", false),
        ] {
            let mut other = db::begin().await?;
            other
                .scope(async |_| {
                    let (table, key) = if waits_for_a_place {
                        ("content_menu_places", col("place").eq("aa"))
                    } else {
                        ("content_menus", col("id").eq(two))
                    };

                    db::table(table).filter(key).lock_for_update().exists().await
                })
                .await?;
            let acts = async {
                match act {
                    "save" => {
                        let places = json!({
                            "a_b": { "shown": three, "ticked": true },
                            "aa": { "shown": two, "ticked": true },
                            "ab": { "shown": one, "ticked": true },
                        });
                        let all = json!({ "name": "All", "items": links(1, "New"), "places": places });

                        send(app, &ada, all).await
                    }
                    "choose none" => choose(app, &ada, &[("a_b", three, 0), ("aa", two, 0), ("ab", one, 0)]).await,
                    "delete" => delete(app, &ada, four).await,
                    "delete for good" => bulk(app, &ada, "pages", "delete", &[goes]).await,
                    _ => choose(app, &ada, &[("a_b", three, one), ("aa", two, three), ("ab", one, two)]).await,
                }
            };
            let looks = async {
                somebody_waits().await?;
                let free = if waits_for_a_place {
                    free_places().await?
                } else {
                    let free = free("content_menus", "id").await?;
                    let names = [(one, "One"), (two, "Two"), (three, "Three")];
                    let names = names.iter().filter(|(id, _)| free.contains(id));

                    names.map(|(_, name)| (*name).to_owned()).collect()
                };
                other.rollback().await?;

                Ok::<_, laravel::Error>(free)
            };
            let (_, free) = tokio::join!(acts, looks);
            assert_eq!(free?, [if waits_for_a_place { "ab" } else { "Three" }], "{act}");

            // As it was, for the next one.
            for (place, menu) in [("a_b", three), ("aa", two), ("ab", one)] {
                shown_at(place, Some(menu)).await?;
            }
        }

        Ok(())
    })
    .await
}

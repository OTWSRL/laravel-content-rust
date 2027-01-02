//! What a change of the menus leaves in the log, and that a client who hangs up can't have the change without its line.

mod common;

use std::cell::Cell;

use common::log::{cut_at_every_wait, keep_the_log, logged};
use common::menus::{at_the_places, entry, id_in, link, send, stored};
use common::{account_as, bulk, driver, enter, moment, plant};
use laravel::db::{self, col};
use laravel::foundation::Application;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, NewMenu, NewMenuItem, RegistersContent, Status};
use serde_json::json;

const THEN: &str = "2026-12-01T10:00:00Z";

fn create() -> Application {
    common::with(otwdesign_content::service_provider())
        .with_services(|app| {
            app.content()
                .menu_place("top", "At the top")
                .menu_place("foot", "At the foot");
        })
        .create()
}

/// The one line that was written since, which has each of `parts` and nothing that somebody typed.
#[track_caller]
fn one_line(parts: &[&str]) {
    let said = logged();
    let [line] = &said[..] else {
        panic!("one line, and not {said:?}");
    };
    for part in parts {
        assert!(line.contains(part), "{part} in {line}");
    }
    assert!(!line.contains("Secret"), "{line}");
}

/// One test for the whole file: the log is the process's, and lines are told apart by when they were written.
#[laravel::test(app = create)]
async fn every_change_of_a_menu_leaves_its_line(app: Application) -> laravel::Result<()> {
    keep_the_log();
    let ada = account_as("Ada", "administrator").await?;
    let session = enter(&app, "Ada").await;
    let goes = plant(Kind::Page, &ada, "Goes", Status::Trash, moment(THEN)).await?.id;
    let other = stored("Other", &["foot"], &[entry(goes), link("Secret", "/").below(1)]).await?;
    logged();
    let by_ada = format!("actor={} ", ada.id);

    let items = json!([
        { "leads_to": "link", "address": "https://example.org/Secret", "words": "Secret" },
        { "leads_to": "front" },
        { "leads_to": "entry", "id": 987_654 },
    ]);
    let new = json!({ "name": "Secret plans", "items": items, "places": { "top": { "ticked": true } } });
    let id = id_in(&send(&app, &session, new.clone()).await);
    let menu = format!("menu={id} ");
    one_line(&[
        "a menu was saved",
        &by_ada,
        &menu,
        "new=true items=2 left_out=1 ",
        "shown_at=[\"top\"] no_longer_at=[]",
    ]);

    let saved = json!({
        "id": id, "version": 1, "name": "Secret", "items": [],
        "places": { "top": { "shown": id, "ticked": false }, "foot": { "shown": other, "ticked": true } },
    });
    id_in(&send(&app, &session, saved.clone()).await);
    one_line(&[
        "a menu was saved",
        &by_ada,
        &menu,
        "new=false items=0 left_out=0 ",
        "shown_at=[\"foot\"] no_longer_at=[\"top\"]",
    ]);

    let choose = |menu: i64, was: i64| {
        app.post("/admin/nav-menus/locations")
            .with_cookies_from(&session)
            .form([("place[top]", menu.to_string()), ("was[top]", was.to_string())])
    };
    choose(other, 0).await.assert_redirect();
    one_line(&[
        "the menus of places were chosen",
        &by_ada,
        &format!("{{\"top\": Some({other})}}"),
    ]);

    // What is deleted for good has its own line, and what it leaves has one for each menu.
    bulk(&app, &session, "pages", "delete", &[goes]).await.assert_redirect();
    let mut said = logged();
    said.sort_by_key(|line| line.contains("taken out of a menu"));
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains(&format!("entry={goes} ")), "{said:?}");
    assert!(said[1].contains(&format!("menu={other} items=1 ")), "{said:?}");

    // What is refused, or changes nothing, leaves no line.
    for (menu, status) in [(new, 409), (saved, 409), (json!({ "name": "SECRET" }), 422)] {
        assert_eq!(send(&app, &session, menu).await.status(), status);
    }
    choose(other, other).await.assert_redirect();
    choose(0, 0).await.assert_redirect();
    let nowhere = app
        .post("/admin/nav-menus/987654/delete")
        .with_cookies_from(&session)
        .await;
    nowhere.assert_redirect();
    let said = logged();
    assert!(said.is_empty(), "{said:?}");

    let deleted = app
        .post(format!("/admin/nav-menus/{id}/delete"))
        .with_cookies_from(&session)
        .await;
    deleted.assert_redirect();
    one_line(&["a menu was deleted", &by_ada, &menu, "no_longer_at=[\"foot\"]"]);

    choose(0, other).await.assert_redirect();
    logged();

    // A program is nobody. Inside a change of its own the line is there once that is kept, and never of what was undone.
    let of_a_program = || {
        NewMenu::called("Secret plans")
            .shown_at("top")
            .items([NewMenuItem::link("Secret", "/")])
    };
    let made = of_a_program().create().await?;
    one_line(&[
        "a menu was saved",
        "actor=the application ",
        &format!("menu={made} new=true items=1 left_out=0 shown_at=[\"top\"] no_longer_at=[]"),
    ]);
    assert_eq!(of_a_program().create_once().await?, None);
    assert!(
        of_a_program().create().await.is_err(),
        "the name and the place are taken"
    );
    let in_a_change = async |is_kept: bool| -> laravel::Result<()> {
        db::transaction(async |_| {
            NewMenu::called("Secret").create().await?;
            assert_eq!(logged(), Vec::<String>::new());

            if is_kept {
                Ok(())
            } else {
                Err(laravel::Error::msg("undone"))
            }
        })
        .await
    };
    assert!(in_a_change(false).await.is_err(), "it is undone");
    let said = logged();
    assert!(said.is_empty(), "{said:?}");
    in_a_change(true).await?;
    one_line(&["a menu was saved", "actor=the application ", "items=0 "]);
    choose(0, made).await.assert_redirect();
    logged();

    // A client that leaves, on SQLite only: see `tests/record.rs`.
    if driver() != "sqlite" {
        return Ok(());
    }
    let saves = async |waits: usize| {
        let name = format!("Cut after {waits}");
        let menu = json!({ "name": name, "items": [{ "leads_to": "front" }] });

        Ok(app
            .post("/admin/nav-menus")
            .with_cookies_from(&session)
            .header("accept", "application/json")
            .json(menu))
    };
    let was_saved = async |waits: usize| {
        let menu = db::table("content_menus").filter(col("name").eq(format!("Cut after {waits}")));
        let Some(menu) = menu.value::<i64>("id").await? else {
            return Ok(false);
        };
        let items = db::table("content_menu_items").filter(col("menu_id").eq(menu));
        assert_eq!(items.count().await?, 1, "the whole of it");

        Ok(true)
    };
    cut_at_every_wait("a menu", saves, was_saved).await?;

    // And a choice: each cut request gives the place its menu, or takes it away.
    let at_top = async || -> laravel::Result<Option<i64>> {
        let places = at_the_places().await?;

        Ok(places
            .into_iter()
            .find(|(place, _)| place == "top")
            .map(|(_, menu)| menu))
    };
    let before = Cell::new(None);
    let chooses = async |_: usize| {
        before.set(at_top().await?);
        let (menu, was) = if before.get().is_some() { (0, other) } else { (other, 0) };

        Ok(choose(menu, was))
    };
    let was_chosen = async |_: usize| Ok(at_top().await? != before.get());
    cut_at_every_wait("a choice", chooses, was_chosen).await?;

    Ok(())
}

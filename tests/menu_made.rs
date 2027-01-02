//! A menu that a program makes: what it can hold, what is wrong with one, and that it takes nothing away from anybody.

mod common;

use common::menus::{at_the_places, id_in, kept, opened, send, shown_at};
use common::site::{probe, shown as site_with};
use common::types::{nested_docs, under};
use common::{account_as, add_category, driver, enter, moment, people, plant};
use laravel::db::{self, col, values};
use laravel::foundation::{Application, ApplicationBuilder};
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, NewMenu, NewMenuItem, RegistersContent, Status, menu, redraw_pages};
use serde_json::json;

const THEN: &str = "2026-12-01T10:00:00Z";

/// A site with a theme, and with one place more that its code has named.
fn themed() -> Application {
    site_with(
        otwdesign_content::service_provider()
            .theme(probe())
            .content_type(nested_docs()),
    )
    .with_services(|app| {
        app.content().menu_place("aside", "Beside the text");
    })
    .create()
}

/// A site without a theme, and with these places for menus.
fn plain(places: &'static [(&'static str, &'static str)]) -> ApplicationBuilder {
    common::with(otwdesign_content::service_provider()).with_services(move |app| {
        for (name, label) in places {
            app.content().menu_place(name, *label);
        }
    })
}

fn with_places() -> Application {
    plain(&[("top", "At the top"), ("foot", "At the foot")]).create()
}

fn without_places() -> Application {
    plain(&[]).create()
}

/// A link to somewhere, for a menu that needs an item.
fn somewhere() -> [NewMenuItem; 1] {
    [NewMenuItem::link("Somewhere", "/somewhere")]
}

/// How many rows there are in the three tables, and how many changes the pages of the site have seen.
async fn written() -> laravel::Result<[i64; 4]> {
    let rows =
        async |table: &'static str| -> laravel::Result<i64> { Ok(i64::try_from(db::table(table).count().await?)?) };
    let changes: Vec<i64> = db::table("content_changes").pluck("changes").await?;

    Ok([
        rows("content_menus").await?,
        rows("content_menu_items").await?,
        rows("content_menu_places").await?,
        changes.iter().sum(),
    ])
}

/// The menu that `wrong` says of itself isn't made.
#[track_caller]
fn says<T: std::fmt::Debug>(made: laravel::Result<T>, words: &[&str]) {
    let said = made.expect_err("it can't be made").to_string();
    for words in words {
        assert!(said.contains(words), "`{words}` in `{said}`");
    }
}

#[laravel::test(app = themed)]
async fn a_program_makes_the_menu_that_somebody_would_have_made_on_the_screen(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let ada = enter(&app, "Ada").await;
    let news = add_category(&app, &ada, "News", None).await?;
    let about = under(Kind::Page, &people.author, "About", None).await?.id;
    let team = under(Kind::Page, &people.author, "Team", Some(about)).await?.id;
    let draft = plant(Kind::Post, &people.author, "Not yet", Status::Draft, moment(THEN))
        .await?
        .id;
    let before = written().await?;

    let making = NewMenu::called("  Main\tmenu ")
        .shown_at("top")
        .shown_at("aside")
        .items([
            NewMenuItem::front(),
            NewMenuItem::entry(about).children([
                NewMenuItem::entry(team).called("Who we are").in_a_new_tab(),
                NewMenuItem::entry(draft),
            ]),
        ])
        .items([
            NewMenuItem::posts().called(" "),
            NewMenuItem::list("docs"),
            NewMenuItem::heading("More")
                .in_a_new_tab()
                .children([NewMenuItem::term(news)])
                .children([NewMenuItem::link("Out", " HTTPS://example.org/a b ").in_a_new_tab()]),
        ])
        .create();
    let made = is_send(making).await?;

    let rows = [
        "0 front".to_owned(),
        format!("0 entry {about}"),
        format!("1 entry {team} \"Who we are\" in a new tab"),
        format!("1 entry {draft}"),
        "0 posts".to_owned(),
        "0 list docs".to_owned(),
        "0 link \"More\"".to_owned(),
        format!("1 term {news}"),
        "1 link https://example.org/a%20b \"Out\" in a new tab".to_owned(),
    ];
    assert_eq!(kept(made).await?, rows);
    assert_eq!(
        at_the_places().await?,
        [("aside".to_owned(), made), ("top".to_owned(), made)]
    );
    let after = written().await?;
    assert_eq!(after, [before[0] + 1, before[1] + 9, before[2] + 2, before[3] + 1]);

    // A visitor sees it at once, without the draft.
    let titles = menu("top")
        .await?
        .into_iter()
        .map(|item| (item.title, item.children.len()));
    let titles: Vec<(String, usize)> = titles.collect();
    let titles: Vec<(&str, usize)> = titles.iter().map(|(title, below)| (&**title, *below)).collect();
    assert_eq!(
        titles,
        [("Home", 0), ("About", 1), ("Latest posts", 0), ("Docs", 0), ("More", 2)]
    );

    // The screen writes the same for it, and goes on with what the program has made.
    let screen = opened(&app, &ada, &format!("/admin/nav-menus?menu={made}")).await;
    let sent = json!({ "name": "Main menu 2", "items": screen["items"] });
    let by_hand = id_in(&send(&app, &ada, sent.clone()).await);
    assert_eq!(kept(by_hand).await?, rows);
    let mut row = Vec::new();
    for id in [made, by_hand] {
        let of_it = || db::table("content_menus").filter(col("id").eq(id));
        let key: String = of_it().value("name_key").await?.expect("the menu");
        let version: i64 = of_it().value("version").await?.expect("the menu");
        row.push((key.len(), version));
    }
    assert_eq!(row[0], row[1]);
    let mut again = sent;
    again["id"] = json!(made);
    again["version"] = json!(1);
    again["name"] = json!("MAIN menu");
    assert_eq!(id_in(&send(&app, &ada, again).await), made);

    Ok(())
}

/// A program may hand over what it awaits to a task of its own.
fn is_send<T: Send>(it: T) -> T {
    it
}

#[laravel::test(app = with_places)]
async fn what_is_wrong_is_said_of_each_item_and_nothing_is_kept(app: Application) -> laravel::Result<()> {
    let ada = account_as("Ada", "administrator").await?;
    let page = plant(Kind::Page, &ada, "About", Status::Publish, moment(THEN))
        .await?
        .id;
    let strange = plant(Kind::Page, &ada, "Strange", Status::Publish, moment(THEN))
        .await?
        .id;
    let of_it = db::table("content_entries").filter(col("id").eq(strange));
    of_it.update(values! { "type": "recipe" }).await?;
    let there = NewMenu::called("There")
        .shown_at("foot")
        .items(somewhere())
        .create()
        .await?;
    let before = written().await?;

    let main = || NewMenu::called("Main").shown_at("top");
    let item = || NewMenuItem::entry(page);
    let long = "é".repeat(201);
    let on_six_levels = (0..5).fold(item(), |below, _| item().children([below]));
    for (menu, words) in [
        (NewMenu::called(" \u{200b} "), &["Give this menu a name."][..]),
        (NewMenu::called(&*long), &["A name has 200 characters at most."]),
        (main().items(vec![item(); 201]), &["A menu has 200 items at most."]),
        (
            main().items([on_six_levels]),
            &["the menu “Main” isn't made. Item 6: A menu has five levels at most."],
        ),
        (
            main().items([
                item(),
                NewMenuItem::link("Out", "javascript:alert(1)"),
                NewMenuItem::link("", "/about"),
                NewMenuItem::heading("\n"),
                item().called(&*long),
            ]),
            &[
                "Item 2, “Out”: An address begins with https://",
                "Item 3, “”: Type what this item is called.",
                "Item 4, “\n”: Type what this item is called.",
                "What an item is called has 200 characters at most.",
            ],
        ),
        (
            main().items([
                item(),
                NewMenuItem::heading("More").children([NewMenuItem::entry(987_654), NewMenuItem::entry(strange)]),
                NewMenuItem::term(987_654).called("News"),
                NewMenuItem::list("docs"),
            ]),
            &[
                "the menu “Main” isn't made. Item 3: there is no entry 987654. Item 4: the entry ",
                "is of a type that this application doesn't have.",
                "Item 5, “News”: there is no category or tag 987654.",
                "Item 6: there is no page with all entries of the type `docs`.",
            ],
        ),
        (
            main().shown_at("bar").shown_at("foot\n").items(somewhere()),
            &[
                "`bar` is no place for a menu on this site. Name it where",
                "`foot\\n` is no place",
            ],
        ),
        (
            NewMenu::called("THERE")
                .shown_at("top")
                .shown_at("foot")
                .items([NewMenuItem::entry(987_654)]),
            &[
                "`foot` shows the menu “There”, and a place keeps what was chosen for it.",
                "Another menu has this name.",
                "Item 1: there is no entry 987654.",
            ],
        ),
    ] {
        says(menu.create().await, words);
        assert_eq!(written().await?, before, "{words:?}");
    }
    // What is wrong with it is said whether or not there is something to do. That the name is taken is nothing wrong there.
    says(
        NewMenu::called("There").shown_at("bar").create_once().await,
        &["`bar` is no place"],
    );
    says(
        main().items([NewMenuItem::entry(987_654)]).create_once().await,
        &["there is no entry 987654."],
    );
    assert_eq!(written().await?, before);
    assert_eq!(at_the_places().await?, [("foot".to_owned(), there)]);

    // It is a program's menu that was wrong, and not the site.
    main().items(vec![item(); 200]).create().await?;
    drop(app);

    Ok(())
}

#[laravel::test(app = without_places)]
async fn a_site_that_shows_no_menus_has_none_made() -> laravel::Result<()> {
    for made in [NewMenu::called("Main"), NewMenu::called("Main").shown_at("top")] {
        says(
            made.items(somewhere()).create().await,
            &["Nothing on this site shows menus. Name a place for one where the application starts"],
        );
    }
    assert_eq!(written().await?[..3], [0, 0, 0]);

    Ok(())
}

/// As each start of an application does it, or each deployment.
async fn at_each_start() -> laravel::Result<Option<i64>> {
    NewMenu::called("Main")
        .shown_at("top")
        .shown_at("foot")
        .items(somewhere())
        .create_once()
        .await
}

#[laravel::test(app = with_places)]
async fn what_somebody_has_done_since_stays_at_each_start(app: Application) -> laravel::Result<()> {
    account_as("Ada", "administrator").await?;
    let ada = enter(&app, "Ada").await;
    // Somebody was faster at one of the two places.
    let theirs = send(
        &app,
        &ada,
        json!({ "name": "Theirs", "items": [], "places": { "foot": { "ticked": true } } }),
    );
    let theirs = id_in(&theirs.await);
    let made = at_each_start()
        .await?
        .expect("the place at the top has never had a menu");
    let nothing_is_made = async |now: &[(&str, i64)]| -> laravel::Result<()> {
        let before = written().await?;
        for _ in 0..2 {
            assert_eq!(at_each_start().await?, None);
        }
        assert_eq!(written().await?, before);
        let places = at_the_places().await?;
        let places: Vec<(&str, i64)> = places.iter().map(|(place, menu)| (&**place, *menu)).collect();
        assert_eq!(places, now);

        Ok(())
    };
    nothing_is_made(&[("foot", theirs), ("top", made)]).await?;

    // Another name for it.
    let renamed = json!({ "id": made, "version": 1, "name": "Ours", "items": [] });
    id_in(&send(&app, &ada, renamed).await);
    nothing_is_made(&[("foot", theirs), ("top", made)]).await?;

    // Another menu at its place.
    let choose = |menu: i64, was: i64| {
        app.post("/admin/nav-menus/locations")
            .with_cookies_from(&ada)
            .form([("place[top]", menu.to_string()), ("was[top]", was.to_string())])
    };
    choose(theirs, made).await.assert_redirect();
    nothing_is_made(&[("foot", theirs), ("top", theirs)]).await?;

    // None at all.
    choose(0, theirs).await.assert_redirect();
    nothing_is_made(&[("foot", theirs)]).await?;

    // And the menus deleted.
    for menu in [made, theirs] {
        let deleted = app
            .post(format!("/admin/nav-menus/{menu}/delete"))
            .with_cookies_from(&ada)
            .await;
        deleted.assert_redirect();
    }
    nothing_is_made(&[]).await?;

    Ok(())
}

/// A version that brings another place has its menu there, and one for no place is known by its name alone.
#[laravel::test(app = with_places)]
async fn one_that_is_made_once_is_known_by_its_name_and_by_its_places() -> laravel::Result<()> {
    shown_at("top", None).await?;
    let made = at_each_start()
        .await?
        .expect("the one at the foot has never had a menu");
    assert_eq!(at_the_places().await?, [("foot".to_owned(), made)]);
    let before = written().await?;
    let by_name = NewMenu::called("MAIN").items(somewhere()).create_once().await?;
    assert_eq!(by_name, None);
    assert_eq!(written().await?, before);

    let nowhere = || NewMenu::called("Nowhere").items(somewhere()).create_once();
    assert!(nowhere().await?.is_some());
    assert_eq!(nowhere().await?, None);
    assert_eq!(at_the_places().await?, [("foot".to_owned(), made)]);

    Ok(())
}

/// Where a new place finds the menu there already, nothing says later that it had one.
#[laravel::test(app = with_places)]
async fn a_place_that_a_menu_did_not_get_is_still_one_that_never_had_any() -> laravel::Result<()> {
    NewMenu::called("Main").items(somewhere()).create().await?;
    assert_eq!(at_each_start().await?, None);

    let other = NewMenu::called("Other")
        .shown_at("top")
        .items(somewhere())
        .create_once()
        .await?;
    assert_eq!(
        at_the_places().await?,
        [("top".to_owned(), other.expect("it is the first there"))]
    );

    Ok(())
}

#[laravel::test(app = with_places)]
async fn inside_a_change_of_the_programs_it_is_kept_or_undone_with_it() -> laravel::Result<()> {
    let before = written().await?;
    let main = || NewMenu::called("Main").shown_at("top").items(somewhere());
    let undone: laravel::Result<()> = db::transaction(async |_| {
        main().create().await?;

        Err(laravel::Error::msg("something else is wrong"))
    })
    .await;
    says(undone, &["something else is wrong"]);
    assert_eq!(written().await?, before);

    // What is wrong with a menu undoes all of that one, its row of a place too. The change may go on without it.
    let (first, second) = db::transaction(async |_| {
        let first = main().create().await?;
        says(
            main().shown_at("foot").create().await,
            &["`top` shows the menu “Main”", "Another menu has this name."],
        );
        assert_eq!(main().create_once().await?, None);
        let second = NewMenu::called("Foot")
            .shown_at("foot")
            .items(somewhere())
            .create_once()
            .await?;

        Ok((first, second))
    })
    .await?;
    assert_eq!(
        at_the_places().await?,
        [
            ("foot".to_owned(), second.expect("the first there")),
            ("top".to_owned(), first)
        ]
    );

    Ok(())
}

/// What a program reads inside its change isn't what visitors are shown: it may be undone. The number that the pages are kept
/// under is the next change's then.
#[laravel::test(app = themed)]
async fn what_is_read_inside_a_change_is_not_kept_for_visitors() -> laravel::Result<()> {
    let titles = async || -> laravel::Result<Vec<String>> {
        Ok(menu("aside").await?.into_iter().map(|item| item.title).collect())
    };
    assert!(titles().await?.is_empty());
    let undone: laravel::Result<()> = db::transaction(async |_| {
        NewMenu::called("Main")
            .shown_at("aside")
            .items(somewhere())
            .create()
            .await?;
        assert_eq!(titles().await?, ["Somewhere"]);

        Err(laravel::Error::msg("something else is wrong"))
    })
    .await;
    assert!(undone.is_err());

    redraw_pages().await?;
    assert!(titles().await?.is_empty(), "{:?} on {}", titles().await?, driver());

    Ok(())
}

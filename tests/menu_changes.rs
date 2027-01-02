//! What is changed on the screen Appearance → Menus: a menu is saved and deleted, a place is given another, and what is deleted
//! for good leaves the menus it is in.

use laravel::db::{self, col};
use laravel::foundation::ApplicationBuilder;
use laravel::model::update;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, RegistersContent, Status, menu};
use serde_json::{Value, json};

mod common;

use common::menus::{
    at_the_places, entry, front, id_in, kept, link, opened, send, shown_at, stored, term, unknown, word,
};
use common::site::{Statements, changes, drawn_by, html, probe, said};
use common::types::{doc, nested_docs, under};
use common::{
    LeadsIntoItsForm, account_as, add_category, bulk, enter, moment, notice, people, plant, role_with,
    term as found_term,
};

const THEN: &str = "2026-12-01T10:00:00Z";

/// A site that draws its pages itself and shows a menu at two places.
fn site() -> ApplicationBuilder {
    common::with(otwdesign_content::service_provider().content_type(nested_docs()))
        .with_env("CONTENT_POST_ADDRESS", "/blog/{slug}")
        .with_env("CONTENT_PAGE_ADDRESS", "/{path}")
        .with_env("CONTENT_CATEGORY_ADDRESS", "/news/{slug}")
        .with_env("CONTENT_TAG_ADDRESS", "/about/{slug}")
        .with_services(|app| {
            app.content()
                .menu_place("top", "At the top")
                .menu_place("foot", "At the foot");
        })
}

fn create() -> Application {
    site().create()
}

/// The titles of what the site shows at `place`, those below an item in brackets behind it.
async fn shown(place: &str) -> laravel::Result<String> {
    fn titles(items: &[otwdesign_content::MenuItem]) -> String {
        let each: Vec<String> = items
            .iter()
            .map(|item| match titles(&item.children) {
                below if below.is_empty() => item.title.clone(),
                below => format!("{}({below})", item.title),
            })
            .collect();

        each.join(" ")
    }

    Ok(titles(&menu(place).await?))
}

#[laravel::test(app = create)]
async fn somebody_puts_a_menu_together_and_the_site_shows_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    let team = under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
    let news = add_category(&app, &session, "News", None).await?;
    let before = opened(&app, &session, "/admin/nav-menus").await;
    assert_eq!((&before["menu"], &before["items"]), (&Value::Null, &json!([])));

    let saved = send(
        &app,
        &session,
        json!({
            "name": " Main\tmenu ",
            "items": [
                { "leads_to": "entry", "id": about.id },
                { "leads_to": "entry", "id": team.id, "words": "The people", "level": 1 },
                { "leads_to": "term", "id": news, "words": "" },
                { "leads_to": "link", "address": "HTTPS://Example.org/a b", "words": "Elsewhere", "new_tab": true },
                { "leads_to": "link", "words": "More" },
                { "leads_to": "front", "level": 1 },
            ],
            "places": { "top": { "ticked": true }, "foot": { "ticked": false }, "side": { "ticked": true } },
        }),
    )
    .await;

    let id = id_in(&saved);
    assert_eq!(
        notice(&app, &saved, &format!("/admin/nav-menus?menu={id}")).await,
        json!({ "kind": "success", "message": "“Main menu” has been created." })
    );
    assert_eq!(
        kept(id).await?,
        [
            format!("0 entry {}", about.id),
            format!("1 entry {} \"The people\"", team.id),
            format!("0 term {news}"),
            "0 link https://Example.org/a%20b \"Elsewhere\" in a new tab".to_owned(),
            "0 link \"More\"".to_owned(),
            "1 front".to_owned(),
        ]
    );
    // A place that the site doesn't have is given none.
    assert_eq!(at_the_places().await?, [("top".to_owned(), id)]);
    assert_eq!(shown("top").await?, "About(The people) News Elsewhere More(Home)");
    assert_eq!(shown("foot").await?, "");

    // Saved once more, with another name, fewer items and another place.
    let screen = opened(&app, &session, &format!("/admin/nav-menus?menu={id}")).await;
    assert_eq!(screen["menu"], json!({ "id": id, "version": 1 }));
    let saved = send(
        &app,
        &session,
        json!({
            "id": id, "version": 1, "name": "Main",
            "items": [{ "leads_to": "term", "id": news }, { "leads_to": "entry", "id": about.id, "level": 1 }],
            "places": { "top": { "shown": id, "ticked": false }, "foot": { "ticked": true } },
        }),
    )
    .await;
    assert_eq!(id_in(&saved), id);
    assert_eq!(
        notice(&app, &saved, "/admin/nav-menus").await["message"],
        "“Main” has been updated."
    );
    assert_eq!(
        kept(id).await?,
        [format!("0 term {news}"), format!("1 entry {}", about.id)]
    );
    assert_eq!(at_the_places().await?, [("foot".to_owned(), id)]);
    assert_eq!(
        (shown("top").await?, shown("foot").await?),
        (String::new(), "News(About)".to_owned())
    );
    let screen = opened(&app, &session, "/admin/nav-menus").await;
    assert_eq!(screen["menu"], json!({ "id": id, "version": 2 }));

    // And emptied.
    let saved = send(&app, &session, json!({ "id": id, "version": 2, "name": "Main" })).await;
    assert_eq!(id_in(&saved), id);
    assert_eq!(kept(id).await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test(app = create)]
async fn whoever_saves_second_is_told_and_loses_nothing(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let id = stored("Main", &["top"], &[front()]).await?;
    let menu = |version: i64, words: &str| {
        json!({
            "id": id, "version": version, "name": "Main",
            "items": [{ "leads_to": "front", "words": words }],
            "places": { "top": { "shown": id, "ticked": true } },
        })
    };
    assert_eq!(id_in(&send(&app, &session, menu(1, "First")).await), id);

    let second = send(&app, &session, menu(1, "Second")).await;
    assert_eq!(second.status(), 409);
    assert_eq!(
        second.json(),
        json!({ "message": "Somebody else saved this menu after you opened it, so yours isn't saved yet.", "version": 2 })
    );
    assert_eq!(kept(id).await?, ["0 front \"First\""]);
    // Theirs in place of it, which only who was told can want.
    assert_eq!(id_in(&send(&app, &session, menu(2, "Second")).await), id);
    assert_eq!(kept(id).await?, ["0 front \"Second\""]);

    // The same where the menu was deleted.
    let deleted = app
        .post(format!("/admin/nav-menus/{id}/delete"))
        .with_cookies_from(&session)
        .await;
    deleted.assert_redirect_to("/admin/nav-menus");
    assert_eq!(
        notice(&app, &deleted, "/admin/nav-menus").await,
        json!({ "kind": "success", "message": "“Main” has been deleted." })
    );
    assert_eq!(at_the_places().await?, []);
    assert_eq!(db::table("content_menu_items").count().await?, 0);
    let late = send(&app, &session, menu(3, "Third")).await;
    assert_eq!(late.status(), 409);
    assert_eq!(
        late.json(),
        json!({ "message": "Somebody else deleted this menu after you opened it, so yours isn't saved yet.", "gone": true })
    );
    assert_eq!(db::table("content_menus").count().await?, 0);
    let again = app
        .post(format!("/admin/nav-menus/{id}/delete"))
        .with_cookies_from(&session)
        .await;
    assert_eq!(
        notice(&app, &again, "/admin/nav-menus").await,
        json!({ "kind": "error", "message": "That menu isn't there any more." })
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_place_is_taken_from_nobody_who_was_not_seen_there(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let main = stored("Main", &["top"], &[front()]).await?;
    let other = stored("Other", &[], &[front()]).await?;
    let menu = |shown: Value, ticked: bool| {
        json!({
            "id": other, "version": 1, "name": "Other", "items": [{ "leads_to": "front" }],
            "places": { "top": { "shown": shown, "ticked": ticked } },
        })
    };

    // The page said that the place is free, and somebody has given it to the main menu since.
    let refused = send(&app, &session, menu(Value::Null, true)).await;
    assert_eq!(refused.status(), 409);
    assert_eq!(
        refused.json(),
        json!({
            "message": "“At the top” shows “Main” now, which somebody else chose after you opened this page. So yours isn't saved yet.",
            "places": { "top": main },
        })
    );
    assert_eq!(at_the_places().await?, [("top".to_owned(), main)]);
    assert_eq!(
        db::table("content_menus")
            .filter(col("id").eq(other))
            .value::<i64>("version")
            .await?,
        Some(1)
    );

    // Whoever has seen it there takes it.
    assert_eq!(id_in(&send(&app, &session, menu(json!(main), true)).await), other);
    assert_eq!(at_the_places().await?, [("top".to_owned(), other)]);

    // What somebody else has done already is no reason to ask: it is as it is wanted.
    shown_at("top", None).await?;
    let none = json!({
        "id": other, "version": 2, "name": "Other", "items": [],
        "places": { "top": { "shown": other, "ticked": false } },
    });
    assert_eq!(id_in(&send(&app, &session, none).await), other);
    assert_eq!(at_the_places().await?, []);

    Ok(())
}

#[laravel::test(app = create)]
async fn no_two_menus_have_one_name(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let main = id_in(&send(&app, &session, json!({ "name": "Main" })).await);
    let other = id_in(&send(&app, &session, json!({ "name": "Ömer" })).await);

    for menu in [
        json!({ "name": "MAIN" }),
        json!({ "name": "main " }),
        json!({ "name": "öMER" }),
        json!({ "id": other, "version": 1, "name": "Main" }),
    ] {
        let refused = send(&app, &session, menu.clone()).await;
        assert_eq!(refused.status(), 422, "{menu}");
        assert_eq!(
            refused.json()["errors"],
            json!({ "name": ["Another menu has this name. Give this one another."] }),
            "{menu}"
        );
    }
    // Its own it keeps, in other capitals too.
    assert_eq!(
        id_in(&send(&app, &session, json!({ "id": main, "version": 1, "name": "MAIN" })).await),
        main
    );
    assert_eq!(db::table("content_menus").count().await?, 2);

    Ok(())
}

#[laravel::test(app = create)]
async fn what_cannot_be_kept_is_said_beside_its_field_and_nothing_is_saved(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    for (menu, wrong) in [
        (json!({}), json!({ "name": ["Give this menu a name."] })),
        (
            json!({ "name": "Main", "items": [
                { "leads_to": "link", "words": "Out", "address": "javascript:alert(1)" },
                { "leads_to": "link", "words": "Out", "address": "java\tscript:alert(1)" },
                { "leads_to": "link", "words": "", "address": "/about" },
            ] }),
            json!({
                "items.0.address": ["An address begins with https://, http://, mailto: or tel:, and one on this site with /, # or ?."],
                "items.1.address": ["There is a line break or a character that nobody sees in this address. Type it again in one line."],
                "items.2.words": ["Type what this item is called."],
            }),
        ),
        (
            json!({ "name": "Main", "items": vec![json!({ "leads_to": "front" }); 201] }),
            json!({ "items": ["A menu has 200 items at most. Take 1 out and save it again."] }),
        ),
    ] {
        let refused = send(&app, &session, menu.clone()).await;
        assert_eq!(refused.status(), 422, "{menu}");
        assert_eq!(refused.json()["errors"], wrong, "{menu}");
    }
    assert_eq!(db::table("content_menus").count().await?, 0);

    Ok(())
}

/// Who may put menus together and do nothing else sees no more of the site's content than a visitor.
#[laravel::test(app = create)]
async fn nobody_puts_into_a_menu_what_they_are_not_shown(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    role_with("gardener", &["access_admin", "edit_theme_options"]).await?;
    account_as("Gus", "gardener").await?;
    let session = enter(&app, "Gus").await;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    let draft = plant(Kind::Page, &people.author, "Secret", Status::Draft, moment(THEN)).await?;
    let hidden = plant(Kind::Post, &people.author, "Hidden", Status::Pending, moment(THEN)).await?;
    let id = stored("Main", &["top"], &[entry(hidden.id), entry(about.id).below(1)]).await?;

    let saved = send(
        &app,
        &session,
        json!({
            "id": id, "version": 1, "name": "Main",
            "items": [
                { "leads_to": "entry", "id": draft.id },
                { "leads_to": "entry", "id": hidden.id, "level": 1 },
                { "leads_to": "entry", "id": about.id, "level": 2 },
                { "leads_to": "entry", "id": 987_654 },
                { "leads_to": "term", "id": 987_654 },
                { "leads_to": "list", "of": "docs" },
                { "leads_to": "elsewhere" },
            ],
        }),
    )
    .await;

    // What was there before stays, whoever saves the menu. The draft is as if it weren't there.
    assert_eq!(id_in(&saved), id);
    assert_eq!(
        notice(&app, &saved, "/admin/nav-menus").await["message"],
        "“Main” has been updated. 5 items were left out: what they led to isn't there any more."
    );
    assert_eq!(
        kept(id).await?,
        [format!("0 entry {}", hidden.id), format!("1 entry {}", about.id)]
    );

    // An administrator is shown it, and adds it.
    let session = enter(&app, "Ada").await;
    let saved = send(
        &app,
        &session,
        json!({ "id": id, "version": 2, "name": "Main", "items": [{ "leads_to": "entry", "id": draft.id }] }),
    )
    .await;
    assert_eq!(id_in(&saved), id);
    assert_eq!(kept(id).await?, [format!("0 entry {}", draft.id)]);
    assert_eq!(shown("top").await?, "");

    Ok(())
}

/// They are refused at the door: nothing of the menus is asked for or held.
#[laravel::test(app = create)]
async fn whoever_lost_the_right_while_they_worked_changes_nothing(app: Application) -> laravel::Result<()> {
    people().await?;
    let id = stored("Main", &["top"], &[front()]).await?;
    let statements = Statements::listen();
    for name in ["Eve", "Art", "Sue"] {
        let session = enter(&app, name).await;
        for answered in [
            send(&app, &session, json!({ "id": id, "version": 1, "name": "Mine" })).await,
            app.post(format!("/admin/nav-menus/{id}/delete"))
                .with_cookies_from(&session)
                .await,
            app.post("/admin/nav-menus/locations")
                .with_cookies_from(&session)
                .form([("place[top]", "0"), ("was[top]", &id.to_string())])
                .await,
        ] {
            answered.assert_forbidden();
        }
    }
    let asked = statements.take();
    assert!(!asked.iter().any(|sql| sql.contains("content_")), "{asked:#?}");
    let signed_out = app
        .post("/admin/nav-menus")
        .header("accept", "application/json")
        .json(json!({ "id": id, "version": 1, "name": "Mine" }))
        .await;
    assert_eq!(signed_out.status(), 401);
    assert_eq!(kept(id).await?, ["0 front"]);
    assert_eq!(at_the_places().await?, [("top".to_owned(), id)]);

    Ok(())
}

#[laravel::test(app = create)]
async fn each_place_is_given_its_menu_on_one_page(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let main = stored("Main", &["top"], &[front()]).await?;
    let other = stored("Other", &[], &[word("Nothing")]).await?;
    let choose = async |chosen: &[(&str, i64)], was: &[(&str, i64)]| {
        let fields = |name: &str, menus: &[(&str, i64)]| -> Vec<(String, String)> {
            menus
                .iter()
                .map(|(place, menu)| (format!("{name}[{place}]"), menu.to_string()))
                .collect()
        };
        let form = [fields("place", chosen), fields("was", was)].concat();
        let answered = app
            .post("/admin/nav-menus/locations")
            .with_cookies_from(&session)
            .form(form)
            .await;
        answered.assert_redirect_to("/admin/nav-menus/locations");

        notice(&app, &answered, "/admin/nav-menus/locations").await
    };

    assert_eq!(
        choose(&[("top", other), ("foot", main)], &[("top", main), ("foot", 0)]).await,
        json!({ "kind": "success", "message": "Menu locations updated." })
    );
    assert_eq!(
        at_the_places().await?,
        [("foot".to_owned(), main), ("top".to_owned(), other)]
    );

    // The page is old: somebody has chosen since.
    assert_eq!(
        choose(&[("top", 0), ("foot", 0)], &[("top", main), ("foot", main)]).await,
        json!({
            "kind": "error",
            "message": "“At the top” shows “Other” now, which somebody else chose after you opened this page. \
                        Nothing was changed: choose again.",
        })
    );
    assert_eq!(
        at_the_places().await?,
        [("foot".to_owned(), main), ("top".to_owned(), other)]
    );

    // A menu that was deleted meanwhile, and a place that there isn't.
    assert_eq!(
        choose(&[("top", 987_654)], &[("top", other)]).await["message"],
        "A menu that you chose isn't there any more. Nothing was changed: choose again."
    );
    assert_eq!(
        choose(&[("side", main)], &[]).await["message"],
        "Menu locations updated."
    );
    assert_eq!(
        choose(&[("top", 0)], &[("top", other)]).await["message"],
        "Menu locations updated."
    );
    assert_eq!(at_the_places().await?, [("foot".to_owned(), main)]);

    Ok(())
}

/// What is deleted for good takes its items along, in the same change, and what stood below one of them takes its place.
#[laravel::test(app = create)]
async fn what_is_deleted_for_good_leaves_the_menus_it_is_in(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    let team = under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
    let post = plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let news = add_category(&app, &session, "News", None).await?;
    let local = add_category(&app, &session, "Local", Some(news)).await?;
    let main = stored(
        "Main",
        &["top"],
        &[
            entry(about.id),
            entry(team.id).below(1),
            entry(about.id).below(2),
            word("Below").below(3),
            term(news).below(1),
            term(local).below(2),
            // The same number, and another thing.
            term(987_654),
            unknown("elsewhere"),
        ],
    )
    .await?;
    let other = stored(
        "Other",
        &[],
        &[link("Out", "https://example.org"), entry(post.id).below(1)],
    )
    .await?;

    // In the Trash it is hidden, and comes back.
    bulk(&app, &session, "pages", "trash", &[about.id]).await;
    assert_eq!(kept(main).await?.len(), 8);
    bulk(&app, &session, "pages", "delete", &[about.id]).await;
    assert_eq!(common::stored(about.id).await?.map(|page| page.id), None);
    assert_eq!(
        kept(main).await?,
        [
            format!("0 entry {}", team.id),
            "1 link \"Below\"".to_owned(),
            format!("0 term {news}"),
            format!("1 term {local}"),
            "0 term 987654".to_owned(),
            "0 elsewhere".to_owned(),
        ]
    );
    // Whoever is at the menu meanwhile goes on.
    assert_eq!(
        opened(&app, &session, &format!("/admin/nav-menus?menu={main}")).await["menu"]["version"],
        1
    );

    bulk(&app, &session, "categories", "delete", &[news]).await;
    assert_eq!(
        kept(main).await?[2..],
        [
            format!("0 term {local}"),
            "0 term 987654".to_owned(),
            "0 elsewhere".to_owned()
        ]
    );

    // An application's own code deletes it through the model.
    let Some(hello) = Entry::find(post.id).await? else {
        panic!("the post is there");
    };
    hello.delete().await?;
    assert_eq!(kept(other).await?, ["0 link https://example.org \"Out\""]);

    Ok(())
}

/// A program that makes a page a doc deletes nothing, though the lists of both types change.
#[laravel::test(app = create)]
async fn an_entry_that_is_given_another_type_stays_in_its_menus(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let mut about = under(Kind::Page, &people.author, "About", None).await?;
    let id = stored("Main", &["top"], &[entry(about.id)]).await?;
    update!(about { kind: doc() }).await?;
    assert_eq!(kept(id).await?, [format!("0 entry {}", about.id)]);
    assert_eq!(shown("top").await?, "About");
    drop(app);

    Ok(())
}

fn themed() -> Application {
    drawn_by(probe()).create()
}

/// Each change of a menu is one that the site has seen, so a page that was kept is drawn again.
#[laravel::test(app = themed)]
async fn the_pages_of_a_theme_show_each_change_at_once(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    let top = async |app: &Application| said(&html(app, "/about").await, "whole top").join("");

    assert_eq!(top(&app).await, "[About > /about current active]");
    let seen = changes().await?;
    let saved = send(
        &app,
        &session,
        json!({
            "name": "Main", "items": [{ "leads_to": "posts" }, { "leads_to": "entry", "id": about.id, "words": "Us", "level": 1 }],
            "places": { "top": { "ticked": true } },
        }),
    )
    .await;
    let id = id_in(&saved);
    assert_eq!(changes().await?, seen + 1);
    assert_eq!(top(&app).await, "[Latest posts > / active[Us > /about current active]]");

    let answered = app
        .post("/admin/nav-menus/locations")
        .with_cookies_from(&session)
        .form([("place[top]", "0"), ("was[top]", &id.to_string())])
        .await;
    answered.assert_redirect();
    assert_eq!(top(&app).await, "[About > /about current active]");
    shown_at("top", Some(id)).await?;
    otwdesign_content::redraw_pages().await?;
    assert_eq!(top(&app).await, "[Latest posts > / active[Us > /about current active]]");
    app.post(format!("/admin/nav-menus/{id}/delete"))
        .with_cookies_from(&session)
        .await
        .assert_redirect();
    assert_eq!(top(&app).await, "[About > /about current active]");

    Ok(())
}

/// A tag that whoever writes may type is in a menu by the hand of somebody who is shown it.
#[laravel::test(app = create)]
async fn a_tag_that_no_published_post_has_is_hidden_from_who_writes_nothing(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    role_with("gardener", &["access_admin", "edit_theme_options"]).await?;
    account_as("Gus", "gardener").await?;
    let session = enter(&app, "Ada").await;
    common::add(
        &app,
        &session,
        "posts",
        &[("title", "Draft"), ("status", "draft"), ("tags", "Whispered")],
    )
    .await
    .assert_added("posts");
    let tag = found_term("content_tag", "Whispered").await?;
    let menu = |name: &str| json!({ "name": name, "items": [{ "leads_to": "term", "id": tag }] });

    let by_ada = id_in(&send(&app, &session, menu("Ada's")).await);
    assert_eq!(kept(by_ada).await?, [format!("0 term {tag}")]);
    let gus = enter(&app, "Gus").await;
    let by_gus = id_in(&send(&app, &gus, menu("Gus's")).await);
    assert_eq!(kept(by_gus).await?, Vec::<String>::new());
    drop(people);

    Ok(())
}

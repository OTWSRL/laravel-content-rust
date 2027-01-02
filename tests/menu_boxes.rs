//! What somebody can add to a menu: the boxes beside it on the screen Appearance → Menus, and what each item says of what it leads
//! to. Nobody is told there of anything that the admin's lists don't show them.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::db::{self, col};
use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, RegistersContent, Status};
use serde_json::{Value, json};

mod common;

use common::menus::{entry, front, link, list, opened, posts, screen, stored, term, unknown, word};
use common::server::with_a_site;
use common::site::{drawn_by, probe};
use common::types::{doc, nested_docs, under};
use common::{
    LeadsIntoItsForm, account_as, add, add_category, bulk, enter, moment, people, plant, role_with, term as found_term,
};

const THEN: &str = "2026-12-01T10:00:00Z";
/// Later than any test runs.
const LATER: &str = "2126-12-01T10:00:00Z";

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

/// What the box that asks for `asked` shows to whoever is signed in.
async fn offered(app: &Application, session: &TestResponse, asked: &str) -> Value {
    let answered = app
        .get(format!("/admin/nav-menus/choices?{asked}"))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await;
    answered.assert_ok();

    answered.json()
}

/// The titles of what a box shows, each with what it says of it where visitors don't see it.
fn titles(offered: &Value) -> Vec<String> {
    offered["choices"]
        .as_array()
        .unwrap_or_else(|| panic!("a box: {offered}"))
        .iter()
        .map(|choice| match (&choice["title"], &choice["state"]) {
            (Value::String(title), Value::Null) => title.clone(),
            (Value::String(title), Value::String(state)) => format!("{title} ({state})"),
            _ => panic!("a choice has a title: {choice}"),
        })
        .collect()
}

/// What the screen says of each item of the menu `menu`.
async fn said_of(app: &Application, session: &TestResponse, menu: i64) -> Vec<String> {
    let state = opened(app, session, &format!("/admin/nav-menus?menu={menu}")).await;
    let text = |item: &Value, key: &str| item[key].as_str().unwrap_or("-").to_owned();

    state["items"]
        .as_array()
        .expect("its items")
        .iter()
        .map(|item| {
            format!(
                "{} {} | {} | {} | {}",
                text(item, "title"),
                text(item, "url"),
                text(item, "sort"),
                text(item, "state"),
                text(item, "why")
            )
        })
        .collect()
}

#[laravel::test(app = create)]
async fn a_box_shows_the_latest_all_of_them_by_pages_and_what_is_looked_for(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    for number in 1..=53 {
        plant(
            Kind::Post,
            &people.author,
            &format!("Post {number:02}"),
            Status::Publish,
            moment(&format!("2026-11-{:02}T10:{:02}:00Z", number % 28 + 1, number)),
        )
        .await?;
    }
    plant(Kind::Post, &people.author, "100% rye", Status::Draft, moment(THEN)).await?;
    plant(
        Kind::Post,
        &people.author,
        "Ünder_score",
        Status::Publish,
        moment(LATER),
    )
    .await?;
    let thrown = plant(Kind::Post, &people.author, "Thrown away", Status::Draft, moment(THEN)).await?;
    bulk(&app, &session, "posts", "trash", &[thrown.id]).await;

    let latest = offered(&app, &session, "of=post").await;
    assert_eq!(latest["choices"].as_array().map(Vec::len), Some(15));
    assert_eq!(
        titles(&latest)[..3],
        ["Ünder_score (Scheduled)", "100% rye (Draft)", "Post 27"]
    );
    assert_eq!((&latest["page"], &latest["pages"]), (&json!(1), &json!(1)));

    let all = offered(&app, &session, "of=post&show=all").await;
    assert_eq!(all["choices"].as_array().map(Vec::len), Some(50));
    assert_eq!((&all["page"], &all["pages"]), (&json!(1), &json!(2)));
    assert_eq!(titles(&all)[..2], ["100% rye (Draft)", "Post 01"]);
    let rest = offered(&app, &session, "of=post&show=all&page=2").await;
    assert_eq!(rest["choices"].as_array().map(Vec::len), Some(5));
    assert_eq!((&rest["page"], &rest["pages"]), (&json!(2), &json!(2)));
    // Behind the last page there is nothing.
    assert_eq!(
        titles(&offered(&app, &session, "of=post&show=all&page=3").await),
        Vec::<String>::new()
    );

    let found =
        async |typed: &str| titles(&offered(&app, &session, &format!("of=post&lookup=choices&s={typed}")).await);
    assert_eq!(found("pOsT%205").await, ["Post 50", "Post 51", "Post 52", "Post 53"]);
    assert_eq!(found("Post").await.len(), 20);
    // What is typed is text and no pattern.
    assert_eq!(found("0%25").await, ["100% rye (Draft)"]);
    assert_eq!(found("r_s").await, ["Ünder_score (Scheduled)"]);
    assert_eq!(found("P").await, Vec::<String>::new());
    assert_eq!(found("thrown").await, Vec::<String>::new());
    // No column holds this one.
    assert_eq!(found("Post%00").await, Vec::<String>::new());

    Ok(())
}

#[laravel::test(app = create)]
async fn a_choice_says_where_it_leads_and_what_it_is_under(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    let team = under(Kind::Page, &people.author, "Team", Some(about.id)).await?;
    let pages = offered(&app, &session, "of=page&show=all").await;
    assert_eq!(
        pages["choices"],
        json!([
            { "leads_to": "entry", "id": about.id, "sort": "Page", "title": "About", "url": "/about" },
            { "leads_to": "entry", "id": team.id, "sort": "Page", "title": "Team", "url": "/about/team" },
        ])
    );

    let news = add_category(&app, &session, "News", None).await?;
    let local = add_category(&app, &session, "Local", Some(news)).await?;
    for (title, filed) in [("One", local), ("Two", local), ("Three", news)] {
        add(
            &app,
            &session,
            "posts",
            &[
                ("title", title),
                ("status", "publish"),
                ("categories", &filed.to_string()),
                ("tags", "Rye, Ovens & more"),
            ],
        )
        .await
        .assert_added("posts");
    }
    let categories = offered(&app, &session, "terms=category&show=all").await;
    assert_eq!(
        categories["choices"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|choice| (choice["title"].clone(), choice["depth"].clone(), choice["url"].clone()))
            .collect::<Vec<_>>(),
        [
            (json!("News"), Value::Null, json!("/news/news")),
            (json!("Local"), json!(1), json!("/news/local")),
            (json!("Uncategorized"), Value::Null, json!("/news/uncategorized")),
        ]
    );
    // The most used first, and those that nothing is filed in not at all.
    assert_eq!(
        titles(&offered(&app, &session, "terms=category").await),
        ["Local", "News"]
    );
    assert_eq!(
        titles(&offered(&app, &session, "terms=category&lookup=choices&s=LOC").await),
        ["Local"]
    );

    let tags = offered(&app, &session, "terms=tag").await;
    assert_eq!(titles(&tags), ["Ovens & more", "Rye"]);
    assert_eq!(tags["choices"][0]["url"], "/about/ovens-more");
    assert_eq!(tags["choices"][0]["sort"], "Tag");
    assert_eq!(
        titles(&offered(&app, &session, "terms=tag&show=all").await),
        ["Ovens & more", "Rye"]
    );
    assert_eq!(
        titles(&offered(&app, &session, "terms=tag&lookup=choices&s=ry").await),
        ["Rye"]
    );

    // A type that there isn't, and nothing that is asked for at all.
    for asked in ["of=elsewhere", "terms=elsewhere", ""] {
        app.get(format!("/admin/nav-menus/choices?{asked}"))
            .header("accept", "application/json")
            .with_cookies_from(&session)
            .await
            .assert_not_found();
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_box_shows_nobody_more_than_the_lists_of_the_admin_do(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    role_with("gardener", &["access_admin", "edit_theme_options"]).await?;
    role_with("writer", &["access_admin", "edit_theme_options", "edit_posts"]).await?;
    account_as("Gus", "gardener").await?;
    let wim = account_as("Wim", "writer").await?;
    for (title, author, status) in [
        ("Out", &people.author, Status::Publish),
        ("Planned", &people.author, Status::Draft),
        ("Waiting", &people.author, Status::Pending),
        ("Wim's own", &wim, Status::Draft),
    ] {
        plant(Kind::Post, author, title, status, moment(THEN)).await?;
        plant(Kind::Page, author, title, status, moment(THEN)).await?;
    }
    plant(
        Kind::Post,
        &people.author,
        "Tomorrow's news",
        Status::Publish,
        moment(LATER),
    )
    .await?;
    let ada = enter(&app, "Ada").await;
    add(
        &app,
        &ada,
        "posts",
        &[("title", "Draft"), ("status", "draft"), ("tags", "Whispered")],
    )
    .await
    .assert_added("posts");
    add(
        &app,
        &ada,
        "posts",
        &[("title", "Said"), ("status", "publish"), ("tags", "Loud")],
    )
    .await
    .assert_added("posts");

    let gus = enter(&app, "Gus").await;
    let wim = enter(&app, "Wim").await;
    for asked in ["of=post&show=all", "of=post"] {
        let mut shown = titles(&offered(&app, &gus, asked).await);
        shown.sort();
        assert_eq!(shown, ["Out", "Said"], "{asked}");
    }
    for typed in ["Planned", "Waiting", "Tomorrow", "Wim", "Draft"] {
        let found = offered(&app, &gus, &format!("of=post&lookup=choices&s={typed}")).await;
        assert_eq!(titles(&found), Vec::<String>::new(), "{typed}");
    }
    assert_eq!(titles(&offered(&app, &gus, "of=page&show=all").await), ["Out"]);
    // Whoever writes posts is shown their own beside what is on the site. The pages' list is none of theirs.
    let mut posts = titles(&offered(&app, &wim, "of=post&show=all").await);
    posts.sort();
    assert_eq!(posts, ["Out", "Said", "Wim's own (Draft)"]);
    assert_eq!(titles(&offered(&app, &wim, "of=page&show=all").await), ["Out"]);

    // A tag of a draft is what a draft says.
    let every_one = vec!["Loud", "Whispered (Not on the site)"];
    for (who, tags) in [(&ada, every_one.clone()), (&wim, every_one), (&gus, vec!["Loud"])] {
        assert_eq!(titles(&offered(&app, who, "terms=tag&show=all").await), tags);
    }
    assert_eq!(
        titles(&offered(&app, &gus, "terms=tag&lookup=choices&s=whi").await),
        Vec::<String>::new()
    );

    Ok(())
}

/// An item whose page isn't on the site is named, with why it isn't. Whoever isn't shown that page is told that it isn't there,
/// and nothing of it: neither its title nor its address nor what becomes of it.
#[laravel::test(app = create)]
async fn an_item_says_why_visitors_do_not_see_it_and_to_whom_it_may(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    role_with("gardener", &["access_admin", "edit_theme_options"]).await?;
    account_as("Gus", "gardener").await?;
    let session = enter(&app, "Ada").await;
    let about = under(Kind::Page, &people.author, "About", None).await?;
    let draft = plant(Kind::Page, &people.author, "Secret", Status::Draft, moment(THEN)).await?;
    let below = under(Kind::Page, &people.author, "Below", Some(draft.id)).await?;
    let pending = plant(Kind::Post, &people.author, "Waiting", Status::Pending, moment(THEN)).await?;
    let later = plant(Kind::Post, &people.author, "Tomorrow", Status::Publish, moment(LATER)).await?;
    let thrown = plant(Kind::Post, &people.author, "Thrown", Status::Draft, moment(THEN)).await?;
    bulk(&app, &session, "posts", "trash", &[thrown.id]).await;
    let untitled = plant(Kind::Page, &people.author, "", Status::Publish, moment(THEN)).await?;
    let chapter = under(doc(), &people.author, "Chapter", None).await?;
    let news = add_category(&app, &session, "News", None).await?;
    add(
        &app,
        &session,
        "posts",
        &[("title", "Draft"), ("status", "draft"), ("tags", "Whispered")],
    )
    .await
    .assert_added("posts");
    let tag = found_term("content_tag", "Whispered").await?;
    let menu = stored(
        "Main",
        &["top"],
        &[
            entry(about.id),
            entry(draft.id).called("Plans"),
            entry(below.id),
            entry(pending.id),
            entry(later.id),
            entry(thrown.id),
            entry(untitled.id),
            entry(chapter.id),
            entry(987_654),
            term(news),
            term(tag),
            term(987_654),
            front(),
            posts(),
            list("docs"),
            list("elsewhere"),
            link("Out", "https://example.org/a"),
            word("More"),
            unknown("elsewhere"),
        ],
    )
    .await?;

    assert_eq!(
        said_of(&app, &session, menu).await,
        [
            "About /about | Page | - | -",
            "Secret - | Page | Draft | it is a draft",
            "Below /below | Page | - | -",
            "Waiting - | Post | Pending | it waits for a review",
            "Tomorrow - | Post | Scheduled | it is scheduled for later",
            "Thrown - | Post | Trash | it is in the Trash",
            "(no title) - | Page | Not on the site | it has no address until it is saved",
            "Chapter /docs/chapter | Doc | - | -",
            "- - | Content | Deleted | it was deleted",
            "News /news/news | Category | - | -",
            "Whispered - | Tag | Not on the site | no published post has this tag yet",
            "- - | Category or tag | Deleted | it was deleted",
            "Home / | Front page | - | -",
            "Latest posts - | Latest posts | Not on the site | the site has no page with the latest posts",
            "Docs - | List | Not on the site | the site has no page with all of these",
            "elsewhere - | List | Not on the site | the site has no page with all of these",
            "- https://example.org/a | Custom Link | - | -",
            "- - | Heading | - | -",
            "- - | Unknown | Unknown | this version of the site doesn't know what it leads to",
        ]
    );

    let gus = enter(&app, "Gus").await;
    let path = format!("/admin/nav-menus?menu={menu}");
    let seen = screen(&app, &gus, &path).await;
    for secret in ["Secret", "Waiting", "Tomorrow", "Thrown", "Whispered", "whispered"] {
        assert!(!seen.contains(secret), "{secret} in {seen}");
    }
    let state = opened(&app, &gus, &path).await;
    for (place, state_of_it, why) in [
        (1, "Not published", "it isn't published"),
        (3, "Not published", "it isn't published"),
        (4, "Not published", "it isn't published"),
        (5, "Not published", "it isn't published"),
        (10, "Not on the site", "it has no page yet"),
    ] {
        let item = &state["items"][place];
        assert_eq!(
            (&item["title"], &item["url"], &item["state"], &item["why"]),
            (&Value::Null, &Value::Null, &json!(state_of_it), &json!(why)),
            "{item}"
        );
    }
    // What somebody called an item is the menu's own.
    assert_eq!(state["items"][1]["words"], "Plans");
    assert_eq!(state["items"][0]["title"], "About");

    Ok(())
}

/// What reads every title or every name there is, is looked at in turn, as a search of the admin's lists is: one for each person at
/// a time, and the server is told how long it has for it. The latest entries of a type are found by an index.
#[laravel::test]
async fn what_no_index_answers_is_looked_at_in_turn() -> laravel::Result<()> {
    let of_menus = |app: ApplicationBuilder| {
        app.with_services(|app| {
            app.content().menu_place("top", "At the top");
        })
    };
    with_a_site("content_menus_in_turn", str::to_owned, of_menus, async |app| {
        account_as("Ada", "administrator").await?;
        let session = enter(app, "Ada").await;
        let limits = Arc::new(AtomicUsize::new(0));
        let heard = Arc::clone(&limits);
        db::listen(move |query| {
            let of_a_statement = ["statement_timeout", "max_execution_time", "max_statement_time"];
            if of_a_statement.iter().any(|limit| query.sql.contains(limit)) {
                heard.fetch_add(1, Ordering::SeqCst);
            }
        });

        for (asked, in_turn) in [
            ("of=post", false),
            ("of=post&show=all", true),
            ("of=post&lookup=choices&s=po", true),
            ("terms=category", true),
            ("terms=category&show=all", true),
            ("terms=category&lookup=choices&s=po", true),
            ("terms=tag", true),
            ("terms=tag&show=all", true),
            ("terms=tag&lookup=choices&s=po", true),
        ] {
            limits.store(0, Ordering::SeqCst);
            offered(app, &session, asked).await;
            assert_eq!(limits.load(Ordering::SeqCst) > 0, in_turn, "{asked}");
        }

        Ok(())
    })
    .await
}

#[laravel::test(app = create)]
async fn the_screen_opens_the_menu_that_is_asked_for(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let main = stored("Main", &["top", "foot"], &[front()]).await?;
    let other = stored("Other <b>one</b>", &[], &[link("</script><b>", "/?a=\"b\"")]).await?;

    let first = screen(&app, &session, "/admin/nav-menus").await;
    assert!(
        first.contains(&format!(
            "<option value=\"{main}\" selected>Main (At the top, At the foot)</option>"
        )),
        "{first}"
    );
    assert!(!first.contains("isn't shown anywhere yet"), "{first}");
    let second = screen(&app, &session, &format!("/admin/nav-menus?menu={other}")).await;
    assert!(second.contains("isn't shown anywhere yet"), "{second}");
    assert!(second.contains("(Currently set to: Main)"), "{second}");
    assert!(!second.contains("<b>") && !second.contains("</script>"), "{second}");
    let state = opened(&app, &session, &format!("/admin/nav-menus?menu={other}")).await;
    assert_eq!(state["items"][0]["words"], "</script><b>");
    assert_eq!(state["items"][0]["address"], "/?a=\"b\"");

    for (asked, menu, says) in [
        ("?menu=987654", json!(main), true),
        ("?menu=x", json!(main), true),
        ("?menu=-1", json!(main), true),
        ("?menu=0", Value::Null, false),
        ("", json!(main), false),
    ] {
        let path = format!("/admin/nav-menus{asked}");
        assert_eq!(opened(&app, &session, &path).await["menu"]["id"], menu, "{asked}");
        let html = common::menus::as_written(&screen(&app, &session, &path).await);
        assert_eq!(html.contains("That menu isn't there any more."), says, "{asked}");
    }
    // A new one that is made for a place has that one ticked.
    let html = screen(&app, &session, "/admin/nav-menus?menu=0&place=foot").await;
    let ticked: Vec<&str> = html
        .split("data-place=\"")
        .skip(1)
        .filter(|rest| rest.split('>').next().is_some_and(|tag| tag.contains(" checked")))
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(ticked, ["foot"]);

    let places = screen(&app, &session, "/admin/nav-menus/locations").await;
    assert!(places.contains("This site has 2 places for menus."), "{places}");
    assert!(places.contains("Other &lt;b&gt;one&lt;/b&gt;"), "{places}");
    assert_eq!(
        places.matches(&format!("<option value=\"{main}\" selected>")).count(),
        2,
        "{places}"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn only_who_may_change_the_look_of_the_site_gets_to_the_screen(app: Application) -> laravel::Result<()> {
    people().await?;
    let id = stored("Main", &["top"], &[front()]).await?;
    for path in [
        "/admin/nav-menus".to_owned(),
        format!("/admin/nav-menus?menu={id}"),
        "/admin/nav-menus/locations".to_owned(),
        "/admin/nav-menus/choices?of=post".to_owned(),
        "/admin/nav-menus/choices?terms=tag&show=all".to_owned(),
        // Whether there is such a type is told to nobody who may not ask either.
        "/admin/nav-menus/choices?of=elsewhere".to_owned(),
    ] {
        for name in ["Eve", "Art", "Sue"] {
            let session = enter(&app, name).await;
            app.get(path.as_str())
                .with_cookies_from(&session)
                .await
                .assert_forbidden();
        }
        app.get(path.as_str()).await.assert_redirect();
    }
    let session = enter(&app, "Eve").await;
    let dashboard = common::page(&app, &session, "/admin").await;
    assert!(!dashboard.to_string().contains("nav-menus"), "{dashboard}");

    Ok(())
}

fn without() -> Application {
    common::with(otwdesign_content::service_provider()).create()
}

/// An application that shows no menus has nothing of them: no screen, and no right to give.
#[laravel::test(app = without)]
async fn a_site_without_a_place_for_a_menu_has_no_screen_for_them(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    for path in [
        "/admin/nav-menus",
        "/admin/nav-menus/locations",
        "/admin/nav-menus/choices?of=post",
    ] {
        app.get(path).with_cookies_from(&session).await.assert_not_found();
    }
    let dashboard = common::page(&app, &session, "/admin").await;
    assert!(!dashboard.to_string().contains("nav-menus"), "{dashboard}");

    Ok(())
}

fn themed() -> Application {
    drawn_by(probe()).create()
}

/// With a theme each type that it draws has a box, and the lists of those that have one are beside the front page.
#[laravel::test(app = themed)]
async fn with_a_theme_the_boxes_offer_what_it_draws(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let state = opened(&app, &session, "/admin/nav-menus").await;
    let site: Vec<(String, String)> = state["site"]
        .as_array()
        .expect("the site's own pages")
        .iter()
        .map(|target| {
            let text = |key: &str| target[key].as_str().unwrap_or("-").to_owned();

            (text("title"), text("url"))
        })
        .collect();
    assert_eq!(site[0], ("Home".to_owned(), "/".to_owned()));
    let html = screen(&app, &session, "/admin/nav-menus").await;
    let boxes: Vec<&str> = html
        .split("data-box=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(boxes[..2], ["of=page", "of=post"]);
    assert_eq!(boxes[boxes.len() - 3..], ["terms=category", "terms=tag", "link"]);
    assert_eq!(db::table("content_menus").filter(col("id").gt(0)).count().await?, 0);

    Ok(())
}

/// Who opens the screen for the first time sees why their site has links at the top already, and which of its pages are missing there.
#[laravel::test(app = themed)]
async fn the_screen_says_what_the_first_place_of_a_theme_shows_until_it_has_a_menu(
    app: Application,
) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let (menus, places) = ("/admin/nav-menus", "/admin/nav-menus/locations");
    let said = async |path: &str| {
        let html = screen(&app, &session, path).await;

        html.matches("the first 10 top-level pages").count()
    };
    assert_eq!(
        (said(menus).await, said(places).await),
        (1, 1),
        "there is no menu at all"
    );
    let html = screen(&app, &session, places).await;
    assert!(html.contains("Until it has a menu, “Top of the page” shows"), "{html}");

    stored("At the foot", &["foot"], &[front()]).await?;
    assert_eq!((said(menus).await, said(places).await), (1, 1), "another place has one");
    stored("At the top", &["top"], &[]).await?;
    assert_eq!(
        (said(menus).await, said(places).await),
        (0, 0),
        "it has one, though nothing is in it"
    );

    Ok(())
}

/// A site that draws its pages itself has nothing at a place until there is a menu, and the screen says nothing else.
#[laravel::test(app = create)]
async fn without_a_theme_no_place_begins_with_pages(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    for path in ["/admin/nav-menus", "/admin/nav-menus/locations"] {
        let html = screen(&app, &session, path).await;
        assert!(!html.contains("top-level pages"), "{html}");
    }

    Ok(())
}

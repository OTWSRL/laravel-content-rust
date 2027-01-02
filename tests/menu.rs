//! A menu as code asks for it: on a site that draws its pages itself, and on one with a theme.

use laravel::container::Registrar;
use laravel::foundation::{ApplicationBuilder, ServiceProvider};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::view::view;
use otwdesign_content::{
    ContentServiceProvider, Kind, MenuItem, RegistersContent, Search, Status, in_theme, menu, redraw_pages,
};
use serde_json::json;

mod common;

use common::menus::{entry, front, link, list, posts, stored, term, word};
use common::site::{Statements, drawn_by, html, probe};
use common::types::{doc, docs, nested_docs, under};
use common::{Account, add, add_category, database, enter, moment, people, plant};

const THEN: &str = "2026-12-01T10:00:00Z";

/// A site that draws its pages itself, and says where each thing is but its tags.
fn site() -> ApplicationBuilder {
    common::with(otwdesign_content::service_provider().content_type(nested_docs()))
        .with_env("CONTENT_POST_ADDRESS", "/blog/{slug}")
        .with_env("CONTENT_PAGE_ADDRESS", "/{path}")
        .with_env("CONTENT_CATEGORY_ADDRESS", "/news/{slug}")
        .with_services(|app| {
            app.content()
                .menu_place("top", "At the top")
                .menu_place("foot", "At the foot");
        })
}

fn create() -> Application {
    site().create()
}

/// The items as `title > address`, with `!` for the page that is shown and `*` for what it is under, and those below each in
/// brackets.
fn said(items: &[MenuItem]) -> String {
    let each = items.iter().map(|item| {
        let mark = match (item.current, item.active) {
            (true, _) => "!",
            (false, true) => "*",
            (false, false) => "",
        };
        let tab = if item.new_tab { " in a new tab" } else { "" };
        let below = said(&item.children);

        format!("[{}{mark} > {}{tab}{below}]", item.title, item.url)
    });

    each.collect()
}

#[laravel::test(app = create)]
async fn a_site_without_a_theme_asks_for_a_menu_by_its_place(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let news = add_category(&app, &session, "News", None).await?;
    let filed = [
        ("title", "Hello"),
        ("status", "publish"),
        ("categories", &news.to_string()),
        ("tags", "Ink"),
    ];
    add(&app, &session, "posts", &filed).await.assert_redirect();
    let hello = common::titled("Hello").await?.id;
    let ink = common::term("content_tag", "Ink").await?;
    let about = under(Kind::Page, &people.author, "About", None).await?.id;
    let team = under(Kind::Page, &people.author, "Team", Some(about)).await?.id;
    let guides = under(doc(), &people.author, "Guides", None).await?.id;
    let install = under(doc(), &people.author, "Install", Some(guides)).await?.id;
    let draft = plant(Kind::Page, &people.author, "Draft", Status::Draft, moment(THEN))
        .await?
        .id;
    assert_eq!(menu("top").await?, [], "nobody has made one");
    stored(
        "Main",
        &["top"],
        &[
            front(),
            entry(about),
            entry(team).below(1).called("People"),
            word("More"),
            entry(install).below(1),
            entry(hello).below(1),
            term(news).below(1),
            link("Elsewhere", "https://example.org").in_a_new_tab(),
            entry(draft),
            // Nothing says that such a site has a page for any of these.
            term(ink),
            posts(),
            list("docs"),
        ],
    )
    .await?;

    assert_eq!(
        said(&menu("top").await?),
        "[Home > /][About > /about[People > /about/team]]\
         [More > [Install > /docs/guides/install][Hello > /blog/hello][News > /news/news]]\
         [Elsewhere > https://example.org in a new tab]"
    );
    assert_eq!(menu("foot").await?, []);
    // What leads to the page is marked, and so is what leads to one that its path begins with.
    for (address, marked) in [
        ("/about/team/ada?a=b", vec!["About*", "People*"]),
        ("/about/team", vec!["About*", "People!"]),
        ("/docs/guides/install", vec!["More*", "Install!"]),
        ("/", vec!["Home!"]),
        ("/contact", vec![]),
        ("", vec!["Home!"]),
    ] {
        let said = said(&menu("top").at(address).await?);
        let found: Vec<&str> = said
            .split('[')
            .filter_map(|item| item.split(" > ").next())
            .filter(|title| title.ends_with(['!', '*']))
            .collect();
        assert_eq!(found, marked, "{address}: {said}");
    }
    // As a page draws it, or a script is given it.
    let people = &menu("top").at("/about/team").await?[1].children[0];
    assert_eq!(
        serde_json::to_value(people)?,
        json!({
            "title": "People", "url": "/about/team", "new_tab": false, "current": true, "active": true, "children": [],
        })
    );

    Ok(())
}

/// A site that says nothing of where its entries are has links typed by hand, and no more.
#[laravel::test]
async fn what_the_site_has_not_said_an_address_of_is_not_there() -> laravel::Result<()> {
    for (setting, address, expected) in [
        ("CONTENT_PAGE_ADDRESS", None, "[Home > /]"),
        // A page is found by its slug alone, wherever it stands.
        ("CONTENT_PAGE_ADDRESS", Some("/p/{slug}"), "[Home > /][Team > /p/team]"),
        (
            "CONTENT_PAGE_ADDRESS",
            Some("https://www.example.org/{path}"),
            "[Home > /][Team > https://www.example.org/about/team]",
        ),
    ] {
        let app = common::bare().with_services(|app| {
            app.content().menu_place("top", "At the top");
        });
        let app = match address {
            Some(address) => app.with_env(setting, address),
            None => app,
        };
        let app = app.create();
        app.scope(async || {
            let people = people().await?;
            let about = under(Kind::Page, &people.author, "About", None).await?.id;
            let team = under(Kind::Page, &people.author, "Team", Some(about)).await?.id;
            stored("Main", &["top"], &[front(), entry(team)]).await?;
            assert_eq!(said(&menu("top").await?), expected, "{address:?}");

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_place_that_nobody_named_is_a_mistake_of_whoever_asks(app: Application) -> laravel::Result<()> {
    let _ = app;
    let wrong = menu("si'de\n").await.expect_err("no such place");

    assert_eq!(
        wrong.to_string(),
        "`si\\'de\\n` is no place for a menu on this site. Name it where the application starts: \
         `app.content().menu_place(\"top\", \"At the top\")`, or in the `theme.json` of its theme."
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_menu_is_one_statement_and_a_second_one_for_entries_under_others(app: Application) -> laravel::Result<()> {
    let _ = app;
    let people = people().await?;
    let about = under(Kind::Page, &people.author, "About", None).await?.id;
    let team = under(Kind::Page, &people.author, "Team", Some(about)).await?.id;
    stored("Main", &["top"], &[front(), entry(about), link("Typed", "/typed")]).await?;
    stored("Small", &["foot"], &[entry(team), entry(about)]).await?;
    let statements = Statements::listen();
    for (place, expected) in [("top", 1), ("foot", 2)] {
        menu(place).at("/about").await?;
        let asked = statements.take();
        assert_eq!(asked.len(), expected, "{place}: {asked:#?}");
    }

    Ok(())
}

/// A page of the application's own in the frame of its theme: no entry and no list, and what it is under is in its address.
async fn basket(request: Request) -> laravel::Result<Response> {
    in_theme(request, "Basket", view("theme::index.html", ())).await
}

/// `GET /of-the-menu`: a menu for a script.
async fn of_the_menu(request: Request) -> laravel::Result<String> {
    let at = request.header("x-at").unwrap_or("/").to_owned();

    Ok(said(&menu("top").at(at).await?))
}

#[laravel::test]
async fn beside_a_theme_it_is_what_the_pages_have() -> laravel::Result<()> {
    let app = drawn_by(probe())
        .with_services(|app| {
            // One that the theme has too, and is called as the theme calls it, and one of the application's own.
            app.content()
                .menu_place("top", "Ours")
                .menu_place("side", "At the side");
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/shop/basket", basket);
                route.get("/of-the-menu", of_the_menu);
            });
        })
        .create();
    app.scope(async || {
        let people = people().await?;
        let about = under(Kind::Page, &people.author, "About", None).await?.id;
        stored("Main", &["top"], &[entry(about), link("Shop", "/shop"), posts()]).await?;
        stored("Side", &["side"], &[front(), entry(about)]).await?;
        redraw_pages().await?;

        assert_eq!(
            said(&menu("top").at("/about").await?),
            "[About! > /about][Shop > /shop][Latest posts > /]"
        );
        assert_eq!(said(&menu("side").await?), "[Home > /][About > /about]");
        assert_eq!(said(&menu("foot").await?), "", "a place of the theme without a menu");
        assert!(menu("bottom").await.is_err());

        let page = html(&app, "/shop/basket").await;
        assert!(
            page.contains("whole top: [About > /about][Shop > /shop active][Latest posts > /]"),
            "{page}"
        );

        // Whoever asks again on the same site hears only that nothing has changed.
        let statements = Statements::listen();
        let asked = app.get("/of-the-menu").header("x-at", "/shop").await.text();
        assert_eq!(asked, "[About > /about][Shop! > /shop][Latest posts > /]");
        let asked = statements.take();
        assert_eq!(asked.len(), 1, "{asked:#?}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// A package that names a place for a menu, before this package's provider has run or after.
struct Package(&'static str, &'static str);

impl ServiceProvider for Package {
    fn register(&self, app: &mut Registrar) {
        app.content().menu_place(self.0, self.1);
    }
}

/// An application whose providers are the package, the admin's and this one's, or this one's and the package.
fn beside(package: Package, comes_first: bool) -> ApplicationBuilder {
    let (connection, url) = database();

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", &connection)
        .with_env("DATABASE_URL", &url)
        .with_migrations(common::migrations())
        .refresh_database()
        .with_providers(move |providers| {
            let content: ContentServiceProvider<Account> = otwdesign_content::service_provider();
            if comes_first {
                providers.add(package);
                providers.add(otwdesign_admin::service_provider::<Account>());
                providers.add(content);
            } else {
                providers.add(otwdesign_admin::service_provider::<Account>());
                providers.add(content);
                providers.add(package);
            }
        })
}

#[laravel::test]
async fn a_package_names_a_place_in_any_order_and_what_is_wrong_with_it_stops_the_start() -> laravel::Result<()> {
    for comes_first in [true, false] {
        let app = beside(Package("shop", "In the shop"), comes_first).create();
        app.boot().await?;
        app.scope(async || {
            stored("Main", &["shop"], &[front()]).await?;
            assert_eq!(said(&menu("shop").await?), "[Home > /]");

            Ok::<_, laravel::Error>(())
        })
        .await?;
        let failed = beside(Package("Shop", "In the shop"), comes_first)
            .create()
            .boot()
            .await;
        let failed = failed.expect_err("no name").to_string();
        assert!(
            failed.ends_with(
                "the place for a menu `In the shop` has the name `Shop`, and a name is a small letter, then small letters, \
                 digits and `_`, 40 characters at most"
            ),
            "{failed}"
        );
    }
    let twice = site().with_services(|app| {
        app.content().menu_place("top", "In the bar");
    });
    let failed = twice.create().boot().await.expect_err("one name twice").to_string();
    assert!(
        failed.ends_with("two places for a menu have the name `top`: `At the top` and `In the bar`"),
        "{failed}"
    );

    Ok(())
}

/// A search has a page where a theme draws one. A site without a theme looks for its content in its own way, so the address of that
/// page is in nobody's way there.
#[laravel::test]
async fn a_search_stands_in_the_way_of_no_menu_on_a_site_without_a_theme() -> laravel::Result<()> {
    let of = |theme: bool| {
        let content = otwdesign_content::service_provider()
            .content_type(nested_docs())
            .search(Search::new().at("/docs"));
        let content = if theme { content.theme(probe()) } else { content };

        common::with(content).with_services(|app| {
            app.content().menu_place("aside", "At the side");
        })
    };
    let app = of(false).create();
    app.boot().await?;
    app.scope(async || {
        let people = people().await?;
        let guides = under(doc(), &people.author, "Guides", None).await?.id;
        stored("Main", &["aside"], &[front(), entry(guides), link("All", "/docs")]).await?;
        assert_eq!(
            said(&menu("aside").at("/docs/guides").await?),
            "[Home > /][Guides! > /docs/guides][All* > /docs]"
        );

        Ok::<_, laravel::Error>(())
    })
    .await?;

    // With a theme both have a page there.
    let failed = of(true)
        .create()
        .boot()
        .await
        .expect_err("one address twice")
        .to_string();
    assert!(
        failed.ends_with("the search is at `/docs`, which is the address of something else on the site"),
        "{failed}"
    );

    Ok(())
}

/// Where the categories are is a setting that nothing but a menu and a theme makes use of.
#[laravel::test]
async fn an_address_that_is_none_stops_a_site_that_shows_menus_and_no_other() -> laravel::Result<()> {
    let wrong = |app: ApplicationBuilder| app.with_env("CONTENT_CATEGORY_ADDRESS", "news/{slug}").create();
    let failed = wrong(site()).boot().await.expect_err("no address").to_string();
    assert!(
        failed.contains("CONTENT_CATEGORY_ADDRESS is `news/{slug}`, which is no address"),
        "{failed}"
    );
    wrong(common::with(otwdesign_content::service_provider().content_type(docs())))
        .boot()
        .await?;

    Ok(())
}

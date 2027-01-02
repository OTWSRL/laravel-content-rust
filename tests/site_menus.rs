//! The menus that somebody has made, as the pages of a theme have them.

use std::collections::BTreeMap;

use laravel::db::{self, col, values};
use laravel::foundation::ApplicationBuilder;
use laravel::model::update;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use otwdesign_content::{Kind, Status, redraw_pages};

mod common;

use common::menus::{Item, entry, front, link, list, posts, shown_at, stored, term, word};
use common::site::{Statements, html, line, probe, shown};
use common::types::{doc, nested_docs, set, under};
use common::{People, add, add_category, enter, moment, people, plant, titled};

const THEN: &str = "2026-12-01T10:00:00Z";

/// A site with posts, pages and documents, which stand under each other.
fn site() -> ApplicationBuilder {
    shown(
        otwdesign_content::service_provider()
            .theme(probe())
            .content_type(nested_docs()),
    )
}

fn create() -> Application {
    site().create()
}

/// The menu at `place` as the page at `path` has it: each item as `[title > address and those below it]`.
async fn whole(app: &Application, path: &str, place: &str) -> String {
    whole_in(&html(app, path).await, place)
}

fn whole_in(page: &str, place: &str) -> String {
    let begins = format!("whole {place}:");
    let line = page.lines().find_map(|line| line.strip_prefix(begins.as_str()));

    line.expect("the theme prints every menu").trim().to_owned()
}

/// The menu at the top of the front page, once something was changed past the screens.
async fn now_at_the_top(app: &Application) -> laravel::Result<String> {
    redraw_pages().await?;

    Ok(whole(app, "/", "top").await)
}

/// A public entry of `kind` that stands under none.
async fn public(kind: Kind, people: &People, title: &str) -> laravel::Result<i64> {
    Ok(under(kind, &people.author, title, None).await?.id)
}

#[laravel::test(app = create)]
async fn a_menu_has_what_was_put_into_it_in_its_order(app: Application) -> laravel::Result<()> {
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
    let hello = titled("Hello").await?.id;
    let ink = common::term("content_tag", "Ink").await?;
    let about = public(Kind::Page, &people, "About").await?;
    let team = under(Kind::Page, &people.author, "Team", Some(about)).await?.id;
    let guides = public(doc(), &people, "Guides").await?;
    let install = under(doc(), &people.author, "Install", Some(guides)).await?.id;
    stored(
        "Main",
        &["top"],
        &[
            front(),
            entry(about).called("Who we are"),
            entry(team).below(1),
            link("Elsewhere", "https://example.org/a?b=c&d").below(2).in_a_new_tab(),
            term(news).below(1),
            word("More"),
            entry(install).below(1),
            entry(hello).below(1),
            term(ink).below(1),
            list("docs"),
            posts().called("Read"),
            // The same one twice is two items.
            entry(team),
        ],
    )
    .await?;
    stored("Small", &["foot"], &[link("Write to us", "mailto:me@example.test")]).await?;
    redraw_pages().await?;
    let page = html(&app, "/docs/guides").await;

    assert_eq!(
        whole_in(&page, "top"),
        "[Home > /]\
         [Who we are > /about\
         [Team > /about/team[Elsewhere > https://example.org/a?b=c&amp;d in a new tab]]\
         [News > /category/news]]\
         [More > [Install > /docs/guides/install][Hello > /blog/hello][Ink > /tag/ink]]\
         [Docs > /docs active]\
         [Read > /]\
         [Team > /about/team]"
    );
    assert_eq!(whole_in(&page, "foot"), "[Write to us > mailto:me@example.test]");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_place_without_a_menu_is_as_it_was_and_a_menu_without_an_item_is_empty(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    public(Kind::Page, &people, "About").await?;
    let draft = plant(Kind::Page, &people.author, "Draft", Status::Draft, moment(THEN))
        .await?
        .id;
    assert_eq!(
        now_at_the_top(&app).await?,
        "[About > /about]",
        "the pages that stand under no other"
    );

    let menu = stored("Main", &["foot"], &[front()]).await?;
    assert_eq!(
        now_at_the_top(&app).await?,
        "[About > /about]",
        "it is for another place"
    );
    assert_eq!(whole(&app, "/", "foot").await, "[Home > / current active]");

    // Somebody has made one for it, so the pages don't come back where nothing in it is on the site.
    shown_at("top", Some(menu)).await?;
    db::table("content_menu_items").delete().await?;
    assert_eq!(now_at_the_top(&app).await?, "");
    db::table("content_menu_items")
        .insert(values! { menu_id: menu, position: 0, level: 0, leads_to: "entry", target_id: draft })
        .await?;
    assert_eq!(now_at_the_top(&app).await?, "");

    // The place of a menu that is gone keeps its row, and is as one that never had any.
    db::table("content_menus").delete().await?;
    let places: Vec<Option<i64>> = db::table("content_menu_places").pluck("menu_id").await?;
    assert_eq!(places, [None, None]);
    assert_eq!(now_at_the_top(&app).await?, "[About > /about]");
    assert_eq!(whole(&app, "/", "foot").await, "");

    Ok(())
}

/// A site has eleven pages and no menu yet. Nobody reads a bar with all of them, and no theme can do anything about it.
#[laravel::test(app = create)]
async fn until_there_is_a_menu_the_first_place_has_the_first_ten_pages(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let mut ids = BTreeMap::new();
    for (title, order) in [
        ("Eleventh", 2),
        ("\u{c9}clair", 1),
        ("zoo", 1),
        ("Cherry", 1),
        ("banana", 1),
        ("Apple", 1),
        ("ab", 1),
        ("a-b", 1),
        ("9", 1),
        ("10", 1),
        ("Zebra", 0),
    ] {
        let id = public(Kind::Page, &people, title).await?;
        set(id, values! { menu_order: order }).await?;
        ids.insert(title, id);
    }
    // None of these is among them: what nobody is shown, and what stands under another page, shown or not.
    let later = moment("2999-01-01T00:00:00Z");
    let draft = plant(Kind::Page, &people.author, "0 draft", Status::Draft, moment(THEN)).await?;
    plant(Kind::Page, &people.author, "0 thrown away", Status::Trash, moment(THEN)).await?;
    plant(Kind::Page, &people.author, "0 planned", Status::Publish, later).await?;
    under(Kind::Page, &people.author, "0 below a draft", Some(draft.id)).await?;
    under(Kind::Page, &people.author, "0 below", Some(ids["Zebra"])).await?;
    public(Kind::Post, &people, "0 post").await?;
    let first = async |path: &str| {
        let shown = whole(&app, path, "top").await;

        shown
            .split(['[', ']'])
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let titles = async || -> laravel::Result<Vec<String>> {
        redraw_pages().await?;
        let titles = first("/")
            .await
            .into_iter()
            .map(|item| item.split(" > ").next().unwrap_or_default().to_owned());

        Ok(titles.collect())
    };
    let ten = [
        "Zebra",
        "10",
        "9",
        "a-b",
        "ab",
        "Apple",
        "banana",
        "Cherry",
        "zoo",
        "\u{c9}clair",
    ];
    let statements = Statements::listen();
    assert_eq!(titles().await?, ten);
    // The database is asked for ten, and not for all there are.
    let asked: Vec<String> = statements
        .take()
        .into_iter()
        .filter(|asked| asked.contains("`parent_id` is null") || asked.contains("\"parent_id\" is null"))
        .collect();
    assert!(asked.len() == 1 && asked[0].contains("limit 10"), "{asked:#?}");

    // A menu that was given no place is shown nowhere, and one that is at another place leaves this one alone.
    for places in [&[][..], &["foot"]] {
        stored(&format!("At {places:?}"), places, &[link("Out", "/out")]).await?;
        assert_eq!(titles().await?, ten, "{places:?}");
    }

    // Where somebody is, is marked among them as in a menu.
    for (path, mark) in [
        ("/10", "10 > /10 current active"),
        ("/zebra/0-below", "Zebra > /zebra active"),
    ] {
        let marked: Vec<String> = first(path)
            .await
            .into_iter()
            .filter(|item| item.ends_with("active"))
            .collect();
        assert_eq!(marked, [mark], "{path}");
    }

    set(ids["10"], values! { status: "draft" }).await?;
    let titles = titles().await?;
    assert_eq!(
        (titles.len(), titles.last().map(String::as_str)),
        (10, Some("Eleventh"))
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn an_item_goes_along_with_what_it_leads_to(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let guides = public(doc(), &people, "Guides").await?;
    let parts = public(doc(), &people, "Parts").await?;
    let mut install = under(doc(), &people.author, "Install", Some(guides)).await?;
    let mut about = under(Kind::Page, &people.author, "About", None).await?;
    stored("Main", &["top"], &[entry(install.id), entry(about.id).called("We")]).await?;
    assert_eq!(
        now_at_the_top(&app).await?,
        "[Install > /docs/guides/install][We > /about]"
    );

    update!(install {
        title: "Set up",
        slug: "set-up"
    })
    .await?;
    update!(about {
        title: "About us",
        slug: "about-us"
    })
    .await?;
    assert_eq!(
        whole(&app, "/", "top").await,
        "[Set up > /docs/guides/set-up][We > /about-us]"
    );

    update!(install { parent_id: parts }).await?;
    assert_eq!(
        whole(&app, "/", "top").await,
        "[Set up > /docs/parts/set-up][We > /about-us]"
    );

    // A title that nobody has typed has words that stand for it.
    update!(install {
        title: "",
        parent_id: None
    })
    .await?;
    assert_eq!(
        whole(&app, "/", "top").await,
        "[(no title) > /docs/set-up][We > /about-us]"
    );

    // The page that is at the front is there and nowhere else, and the one with the posts is where it was.
    let chosen = |front: Option<i64>, posts: Option<i64>| async move {
        db::table("content_settings").delete().await?;
        db::table("content_settings")
            .insert(values! { id: 1, front_page_id: front, posts_page_id: posts, discourages_search_engines: false })
            .await
    };
    chosen(Some(about.id), None).await?;
    assert_eq!(
        now_at_the_top(&app).await?,
        "[(no title) > /docs/set-up][We > / current active]"
    );

    Ok(())
}

/// What is not on the site, each with how it gets there.
#[laravel::test(app = create)]
async fn what_visitors_cannot_see_is_not_there_and_what_stands_below_it_takes_its_place(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    let parent = public(doc(), &people, "Parent").await?;
    let child = under(doc(), &people.author, "Child", Some(parent)).await?.id;
    let below = public(Kind::Page, &people, "Below").await?;
    let last = public(Kind::Page, &people, "Last").await?;
    stored(
        "Main",
        &["top"],
        &[
            entry(child),
            entry(below).below(1),
            link("Further", "/further").below(2),
            entry(last),
        ],
    )
    .await?;
    let whole_menu = "[Child > /docs/parent/child[Below > /below[Further > /further]]][Last > /last]";
    let without_child = "[Below > /below[Further > /further]][Last > /last]";
    let without_last = "[Child > /docs/parent/child[Below > /below[Further > /further]]]";
    assert_eq!(now_at_the_top(&app).await?, whole_menu);

    let later = laravel::now().timestamp().checked_add(2.hours())?;
    let hidden_by_itself = [
        (values! { status: "draft" }, values! { status: "publish" }),
        (values! { status: "pending" }, values! { status: "publish" }),
        (
            values! { status: "trash", trashed_status: "publish" },
            values! { status: "publish", trashed_status: None::<String> },
        ),
        (values! { published_at: later }, values! { published_at: moment(THEN) }),
        // A row that this version doesn't know.
        (values! { status: "hidden" }, values! { status: "publish" }),
    ];
    // Of one that stands under another and of one that stands under none: the first is looked up with those above it.
    let of_both = [(child, without_child), (last, without_last)]
        .into_iter()
        .flat_map(|(id, without_it)| {
            let each = hidden_by_itself.iter();

            each.map(move |(hidden, back)| (id, hidden.clone(), back.clone(), without_it))
        });
    let of_the_child = [
        // An entry is found under those above it, so it isn't there while one of them isn't.
        (
            parent,
            values! { status: "draft" },
            values! { status: "publish" },
            without_child,
        ),
        // A type that this application doesn't have.
        (
            child,
            values! { type: "event" },
            values! { type: "docs" },
            without_child,
        ),
    ];
    for (id, hidden, back, without_it) in of_both.chain(of_the_child) {
        let said = format!("{hidden:?}");
        set(id, hidden).await?;
        assert_eq!(now_at_the_top(&app).await?, without_it, "{said}");
        set(id, back).await?;
        assert_eq!(now_at_the_top(&app).await?, whole_menu, "after {said}");
    }
    db::table("content_entries")
        .filter(col("id").eq(child))
        .delete()
        .await?;
    assert_eq!(now_at_the_top(&app).await?, without_child, "gone by a query");

    Ok(())
}

#[laravel::test(app = create)]
async fn an_entry_that_was_planned_is_in_the_menu_from_its_moment_on(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    let sale = plant(
        Kind::Page,
        &people.author,
        "Sale",
        Status::Publish,
        moment("2026-12-20T09:05:00Z"),
    )
    .await?;
    stored("Main", &["top"], &[front(), entry(sale.id)]).await?;
    redraw_pages().await?;
    for (now, expected) in [
        ("2026-12-20T09:01:00Z", "[Home > / current active]"),
        ("2026-12-20T09:04:59Z", "[Home > / current active]"),
        ("2026-12-20T09:05:00Z", "[Home > / current active][Sale > /sale]"),
    ] {
        app.travel_to(moment(now));
        // Nothing tells of the change but the time.
        assert_eq!(whole(&app, "/", "top").await, expected, "{now}");
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_category_is_there_from_the_start_and_a_tag_once_a_published_post_has_it(
    app: Application,
) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let news = add_category(&app, &session, "News", None).await?;
    let fields = |status| {
        [
            ("title", "Hello"),
            ("slug", "hello"),
            ("status", status),
            ("tags", "Ink"),
        ]
    };
    add(&app, &session, "posts", &fields("draft")).await.assert_redirect();
    let hello = titled("Hello").await?.id;
    let ink = common::term("content_tag", "Ink").await?;
    stored("Main", &["top"], &[term(news), term(ink)]).await?;
    assert_eq!(now_at_the_top(&app).await?, "[News > /category/news]");

    common::save(&app, &session, "posts", hello, &fields("publish"))
        .await
        .assert_redirect();
    assert_eq!(whole(&app, "/", "top").await, "[News > /category/news][Ink > /tag/ink]");

    // A tag that nobody has made a category or a tag of this site, as another package may have its own.
    db::table("tags")
        .filter(col("id").eq(news))
        .update(values! { type: "colour" })
        .await?;
    assert_eq!(now_at_the_top(&app).await?, "[Ink > /tag/ink]");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_latest_posts_are_where_the_site_has_them(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let welcome = public(Kind::Page, &people, "Welcome").await?;
    let news = public(Kind::Page, &people, "News").await?;
    stored(
        "Main",
        &["top"],
        &[
            front(),
            posts(),
            entry(news),
            list("docs"),
            list("events"),
            list("post"),
        ],
    )
    .await?;
    assert_eq!(
        now_at_the_top(&app).await?,
        "[Home > / current active][Latest posts > / current active][News > /news][Docs > /docs]"
    );
    let chosen = async |posts: Option<i64>| -> laravel::Result<()> {
        db::table("content_settings").delete().await?;
        db::table("content_settings")
            .insert(values! { id: 1, front_page_id: welcome, posts_page_id: posts, discourages_search_engines: false })
            .await?;

        Ok(())
    };
    chosen(Some(news)).await?;
    assert_eq!(
        now_at_the_top(&app).await?,
        "[Home > / current active][News > /news][News > /news][Docs > /docs]"
    );
    // The latest posts aren't anywhere then.
    chosen(None).await?;
    assert_eq!(
        now_at_the_top(&app).await?,
        "[Home > / current active][News > /news][Docs > /docs]"
    );

    Ok(())
}

/// What the site itself calls a link is in the site's language.
#[laravel::test]
async fn the_front_page_and_the_latest_posts_are_called_as_the_language_has_it() -> laravel::Result<()> {
    let app = site().with_env("APP_LOCALE", "de").create();

    app.scope(async || {
        stored("Main", &["top"], &[front(), posts(), front().called("Home")]).await?;

        assert_eq!(
            now_at_the_top(&app).await?,
            "[Startseite > / current active][Neueste Beiträge > / current active][Home > / current active]"
        );

        Ok(())
    })
    .await
}

#[laravel::test(app = create)]
async fn an_address_that_something_else_stored_is_looked_at_before_a_page_has_it(
    app: Application,
) -> laravel::Result<()> {
    people().await?;
    let of = |address: &str| link("Typed", address);
    let mut items: Vec<Item> = [
        "javascript:alert(1)",
        " JaVaScRiPt:alert(1)",
        "java\nscript:alert(1)",
        "\u{1}javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:msgbox(1)",
        "//elsewhere.example",
        "/\\elsewhere.example",
    ]
    .map(of)
    .into();
    items.push(link("Kept <b>", "/a\"b").below(1));
    items.push(link("  ", "/without-a-word"));
    stored("Main", &["top"], &items).await?;

    assert_eq!(
        now_at_the_top(&app).await?,
        "[Kept &lt;b&gt; > /a%22b][&#x2f;without-a-word > /without-a-word]".replace("&#x2f;", "/")
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_word_that_leads_nowhere_is_there_while_something_below_it_is(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let about = public(Kind::Page, &people, "About").await?;
    let draft = plant(Kind::Page, &people.author, "Draft", Status::Draft, moment(THEN))
        .await?
        .id;
    stored(
        "Main",
        &["top"],
        &[
            word("Empty"),
            word("All of it a draft"),
            entry(draft).below(1),
            word("Words above words"),
            word("Further").below(1),
            word("And further").below(2),
            word("Company").in_a_new_tab(),
            word("Nothing").below(1),
            entry(draft).below(1),
            entry(about).below(2),
        ],
    )
    .await?;

    assert_eq!(now_at_the_top(&app).await?, "[Company > [About > /about]]");

    Ok(())
}

/// A menu that a newer version has written, or that something else has: nothing in it ends a page.
#[laravel::test(app = create)]
async fn a_row_that_this_version_does_not_know_is_not_on_the_site(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let about = public(Kind::Page, &people, "About").await?;
    stored(
        "Main",
        &["top"],
        &[
            Item::unknown("author").called("Ada").below(3),
            entry(about).below(7),
            Item::unknown("entry"),
            Item::unknown("list"),
            entry(987_654).called("Gone"),
            front().below(-2),
        ],
    )
    .await?;

    assert_eq!(now_at_the_top(&app).await?, "[About > /about][Home > / current active]");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_page_that_is_shown_is_marked_and_what_it_is_under(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let news = add_category(&app, &session, "News", None).await?;
    let local = add_category(&app, &session, "Local", Some(news)).await?;
    for number in 1..=11 {
        let values = [
            ("title", format!("Post {number}")),
            ("status", "publish".to_owned()),
            ("categories", local.to_string()),
        ];
        let values: Vec<(&str, &str)> = values.iter().map(|(key, value)| (*key, value.as_str())).collect();
        add(&app, &session, "posts", &values).await.assert_redirect();
    }
    let about = public(Kind::Page, &people, "About").await?;
    let team = under(Kind::Page, &people.author, "Team", Some(about)).await?.id;
    let blog = public(Kind::Page, &people, "Blog").await?;
    let welcome = public(Kind::Page, &people, "Welcome").await?;
    let guides = public(doc(), &people, "Guides").await?;
    under(doc(), &people.author, "Install", Some(guides)).await?;
    db::table("content_settings").delete().await?;
    db::table("content_settings")
        .insert(values! { id: 1, front_page_id: welcome, posts_page_id: blog, discourages_search_engines: false })
        .await?;
    stored(
        "Main",
        &["top"],
        &[
            front(),
            entry(about),
            posts(),
            term(news),
            list("docs"),
            entry(guides).below(1),
            word("People"),
            entry(team).below(1),
            link("Second", "/blog?page=2"),
            link("A place", "/about#team"),
            link("Whole", "https://www.example.com/about"),
        ],
    )
    .await?;
    redraw_pages().await?;
    for (path, marked) in [
        ("/", "Home!"),
        ("/about", "About! Whole!"),
        // Where it stands on the site, and where it stands in the menu.
        ("/about/team", "About* People* Team! Whole*"),
        ("/blog", "Blog!"),
        ("/blog?page=2", "Blog! Second!"),
        ("/blog/post-1", "Blog*"),
        ("/category/news", "Blog* News!"),
        ("/category/local", "Blog* News*"),
        ("/category/local?page=2", "Blog* News*"),
        ("/docs", "Docs!"),
        ("/docs/guides", "Docs* Guides!"),
        ("/docs/guides/install", "Docs* Guides*"),
    ] {
        let whole = whole(&app, path, "top").await;
        let found: Vec<String> = whole
            .split('[')
            .filter_map(|item| {
                let (title, rest) = item.split_once(" > ")?;
                let mark = if rest.contains(" current active") {
                    "!"
                } else if rest.contains(" active") {
                    "*"
                } else {
                    return None;
                };

                Some(format!("{title}{mark}"))
            })
            .collect();
        assert_eq!(found.join(" "), marked, "{path}: {whole}");
    }
    let nothing = app.get("/nowhere").await.text();
    assert!(!whole_in(&nothing, "top").contains("active"), "{nothing}");

    Ok(())
}

/// How many statements a page runs that is drawn as the first one after a change, and how many of them are about menus.
async fn asked(app: &Application, statements: &Statements, path: &str) -> laravel::Result<(usize, usize)> {
    redraw_pages().await?;
    statements.take();
    html(app, path).await;
    let asked = statements.take();
    let about_menus = asked
        .iter()
        .filter(|statement| statement.contains("content_menu_items"))
        .count();

    Ok((asked.len(), about_menus))
}

#[laravel::test(app = create)]
async fn menus_take_one_statement_for_all_pages_and_one_more_for_entries_under_others(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    let about = public(Kind::Page, &people, "About").await?;
    let flat = public(doc(), &people, "Guides").await?;
    let nested = under(doc(), &people.author, "Install", Some(flat)).await?.id;
    let statements = Statements::listen();
    // Without a menu there are the first pages that stand under no other.
    let (front_page, about_menus) = asked(&app, &statements, "/").await?;
    assert_eq!(about_menus, 0);
    let (without, about_menus) = asked(&app, &statements, "/about").await?;
    assert_eq!(about_menus, 0);

    stored("Main", &["top"], &[entry(about), entry(flat), list("docs")]).await?;
    stored("Small", &["foot"], &[front(), entry(about)]).await?;
    // The one for the pages is gone, and the one for the menus is there.
    assert_eq!(asked(&app, &statements, "/").await?, (front_page, 1));
    assert_eq!(asked(&app, &statements, "/about").await?, (without, 1));

    // The next page of the same moment has them already, and one that is kept asks whether anything has changed.
    html(&app, "/docs/guides").await;
    let of_the_page = statements.take();
    assert!(
        !of_the_page.iter().any(|statement| statement.contains("content_menu")),
        "{of_the_page:#?}"
    );
    html(&app, "/docs/guides").await;
    assert_eq!(statements.take().len(), 1);

    db::table("content_menus").delete().await?;
    stored("Main", &["top"], &[entry(about), entry(flat), entry(nested)]).await?;
    assert_eq!(asked(&app, &statements, "/about").await?, (without + 1, 1));

    // As many as a menu can have, in both places, and five levels deep.
    db::table("content_menus").delete().await?;
    let mut many = Vec::new();
    for number in 0..100 {
        let page = under(Kind::Page, &people.author, &format!("Page {number}"), Some(about))
            .await?
            .id;
        many.push(entry(page).below(number % 5));
        many.push(link("Typed", "/typed").below(number % 5));
    }
    stored("Main", &["top"], &many).await?;
    stored("Small", &["foot"], &many).await?;
    assert_eq!(asked(&app, &statements, "/about").await?, (without + 1, 1));
    let page = html(&app, "/about").await;
    assert_eq!(whole_in(&page, "top").matches(" > ").count(), 200);
    assert_eq!(whole_in(&page, "top"), whole_in(&page, "foot"));

    Ok(())
}

/// Each row of what was chosen for the site says whether there is a menu, also where there is no such row.
#[laravel::test(app = create)]
async fn a_menu_is_there_whether_or_not_anything_was_chosen_for_the_site(app: Application) -> laravel::Result<()> {
    people().await?;
    let settings = || db::table("content_settings");
    stored("Main", &["top"], &[front()]).await?;
    for with_a_row in [false, true] {
        settings().delete().await?;
        if with_a_row {
            settings()
                .insert(values! { id: 1, site_title: "A name", discourages_search_engines: false })
                .await?;
        }
        redraw_pages().await?;
        let page = html(&app, "/").await;
        assert_eq!(whole_in(&page, "top"), "[Home > / current active]", "{with_a_row}");
        assert_eq!(line(&page, "site").starts_with("A name | "), with_a_row, "{page}");
    }

    Ok(())
}

/// What another theme calls a place the same way has the same menu there, and one whose place this theme lacks is kept.
#[laravel::test(app = create)]
async fn a_place_that_this_theme_does_not_have_keeps_its_menu(app: Application) -> laravel::Result<()> {
    people().await?;
    let menu = stored("Main", &["sidebar", "top"], &[front()]).await?;
    assert_eq!(now_at_the_top(&app).await?, "[Home > / current active]");
    shown_at("top", None).await?;
    assert_eq!(now_at_the_top(&app).await?, "");
    let kept: Vec<i64> = db::table("content_menu_places")
        .filter(col("place").eq("sidebar"))
        .pluck("menu_id")
        .await?;
    assert_eq!(kept, [menu]);

    Ok(())
}

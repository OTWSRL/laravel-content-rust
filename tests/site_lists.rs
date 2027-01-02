//! What a template brings to a page from the rest of the site, with a theme that has one template and no more.

use std::fs;
use std::path::Path;

use laravel::model::update;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status, Theme, redraw_pages, theme};
use spatie_tags::HasTags;

mod common;

use common::site::{SEA, Statements, drawn_by, html, shown, with_files};
use common::types::{doc, nested_docs, under};
use common::{add, add_category, enter, moment, people, plant, term};

const THEN: &str = "2026-12-01T10:00:00Z";

/// A theme with `index.html` alone, which takes its macros from another file.
fn lists() -> Theme {
    theme!("tests/themes/lists")
}

fn create() -> Application {
    with_files(shown(
        otwdesign_content::service_provider()
            .theme(lists())
            .content_type(nested_docs()),
    ))
    .create()
}

/// What a page of [`lists`] says behind `name:`, which may be nothing.
#[track_caller]
fn line<'a>(page: &'a str, name: &str) -> &'a str {
    let begins = format!("{name}:");
    let said: Vec<&str> = page
        .lines()
        .filter_map(|line| line.strip_prefix(begins.as_str()))
        .collect();
    assert_eq!(said.len(), 1, "one line says `{name}`: {page}");

    said[0].trim()
}

#[test]
fn a_theme_of_one_template_has_nothing_wrong_in_it() {
    lists().check().unwrap();
}

#[laravel::test(app = create)]
async fn one_template_draws_every_page(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let day = moment(THEN);
    plant(Kind::Post, &people.author, "Hello", Status::Publish, day).await?;
    plant(Kind::Page, &people.author, "About", Status::Publish, day).await?;
    under(doc(), &people.author, "Guides", None).await?;
    add_category(&app, &session, "News", None).await?;

    for (path, kind, title) in [
        ("/", "home", "Latest posts"),
        ("/blog/hello", "entry", "Hello"),
        ("/about", "entry", "About"),
        ("/docs", "archive", "Docs"),
        ("/docs/guides", "entry", "Guides"),
        ("/category/news", "category", "News"),
    ] {
        let page = html(&app, path).await;
        assert!(page.contains(&format!("<h1>{title}</h1>")), "{path}: {page}");
        // What a macro of another file prints knows the page and the site as the page itself does.
        let said = line(&page, "macro");
        let style = said.strip_prefix(&format!("Laravel | {kind} | Older posts | "));
        assert!(
            style.is_some_and(|style| style.starts_with("/") && style.contains("lists.css")),
            "{path}: {said}"
        );
    }
    let nothing = app.get("/nowhere").await;
    nothing.assert_not_found();
    assert!(nothing.text().contains("<h1>Page not found</h1>"), "{}", nothing.text());

    Ok(())
}

#[laravel::test(app = create)]
async fn a_template_brings_the_latest_of_each_type_and_of_each_term(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let news = add_category(&app, &session, "News", None).await?;
    let of_the_town = add_category(&app, &session, "Of the town", Some(news)).await?;
    add(&app, &session, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term("content_tag", "Rust").await?;
    for (day, title, terms) in [
        (1, "First", vec![news]),
        (2, "Second", vec![of_the_town, rust]),
        (3, "Third", vec![]),
    ] {
        let at = moment(&format!("2026-12-0{day}T10:00:00Z"));
        let entry = plant(Kind::Post, &people.author, title, Status::Publish, at).await?;
        entry.taggable().attach(&terms).await?;
    }
    for title in ["Guides", "Reference"] {
        under(doc(), &people.author, title, None).await?;
    }

    let page = html(&app, "/").await;
    let called = |titles: &[&str], at: &str| -> String {
        let one = |title: &&str| format!("[{title} > {at}/{} | {title} | ]", title.to_lowercase());

        titles.iter().map(one).collect()
    };
    assert_eq!(line(&page, "latest"), called(&["Third", "Second"], "/blog"));
    assert_eq!(
        line(&page, "news"),
        called(&["Second", "First"], "/blog"),
        "with those below it"
    );
    assert_eq!(line(&page, "rust"), called(&["Second"], "/blog"));
    assert_eq!(line(&page, "docs"), called(&["Guides", "Reference"], "/docs"));
    assert_eq!(
        line(&page, "categories"),
        "[News > /category/news[Of the town > /category/of-the-town]]"
    );
    assert_eq!(line(&page, "tags"), "[Rust > /tag/rust]");

    Ok(())
}

#[laravel::test(app = create)]
async fn what_stands_right_below_an_entry_is_there_with_its_picture_and_its_excerpt(
    app: Application,
) -> laravel::Result<()> {
    let people = people().await?;
    let services = under(Kind::Page, &people.author, "Services", None).await?;
    under(Kind::Page, &people.author, "Away from it", None).await?;
    for (title, order) in [("Repairs", 3), ("Building", 1), ("Advice", 4), ("Moving", 2)] {
        let mut page = under(Kind::Page, &people.author, title, Some(services.id)).await?;
        update!(page { menu_order: order }).await?;
    }
    let mut building = common::titled("Building").await?;
    update!(building {
        excerpt: "We build <houses>.",
        featured_media: Some(SEA)
    })
    .await?;
    under(Kind::Page, &people.author, "Kitchens", Some(building.id)).await?;

    let page = html(&app, "/services").await;
    let of_the_page = "[Building > /services/building | We build &lt;houses&gt;. | a picture]\
                       [Moving > /services/moving | Moving | ][Repairs > /services/repairs | Repairs | ]";
    assert_eq!(
        line(&page, "below"),
        of_the_page,
        "in the order of the tree, and no more than three"
    );
    assert_eq!(line(&page, "pages below"), of_the_page);
    assert_eq!(line(&page, "docs below"), "", "no page of the handbook is below it");
    let building = html(&app, "/services/building").await;
    assert_eq!(
        line(&building, "below"),
        "[Kitchens > /services/building/kitchens | Kitchens | ]"
    );
    assert_eq!(line(&html(&app, "/away-from-it").await, "below"), "");

    // The same template draws a post, which never has one below it.
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let post = html(&app, "/blog/hello").await;
    assert_eq!((line(&post, "below"), line(&post, "pages below")), ("", ""));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_page_is_drawn_again_when_one_below_it_changes(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let services = under(Kind::Page, &people.author, "Services", None).await?;
    let mut repairs = under(Kind::Page, &people.author, "Repairs", Some(services.id)).await?;
    let repaired = "[Repairs > /services/repairs | Repairs | ]";
    assert_eq!(line(&html(&app, "/services").await, "below"), repaired);

    // Nothing that isn't on the site is named here either.
    for (title, status, from) in [
        ("A draft", Status::Draft, THEN),
        ("Thrown away", Status::Trash, THEN),
        ("Planned", Status::Publish, "2099-01-01T00:00:00Z"),
    ] {
        let mut hidden = under(Kind::Page, &people.author, title, Some(services.id)).await?;
        update!(hidden {
            status: status,
            published_at: moment(from)
        })
        .await?;
        assert_eq!(line(&html(&app, "/services").await, "below"), repaired, "{title}");
    }

    update!(repairs { excerpt: "We mend it." }).await?;
    assert_eq!(
        line(&html(&app, "/services").await, "below"),
        "[Repairs > /services/repairs | We mend it. | ]"
    );
    update!(repairs { status: Status::Draft }).await?;
    assert_eq!(line(&html(&app, "/services").await, "below"), "");

    Ok(())
}

#[laravel::test(app = create)]
async fn many_below_an_entry_are_as_many_questions_as_one(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let services = under(Kind::Page, &people.author, "Services", None).await?;
    let drawn_anew = async || {
        redraw_pages().await?;
        let statements = Statements::listen();
        let page = html(&app, "/services").await;
        let asked = statements.take();

        Ok::<_, laravel::Error>((line(&page, "below").matches('[').count(), asked))
    };
    let mut counts = Vec::new();
    for title in ["Building", "Moving", "Repairs"] {
        let mut page = under(Kind::Page, &people.author, title, Some(services.id)).await?;
        update!(page {
            featured_media: Some(SEA)
        })
        .await?;
        counts.push(drawn_anew().await?);
    }
    let [(one, for_one), _, (three, for_three)] = &counts[..] else {
        unreachable!("three were added");
    };
    assert_eq!((*one, *three), (1, 3));
    assert_eq!(for_one.len(), for_three.len(), "{for_one:#?}\n{for_three:#?}");

    Ok(())
}

/// A template that asks for what no site can answer says what is wrong with it, and how it is written.
#[laravel::test]
async fn what_is_asked_for_wrongly_is_said_in_words() -> laravel::Result<()> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("asked-for-wrongly");
    let template = folder.join("resources/views/vendor/theme/index.html");
    fs::create_dir_all(template.parent().unwrap()).unwrap();
    fs::write(&template, "").unwrap();
    let app = drawn_by(lists())
        .with_env("APP_DEBUG", "true")
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();
    app.scope(async || {
        let people = people().await?;
        under(Kind::Page, &people.author, "About", None).await?;

        for (path, written, says) in [
            (
                "/",
                "latest(6, type=\"page\", parent=entry)",
                "what `latest(..)` is given as `parent` isn't on this page. Where a template is for other pages too, ask first: \
                 `{% if entry %}`",
            ),
            (
                "/about",
                "latest(6, parent=page)",
                "what `latest(..)` is given as `parent` isn't on this page.",
            ),
            (
                "/about",
                "latest(6, parent=entry.id)",
                "`parent` is an entry itself: `latest(6, type=\"page\", parent=entry)`",
            ),
            (
                "/about",
                "latest(6, parent=menus.top)",
                "`menus` has no `top`.",
            ),
            (
                "/about",
                "latest(6, type=\"post\", parent=entry)",
                "no `post` stands under another entry: leave out `parent`, or ask for a type whose entries do, such as \
                 `type=\"page\"`",
            ),
            (
                "/about",
                "latest(6, category=\"news\", parent=entry)",
                "only posts are in categories and have tags, and they stand under no other: leave out `category` and `tag`, or \
                 `type` and `parent`",
            ),
            (
                "/about",
                "latest(6, type=\"docs\", parent=entry)",
                "the site has no type of content `docs`. It has: `post`, `page`",
            ),
            (
                "/about",
                "latest(6, above=entry)",
                "It is written `latest(3)`, and after the number `category`, `tag`, `type` or `parent` by name",
            ),
        ] {
            fs::write(&template, format!("{{{{ {written} }}}}\n")).unwrap();
            let page = app.get(path).await;
            page.assert_status(500);
            let page = page.text();
            let headline = page.split("<title>").nth(1).unwrap().split("</title>").next().unwrap();
            let headline = headline
                .replace("&quot;", "\"")
                .replace("&#039;", "'")
                .replace("&amp;", "&");
            assert!(headline.contains(says), "{written}: {headline}");
        }

        Ok::<_, laravel::Error>(())
    })
    .await
}

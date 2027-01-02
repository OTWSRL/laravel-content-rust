//! `theme:check`, and the same check for the tests of a crate that is a theme.

mod common;

use std::fs;
use std::path::Path;

use laravel::testing::TestCommandResult;
use laravel::testing::prelude::*;
use otwdesign_content::{ContentServiceProvider, Search, Theme, service_provider, theme};

use common::site::{Statements, begun};
use common::types::{docs, nested_docs};
use common::{Account, bare, with};

fn example() -> Theme {
    theme!("site/themes/aurora")
}

/// A theme with one of each mistake in it.
fn mistaken() -> Theme {
    theme!("tests/themes/mistaken")
}

/// What is wrong with [`mistaken`], a line for each.
const MISTAKES: &str = include_str!("themes/mistaken.txt");

fn with_the_theme(theme: Theme) -> ContentServiceProvider<Account> {
    service_provider().theme(theme)
}

#[test]
fn a_new_theme_has_nothing_wrong_in_it() {
    begun().check().unwrap();
}

#[test]
fn a_theme_with_a_type_of_its_own_and_another_language_has_nothing_wrong_in_it() {
    example().check().unwrap();
}

#[test]
fn whatever_is_wrong_is_said_with_its_file_and_line() {
    let wrong = mistaken().check().unwrap_err();

    let said = wrong.to_string();
    let (in_short, each) = said.split_once("\n\n").unwrap();
    assert_eq!(format!("{each}\n"), MISTAKES, "this was said:\n{each}");
    assert!(in_short.starts_with("Mistaken: "), "{in_short}");
    let things = MISTAKES.lines().count();
    assert!(
        in_short.ends_with(&format!(" pages were drawn, and {things} things are wrong.")),
        "{in_short}"
    );
    assert_eq!(format!("{wrong:?}"), said, "`unwrap()` prints what one can read");
}

#[test]
fn a_mistake_in_theme_json_is_all_that_is_said() {
    let said = theme!("tests/themes/unreadable").check().unwrap_err().to_string();

    assert!(
        said.ends_with(
            "theme.json:3: unknown field `menu`, expected one of `name`, `description`, `menus`, `templates`, `settings`"
        ),
        "{said}"
    );
}

#[laravel::test]
async fn a_test_that_waits_for_other_things_can_check_a_theme_too() {
    begun().check().unwrap();
}

#[laravel::test]
async fn a_site_checks_its_theme_and_asks_no_database() {
    let app = with(with_the_theme(begun())).create();
    let statements = app.scope(async || Statements::listen()).await;
    statements.take();

    let checked = app.command("theme:check").await;

    checked.assert_exit_code(0);
    checked.assert_error_output_contains(" pages were drawn, and nothing is wrong with them.");
    assert_eq!(statements.take(), Vec::<String>::new());
}

#[laravel::test]
async fn a_site_hears_of_each_mistake_and_the_command_fails() {
    let app = with(with_the_theme(mistaken())).create();

    let checked = app.command("theme:check").await;

    checked.assert_exit_code(1);
    for mistake in MISTAKES.lines() {
        checked.assert_error_output_contains(mistake);
    }
}

#[laravel::test]
async fn what_is_no_mistake_is_said_and_the_command_passes() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-notes");
    fs::create_dir_all(folder.join("public")).unwrap();
    fs::write(folder.join("public/robots.txt"), "User-agent: *\nDisallow:\n").unwrap();
    let app = with(with_the_theme(example()))
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/", || async { "the site's home" });
            });
        })
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();

    let checked = app.command("theme:check").await;

    checked.assert_exit_code(0);
    for note in [
        "the theme has templates for the type of content `docs`, and this site has none of that name",
        "lang/de.json doesn't have \"(no title)\", \"Chapters\", \"More chapters\", \"On this page\", \"Page :number\"",
        "what the application answers by itself never reaches the theme: the route for `/`",
        "`public/robots.txt` stands in front of the one that the site has with a theme",
    ] {
        checked.assert_error_output_contains(note);
    }
}

#[laravel::test]
async fn a_type_that_the_site_has_is_drawn_as_it_is() {
    for docs in [docs(), nested_docs()] {
        let app = with(with_the_theme(example()).content_type(docs)).create();

        let checked = app.command("theme:check").await;

        checked.assert_exit_code(0);
        checked.assert_error_output_missing("has none of that name");
    }
}

/// A template that the site has in the place of the theme's is the one that counts, and a mistake is in the site's file.
#[laravel::test]
async fn a_template_of_the_site_is_checked_in_the_place_of_the_theme_s() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-override");
    let of_the_site = folder.join("resources/views/vendor/theme");
    fs::create_dir_all(&of_the_site).unwrap();
    fs::write(
        of_the_site.join("404.html"),
        "{% extends \"layout.html\" %}\n{% block content %}<h1>{{ here.titel }}</h1>{% endblock %}\n",
    )
    .unwrap();
    let app = with(with_the_theme(begun()))
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();

    let checked = app.command("theme:check").await;

    checked.assert_exit_code(1);
    checked.assert_error_output_contains(
        "resources/views/vendor/theme/404.html:2: `here` has no `titel`. It has: breadcrumbs, classes, kind, title, tree, url",
    );
    checked.assert_error_output_contains(" pages were drawn, and one thing is wrong.");
}

/// Most templates take in others. A mistake is said of the file that it is in.
#[laravel::test]
async fn a_mistake_in_a_part_is_said_of_the_part() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-part");
    let of_the_site = folder.join("resources/views/vendor/theme");
    fs::create_dir_all(of_the_site.join("parts")).unwrap();
    fs::write(
        of_the_site.join("parts/entry.html"),
        "<h2><a href=\"{{ entry.url }}\">{{ entry.title }}</a></h2>\n{{ image(entry.image, eager=entry.title) }}\n",
    )
    .unwrap();
    let app = with(with_the_theme(begun()))
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();

    let checked = app.command("theme:check").await;

    checked.assert_exit_code(1);
    checked.assert_error_output_contains("resources/views/vendor/theme/parts/entry.html:2: ");
    checked.assert_error_output_missing("could not render include");
    checked.assert_error_output_contains(" pages were drawn, and one thing is wrong.");
}

/// A site's theme with `files` in the place of its own, as `theme:check` sees it on a site that says `content`.
async fn checked_with(
    name: &str,
    content: ContentServiceProvider<Account>,
    files: &[(&str, &str)],
) -> TestCommandResult {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let of_the_site = folder.join("resources/views/vendor/theme");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&of_the_site).unwrap();
    for (file, text) in files {
        fs::write(of_the_site.join(file), text).unwrap();
    }
    let app = with(content)
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();

    app.command("theme:check").await
}

const RESULTS: &str = "{% extends \"layout.html\" %}\n{% block content %}<h1>{{ here.title }}</h1>\n\
     {% for entry in entries %}<a href=\"{{ entry.url }}\">{{ entry.title or entry.url }}</a> {{ entry.excerpt }}\n{% endfor %}\n\
     {% if pagination.next %}<a href=\"{{ pagination.next }}\">On</a>{% endif %}{% endblock %}\n";

/// The page of a search is drawn with what was found, with nothing, and where there are too many searches.
#[laravel::test]
async fn a_template_for_a_search_is_drawn_too() {
    let site = || with_the_theme(begun()).search(Search::new());
    let right = checked_with("check-search", site(), &[("search.html", RESULTS)]).await;
    right.assert_exit_code(0);
    right.assert_error_output_missing("search.html");

    let typed = RESULTS.replace("<h1>", "<input name=\"s\" value={{ search.text }}><h1>");
    let cut = RESULTS.replace("entry.excerpt", "entry.excerpt[:60]");
    let as_html = RESULTS.replace("{{ here.title }}", "{{ here.title }}{{ search.text|safe }}");
    let no_way_on = RESULTS.replace("pagination.next", "pagination.previous");
    for (wrong, says) in [
        (
            typed,
            "search.html:2: what somebody looks for stands in an attribute and ends it",
        ),
        (
            cut,
            "search.html: a piece of a text that a search found shows its tags: `entry.excerpt` is HTML there",
        ),
        (
            as_html,
            "search.html:2: what somebody looks for is printed as HTML, and it is a text",
        ),
        (no_way_on, "search.html: nothing leads to the next page of this list"),
    ] {
        let checked = checked_with("check-search-wrong", site(), &[("search.html", &wrong)]).await;
        checked.assert_exit_code(1);
        checked.assert_error_output_contains(says);
        checked.assert_error_output_contains(" pages were drawn, and one thing is wrong.");
    }
}

/// A site may have no search, and the same theme is for both.
#[laravel::test]
async fn a_form_for_a_search_is_only_where_there_is_one() {
    let form =
        "<form action=\"{{ search.url }}\"><input name=\"s\" aria-label=\"Search\" value=\"{{ search.text }}\"></form>";
    let frame = "{% extends \"layout.html\" %}{% block content %}<h1>{{ here.title }}</h1>";
    for (asks, code) in [(false, 1), (true, 0)] {
        let form = if asks {
            format!("{{% if search %}}{form}{{% endif %}}")
        } else {
            form.to_owned()
        };
        let page = format!("{frame}\n{form}{{% endblock %}}\n");
        let files = [("404.html", page.as_str()), ("search.html", RESULTS)];
        for content in [with_the_theme(begun()), with_the_theme(begun()).search(Search::new())] {
            let checked = checked_with("check-search-form", content, &files).await;
            checked.assert_exit_code(code);
            if !asks {
                checked.assert_error_output_contains(
                    "404.html:2: there is no `search` on this page. Where a template is for other pages too, ask first: \
                     `{% if search %}`",
                );
            }
        }
    }
}

#[laravel::test]
async fn a_site_without_a_theme_is_told_how_to_make_one() {
    let app = bare().create();

    let checked = app.command("theme:check").await;

    checked.assert_exit_code(1);
    checked.assert_error_output_contains("The site has no theme. `make:theme` makes one, and says where to name it.");
}

/// What a program has in it is what it was built with. Nobody mends that.
#[laravel::test]
async fn a_theme_that_is_read_from_the_program_is_not_checked() {
    let app = with(with_the_theme(begun())).with_env("APP_DEBUG", "false").create();

    let checked = app.command("theme:check").await;

    checked.assert_exit_code(1);
    checked.assert_error_output_contains("A theme is checked in its folder, and it isn't read there");
}

//! What is wrong in a template, and who hears of it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::view::view;
use otwdesign_content::{Kind, Status, in_theme, theme};

mod common;

use common::site::{begun, drawn_by, probe};
use common::{moment, people, plant};

/// A folder of a site whose own templates stand in the place of some of the theme's.
fn folder_with(name: &str, templates: &[(&str, &str)]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    for (path, written) in templates {
        let file = folder.join("resources/views/vendor/theme").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, written).unwrap();
    }

    folder
}

/// What the application was told of by itself, one after the other, each with its causes.
#[derive(Clone, Default)]
struct Reports(Arc<Mutex<Vec<String>>>);

impl Reports {
    fn of(&self, app: ApplicationBuilder) -> ApplicationBuilder {
        let heard = Arc::clone(&self.0);

        app.with_errors(move |errors, _| {
            errors.report_all(move |error| {
                heard
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(format!("{error:#}"));
            });
        })
    }

    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

async fn a_post() -> laravel::Result<()> {
    let people = people().await?;
    let day = moment("2026-12-01T10:00:00Z");
    plant(Kind::Post, &people.author, "Hello", Status::Publish, day).await?;

    Ok(())
}

/// An application whose theme can't be read doesn't start, and says where the mistake is and what there is in its place.
#[laravel::test]
async fn a_mistake_in_theme_json_stops_the_start() {
    let failed = drawn_by(theme!("tests/themes/unreadable"))
        .create()
        .boot()
        .await
        .expect_err("a theme with a misspelled name");
    let said = "tests/themes/unreadable/theme.json:3: unknown field `menu`, expected one of `name`, `description`, `menus`, \
                `templates`, `settings`";
    assert!(failed.to_string().ends_with(said), "{failed}");
}

/// A theme is made of files that take in others. What is wrong is said of the one it is in, and then how the page got there.
#[laravel::test]
async fn a_mistake_in_a_part_is_told_where_it_is() -> laravel::Result<()> {
    let folder = folder_with(
        "mistake-in-a-part",
        &[
            (
                "parts/all.html",
                "<main>\n{% include \"parts/deeper.html\" %}\n</main>\n",
            ),
            (
                "parts/deeper.html",
                "<h1>{{ entry.title }}</h1>\n\n<p>{{ entry.titel }}</p>\n",
            ),
        ],
    );
    let reports = Reports::default();
    let app = reports
        .of(drawn_by(probe()))
        .with_env("APP_DEBUG", "true")
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();
    app.scope(async || {
        a_post().await?;

        let page = app.get("/blog/hello").await;

        page.assert_status(500);
        let page = page.text();
        let headline = page.split("<title>").nth(1).unwrap().split("</title>").next().unwrap();
        let of_the_site = folder.join("resources/views/vendor/theme");
        let (deeper, all) = (
            of_the_site.join("parts/deeper.html"),
            of_the_site.join("parts/all.html"),
        );
        assert!(
            headline.starts_with("`entry` has no `titel`. It has: author, "),
            "{headline}"
        );
        assert!(headline.ends_with(&format!("({}:3)", deeper.display())), "{headline}");
        // The lines around it, and below them how the page got there, the nearest first.
        let (around, way) = page.split_once("Caused by").unwrap();
        assert!(around.contains("entry.titel"), "{around}");
        let steps = [
            format!("`theme::parts/deeper.html` is taken in by {}:2", all.display()),
            "`theme::parts/all.html` is taken in by ".to_owned(),
        ];
        let places: Vec<Option<usize>> = steps.iter().map(|step| way.find(step.as_str())).collect();
        assert!(
            places.iter().all(Option::is_some) && places.is_sorted(),
            "{places:?}: {way}"
        );
        assert!(way.contains("tests/themes/probe/single.html:2"), "{way}");
        assert!(!page.contains("could not render include"), "{page}");

        let heard = reports.all();
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert!(
            heard[0].starts_with("`entry` has no `titel`. It has: author, "),
            "{heard:?}"
        );
        assert!(
            heard[0].contains("parts/deeper.html:3): `theme::parts/deeper.html` is taken in by "),
            "{heard:?}"
        );

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// `GET /contact`, a page of the site's own in the theme's frame.
async fn contact(request: Request) -> laravel::Result<Response> {
    in_theme(request, "Contact", view("pages.contact", ())).await
}

/// The way there has each sort of step: a block that prints what another file has in it, a file of the site's own, and the line
/// of the program that made the view.
#[laravel::test]
async fn the_way_to_a_mistake_is_told_whatever_it_goes_through() -> laravel::Result<()> {
    let folder = folder_with(
        "ways-to-a-mistake",
        &[
            (
                "single.html",
                "{% extends \"frame.html\" %}\n{% block content %}\n{{ super() }}\n{% endblock %}\n",
            ),
            (
                "frame.html",
                "{{ head() }}\n{% block content %}\n\n{{ entry.titel }}{% endblock %}\n",
            ),
            (
                "../../pages/contact.html",
                "{% extends \"theme::frame.html\" %}\n{% block content %}{% include \"pages.row\" %}{% endblock %}\n",
            ),
            ("../../pages/row.html", "{{ here.titel }}\n"),
        ],
    );
    let app = drawn_by(probe())
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/contact", contact);
            });
        })
        .with_env("APP_DEBUG", "true")
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();
    app.scope(async || {
        a_post().await?;
        let views = folder.join("resources/views");
        for (path, place, way) in [
            (
                "/blog/hello",
                "vendor/theme/frame.html:4",
                vec![format!(
                    "`super()` prints it at {}:3",
                    views.join("vendor/theme/single.html").display()
                )],
            ),
            (
                "/contact",
                "pages/row.html:1",
                vec![
                    format!(
                        "`pages.row` is taken in by {}:2",
                        views.join("pages/contact.html").display()
                    ),
                    "the view is made at tests/site_mistakes.rs:".to_owned(),
                ],
            ),
        ] {
            let page = app.get(path).await.text();
            let headline = page.split("<title>").nth(1).unwrap().split("</title>").next().unwrap();
            let named = headline.contains("has no `titel`") && headline.ends_with(&format!("{place})"));
            assert!(named, "{path}: {headline}");
            let (_, told) = page.split_once("Caused by").unwrap();
            let steps: Vec<&str> = told
                .split("<li>")
                .skip(1)
                .map(|step| step.split("</li>").next().unwrap())
                .collect();
            assert_eq!(steps.len(), way.len(), "{steps:?}");
            for (step, expected) in steps.iter().zip(&way) {
                assert!(step.starts_with(expected.as_str()), "{step} is {expected}");
            }
        }

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// Visitors are told nothing of it. Whoever keeps the site finds the file and the line in the log.
#[laravel::test]
async fn a_visitor_is_told_nothing_of_it_and_the_log_everything() -> laravel::Result<()> {
    let folder = folder_with(
        "mistake-on-a-live-site",
        &[("parts/all.html", "{{ entry.title }}\n{{ super_secret }}\n")],
    );
    let reports = Reports::default();
    let app = reports
        .of(drawn_by(probe()))
        .with_env("APP_BASE_PATH", folder.to_str().unwrap())
        .create();
    app.scope(async || {
        a_post().await?;

        let page = app.get("/blog/hello").await;

        page.assert_status(500);
        let page = page.text();
        for hidden in ["super_secret", "all.html", "single.html", "undefined"] {
            assert!(!page.contains(hidden), "{hidden}: {page}");
        }
        let heard = reports.all();
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert!(heard[0].contains("parts/all.html:2"), "{heard:?}");
        // The theme is in the program here, and is named as it lay when the program was built.
        assert!(heard[0].contains("tests/themes/probe/single.html:2"), "{heard:?}");

        Ok::<_, laravel::Error>(())
    })
    .await
}

/// A server has the program and no folder. What the site has in the place of the theme's templates is in the program then, and so
/// is the theme behind it.
#[laravel::test]
async fn the_templates_of_the_site_come_with_the_program() -> laravel::Result<()> {
    let nothing = folder_with("no-templates", &[]);
    let in_the_folder = folder_with(
        "one-template",
        &[("parts/entry.html", "in the folder: {{ entry.title }}\n")],
    );
    for (folder, entry) in [(nothing, "this site says: "), (in_the_folder, "in the folder: ")] {
        let reports = Reports::default();
        let theme = begun().with(laravel::embed!("tests/themes/of-the-site"));
        let app = reports
            .of(drawn_by(theme))
            .with_env("APP_BASE_PATH", folder.to_str().unwrap())
            .with_services(|app| {
                app.views().namespace("host", laravel::embed!("tests/views"));
            })
            .with_routing(|routing, _| {
                routing.web(|route| {
                    route.get("/contact", async |request: Request| {
                        in_theme(
                            request,
                            "Contact",
                            view("host::contact", data! { topics => ["Orders"], theme => "" }),
                        )
                        .await
                    });
                });
            })
            .create();
        app.scope(async || {
            let people = people().await?;
            let day = moment("2026-12-01T10:00:00Z");
            plant(Kind::Page, &people.author, "About", Status::Publish, day).await?;
            plant(Kind::Post, &people.author, "Hello", Status::Publish, day).await?;

            // One that the theme doesn't have, one in the place of the theme's, and the theme's frame around both.
            let about = app.get("/about").await.text();
            for part in [
                "about, as this site has it",
                &format!("{entry}About"),
                "<main id=\"_content\">",
            ] {
                assert!(about.contains(part), "{part}: {about}");
            }
            let (_, style) = about.split_once("/vendor/theme/about.css").expect("its address");
            let style = style.split('"').next().unwrap_or_default();
            let style = app.get(format!("/vendor/theme/about.css{style}")).await;
            style
                .assert_ok()
                .assert_header("content-type", "text/css; charset=utf-8");
            assert!(style.text().contains("color: teal"));
            let list = app.get("/").await.text();
            assert!(list.contains(&format!("{entry}Hello")), "{list}");
            let contact = app.get("/contact").await.text();
            assert!(contact.contains("<main id=\"_content\">"), "{contact}");

            app.get("/blog/hello").await.assert_status(500);
            let heard = reports.all();
            for place in [
                "resources/views/vendor/theme/parts/wrong.html:2",
                "resources/views/vendor/theme/single.html:2",
            ] {
                assert!(heard[0].contains(place), "{place}: {heard:?}");
            }

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

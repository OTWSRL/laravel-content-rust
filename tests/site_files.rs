//! What a site sends besides its pages: the files of its theme, and its feed.

use std::io::Read as _;

use laravel::model::update;
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};

mod common;

use common::site::{begun, drawn_by, html, probe};
use common::{moment, people, plant};

fn create() -> Application {
    drawn_by(begun()).create()
}

/// The same while somebody works on the theme: each file is read again for every answer.
fn at_work() -> Application {
    drawn_by(begun()).with_env("APP_DEBUG", "true").create()
}

/// The address of the theme's style sheet, as its pages have it.
async fn style(app: &Application) -> String {
    let page = html(app, "/").await;
    let (_, address) = page
        .split_once("<link rel=\"stylesheet\" href=\"")
        .expect("a style sheet");

    address.split('"').next().unwrap().to_owned()
}

/// The file at `path` for somebody who takes `encodings`.
async fn taken(app: &Application, path: &str, encodings: &str) -> TestResponse {
    app.get(path).header("accept-encoding", encodings).await
}

/// What `sent` has in it once it is unpacked.
fn unpacked(sent: &TestResponse) -> Vec<u8> {
    let mut read = Vec::new();
    match sent.header("content-encoding") {
        Some("br") => brotli::BrotliDecompress(&mut &sent.bytes()[..], &mut read).unwrap(),
        Some("gzip") => drop(
            flate2::read::GzDecoder::new(&sent.bytes()[..])
                .read_to_end(&mut read)
                .unwrap(),
        ),
        Some(other) => panic!("nobody asked for {other}"),
        None => read.extend_from_slice(sent.bytes()),
    }

    read
}

/// The style sheet of the theme, as it is in its folder.
const STYLE: &str = include_str!("../stubs/theme/assets/theme.css");

/// The words of `style`, one after the other.
fn words(style: &str) -> Vec<&str> {
    style.split_whitespace().collect()
}

/// A style sheet is a quarter of its size when it is compressed, and no page is drawn before it is there. Once it is unpacked
/// it has the words of `written`.
async fn is_sent_as_it_is_taken(app: &Application, written: &str) -> laravel::Result<()> {
    let style = style(app).await;

    let mut tags = Vec::new();
    for (encodings, form) in [
        ("gzip, deflate, br, zstd", Some("br")),
        ("gzip", Some("gzip")),
        ("br;q=0", None),
        ("", None),
        ("br", Some("br")),
    ] {
        let sent = taken(app, &style, encodings).await;
        sent.assert_ok();
        assert_eq!(sent.header("content-encoding"), form, "{encodings}");
        let read = String::from_utf8(unpacked(&sent)).expect("text");
        assert_eq!(words(&read), words(written), "{encodings}");
        assert!(form.is_none() || sent.bytes().len() * 2 < written.len(), "{encodings}");
        // Whoever keeps it for others keeps one of each form.
        assert_eq!(sent.header("vary"), Some("Accept-Encoding"), "{encodings}");
        assert_eq!(sent.header("content-type"), Some("text/css; charset=utf-8"));
        assert_eq!(
            sent.header("cache-control"),
            Some("public, max-age=31536000, immutable")
        );
        tags.push(sent.header("etag").expect("a tag").to_owned());
    }
    // It is one file in every form, and whoever has it in one has it.
    tags.dedup();
    assert!(tags.len() == 1 && tags[0].starts_with("W/\""), "{tags:?}");
    for encodings in ["br", "gzip", ""] {
        let had = app
            .get(&*style)
            .header("accept-encoding", encodings)
            .header("if-none-match", &tags[0])
            .await;
        had.assert_status(304);
        assert!(had.bytes().is_empty());
        assert_eq!(had.header("vary"), Some("Accept-Encoding"));
        assert_eq!(had.header("etag"), Some(&*tags[0]));
    }

    Ok(())
}

/// The comments of a style sheet are for whoever reads it in the folder of the theme. No visitor has to wait for them.
#[laravel::test(app = create)]
async fn a_style_is_sent_compressed_and_without_its_comments(app: Application) -> laravel::Result<()> {
    let without: String = STYLE
        .split("/*")
        .map(|part| part.split_once("*/").map_or(part, |(_, behind)| behind))
        .collect();
    assert!(without.len() + 500 < STYLE.len());

    is_sent_as_it_is_taken(&app, &without).await
}

#[laravel::test(app = at_work)]
async fn whoever_works_on_a_style_is_sent_it_compressed_and_whole(app: Application) -> laravel::Result<()> {
    is_sent_as_it_is_taken(&app, STYLE).await
}

/// A file is fetched by its name below `assets`. What else the theme has, and what lies beside it, is at no address, whether the
/// files are in the program or read from the folder.
#[laravel::test]
async fn no_address_leads_out_of_the_folder_with_the_files() -> laravel::Result<()> {
    for app in [create(), at_work()] {
        app.scope(async || {
            app.get("/vendor/theme/theme.css").await.assert_ok();
            for path in [
                "../theme.json",
                "%2e%2e/theme.json",
                "..%2ftheme.json",
                "%2e%2e%2ftheme.json",
                "..%5ctheme.json",
                "../layout.html",
                "%2e%2e%2f%2e%2e%2f%2e%2e%2fCargo.toml",
                "fonts/..%2ftheme.css",
                ".%2ftheme.css",
                "%2ftheme.css",
                "%2fetc%2fhosts",
                "theme.css%00",
                "",
            ] {
                app.get(format!("/vendor/theme/{path}")).await.assert_not_found();
            }

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

fn with_small_files() -> Application {
    drawn_by(probe()).create()
}

/// A font and a picture are packed already, and of a few bytes the names of the form are more than what it saves.
#[laravel::test(app = with_small_files)]
async fn what_compressing_makes_no_smaller_is_sent_as_it_is(app: Application) -> laravel::Result<()> {
    for path in ["/vendor/theme/probe.css", "/vendor/theme/fonts/probe.woff2"] {
        let sent = taken(&app, path, "gzip, br").await;
        sent.assert_ok();
        assert_eq!(sent.header("content-encoding"), None, "{path}");
    }
    assert_eq!(
        taken(&app, "/vendor/theme/fonts/probe.woff2", "br")
            .await
            .header("vary"),
        None
    );

    Ok(())
}

/// A film as the editor writes it, a list that counts down, and a picture: whoever reads them in a reader of feeds is led here.
#[laravel::test(app = create)]
async fn the_feed_has_every_text_with_whole_addresses(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let then = moment("2026-12-01T10:00:00Z");
    let mut post = plant(Kind::Post, &people.author, "A film", Status::Publish, then).await?;
    update!(post {
        body: "<video controls src=\"/media/film.mp4\"></video><ol reversed><li>One</li></ol><img src=\"/media/sea.png\" alt>"
    })
    .await?;

    let feed = html(&app, "/feed").await;
    let text = "<video controls src=\"https://www.example.com/media/film.mp4\"></video><ol reversed><li>One</li></ol>\
                <img src=\"https://www.example.com/media/sea.png\" alt>";
    assert!(feed.contains(text), "{feed}");

    Ok(())
}

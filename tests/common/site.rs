//! A host whose site is drawn by a theme.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_admin::capability::{ADMINISTRATOR, AUTHOR, EDITOR};
use otwdesign_admin::{Action, Attachment, Column, ListQuery, Listing, RegistersAdmin, Resource, Row};
use otwdesign_content::{ContentServiceProvider, Theme, theme};

use super::{Account, page, with};

/// The host's address in the tests.
pub const SITE: &str = "https://www.example.com";

/// The host with `theme` in front of its content, as visitors see it: what is drawn is kept.
pub fn drawn_by(theme: Theme) -> ApplicationBuilder {
    shown(otwdesign_content::service_provider().theme(theme))
}

/// The same with all that the host says of this package.
pub fn shown(content: ContentServiceProvider<Account>) -> ApplicationBuilder {
    as_visitors_see_it(with(content))
}

/// `app` at the address of the tests, with pages that are kept: while somebody works on a theme, none is.
pub fn as_visitors_see_it(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_env("APP_URL", SITE).with_env("APP_DEBUG", "false")
}

/// The theme that `make:theme` writes.
pub fn begun() -> Theme {
    theme!("stubs/theme")
}

/// The theme that prints everything that a template is given.
pub fn probe() -> Theme {
    theme!("tests/themes/probe")
}

/// The page at `path`, which is there.
#[track_caller]
pub fn html(app: &Application, path: &str) -> impl Future<Output = String> {
    let asked = app.get(path);

    async move {
        let answered = asked.await;
        answered.assert_ok();

        answered.text()
    }
}

/// Every page of the site that its front page, its feed or its sitemap leads to, by way of others or at once, each by its address.
/// Everything that one of them leads to is there.
pub async fn walked(app: &Application) -> BTreeMap<String, String> {
    let mut pages = BTreeMap::new();
    let mut ways: Vec<(String, String)> = ["/", "/feed", "/sitemap.xml"]
        .map(|to| ("the site".to_owned(), to.to_owned()))
        .into();
    while let Some((from, to)) = ways.pop() {
        if pages.contains_key(&to) {
            continue;
        }
        let answered = app.get(&*to).await;
        assert_eq!(answered.status(), 200, "{from} leads to `{to}`");
        let page = answered.text();
        for (before, behind) in [("href=\"", '"'), ("<loc>", '<'), ("<link>", '<')] {
            for rest in page.split(before).skip(1) {
                let written = rest.split(behind).next().unwrap_or_default().replace("&amp;", "&");
                assert!(!written.is_empty(), "`{to}` has a link that leads nowhere: {page}");
                let here = written.strip_prefix(SITE).unwrap_or(&written);
                if here.starts_with('/') {
                    ways.push((to.clone(), here.to_owned()));
                }
            }
        }
        pages.insert(to, page);
    }

    pages
}

/// The lines of a page of [`probe`] that begin with `name: `, each without that.
pub fn said<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let begins = format!("{name}: ");

    html.lines()
        .filter_map(|line| line.trim_end().strip_prefix(begins.as_str()))
        .collect()
}

/// The one line of a page of [`probe`] that begins with `name: `, without that.
#[track_caller]
pub fn line<'a>(html: &'a str, name: &str) -> &'a str {
    let said = said(html, name);
    assert_eq!(said.len(), 1, "one line says `{name}`: {html}");

    said[0]
}

/// The statements that are run from now on and read or write rows.
#[derive(Clone, Default)]
pub struct Statements(Arc<Mutex<Vec<String>>>);

impl Statements {
    /// Listens in the application whose scope this is called in.
    pub fn listen() -> Self {
        let statements = Self::default();
        let heard = statements.clone();
        db::listen(move |query| {
            let begins = query.sql.trim_start_matches([' ', '\n', '(']).to_lowercase();
            if ["select", "insert", "update", "delete", "with"]
                .iter()
                .any(|verb| begins.starts_with(verb))
            {
                heard
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(query.sql.clone());
            }
        });

        statements
    }

    /// Those since this was last asked.
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Waits until one that has `words` in it was run since this was last asked: what runs beside a request.
    pub async fn wait_for(&self, words: &str) {
        let begun = Instant::now();
        let has_it = |heard: &Vec<String>| heard.iter().any(|statement| statement.contains(words));
        while !has_it(&self.0.lock().unwrap_or_else(PoisonError::into_inner)) {
            assert!(begun.elapsed() < Duration::from_secs(4), "nothing asked for {words}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// How many changes the site has seen.
pub async fn changes() -> laravel::Result<i64> {
    let rows: Vec<i64> = db::table("content_changes").pluck("changes").await?;

    Ok(rows.iter().sum())
}

/// A picture of the library that has its alternative text and its sizes, one without either, a file that is no picture, and a
/// picture that isn't for visitors.
pub const SEA: i64 = 12;
pub const HILLS: i64 = 11;
pub const PAPER: i64 = 13;
pub const SECRET: i64 = 14;

/// A library of files, as any package may bring one.
struct Files;

impl Files {
    fn of(id: i64) -> Option<Attachment> {
        let png = |name: &str| Attachment::new(format!("/kept/{name}.png"), format!("{name}.png"), "image/png");

        Some(match id {
            SEA => png("sea")
                .picture(2_400, 1_600)
                .alt("The sea at \"Brighton\"")
                .size("small", "Small", "/kept/sea-400.png", 400, 267)
                .size("large", "Large", "/kept/sea-1200.png", 1_200, 800),
            HILLS => png("hills").picture(640, 480),
            PAPER => Attachment::new("/kept/terms.pdf", "terms.pdf", "application/pdf"),
            SECRET => png("secret").picture(10, 10),
            _ => return None,
        })
    }
}

impl Resource for Files {
    fn slug(&self) -> &str {
        "files"
    }

    fn label(&self) -> &str {
        "Files"
    }

    fn capability(&self, _: Action<'_>) -> &str {
        "upload_files"
    }

    fn columns(&self) -> Vec<Column> {
        vec![Column::new("name", "Name")]
    }

    fn grid(&self) -> bool {
        true
    }

    async fn attachment(&self, _: &Request, id: &str) -> laravel::Result<Option<Attachment>> {
        Ok(id.parse().ok().and_then(Self::of))
    }

    async fn for_visitors(&self, ids: &[String]) -> laravel::Result<Vec<(String, Attachment)>> {
        let file = |id: &String| Some((id.clone(), Self::of(id.parse().ok().filter(|id| *id != SECRET)?)?));

        Ok(ids.iter().filter_map(file).collect())
    }

    async fn list(&self, _: &Request, _: &ListQuery) -> laravel::Result<Listing> {
        Ok(Listing {
            rows: [HILLS, SEA, PAPER, SECRET].map(Row::new).into(),
            total: 4,
        })
    }
}

/// `app` with a library of files: [`SEA`] and the others.
pub fn with_files(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_services(|app| {
        let admin = app.admin();
        admin
            .capability("upload_files", "Upload files")
            .roles([ADMINISTRATOR, EDITOR, AUTHOR]);
        admin.resource(Files);
        admin.library("files");
    })
}

/// Saves a settings screen with `values`, each as `(key, value)`, as its page does.
pub async fn set(app: &Application, session: &TestResponse, screen: &str, values: &[(&str, &str)]) -> TestResponse {
    let form = page(app, session, screen).await;
    let seen = form["options"]["seen"].as_str().expect("the form's mark").to_owned();
    let mut sent = vec![("seen".to_owned(), seen)];
    sent.extend(super::form(values));

    app.put(screen).with_cookies_from(session).form(sent).await
}

//! A host whose site is drawn by a theme.

use std::sync::{Arc, Mutex, PoisonError};

use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use otwdesign_content::{ContentServiceProvider, Theme, theme};

use super::{Account, with};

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
}

/// How many changes the site has seen.
pub async fn changes() -> laravel::Result<i64> {
    let rows: Vec<i64> = db::table("content_changes").pluck("changes").await?;

    Ok(rows.iter().sum())
}

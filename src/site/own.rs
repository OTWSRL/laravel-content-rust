//! Pages of the application's own in the frame of the site's theme.

use std::sync::Arc;

use laravel::db;
use laravel::prelude::{Request, Response};
use laravel::view::{Html, View};

use crate::on_each;

use super::draw::in_rounds;
use super::drawing::{Drawing, Viewer};
use super::engine::Engine;
use super::facts::Facts;
use super::find;
use super::functions::with_everything;
use super::mark;
use super::page::{Page, What};
use super::places::for_this_visit;
use super::searching::typed_on_an_own_page;
use super::serve::facts_of;
use super::shelf::Shelf;

/// Draws `view`, a page of the application's own, in the frame of the site's theme: a form, a basket, whatever the theme
/// doesn't know. `title` is its heading, `{{ here.title }}`, and what the browser's tab begins with.
///
/// ```no_run
/// use laravel::prelude::*;
/// use laravel::view::view;
/// use otwdesign_content::in_theme;
///
/// /// `GET /contact`
/// async fn contact(request: Request) -> laravel::Result<Response> {
///     in_theme(request, "Contact", view("contact", data! { topics => ["Orders", "Something else"] })).await
/// }
/// ```
///
/// The template lies in the application's `resources/views`, and takes the theme's frame by its name there:
/// `{% extends "theme::layout.html" %}`. It has everything that a template of the theme has: `site`, `here`, `menus`, `theme`,
/// `head()`, `latest()` and the others. Where the view has something of its own under one of these names, it is the view's.
///
/// The page is drawn for this request and kept for nobody, so a form can be in it, and what is of one visitor. What the
/// handler says with [`laravel::head::merge`] before is in its head.
///
/// # Errors
///
/// What is wrong in the template, with its file and line, what the database said, or that the site has no theme.
pub async fn in_theme(request: Request, title: impl Into<String>, view: View) -> laravel::Result<Response> {
    let engine: Arc<Engine> = laravel::resolve::<Engine>()
        .await
        .map_err(|error| laravel::Error::msg(format!("`in_theme` needs a site with a theme: {error:#}")))?
        .into();
    let facts = known_of(&engine).await?;
    let page = Page {
        title: Some(title.into()),
        sought: typed_on_an_own_page(&engine, &request).await?,
        ..Page::of(What::Own, request.path().to_owned())
    };
    let drawing = Drawing::new(facts, page, Viewer::Everybody);
    let html = in_rounds(&with_everything(view, &drawing), &drawing).await?;
    let html = for_this_visit(&engine.places, &html, drawing.shown(), Some(&Arc::new(request))).await;

    Ok(Response::new(Html::raw(html)))
}

/// What is known of the site now, for what isn't one of its pages.
pub(crate) async fn facts_now() -> laravel::Result<Arc<Facts>> {
    let engine: Arc<Engine> = laravel::resolve::<Engine>().await?.into();

    known_of(&engine).await
}

/// What is known of the site now. It was read for a page before this, unless something has changed since.
///
/// Inside a change that isn't kept yet it is read for that change alone: the number of a change that is undone is the next one's,
/// and what was kept under it would be shown to everybody then.
async fn known_of(engine: &Arc<Engine>) -> laravel::Result<Arc<Facts>> {
    if engine.files.can_change() || db::in_transaction()? {
        return find::facts(engine, 0, Arc::default()).await;
    }
    let shelf = on_each::here::<Shelf>().await?;
    let mark = mark::now().await?;

    facts_of(engine, Some(&shelf), &laravel::lang::locale(), mark).await
}

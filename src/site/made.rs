//! Answers of the application's own that are kept as the site's pages are.

use std::sync::Arc;

use laravel::http::Request;
use laravel::prelude::Response;
use laravel::{abort, db, lang};

use crate::on_each;

use super::address::plain;
use super::engine::Engine;
use super::kept::Kept;
use super::mark;
use super::serve::{facts_of, once_for_all, other_origin};
use super::shelf::{Come, Shelf};

/// Answers with what `make` makes, and keeps that as the site's pages are kept: made once, and sent to everybody until something
/// that a visitor sees is changed.
///
/// It is for what is the same for every visitor and is made of what the site has: its pages as a list for another program, its
/// texts as Markdown. `kind` is what the answer says it is, its `Content-Type`.
///
/// ```no_run
/// use laravel::prelude::*;
/// use otwdesign_content::{Kind, kept_like_a_page, tree_of};
///
/// /// `GET /pages.json`
/// async fn pages(request: Request) -> laravel::Result<Response> {
///     kept_like_a_page(&request, "application/json", || async {
///         let pages = tree_of(Kind::Page).await?;
///         let addresses: Vec<String> = pages.into_iter().map(|page| format!("/{}", page.path)).collect();
///
///         Ok(Some(serde_json::to_string(&addresses)?))
///     })
///     .await
/// }
/// ```
///
/// - **Nothing of who asks may be in it.** The next visitor is sent the same. `make` runs beside the request, which may be over
///   before it is, and is given nothing of it.
/// - **It is one answer for each path, each `kind` and each language.** What stands behind a `?` makes no other one.
/// - **What the handler needs no line for:** the `ETag` and the `304` for whoever has it, Brotli and gzip, one making for all who
///   ask at the same moment, `X-Robots-Tag` while search engines are discouraged, and `HEAD`, which the router answers from it.
/// - **It shares the 24 MB with the pages.** One of more than 2 MB isn't kept, since it would take the place of a hundred of
///   them: it is made for each who asks.
/// - **`None` is a `404`,** and isn't kept: there are as many of those addresses as somebody can think of.
/// - **Inside a transaction** it is made for this request alone.
/// - **What it shows of other records** than entries changes it where whoever changes them says so, with
///   [`redraw_pages`](crate::redraw_pages). It is never older than ten minutes.
///
/// # Errors
///
/// What `make` fails with, what the database said, or that the site has no theme.
pub async fn kept_like_a_page<F, A>(request: &Request, kind: &'static str, make: F) -> laravel::Result<Response>
where
    F: Fn() -> A + Send + Sync + 'static,
    A: Future<Output = laravel::Result<Option<String>>> + Send,
{
    let engine: Arc<Engine> = laravel::resolve::<Engine>()
        .await
        .map_err(|error| laravel::Error::msg(format!("`kept_like_a_page` needs a site with a theme: {error:#}")))?
        .into();
    // While somebody works on the site, each visit shows what they wrote last. And what is made inside a change is for whoever
    // makes that: it may be undone, and then the number it would be kept under is the next one's.
    if engine.files.can_change() || db::in_transaction()? {
        let facts = facts_of(&engine, None, &lang::locale(), 0).await?;
        let Some(text) = make().await? else {
            abort!(404);
        };

        return Ok(Kept::beside_the_pages(kind, String::new(), 0, &facts).send_to_one(text, request.headers()));
    }
    let shelf = on_each::here::<Shelf>().await?;
    let mark = mark::now().await?;
    let path = plain(request.path()).unwrap_or_else(|| request.path().to_owned());
    let name = format!("{} {kind} {path}", lang::locale());
    if let Some(kept) = shelf.get(&name, mark, laravel::now().timestamp()) {
        return Ok(kept.send(request.headers()));
    }

    let making = Arc::new(Making {
        other: other_origin(request, &engine),
        engine,
        shelf: Arc::clone(&shelf),
        name,
        kind,
        mark,
        locale: lang::locale(),
        make,
    });
    let begun = Arc::clone(&making);
    let come = match once_for_all(&shelf, &making.name, mark, async move { begun.made().await }).await {
        Some(come) => come,
        None => making.made().await?,
    };

    match come {
        Come::Kept(kept) => Ok(kept.send(request.headers())),
        Come::Failed(why) => Err(laravel::Error::msg(why.to_string())),
        Come::There(_) | Come::Nothing => abort!(404),
    }
}

/// An answer that isn't there yet.
struct Making<F> {
    engine: Arc<Engine>,
    shelf: Arc<Shelf>,
    name: String,
    kind: &'static str,
    mark: i64,
    locale: String,
    /// The origin by which the site was asked for, where that isn't its own.
    other: Option<String>,
    make: F,
}

impl<F, A> Making<F>
where
    F: Fn() -> A,
    A: Future<Output = laravel::Result<Option<String>>>,
{
    async fn made(&self) -> laravel::Result<Come> {
        // Before anything of it is read: so it is asked where the change was made that it goes by.
        let facts = facts_of(&self.engine, Some(&self.shelf), &self.locale, self.mark).await?;
        let Some(text) = (self.make)().await? else {
            return Ok(Come::Nothing);
        };
        // The next one may ask for the site by another name.
        let is_of_this_request = self.other.as_ref().is_some_and(|origin| text.contains(origin));
        let kept = Arc::new(Kept::beside_the_pages(self.kind, text, self.mark, &facts));
        if !is_of_this_request {
            self.shelf
                .put(self.name.clone(), Arc::clone(&kept), laravel::now().timestamp());
        }

        Ok(Come::Kept(kept))
    }
}

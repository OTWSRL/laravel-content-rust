//! What the site answers where the application has no route of its own.
//!
//! **A page is drawn once.** What was drawn is kept and sent again, to everybody, as long as the site has seen no more changes
//! than it had before the page was drawn: one short question to the database for each visit. Nobody waits twice for one page:
//! who asks for a page that is being drawn is given that one.

use std::marker::PhantomData;
use std::sync::Arc;

use laravel::config::config;
use laravel::http::header::{CACHE_CONTROL, HeaderValue, LOCATION, RETRY_AFTER};
use laravel::http::{Middleware, Next, Request, StatusCode};
use laravel::prelude::Response;
use laravel::time::ToSpan;
use laravel::view::{Html, csp_nonce};
use laravel::{db, lang, task};
use otwdesign_admin::AdminUser;
use percent_encoding::percent_decode_str;

use crate::entry::Entry;
use crate::on_each;
use crate::search::ASK_AGAIN_AFTER;

use super::address::{page_in, page_of, plain};
use super::assets::ASSETS;
use super::draw::{Drawn, draw};
use super::drawing::Viewer;
use super::engine::Engine;
use super::facts::Facts;
use super::find::{self, Asked, Found};
use super::kept::{ASK_AGAIN, HTML, Kept};
use super::mark;
use super::page::{Page, What};
use super::places::{for_this_visit, is_for_each_visit};
use super::searching::{self, Typed};
use super::shelf::{Come, Shelf, Turn, arrival};
use super::visitor::{has_cookie, in_its_session};

/// The page that says that nothing is at an address, among those that are kept. It is one for all of them: there are as many as
/// somebody can think of. No address of the site is empty.
const NOTHING: &str = "";

/// How long a page may take to be drawn, or something to be read for all, in seconds. Those who wait for it learn then that it will not come, and the next one
/// who asks begins anew.
pub(crate) const TAKES: i64 = 30;

/// What was asked for, as a request says it.
#[derive(Debug, Clone)]
struct Address {
    /// The path as it came.
    written: String,
    /// The path as it reads. `None` where no address of the site is so.
    path: Option<String>,
    /// Which page of a list. `None` where no list has such a page.
    number: Option<u64>,
    locale: String,
}

/// `asked` as whoever asked has written it, which reads as `path`.
///
/// Files come first, and where `public` has a folder of that name, whoever asks for `/pictures` is sent to `/pictures/` before the
/// site hears of it. The page is there then: sent back to its address, they would go round in a circle.
fn as_written<'a>(asked: &'a str, path: Option<&str>) -> &'a str {
    let folder = |path: &str| config().app.public_path(path.trim_start_matches('/'));

    match asked.strip_suffix('/') {
        Some(name) if !name.is_empty() && path.is_some_and(|path| folder(path).is_dir()) => name,
        _ => asked,
    }
}

/// Where `request` asked for the site, where that isn't what the application says of itself.
pub(crate) fn other_origin(request: &Request, engine: &Engine) -> Option<String> {
    Some(request.origin()).filter(|origin| *origin != engine.addresses.absolute(""))
}

impl Address {
    fn of(request: &Request) -> Self {
        let path = plain(request.path());

        Self {
            written: as_written(request.path(), path.as_deref()).to_owned(),
            path,
            number: page_in(request.uri().query()),
            locale: lang::locale(),
        }
    }

    fn asked(&self) -> Option<Asked<'_>> {
        Some(Asked {
            written: &self.written,
            path: self.path.as_deref()?,
            number: self.number,
        })
    }

    /// The name by which the page at `url` is kept.
    fn named(&self, url: &str) -> String {
        format!("{} {url}", self.locale)
    }

    /// What is kept for this address and is still right. What was asked for as the site writes it is there under its path, and
    /// nothing else ever is.
    fn on(&self, shelf: &Shelf, mark: i64) -> Option<Arc<Kept>> {
        let now = laravel::now().timestamp();
        let first = shelf.get(&self.named(&self.written), mark, now);
        match (first, self.number) {
            // The number of a page means nothing where there is no list.
            (Some(kept), _) if !kept.has_pages => Some(kept),
            (Some(kept), Some(1)) => Some(kept),
            (_, Some(number)) if number > 1 => shelf.get(&self.named(&page_of(&self.written, number)), mark, now),
            _ => None,
        }
    }
}

/// Answers a request that no route of the application's takes: with a page of the site, or a file of the theme. What stands
/// behind it is asked only who is looking: see [`in_its_session`].
pub(crate) struct Answers<U>(PhantomData<fn() -> U>);

impl<U> Default for Answers<U> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<U: AdminUser> Middleware for Answers<U> {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let engine: Arc<Engine> = laravel::resolve::<Engine>().await?.into();
        if let Some(file) = file_of_the_theme(&engine, &request) {
            return Ok(file);
        }
        // Another application shows the site. This one has its admin, which names the theme for its settings and its templates.
        if !engine.addresses.is_here() {
            laravel::abort!(404);
        }
        let address = Address::of(&request);
        if let Some(typed) = Typed::at(&address.written, request.uri().query(), &engine) {
            return looked_for::<U>(&engine, &address, typed, request, next).await;
        }
        // While somebody works on the theme, each visit shows what they wrote last. And a page that has the nonce of one
        // answer's content security policy in it is right for that answer alone.
        let shelf = if engine.files.can_change() || csp_nonce().is_some() {
            None
        } else {
            Some(on_each::here::<Shelf>().await?)
        };
        let come = match &shelf {
            Some(shelf) => for_everybody(&engine, shelf, &address, &request).await?,
            None => drawn(&engine, None, &address, other_origin(&request, &engine), 0).await?,
        };
        let kept = match come {
            Come::Kept(kept) => kept,
            Come::There(there) => return Ok(elsewhere(&there, request.uri().query())),
            Come::Nothing => laravel::abort!(404),
            Come::Failed(why) => return Err(laravel::Error::msg(why.to_string())),
        };
        let asks_who = !kept.editable.is_empty() && has_cookie(request.headers(), &engine.session);
        if asks_who || kept.for_each_visit.is_some() {
            let again = Again::Look(&address, shelf.as_deref());

            return for_this_visitor::<U>(&engine, again, &kept, asks_who, request, next).await;
        }

        Ok(if shelf.is_some() {
            kept.send(request.headers())
        } else {
            kept.send_to_one(kept.text().to_owned(), request.headers())
        })
    }
}

/// What is found for `typed`, for whoever asked and for nobody else: nothing of it is kept, here or on the way.
async fn looked_for<U: AdminUser>(
    engine: &Arc<Engine>,
    address: &Address,
    typed: Typed,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let (shelf, mark) = if engine.files.can_change() {
        (None, 0)
    } else {
        (Some(on_each::here::<Shelf>().await?), mark::now().await?)
    };
    let facts = facts_of(engine, shelf.as_deref(), &address.locale, mark).await?;
    let page = match searching::found(&facts, typed).await? {
        Found::Page(page) => page,
        _ => Page::nothing().into(),
    };
    let is_busy = page.sought.as_ref().is_some_and(|sought| sought.busy);
    let other = other_origin(&request, engine);
    let drawn = Arc::new(as_drawn(&facts, Page::clone(&page), Viewer::Everybody, other.as_deref()).await?);
    let asks_who = !drawn.editable.is_empty() && has_cookie(request.headers(), &engine.session);
    let mut answer = if asks_who || drawn.for_each_visit.is_some() {
        let again = Again::Draw(&facts, page);

        for_this_visitor::<U>(engine, again, &drawn, asks_who, request, next).await?
    } else {
        drawn.send_to_one(drawn.text().to_owned(), request.headers())
    };
    if is_busy {
        answer.headers_mut().insert(RETRY_AFTER, ASK_AGAIN_AFTER);
    }

    Ok(answer)
}

/// The file that `request` asks for by an address of the theme's files.
fn file_of_the_theme(engine: &Engine, request: &Request) -> Option<Response> {
    let file = request.path().strip_prefix(ASSETS)?;
    let file = percent_decode_str(file).decode_utf8().ok()?;

    engine.assets.answer(&file, request.uri().query(), request.headers())
}

/// What is at `address` as everybody sees it: what was kept of it, or else drawn once for all who ask for it now.
async fn for_everybody(
    engine: &Arc<Engine>,
    shelf: &Arc<Shelf>,
    address: &Address,
    request: &Request,
) -> laravel::Result<Come> {
    let mark = mark::now().await?;
    if let Some(kept) = address.on(shelf, mark) {
        return Ok(Come::Kept(kept));
    }
    let name = address.named(&page_of(&address.written, address.number.unwrap_or(0)));
    let other = other_origin(request, engine);
    let drawing = {
        let (engine, shelf, address, other) = (Arc::clone(engine), Arc::clone(shelf), address.clone(), other.clone());

        async move { drawn(&engine, Some(&shelf), &address, other, mark).await }
    };

    match once_for_all(shelf, &name, mark, drawing).await {
        Some(come) => Ok(come),
        // It was broken off, and whoever is here already is still given their page.
        None => drawn(engine, None, address, other, mark).await,
    }
}

/// What comes of `drawing`, begun once for all who ask for `name` now and know of no later change than `mark`. `None` where it was
/// broken off.
pub(crate) async fn once_for_all(
    shelf: &Arc<Shelf>,
    name: &str,
    mark: i64,
    drawing: impl Future<Output = laravel::Result<Come>> + Send + 'static,
) -> Option<Come> {
    let arrives = match shelf.turn(name, mark) {
        Turn::Waits(arrives) => arrives,
        Turn::Draws(landing) => {
            let arrives = landing.arrives();
            let drawing = async move {
                let come = match task::timeout(TAKES.seconds(), drawing).await {
                    Ok(come) => come,
                    Err(too_long) => Err(too_long),
                };
                // Each of those who wait has it in their answer, and so in the log.
                landing.lands(come.unwrap_or_else(|why| Come::Failed(format!("{why:#}").into())));

                Ok(())
            };
            // It goes on when whoever began it is gone, for the others. An application that is stopping begins nothing of the
            // kind any more.
            if let Err(stopping) = task::background(drawing) {
                tracing::debug!("Content: a page is drawn by who asked for it: {stopping:#}");
            }

            arrives
        }
    };

    arrival(arrives).await
}

/// Draws what is at `address` for everybody, and keeps it on `shelf`, where there is one. `other` is the origin by which the
/// site was asked for, where that isn't its own.
async fn drawn(
    engine: &Arc<Engine>,
    shelf: Option<&Shelf>,
    address: &Address,
    other: Option<String>,
    mark: i64,
) -> laravel::Result<Come> {
    let facts = facts_of(engine, shelf, &address.locale, mark).await?;
    let page = match found(&facts, address).await? {
        Found::Page(page) => *page,
        Found::File(kind, text) => {
            let kept = Arc::new(Kept::beside_the_pages(kind, text, mark, &facts));
            if let Some(shelf) = shelf {
                shelf.put(
                    address.named(&address.written),
                    Arc::clone(&kept),
                    laravel::now().timestamp(),
                );
            }

            return Ok(Come::Kept(kept));
        }
        Found::There(there) => return Ok(Come::There(there)),
        Found::Nothing => {
            let known = shelf.and_then(|shelf| shelf.get(&address.named(NOTHING), mark, facts.now));
            if let Some(kept) = known {
                return Ok(Come::Kept(kept));
            }

            Page::nothing()
        }
    };
    let name = address.named(&page.url);
    let kept = Arc::new(as_drawn(&facts, page, Viewer::Everybody, other.as_deref()).await?);
    // What is made by something other than the theme and the framework may have the name in it by which this request asked for
    // the site. The next one may ask by another.
    let is_of_this_request = other.is_some_and(|origin| kept.text().contains(&origin));
    if let Some(shelf) = shelf.filter(|_| !is_of_this_request) {
        shelf.put(name, Arc::clone(&kept), laravel::now().timestamp());
    }

    Ok(Come::Kept(kept))
}

/// What is known of the site under `mark`.
pub(crate) async fn facts_of(
    engine: &Arc<Engine>,
    shelf: Option<&Shelf>,
    locale: &str,
    mark: i64,
) -> laravel::Result<Arc<Facts>> {
    // A copy of the database may be behind, and the page would be older than the changes it goes by.
    db::default_connection()?.use_write_connection_when_reading(true);
    let Some(shelf) = shelf else {
        return find::facts(engine, mark, Arc::default()).await;
    };
    if let Some(facts) = shelf.facts(locale, mark, laravel::now().timestamp()) {
        return Ok(facts);
    }
    let facts = find::facts(engine, mark, shelf.numbers()).await?;
    shelf.learn(Arc::clone(&facts), laravel::now().timestamp());

    Ok(facts)
}

async fn found(facts: &Facts, address: &Address) -> laravel::Result<Found> {
    match address.asked() {
        Some(asked) => find::at(facts, asked).await,
        None => Ok(Found::Nothing),
    }
}

/// `page`, drawn for `viewer`, with all that is said of it beside its text.
async fn as_drawn(facts: &Arc<Facts>, page: Page, viewer: Viewer, other: Option<&str>) -> laravel::Result<Kept> {
    let status = match (&page.what, &page.sought) {
        (What::Nothing, _) => StatusCode::NOT_FOUND,
        (What::Search, Some(sought)) if sought.busy => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::OK,
    };
    let has_pages = page.list.is_some();
    let Drawn { html, drawing } = draw(facts, page, viewer, other).await?;
    let for_each_visit = is_for_each_visit(&html).then(|| drawing.shown().clone());
    let mut kept = Kept::new(status, HTML, html, facts.mark, drawing.until());
    kept.has_pages = has_pages;
    kept.editable = drawing.editable();
    kept.for_each_visit = for_each_visit;
    kept.discouraged = facts.settings.discouraged;

    Ok(kept)
}

/// How a page that everybody sees is drawn again for one of them.
enum Again<'a> {
    /// What is at its address now. What is known of the site may be on a shelf.
    Look(&'a Address, Option<&'a Shelf>),
    /// The page as it was found.
    Draw(&'a Arc<Facts>, Box<Page>),
}

/// The page that everybody sees, `kept`, as whoever asks for it now sees it: with its Edit links, for somebody who may use
/// them, and with the parts that are drawn for every visit.
async fn for_this_visitor<U: AdminUser>(
    engine: &Arc<Engine>,
    again: Again<'_>,
    kept: &Arc<Kept>,
    asks_who: bool,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let asked = request.headers().clone();
    let other = other_origin(&request, engine);
    let is_kept = matches!(again, Again::Look(..));

    in_its_session::<U, _>(request, next, async |visit| {
        let forms = match &visit {
            Some(visit) if asks_who => visit.forms(&kept.editable).await,
            _ => std::collections::BTreeMap::new(),
        };
        let mut page = Arc::clone(kept);
        if !forms.is_empty() {
            let (facts, found) = match again {
                Again::Look(address, shelf) => {
                    let facts = facts_of(engine, shelf, &address.locale, kept.mark).await?;
                    let found = found(&facts, address).await?;

                    (facts, found)
                }
                Again::Draw(facts, page) => (Arc::clone(facts), Found::Page(page)),
            };
            // What was found a moment ago may be gone. They are shown what was there then.
            if let Found::Page(found) = found {
                page = Arc::new(as_drawn(&facts, *found, Viewer::Editor(forms), other.as_deref()).await?);
            }
        } else if kept.for_each_visit.is_none() && is_kept {
            return Ok(kept.send(&asked));
        }
        let text = match &page.for_each_visit {
            Some(shown) => {
                let visit = visit.map(|visit| Arc::new(visit.request));

                for_this_visit(&engine.places, page.text(), shown, visit.as_ref()).await
            }
            None => page.text().to_owned(),
        };

        Ok(page.send_to_one(text, &asked))
    })
    .await
}

/// Draws `entry`, which holds what somebody has typed and not saved, for whoever typed it.
///
/// # Errors
///
/// What is wrong in a template, or what the database said.
pub(crate) async fn preview(entry: Entry) -> laravel::Result<Response> {
    let engine: Arc<Engine> = laravel::resolve::<Engine>().await?.into();
    let facts = find::facts(&engine, 0, Arc::default()).await?;
    let page = find::preview(&facts, entry).await?;
    let drawn = draw(&facts, page, Viewer::Writer, None).await?;
    let html = for_this_visit(&engine.places, &drawn.html, drawn.drawing.shown(), None).await;

    Ok(Response::new(Html::raw(html)))
}

/// Sends whoever asked for a page in another spelling to its own address, with what stood behind it.
fn elsewhere(address: &str, query: Option<&str>) -> Response {
    let address = match query {
        Some(query) => format!("{address}?{query}"),
        None => address.to_owned(),
    };
    let mut answer = Response::new("").with_status(StatusCode::MOVED_PERMANENTLY);
    // An address is made by the package out of letters that a header takes, and a query came in as one.
    if let Ok(address) = HeaderValue::from_str(&address) {
        answer.headers_mut().insert(LOCATION, address);
    }
    // Where a page is may be changed again, and a browser would go by what it was told once for good.
    answer
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static(ASK_AGAIN));

    answer
}

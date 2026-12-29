//! WordPress's "Discourage search engines from indexing this site": the setting, what a copy of the application
//! knows of it, and the header it puts on the site's pages.
//!
//! A page asks nothing of the database for it. Each server keeps the setting in memory and looks at it again about
//! once a minute, beside its requests, so every copy of the site follows a change within that minute. The copy it
//! was changed on looks as soon as the change is kept. What can't be read leaves what was known: a copy that never
//! could says nothing to search engines.
//!
//! A process that serves nothing, such as a queue worker or a command, keeps nothing in memory: it asks when it
//! needs to know.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use laravel::container::Registrar;
use laravel::db::{self, col, values};
use laravel::foundation;
use laravel::http::header::{CONTENT_TYPE, HeaderName, HeaderValue};
use laravel::http::{Middleware, Next, StatusCode};
use laravel::prelude::*;
use laravel::time::ToSpan;

const TABLE: &str = "content_settings";
const ROW: i64 = 1;

/// The tick that looks at the setting: `app.tick(LOOK)` runs it in a test.
const LOOK: &str = "content:search-engines";
/// How long it is from one look to the next, in seconds: from the first to the sum of both, so that copies that were
/// started together don't all ask at once.
const LOOKS_AFTER: i64 = 45;
const OR_LATER_BY: i64 = 15;
/// How long a look may take, in seconds.
const LOOK_TAKES: i64 = 5;

const ROBOTS: HeaderName = HeaderName::from_static("x-robots-tag");
const DISCOURAGED: &str = "noindex, nofollow";

/// What this copy of the application knows of the setting.
#[derive(Debug, Default)]
pub(crate) struct Known {
    discouraged: AtomicBool,
    /// How many looks have begun.
    begun: AtomicU64,
    /// The number of the look that `discouraged` comes from.
    learned: Mutex<u64>,
    /// Whether the last look failed.
    fails: AtomicBool,
}

impl Known {
    pub(crate) fn is_discouraged(&self) -> bool {
        self.discouraged.load(Ordering::Relaxed)
    }

    /// Begins a look, before anything is read for it.
    fn begins(&self) -> u64 {
        self.begun.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Keeps what the look `number` read, unless one that began after it was kept already. The look behind a save
    /// begins once the save is kept, so nothing that was read before the save takes its place.
    fn learns(&self, number: u64, discouraged: bool) {
        let mut learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
        if number > *learned {
            *learned = number;
            self.discouraged.store(discouraged, Ordering::Relaxed);
        }
    }
}

/// Registers what is kept in memory, the look that keeps it right and the header.
pub(crate) fn register(app: &mut Registrar) {
    app.instance(Known::default());
    app.ticks()
        .every(LOOKS_AFTER.seconds(), look)
        .name(LOOK)
        .immediately()
        .jitter(OR_LATER_BY.seconds())
        .when(|host| host.is_server());
    app.middleware().web(|web| {
        // In front of everything else of the group, so that it sees the answer that leaves: a page that a cache of the
        // site's gave out, and one that was drawn behind the route.
        web.prepend(DiscourageSearchEngines);
    });
}

/// What is stored. It is asked of the connection that writes, since a copy that reads elsewhere may be behind.
async fn stored() -> laravel::Result<bool> {
    let stored = db::table(TABLE)
        .use_write_connection()
        .filter(col("id").eq(ROW))
        .value::<bool>("discourages_search_engines")
        .await?;

    Ok(stored.unwrap_or(false))
}

/// Looks at the setting for this copy. A look that fails leaves what was known, and fails nothing: the next one is
/// a minute away. The log is told when looks begin to fail and when they work again, and not of each.
async fn look() -> laravel::Result<()> {
    let known = laravel::resolve::<Known>().await?;
    let number = known.begins();
    let read = match laravel::task::timeout(LOOK_TAKES.seconds(), stored()).await {
        Ok(read) => read,
        Err(too_long) => Err(too_long),
    };
    match read {
        Ok(discouraged) => {
            known.learns(number, discouraged);
            if known.fails.swap(false, Ordering::Relaxed) {
                tracing::info!(
                    discouraged,
                    "Content: whether search engines are discouraged can be read again"
                );
            }
        }
        Err(error) => {
            if !known.fails.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    %error,
                    discouraged = known.is_discouraged(),
                    "Content: whether search engines are discouraged can't be read, and this copy goes on with what it \
                     last knew. It is looked at once a minute. (Where this version is new here, `migrate` makes the \
                     table.)"
                );
            }
        }
    }

    Ok(())
}

/// Stores the setting, inside the change of whoever saves it, and has this copy follow once that is kept.
pub(crate) async fn store(discouraged: bool) -> laravel::Result<()> {
    db::table(TABLE)
        .upsert(
            values! { id: ROW, discourages_search_engines: discouraged },
            ["id"],
            ["discourages_search_engines"],
        )
        .await?;

    db::after_commit(look).await
}

/// What the settings screen shows.
pub(crate) async fn load() -> laravel::Result<bool> {
    stored().await
}

/// Whether "Discourage search engines from indexing this site" is ticked on Settings → Reading: for a site that
/// leaves out its sitemap or its feed then, or writes the robots meta tag itself.
///
/// ```ignore
/// // GET /sitemap.xml
/// pub async fn sitemap() -> laravel::Result<Response> {
///     if otwdesign_content::discourages_search_engines().await? {
///         laravel::abort!(404);
///     }
///     // …
/// }
/// ```
///
/// On a server it answers from memory: it asks the database nothing, and it is as old as a minute. Anywhere else, in
/// a queue worker, a command, the scheduler and a test, it asks the database, in one statement, so that a sitemap
/// which a job writes is right.
///
/// # Errors
///
/// On a server none. Anywhere else it fails when the database can't be asked, or has no such table yet: a job that
/// passes the error on is tried again, and writes nothing it doesn't know.
pub async fn discourages_search_engines() -> laravel::Result<bool> {
    if foundation::host().is_some_and(|host| host.is_server()) {
        return Ok(laravel::resolve::<Known>().await?.is_discouraged());
    }

    stored().await
}

/// Puts `X-Robots-Tag: noindex, nofollow` on the pages of the site while search engines are discouraged. The
/// package's provider adds it to the framework's `web` group, so there is nothing to do for a page whose route is
/// there. A page elsewhere takes it by one line:
///
/// ```ignore
/// route.get("/", home).middleware(otwdesign_content::DiscourageSearchEngines);
/// ```
///
/// A page is an answer in HTML, whatever its status. A `304 Not Modified` says no more what it is about, and has the
/// header too: whoever kept the page takes the header over from it. Pictures, files, feeds and data go out as they are.
/// What a page says to search engines itself stays beside it, and they go by the stricter of the two.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiscourageSearchEngines;

impl Middleware for DiscourageSearchEngines {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let mut answer = next.run(request).await;
        if laravel::resolve::<Known>().await?.is_discouraged() {
            discourage(&mut answer);
        }

        Ok(answer)
    }
}

fn discourage(answer: &mut Response) {
    if !is_a_page(answer) {
        return;
    }
    let headers = answer.headers_mut();
    if headers.get_all(&ROBOTS).iter().any(|said| said == DISCOURAGED) {
        return;
    }
    headers.append(ROBOTS, HeaderValue::from_static(DISCOURAGED));
}

fn is_a_page(answer: &Response) -> bool {
    if answer.status() == StatusCode::NOT_MODIFIED {
        return true;
    }
    let kind = answer
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .and_then(|kind| kind.split(';').next())
        .unwrap_or_default()
        .trim();

    ["text/html", "application/xhtml+xml"]
        .iter()
        .any(|page| kind.eq_ignore_ascii_case(page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_read_before_a_save_never_takes_the_place_of_what_was_read_after_it() {
        let known = Known::default();
        assert!(!known.is_discouraged());
        // A look begins, somebody saves, and the look behind the save ends first.
        let (before, after) = (known.begins(), known.begins());
        known.learns(after, true);
        known.learns(before, false);
        assert!(known.is_discouraged());
        // The next one is newer than both.
        let next = known.begins();
        known.learns(next, false);
        assert!(!known.is_discouraged());
    }

    fn answered(status: u16, kind: Option<&str>) -> Response {
        let answer = Response::new("").with_status(status);
        match kind {
            Some(kind) => answer.with_header(CONTENT_TYPE, kind),
            None => {
                let mut answer = answer;
                answer.headers_mut().remove(CONTENT_TYPE);
                answer
            }
        }
    }

    fn said(mut answer: Response) -> Vec<String> {
        discourage(&mut answer);

        answer
            .headers()
            .get_all(&ROBOTS)
            .iter()
            .map(|said| said.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_page_is_an_answer_in_html_or_one_that_says_the_page_is_as_it_was() {
        for (status, kind) in [
            (200, Some("text/html; charset=utf-8")),
            (200, Some("Text/HTML")),
            (200, Some("application/xhtml+xml")),
            (404, Some("text/html")),
            (304, None),
        ] {
            assert_eq!(said(answered(status, kind)), [DISCOURAGED], "{status} {kind:?}");
        }
        for kind in [
            Some("application/rss+xml"),
            Some("application/xml"),
            Some("application/json"),
            Some("text/plain"),
            Some("text/htmlx"),
            Some("image/svg+xml"),
            Some("application/pdf"),
            None,
        ] {
            assert!(said(answered(200, kind)).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn what_a_page_says_itself_stays_and_nothing_is_said_twice() {
        let page = || answered(200, Some("text/html"));
        assert_eq!(
            said(page().with_header(ROBOTS, "noarchive")),
            ["noarchive", DISCOURAGED]
        );
        assert_eq!(said(page().with_header(ROBOTS, DISCOURAGED)), [DISCOURAGED]);
    }
}

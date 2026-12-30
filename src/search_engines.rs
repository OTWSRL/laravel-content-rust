//! WordPress's "Discourage search engines from indexing this site": the setting, what a copy of the application
//! knows of it, and the header it puts on the site's pages.
//!
//! A page asks nothing of the database for it. Each server keeps the setting in memory. It looks at it as it starts, and
//! again beside a visit when the last look is a minute old or more. So a copy that is visited follows a change within
//! about that minute, and one that nobody visits asks the database nothing: it lets a database sleep that goes to sleep
//! when it isn't asked. The copy it was changed on looks as soon as the change is kept. What can't be read leaves what
//! was known: a copy that never could says nothing to search engines.
//!
//! A process that serves nothing, such as a queue worker or a command, keeps nothing in memory: it asks when it
//! needs to know.
//!
//! An application may run a request under another connection than its own, with a database for each customer say. Each
//! connection has a setting of its own then, and all of the above is so for each by itself.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use laravel::config::app::Environment;
use laravel::container::Registrar;
use laravel::db::{self, Connection, col, values};
use laravel::foundation;
use laravel::http::header::{CONTENT_TYPE, HeaderName, HeaderValue};
use laravel::http::{Middleware, Next, StatusCode};
use laravel::prelude::*;
use laravel::time::ToSpan;

const TABLE: &str = "content_settings";
const ROW: i64 = 1;

/// The tick that looks at the setting: `app.tick(LOOK)` runs it in a test.
const LOOK: &str = "content:search-engines";
/// How old the last look is when a visit begins the next, in milliseconds.
const LOOKS_AFTER: i64 = 60_000;
/// How long a look may take, in seconds. It is over long before the next one is due, so no two visits' looks are on their
/// way at once.
const LOOK_TAKES: i64 = 5;
/// When the last look began, before the first one.
const NEVER: i64 = i64::MIN;

const ROBOTS: HeaderName = HeaderName::from_static("x-robots-tag");
const DISCOURAGED: &str = "noindex, nofollow";

/// What this copy of the application knows of the setting on each connection it was asked under.
#[derive(Debug, Clone, Default)]
struct OnEach(Arc<RwLock<HashMap<String, Known>>>);

impl OnEach {
    /// What it knows of the setting on `connection`. Whoever has one to hand over has one that the application is set up
    /// with: a name that is made of what somebody typed takes no room here.
    fn of(&self, connection: &Connection) -> Known {
        let name = connection.name();
        let known = self.0.read().unwrap_or_else(PoisonError::into_inner).get(name).cloned();

        known.unwrap_or_else(|| {
            let mut each = self.0.write().unwrap_or_else(PoisonError::into_inner);

            each.entry(name.to_owned()).or_default().clone()
        })
    }
}

/// What is known of the setting on the connection this runs under.
async fn known() -> laravel::Result<Known> {
    let connection = db::default_connection()?;

    Ok(laravel::resolve::<OnEach>().await?.of(&connection))
}

/// What this copy of the application knows of the setting on one connection.
#[derive(Debug, Clone)]
struct Known(Arc<Kept>);

#[derive(Debug)]
struct Kept {
    discouraged: AtomicBool,
    /// When the last look began, in milliseconds since 1970.
    looked_at: AtomicI64,
    /// How many looks have begun.
    begun: AtomicU64,
    /// The number of the look that `discouraged` comes from.
    learned: Mutex<u64>,
    /// Whether the last look failed.
    fails: AtomicBool,
}

impl Default for Known {
    fn default() -> Self {
        Self(Arc::new(Kept {
            discouraged: AtomicBool::new(false),
            looked_at: AtomicI64::new(NEVER),
            begun: AtomicU64::new(0),
            learned: Mutex::new(0),
            fails: AtomicBool::new(false),
        }))
    }
}

impl Known {
    /// Whether search engines are discouraged, for somebody who asks because the site is visited. Where the last look is
    /// a minute old, the next one begins beside them. They don't wait for it: they are told what was known.
    fn asked(&self) -> bool {
        let discouraged = self.is_discouraged();
        let now = now();
        // A test has no look of its own accord beside its pages, on a connection that is the test's.
        if self.is_old(now) && laravel::config().app.env != Environment::Testing && self.takes(now) {
            // It runs under their connection and in no transaction of theirs, and a server that is told to stop waits for
            // it. One that is stopping already takes no more work, and needs to know nothing any more.
            let _ = laravel::task::background(look());
        }

        discouraged
    }

    fn is_discouraged(&self) -> bool {
        self.0.discouraged.load(Ordering::Relaxed)
    }

    /// Whether the last look is a minute old or more, or there was none.
    fn is_old(&self, now: i64) -> bool {
        is_old(self.0.looked_at.load(Ordering::Relaxed), now)
    }

    /// Takes the next look for whoever asks, where it is due. Of any number who ask at once one gets it.
    fn takes(&self, now: i64) -> bool {
        let last = self.0.looked_at.load(Ordering::Relaxed);

        is_old(last, now) && self.takes_after(last, now)
    }

    fn takes_after(&self, last: i64, now: i64) -> bool {
        self.0
            .looked_at
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    /// Begins a look, before anything is read for it.
    fn begins(&self, now: i64) -> u64 {
        self.0.looked_at.store(now, Ordering::Relaxed);

        self.0.begun.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Keeps what the look `number` read, unless one that began after it was kept already. The look behind a save
    /// begins once the save is kept, so nothing that was read before the save takes its place.
    fn learns(&self, number: u64, discouraged: bool) {
        let mut learned = self.0.learned.lock().unwrap_or_else(PoisonError::into_inner);
        if number > *learned {
            *learned = number;
            self.0.discouraged.store(discouraged, Ordering::Relaxed);
        }
    }

    /// Keeps whether the last look failed, and says whether the one before it did.
    fn failed(&self, fails: bool) -> bool {
        self.0.fails.swap(fails, Ordering::Relaxed)
    }
}

/// A look from the future is old as well: the machine's clock was set back, and nobody waits until it is there again.
fn is_old(looked_at: i64, now: i64) -> bool {
    looked_at > now || now.saturating_sub(looked_at) >= LOOKS_AFTER
}

fn now() -> i64 {
    laravel::now().timestamp().as_millisecond()
}

/// Says yes once, to whoever asks first.
fn once() -> impl Fn() -> bool + Send + Sync {
    let asked = AtomicBool::new(false);

    move || !asked.swap(true, Ordering::Relaxed)
}

/// Registers what is kept in memory, the look that keeps it right and the header.
pub(crate) fn register(app: &mut Registrar) {
    app.instance(OnEach::default());
    // The look of a server that starts, under the application's own connection. From then on the tick asks nothing: what
    // comes after is begun by visits.
    let starts = once();
    app.ticks()
        .every(1.day(), look)
        .name(LOOK)
        .immediately()
        .when(move |host| host.is_server() && starts());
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

/// Looks at the setting for this copy, on the connection it runs under. A look that fails leaves what was known, and fails
/// nothing: the next one is a minute away, however many visits there are. The log is told when looks begin to fail and
/// when they work again, and not of each.
async fn look() -> laravel::Result<()> {
    let connection = db::default_connection()?;
    let known = known().await?;
    let number = known.begins(now());
    let read = match laravel::task::timeout(LOOK_TAKES.seconds(), stored()).await {
        Ok(read) => read,
        Err(too_long) => Err(too_long),
    };
    match read {
        Ok(discouraged) => {
            known.learns(number, discouraged);
            if known.failed(false) {
                tracing::info!(
                    discouraged,
                    connection = connection.name(),
                    "Content: whether search engines are discouraged can be read again"
                );
            }
        }
        Err(error) => {
            if !known.failed(true) {
                tracing::warn!(
                    %error,
                    discouraged = known.is_discouraged(),
                    connection = connection.name(),
                    "Content: whether search engines are discouraged can't be read, and this copy goes on with what it \
                     last knew. A visit has it looked at again, a minute after the last time. (Where this version is \
                     new here, `migrate` makes the table.)"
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
/// On a server it answers from memory, and nobody waits for the database: what it says is what was known at the last look.
/// When that is a minute old or more, this has the next one begin. Anywhere else, in a queue worker, a command, the
/// scheduler and a test, it asks the database, in one statement, so that a sitemap which a job writes is right.
///
/// # Errors
///
/// On a server none, but where a request runs under a connection that the application doesn't have. Anywhere else it fails
/// when the database can't be asked, or has no such table yet: a job that passes the error on is tried again, and writes
/// nothing it doesn't know.
pub async fn discourages_search_engines() -> laravel::Result<bool> {
    if foundation::host().is_some_and(|host| host.is_server()) {
        return Ok(known().await?.asked());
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
        // Once the page is made, so that a look takes no connection it waits for. The page stands, also where it ran under
        // a connection that the application doesn't have.
        if known().await.is_ok_and(|known| known.asked()) {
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
        let (before, after) = (known.begins(0), known.begins(0));
        known.learns(after, true);
        known.learns(before, false);
        assert!(known.is_discouraged());
        // The next one is newer than both.
        let next = known.begins(0);
        known.learns(next, false);
        assert!(!known.is_discouraged());
    }

    #[test]
    fn a_look_is_due_a_minute_after_the_last_one_began_and_is_one_visits() {
        let known = Known::default();
        let noon = 1_800_000_000_000;
        assert!(known.is_old(noon), "there was none yet");
        assert!(known.takes(noon) && !known.takes(noon), "one of two gets it");
        for (later, due) in [
            (0, false),
            (1, false),
            (59_999, false),
            (60_000, true),
            (3_600_000, true),
        ] {
            assert_eq!(known.is_old(noon + later), due, "{later}");
        }
        // Two that read when the last one began, before either of them took the next.
        assert!(known.takes_after(noon, noon + 1) && !known.takes_after(noon, noon + 1));
        // One that a save began counts as well.
        known.begins(noon + 30_000);
        assert!(!known.takes(noon + 89_999));
        assert!(known.takes(noon + 90_000) && !known.takes(noon + 90_000));
        // The clock was set back by an hour.
        assert!(known.takes(noon - 3_600_000) && !known.is_old(noon - 3_600_000));
    }

    #[test]
    fn a_server_looks_by_itself_once() {
        let starts = once();
        assert!(starts());
        assert!(!starts(), "a day later, without a visit");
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

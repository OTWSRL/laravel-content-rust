//! Fixed places of the site's pages, at which other packages put something of their own.

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use laravel::prelude::Request;
use laravel::task;
use laravel::time::{Timestamp, ToSpan};
use laravel::view::Html;

use crate::brief::Brief;
use crate::reading::Term;
use crate::registry::Content;
use crate::term::TermKind;

use super::page::{Page, What};

/// A place of a page where every theme prints what other packages put there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Place {
    /// In the page's `<head>`, behind everything else there: `{{ head() }}`. What a part says of the page with
    /// [`laravel::head::merge`], such as another title or description, takes the place of what the theme says.
    Head,
    /// At the end of the page, before `</body>`: `{{ foot() }}`.
    Foot,
    /// Before the text of the entry that the page shows: `{{ before_entry() }}`. A page that shows none doesn't have it.
    BeforeEntry,
    /// Behind that text: `{{ after_entry() }}`.
    AfterEntry,
}

/// What a page of the theme shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PageKind {
    /// The front page: the latest posts, or the page that was chosen for it.
    Home,
    /// The latest posts, where the front page is another.
    Posts,
    /// A post, a page, or an entry of a type that was added.
    Entry,
    /// The list of all entries of a type that was added.
    Archive,
    /// The posts of a category.
    Category,
    /// The posts with a tag.
    Tag,
    /// What a search found, or its form. The words that were looked for are in its [`url`](ShownPage::url).
    Search,
    /// An address where nothing is.
    NotFound,
    /// A page of the application's own ([`in_theme`](crate::in_theme)).
    Own,
}

/// The page that something is put on: what a package is told of it.
#[derive(Clone)]
pub struct ShownPage(Arc<Told>);

struct Told {
    page: Page,
    title: String,
    is_preview: bool,
}

impl fmt::Debug for ShownPage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ShownPage")
            .field("kind", &self.kind())
            .field("url", &self.url())
            .finish_non_exhaustive()
    }
}

impl ShownPage {
    pub(crate) fn of(page: Page, title: String, is_preview: bool) -> Self {
        Self(Arc::new(Told {
            page,
            title,
            is_preview,
        }))
    }

    /// What the page shows.
    #[must_use]
    pub fn kind(&self) -> PageKind {
        match (&self.0.page.what, &self.0.page.term) {
            (What::Front, _) => PageKind::Home,
            (What::Posts, _) => PageKind::Posts,
            (What::Entry, _) => PageKind::Entry,
            (What::Archive(_), _) => PageKind::Archive,
            (What::Term, Some(term)) if term.kind == TermKind::Tag => PageKind::Tag,
            (What::Term, _) => PageKind::Category,
            (What::Search, _) => PageKind::Search,
            (What::Nothing, _) => PageKind::NotFound,
            (What::Own, _) => PageKind::Own,
        }
    }

    /// The address of the page, as `/blog/hello`. It is empty where there is none to link to: on the page that says that nothing
    /// was found, and on the preview of a draft.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.0.page.url
    }

    /// The heading of the page.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.0.title
    }

    /// The entry that the page shows, where it shows one.
    #[must_use]
    pub fn entry(&self) -> Option<&Brief> {
        self.0.page.entry.as_ref().map(|entry| &entry.brief)
    }

    /// The text of that entry, as it is stored: HTML.
    #[must_use]
    pub fn body(&self) -> Option<&str> {
        self.0.page.entry.as_ref().map(|entry| entry.body.as_str())
    }

    /// The category or the tag whose posts the page lists.
    #[must_use]
    pub fn term(&self) -> Option<&Term> {
        self.0.page.term.as_ref()
    }

    /// Whether the page is somebody's preview of what they are writing, and no visitor's.
    #[must_use]
    pub fn is_preview(&self) -> bool {
        self.0.is_preview
    }
}

/// What a package puts at a place: HTML, or nothing on this page.
///
/// An `Html` is one by itself, and so is an `Option<Html>`.
#[derive(Debug, Clone, Default)]
pub struct Part {
    html: Option<Html>,
    until: Option<Timestamp>,
}

impl Part {
    /// Has the page drawn again at `moment`, when what is in it isn't right any more: an offer that ends, an event that begins.
    #[must_use]
    pub const fn until(mut self, moment: Timestamp) -> Self {
        self.until = Some(moment);
        self
    }
}

impl From<Html> for Part {
    fn from(html: Html) -> Self {
        Self {
            html: Some(html),
            until: None,
        }
    }
}

impl From<Option<Html>> for Part {
    fn from(html: Option<Html>) -> Self {
        Self { html, until: None }
    }
}

type Drawing = Pin<Box<dyn Future<Output = laravel::Result<Part>> + Send>>;

/// What draws a part: once with the page, or for every visit.
#[derive(Clone)]
enum Draws {
    WithThePage(Arc<dyn Fn(ShownPage) -> Drawing + Send + Sync>),
    ForEachVisit(Arc<dyn Fn(ShownPage, Arc<Request>) -> Drawing + Send + Sync>),
}

/// A part that a package has put at a place.
#[derive(Clone)]
pub(crate) struct Placed {
    place: Place,
    draws: Draws,
    /// The function that draws it, as the program calls it: for a line in the log.
    by: &'static str,
}

impl fmt::Debug for Placed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?} by {}", self.place, self.by)
    }
}

/// How long a part may take, in seconds. A page doesn't wait longer for what isn't its own.
const TAKES: i64 = 3;
/// How long a page is kept on which a part is missing that failed, in seconds.
const WITHOUT: i64 = 60;

/// What stands in a page for the part that is drawn for every visit: this, the number of the part, and [`ENDS`].
///
/// It is made when the program starts and is taken out of every page before it is sent, so nobody knows it. A text that somebody
/// has written is never taken for one, whatever is in it.
static BEGINS: LazyLock<String> = LazyLock::new(|| format!("\u{fdd0}{}", laravel::str::random(32)));
const ENDS: char = '\u{fdd1}';

/// What was drawn for a place of one page.
#[derive(Debug, Clone, Default)]
pub(crate) struct Drawn {
    pub(crate) html: String,
    /// When it isn't right any more.
    pub(crate) until: Option<Timestamp>,
}

/// Whether a package has put something at `place`.
pub(crate) fn has(placed: &[Placed], place: Place) -> bool {
    placed.iter().any(|one| one.place == place)
}

/// Draws what the packages have put at `place`, in the order in which they did. What is drawn for every visit has its number
/// there.
pub(crate) async fn parts(placed: &[Placed], place: Place, page: &ShownPage) -> Drawn {
    let mut drawn = Drawn::default();
    for (number, one) in placed.iter().enumerate().filter(|(_, one)| one.place == place) {
        match &one.draws {
            Draws::WithThePage(draw) => {
                let part = one.in_time(draw(page.clone())).await.unwrap_or_else(|| {
                    Part::default().until(
                        laravel::now()
                            .timestamp()
                            .saturating_add(WITHOUT.seconds())
                            .unwrap_or(Timestamp::MAX),
                    )
                });
                drawn.html.extend(part.html.iter().map(Html::as_str));
                drawn.until = [drawn.until, part.until].into_iter().flatten().min();
            }
            Draws::ForEachVisit(_) => drawn.html.push_str(&format!("{}{number}{ENDS}", *BEGINS)),
        }
    }

    drawn
}

/// `html` with each part in its place that is drawn for every visit, or without any where the page is drawn in no visit.
pub(crate) async fn for_this_visit(
    placed: &[Placed],
    html: &str,
    page: &ShownPage,
    visit: Option<&Arc<Request>>,
) -> String {
    let mut whole = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((before, behind)) = rest.split_once(BEGINS.as_str()) {
        whole.push_str(before);
        // The number stands right behind it. Looking for its end would go through the rest of the page each time.
        let digits = behind.bytes().take_while(u8::is_ascii_digit).count();
        let (number, behind) = behind.split_at(digits);
        rest = behind.strip_prefix(ENDS).unwrap_or(behind);
        let one = number.parse().ok().and_then(|number: usize| placed.get(number));
        if let (Some(one), Some(visit)) = (one, visit)
            && let Draws::ForEachVisit(draw) = &one.draws
            && let Some(part) = one.in_time(draw(page.clone(), Arc::clone(visit))).await
        {
            whole.extend(part.html.iter().map(Html::as_str));
        }
    }
    whole.push_str(rest);

    whole
}

/// Whether a part of `html` is drawn for every visit.
pub(crate) fn is_for_each_visit(html: &str) -> bool {
    html.contains(BEGINS.as_str())
}

impl Placed {
    /// What is drawn, where it is drawn in time. What fails is told to the log, and the page goes on without it.
    async fn in_time(&self, drawing: Drawing) -> Option<Part> {
        // Work of its own, so that one that panics takes the page along as little as one that fails.
        let mut work = task::spawn(drawing);
        let why = match task::timeout(TAKES.seconds(), &mut work).await {
            Ok(Ok(Ok(part))) => return Some(part),
            Ok(Ok(Err(error))) => format!("{error:#}"),
            Ok(Err(panicked)) => panicked.to_string(),
            Err(too_long) => {
                work.abort();
                format!("{too_long:#}")
            }
        };
        tracing::error!(
            place = ?self.place,
            by = self.by,
            "Content: a part of the site's pages was left out: {why}"
        );

        None
    }
}

impl Content<'_> {
    /// Puts what `part` gives at `place` of the site's pages. It is drawn with the page and kept with it, the same for
    /// everybody: [`place_for_each_visit`](Self::place_for_each_visit) is for what isn't.
    ///
    /// ```ignore
    /// // A provider's `register`.
    /// app.content().place(Place::AfterEntry, share);
    ///
    /// async fn share(page: ShownPage) -> laravel::Result<Option<Html>> {
    ///     match page.entry().filter(|entry| entry.kind == Kind::Post) {
    ///         Some(post) => Ok(Some(view("share::links", data! { title => post.title, url => page.url() }).render()?)),
    ///         None => Ok(None),
    ///     }
    /// }
    /// ```
    ///
    /// When what it shows is changed, say so with [`redraw_pages`](crate::redraw_pages); when it is right until a moment that is
    /// known beforehand, with [`Part::until`]. What fails, or takes more than three seconds, is left out of the page and told
    /// to the log.
    ///
    /// A site without a theme has no such places, and nothing is asked for.
    pub fn place<F, Fut, P>(&mut self, place: Place, part: F) -> &mut Self
    where
        F: Fn(ShownPage) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<P>> + Send + 'static,
        P: Into<Part>,
    {
        self.registry().site.places.push(Placed {
            place,
            by: std::any::type_name::<F>(),
            draws: Draws::WithThePage(Arc::new(move |page| {
                let part = part(page);
                Box::pin(async move { part.await.map(Into::into) })
            })),
        });
        self
    }

    /// Puts what `part` gives at `place` of the site's pages, and asks for it at every visit: what is another for each visitor,
    /// such as the number of things in their basket.
    ///
    /// The rest of the page is still drawn once. But a page with such a part is made ready anew for every visit, and no browser
    /// and no proxy keeps it: where a script can fetch the same thing, the page stays as quick as any other.
    ///
    /// ```ignore
    /// app.content().place_for_each_visit(Place::Foot, basket);
    ///
    /// async fn basket(_: ShownPage, request: Arc<Request>) -> laravel::Result<Option<Html>> {
    ///     // …
    /// }
    /// ```
    pub fn place_for_each_visit<F, Fut, P>(&mut self, place: Place, part: F) -> &mut Self
    where
        F: Fn(ShownPage, Arc<Request>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<P>> + Send + 'static,
        P: Into<Part>,
    {
        self.registry().site.places.push(Placed {
            place,
            by: std::any::type_name::<F>(),
            draws: Draws::ForEachVisit(Arc::new(move |page, request| {
                let part = part(page, request);
                Box::pin(async move { part.await.map(Into::into) })
            })),
        });
        self
    }
}

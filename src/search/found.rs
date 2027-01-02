//! A search from within an application: what a visitor of a theme finds, for a page or an answer of one's own.

use laravel::time::Timestamp;
use serde::Serialize;
use tokio::task::yield_now;

use crate::brief::Brief;
use crate::kind::Kind;
use crate::path::paths_of;
use crate::registry::Registry;

use super::piece::{self, Piece};
use super::places::{Time, in_a_place};
use super::question::Question;
use super::statement::{Shown, found, shown};

/// How many pages of what was found there are at most. Nobody reads the eleventh, and a program that asks for all of them has
/// the search do its dearest work.
pub(crate) const PAGES: u64 = 10;

/// So many entries one page has, unless it is told another number, and the most that it can have.
const EACH: u64 = 10;
const MOST_OF_EACH: u64 = 20;

/// The most keys that are handed over in one.
const KEYS: u64 = 1_000;

/// Looks for what somebody typed in the entries that are public, as the page of a theme does.
///
/// ```ignore
/// use otwdesign_content::search_for;
///
/// let Some(found) = search_for(&typed).page(1).await? else {
///     // There is no such page.
/// };
/// for result in found.entries {
///     // result.entry.title, result.path, result.piece.marked …
/// }
/// ```
///
/// Every word has to be there. The last one may be the beginning of one, where it has three letters or more, and nothing else of
/// what was typed means anything: `-`, `"` and `*` are between words. Capitals and accents make no difference. Of a text 120
/// characters are looked at, and eight words. Where no entry has them all, the words are tried without their endings.
///
/// It needs the search: see [`ContentServiceProvider::search`](crate::ContentServiceProvider::search).
#[must_use]
pub fn search_for(text: &str) -> SearchFor {
    SearchFor {
        question: Question::of(text),
        kinds: Vec::new(),
        each: EACH,
    }
}

/// A search that is about to be made: see [`search_for`].
///
/// A copy of the application makes up to four at a time in a database, and no more than half as many as it has connections to
/// it. The others wait for a moment, and where too many do [`page`](Self::page) and [`keys`](Self::keys) fail with
/// [`SearchIsBusy`](crate::SearchIsBusy), as they do after a few seconds.
#[derive(Debug, Clone)]
pub struct SearchFor {
    question: Question,
    /// The types that were named. Where that is none, every one is looked in.
    kinds: Vec<Kind>,
    each: u64,
}

impl SearchFor {
    /// Only the entries of `kind`, and of each other type that is named this way. Of a type that isn't searched nothing is
    /// found.
    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kinds.push(kind);
        self
    }

    /// One of the words is enough, and each may be the beginning of one. What has all of them comes first. It is for a page
    /// that has something else to say where nothing has them all.
    #[must_use]
    pub fn any_word(mut self) -> Self {
        self.question = self.question.any();
        self
    }

    /// How many entries one page has: ten unless this says another number, and twenty at most.
    #[must_use]
    pub fn per_page(mut self, entries: u64) -> Self {
        self.each = entries.clamp(1, MOST_OF_EACH);
        self
    }

    /// What was typed, to show it again: on one line, and no more of it than is looked at.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.question.text
    }

    /// The page `number` of what is found, the first of which is 1, with a piece of each text. `None` where there is no such
    /// page: there are ten at most. Where nothing is found the first page is there and has no entries.
    ///
    /// # Errors
    ///
    /// Fails with [`SearchIsBusy`](crate::SearchIsBusy) where there are too many searches at the moment, where the application
    /// has no search, and with the database's error when a statement fails.
    pub async fn page(self, number: u64) -> laravel::Result<Option<SearchResults>> {
        let (kinds, now) = (self.types().await?, laravel::now().timestamp());
        if !(1..=PAGES).contains(&number) {
            return Ok(None);
        }
        if self.question.is_empty() || kinds.is_empty() {
            return Ok((number == 1).then(SearchResults::none));
        }
        let Self { question, each, .. } = self;

        in_a_place(move |time| async move {
            let looks = async {
                let matches = best(&time, question, &kinds, now, PAGES * each).await?;
                let (skip, take) = (usize::try_from((number - 1) * each)?, usize::try_from(each)?);
                let ids: Vec<i64> = matches.ids.iter().copied().skip(skip).take(take).collect();
                let (entries, bodies): (Vec<Brief>, Vec<String>) = shown(&time, &ids, &kinds, now)
                    .await?
                    .into_iter()
                    .map(|Shown { entry, body }| (entry, body))
                    .unzip();
                let paths = paths_of(&entries).await?;

                Ok((matches, entries, bodies, paths))
            };
            let (matches, entries, bodies, mut paths) = time.limits(looks).await?;
            let last_page = matches.total.div_ceil(each).clamp(1, PAGES);
            if number > last_page {
                return Ok(None);
            }
            let mut results = Vec::with_capacity(entries.len());
            for (entry, body) in entries.into_iter().zip(bodies) {
                if let Some(path) = paths.remove(&entry.id) {
                    let piece = piece_of(&matches.question, &entry, &body);
                    results.push(SearchResult { entry, path, piece });
                }
                // A long text takes a moment, and others wait for this thread.
                yield_now().await;
            }

            Ok(Some(SearchResults {
                entries: results,
                total: matches.total,
                page: number,
                last_page,
            }))
        })
        .await
    }

    /// The keys of what is found, the best first, for a page that reads the entries itself. It is one statement, where
    /// something is found.
    ///
    /// # Errors
    ///
    /// Fails as [`page`](Self::page) does.
    pub async fn keys(self) -> laravel::Result<Matches> {
        let (kinds, now) = (self.types().await?, laravel::now().timestamp());
        let question = self.question;
        if question.is_empty() || kinds.is_empty() {
            return Ok(Matches::none(question));
        }

        in_a_place(move |time| async move { time.limits(best(&time, question, &kinds, now, KEYS)).await }).await
    }

    /// The types that are looked in: those that are searched now, whatever was when an entry was written.
    async fn types(&self) -> laravel::Result<Vec<Kind>> {
        let registry = laravel::resolve::<Registry>().await?;
        if registry.search.is_none() {
            return Err(laravel::Error::msg(
                "This application has no search. Give it one with `.search(Search::new())` on the service provider of the \
                 content package, run its migrations, and then `content:search`.",
            ));
        }

        Ok(registry
            .searched()
            .filter(|kind| self.kinds.is_empty() || self.kinds.contains(kind))
            .collect())
    }
}

/// What `question` finds, and where that is nothing, what it finds without the endings of its words.
async fn best(time: &Time, question: Question, kinds: &[Kind], now: Timestamp, most: u64) -> laravel::Result<Matches> {
    let without_endings = question.without_endings();
    for question in std::iter::once(question.clone()).chain(without_endings) {
        let found = found(time, &question, kinds, now, most).await?;
        if let Some(first) = found.first() {
            return Ok(Matches {
                total: first.total.unsigned_abs(),
                ids: found.iter().map(|found| found.id).collect(),
                question,
            });
        }
    }

    Ok(Matches::none(question))
}

/// The piece that is shown of an entry: of its text, or of its excerpt where that alone has the words. One that has them in its
/// title shows its excerpt, or how its text begins.
fn piece_of(question: &Question, entry: &Brief, body: &str) -> Piece {
    piece::piece_of(question, body)
        .or_else(|| piece::piece_of_text(question, &entry.excerpt))
        .unwrap_or_else(|| {
            if entry.excerpt.trim().is_empty() {
                piece::beginning(body)
            } else {
                piece::beginning_of_text(&entry.excerpt)
            }
        })
}

/// A page of what was found: see [`SearchFor::page`].
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct SearchResults {
    /// The entries, the best first.
    pub entries: Vec<SearchResult>,
    /// How many were found in all. It may be more than ten pages have.
    pub total: u64,
    /// The number of this page.
    pub page: u64,
    /// The number of the last one that there is.
    pub last_page: u64,
}

impl SearchResults {
    const fn none() -> Self {
        Self {
            entries: Vec::new(),
            total: 0,
            page: 1,
            last_page: 1,
        }
    }
}

/// An entry that was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct SearchResult {
    /// The entry, without its text.
    pub entry: Brief,
    /// The path it is at, as [`path_of`](crate::path_of) has it, and a post's slug.
    pub path: String,
    /// What is shown of its text.
    pub piece: Piece,
}

/// What was found, by its keys: see [`SearchFor::keys`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Matches {
    /// The keys of the entries, the best first: a thousand at most.
    pub ids: Vec<i64>,
    /// How many were found in all.
    pub total: u64,
    /// The words that found them, which needn't be all that was typed.
    question: Question,
}

impl Matches {
    const fn none(question: Question) -> Self {
        Self {
            ids: Vec::new(),
            total: 0,
            question,
        }
    }

    /// The piece around the words of a text in HTML, such as the body of one of the entries, or how that text begins where it
    /// has none of them.
    #[must_use]
    pub fn piece_of(&self, html: &str) -> Piece {
        piece::piece_of(&self.question, html).unwrap_or_else(|| piece::beginning(html))
    }

    /// `text`, a title say, as HTML with each of the words in a `<mark>`.
    #[must_use]
    pub fn marked(&self, text: &str) -> String {
        piece::marked(&self.question, text)
    }
}

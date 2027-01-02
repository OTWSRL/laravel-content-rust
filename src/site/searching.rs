//! The page that shows what a search found.
//!
//! It is drawn for whoever asks, and kept for nobody: neither here, where there would be as many as people can think of, nor in
//! a browser or a proxy, where others would find what somebody looked for.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;

use laravel::container::Registrar;
use laravel::prelude::Request;
use laravel::view::minijinja::value::Value;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use crate::kind::Kind;
use crate::registry::Registry;
use crate::search::{PAGES, Search, SearchFor, SearchIsBusy, SearchResult, search_for};

use super::address::{page_in, page_of};
use super::drawing::Drawing;
use super::engine::Engine;
use super::facts::Facts;
use super::find::Found;
use super::page::{Listed, Page, What};
use super::record::{Record, nothing};
use super::source::at_its_path;
use super::words::{Words, fill_in};

/// The field that the words are typed in, as WordPress has it, and the one that says which type alone is looked in.
const TEXT: &str = "s";
const TYPE: &str = "type";

/// What the page is called: with nothing that was looked for, with what was found, and where nobody looked.
pub(crate) const SEARCH: &str = "Search";
pub(crate) const RESULTS: &str = "Search results for \u{201c}:text\u{201d}";
pub(crate) const BUSY: &str = "Too many searches at the moment. Try again in a moment.";

/// The most entries on one page of what was found, however many the site has on a page of its lists.
const MOST: u64 = 20;

/// What stands in an address as it is.
const PLAIN: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// What a search does, for whoever has to call it without naming it: see [`Search::switched_on`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Runs {
    /// Gives the application all that a search needs.
    pub(crate) registers: fn(&mut Registrar),
    /// The page that shows what is found.
    pub(crate) finds: for<'a> fn(&'a Facts, Typed) -> Finding<'a>,
    /// What was typed, as it is looked at.
    pub(crate) reads: fn(&str) -> String,
}

type Finding<'a> = Pin<Box<dyn Future<Output = laravel::Result<Found>> + Send + 'a>>;

/// What somebody looks for, as the request says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Typed {
    text: String,
    /// The name of the one type that is asked for.
    kind: Option<String>,
    /// Which page of what was found. 0 where it is none.
    number: u64,
}

impl Typed {
    /// What `query` asks for at `path`, where that is the page of the search. `None` where it looks for nothing, or asks for a
    /// page that no search has: that is an address as any other.
    pub(crate) fn at(path: &str, query: Option<&str>, engine: &Engine) -> Option<Self> {
        engine.addresses.search().filter(|at| *at == path)?;

        Self::of(query).filter(|typed| (1..=PAGES).contains(&typed.number))
    }

    /// What `query` asks for. `None` where no word is in it.
    fn of(query: Option<&str>) -> Option<Self> {
        let text = field(query, TEXT).filter(|text| !text.trim().is_empty())?;

        Some(Self {
            text,
            kind: field(query, TYPE).filter(|name| !name.is_empty()),
            number: page_in(query).unwrap_or(0),
        })
    }
}

/// The first value of the field `name` of a form that was sent in an address. What is no letter in it is a `\u{fffd}`.
fn field(query: Option<&str>, name: &str) -> Option<String> {
    let value = query?
        .split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))?
        .replace('+', " ");

    Some(percent_decode_str(&value).decode_utf8_lossy().into_owned())
}

/// What was looked for, as a page knows it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sought {
    /// As the field of the form shows it again.
    pub(crate) text: String,
    /// The one type that was asked for, where the site has it.
    pub(crate) kind: Option<Kind>,
    /// Whether it wasn't looked for, since there are too many searches at the moment.
    pub(crate) busy: bool,
    /// The piece of each entry that was found, by its key: HTML.
    pub(crate) pieces: BTreeMap<i64, String>,
}

/// The page with the empty form.
pub(crate) fn empty(facts: &Facts) -> Page {
    page(facts, Sought::default(), none())
}

/// The page that shows what is found for `typed`.
///
/// # Errors
///
/// What the database said. That there are too many searches at the moment is a page.
pub(crate) async fn found(facts: &Facts, typed: Typed) -> laravel::Result<Found> {
    let registry = laravel::resolve::<Registry>().await?;

    match registry.search.as_ref().and_then(Search::runs) {
        Some(runs) => (runs.finds)(facts, typed).await,
        None => Ok(Found::Nothing),
    }
}

/// [`found`], where the application has a search.
pub(crate) fn looked_for(facts: &Facts, typed: Typed) -> Finding<'_> {
    Box::pin(look_for(facts, typed))
}

/// What was typed as a search looks at it: on one line, and no more than that.
pub(crate) fn as_it_is_read(typed: &str) -> String {
    search_for(typed).text().to_owned()
}

async fn look_for(facts: &Facts, typed: Typed) -> laravel::Result<Found> {
    let registry = laravel::resolve::<Registry>().await?;
    let kinds = types(&facts.engine, &registry, typed.kind.as_deref());
    let looks = search_for(&typed.text).per_page(facts.settings.per_page.min(MOST));
    let mut sought = Sought {
        text: looks.text().to_owned(),
        kind: kinds.first().copied().filter(|_| typed.kind.is_some()),
        ..Sought::default()
    };
    if kinds.is_empty() {
        // Nothing is of a type that there isn't.
        return Ok(if typed.number == 1 {
            page(facts, sought, none()).into()
        } else {
            Found::Nothing
        });
    }
    let found = match kinds.into_iter().fold(looks, SearchFor::kind).page(typed.number).await {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(Found::Nothing),
        Err(error) if error.is::<SearchIsBusy>() => {
            sought.busy = true;

            return Ok(page(facts, sought, none()).into());
        }
        Err(error) => return Err(error),
    };
    let mut entries = Vec::with_capacity(found.entries.len());
    for SearchResult { entry, path, piece } in found.entries {
        sought.pieces.insert(entry.id, piece.marked);
        entries.extend(at_its_path(facts, entry, &path));
    }
    let list = Listed {
        entries,
        number: found.page,
        last: found.last_page,
        total: found.total,
    };

    Ok(page(facts, sought, list).into())
}

/// The types that are searched and have a page here: all of them, or the one of this name.
fn types(engine: &Engine, registry: &Registry, name: Option<&str>) -> Vec<Kind> {
    registry
        .searched()
        .filter(|kind| engine.addresses.shows(*kind))
        .filter(|kind| name.is_none_or(|name| name == kind.name()))
        .collect()
}

/// A list with nothing in it. The page has one whether anything was looked for or not, so that a template needn't ask.
fn none() -> Listed {
    Listed {
        entries: Vec::new(),
        number: 1,
        last: 1,
        total: 0,
    }
}

fn page(facts: &Facts, sought: Sought, list: Listed) -> Page {
    let at = facts.engine.addresses.search().unwrap_or_default();

    of_it(at, sought, list)
}

/// The page that says what was `sought` at the address `at` and lists what was found.
pub(crate) fn of_it(at: &str, sought: Sought, list: Listed) -> Page {
    Page {
        url: page_of(&address(at, &sought), list.number),
        list: Some(list),
        sought: Some(Arc::new(sought)),
        ..Page::of(What::Search, String::new())
    }
}

/// The address at which what was `sought` is found, without the number of a page.
fn address(at: &str, sought: &Sought) -> String {
    if sought.text.is_empty() {
        return at.to_owned();
    }
    let mut address = format!("{at}?{TEXT}={}", utf8_percent_encode(&sought.text, PLAIN));
    if let Some(kind) = sought.kind {
        address.push_str(&format!("&{TYPE}={}", utf8_percent_encode(kind.name(), PLAIN)));
    }

    address
}

/// What `request`, for a page of the application's own, looks for: where that page is at the address of the search, its form
/// shows the words again too.
pub(crate) async fn typed_on_an_own_page(engine: &Engine, request: &Request) -> laravel::Result<Option<Arc<Sought>>> {
    let is_there = engine.addresses.search().is_some_and(|at| at == request.path());
    let Some(typed) = Typed::of(request.uri().query()).filter(|_| is_there) else {
        return Ok(None);
    };
    let registry = laravel::resolve::<Registry>().await?;
    let Some(runs) = registry.search.as_ref().and_then(Search::runs) else {
        return Ok(None);
    };
    let kind = typed.kind.as_deref().map(|name| types(engine, &registry, Some(name)));

    Ok(Some(Arc::new(Sought {
        text: (runs.reads)(&typed.text),
        kind: kind.and_then(|kinds| kinds.first().copied()),
        ..Sought::default()
    })))
}

/// What the page is called.
pub(crate) fn title(words: &Words, sought: Option<&Sought>) -> String {
    match sought {
        Some(Sought { busy: true, .. }) => words.text(BUSY).into_owned(),
        Some(sought) if !sought.text.is_empty() => fill_in(&words.text(RESULTS), &[("text", sought.text.clone())]),
        _ => words.text(SEARCH).into_owned(),
    }
}

/// `search`, as a template is given it: nothing, where the site has no search.
pub(crate) fn given(drawing: &Drawing) -> Value {
    let Some(at) = drawing.facts.engine.addresses.search() else {
        return nothing();
    };
    let sought = drawing.page.sought.as_deref();
    let text = sought.map_or("", |sought| &sought.text);

    Record::of(
        "`search`",
        text,
        [
            ("url", at.into()),
            ("text", text.into()),
            (
                "type",
                sought
                    .and_then(|sought| sought.kind)
                    .map_or_else(nothing, |kind| kind.name().into()),
            ),
            ("busy", sought.is_some_and(|sought| sought.busy).into()),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_typed_is_read_as_a_form_sends_it() {
        let typed = |query: &str| Typed::of(Some(query)).map(|typed| (typed.text, typed.kind, typed.number));
        let of = |text: &str, kind: Option<&str>, number| Some((text.to_owned(), kind.map(str::to_owned), number));
        for (query, read) in [
            ("s=roses", of("roses", None, 1)),
            (
                "s=roses+in%20water&type=docs&page=3",
                of("roses in water", Some("docs"), 3),
            ),
            ("page=2&x=y&s=%C3%A9t%C3%A9&type=", of("\u{e9}t\u{e9}", None, 2)),
            ("s=a%26type%3Db%2B", of("a&type=b+", None, 1)),
            // The first one counts.
            ("s=one&s=two", of("one", None, 1)),
            // A byte that is no letter, and a sign that is no end of one.
            ("s=a%FFb%", of("a\u{fffd}b%", None, 1)),
            ("s=a&page=0", of("a", None, 0)),
            ("s=a&page=x", of("a", None, 0)),
            ("s=", None),
            ("s=+%20%09", None),
            ("", None),
            ("ss=a&s[]=b&xs=c", None),
        ] {
            assert_eq!(typed(query), read, "{query}");
        }
        assert_eq!(Typed::of(None), None);
    }

    #[test]
    fn the_address_of_a_page_has_what_was_sought_in_it_and_nothing_gets_out_of_it() {
        let at = |text: &str, kind, number| {
            let sought = Sought {
                text: text.to_owned(),
                kind,
                ..Sought::default()
            };

            of_it("/search", sought, Listed { number, ..none() }).url
        };
        assert_eq!(at("", None, 1), "/search");
        assert_eq!(at("roses", None, 1), "/search?s=roses");
        assert_eq!(
            at("a&b=c #\"<\u{e9}", Some(Kind::own("docs")), 2),
            "/search?s=a%26b%3Dc%20%23%22%3C%C3%A9&type=docs&page=2"
        );
        for text in ["a&b=c #\"<\u{e9}", "page=7", "&page=7", "+ %2B"] {
            let url = at(text, None, 3);
            let (_, query) = url.split_once('?').unwrap();
            assert_eq!(
                Typed::of(Some(query)),
                Some(Typed {
                    text: text.to_owned(),
                    kind: None,
                    number: 3
                }),
                "{url}"
            );
        }
    }
}

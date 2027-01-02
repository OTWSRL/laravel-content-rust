//! What is at an address of the site.

use std::sync::Arc;

use laravel::time::ToSpan;

use crate::entry::{Entry, Kind, published};
use crate::path::{self, find_by_path, links_to, path_of};
use crate::reading::find_term;
use crate::registry::Type;
use crate::term::TermKind;
use crate::when::Zone;

use super::address::{FRONT, File, Named, page_of, plain};
use super::engine::Engine;
use super::facts::{Chosen, Facts, Read};
use super::feed::{RSS, feed};
use super::mark;
use super::numbers::{List, Numbers};
use super::page::{Listed, Page, Shown, What};
use super::searching;
use super::sitemap::{TEXT, XML, robots, sitemap};
use super::source::{Database, by_its_slug, in_their_order};
use super::stored;
use super::template_box::chosen_for;
use super::words::Words;

/// What was found.
#[derive(Debug)]
pub(crate) enum Found {
    /// A page to draw.
    Page(Box<Page>),
    /// A file that the site makes itself: what it is, and its text.
    File(&'static str, String),
    /// The page is at another address, and whoever asked is sent there.
    There(String),
    Nothing,
}

impl From<Page> for Found {
    fn from(page: Page) -> Self {
        Self::Page(Box::new(page))
    }
}

/// How long what was read is right where nothing tells of a change: a user has another name, a picture another text, a row was
/// written by hand.
const FOR_TEN_MINUTES: i64 = 10;

/// The site as it is now: what was chosen for it, and its two chosen pages where they are on the site. It has seen `mark`
/// changes, which was asked before this. How many entries its lists have is looked for and kept in `numbers`.
pub(crate) async fn facts(engine: &Arc<Engine>, mark: i64, numbers: Arc<Numbers>) -> laravel::Result<Arc<Facts>> {
    let now = laravel::now().timestamp();
    // Before anything that shows an entry.
    let kinds: Vec<Kind> = engine.types.iter().map(|of| of.kind).collect();
    let planned = mark::next_planned(&kinds, now).await?;
    let old = now.saturating_add(FOR_TEN_MINUTES.minutes())?;
    let definition = engine.theme.definition(&engine.files).map_err(laravel::Error::msg)?;
    let settings = stored::settings().await?;
    let locale = laravel::lang::locale();
    let words = Words::of(&engine.files, &locale).map_err(laravel::Error::msg)?;
    let [front, posts] = chosen([settings.front_page, settings.posts_page]).await?;

    Ok(Arc::new(Facts {
        engine: Arc::clone(engine),
        source: Arc::new(Database(Arc::clone(&engine.names))),
        // One page can't be both: it is the front page then, as in WordPress.
        posts: posts.filter(|posts| front.as_ref().is_some_and(|front| front.id != posts.id)),
        front,
        settings,
        definition,
        words: Arc::new(words),
        locale,
        zone: Zone::of_application(),
        now,
        mark,
        until: planned.map_or(old, |planned| planned.min(old)),
        read: Read::default(),
        numbers,
    }))
}

/// Those of the pages `ids` that are on the site, each at its place.
async fn chosen(ids: [Option<i64>; 2]) -> laravel::Result<[Option<Chosen>; 2]> {
    let asked: Vec<i64> = ids.iter().flatten().copied().collect();
    let on_the_site = links_to(&asked).await?;

    Ok(ids.map(|id| {
        let page = on_the_site.get(&id?).filter(|entry| entry.kind == Kind::Page)?;

        Some(Chosen {
            id: id?,
            title: page.title.clone(),
            path: page.path.clone(),
        })
    }))
}

/// What is asked for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asked<'a> {
    /// The path as it came, and as it reads: see [`plain`](super::address::plain).
    pub(crate) written: &'a str,
    pub(crate) path: &'a str,
    /// Which page of a list: `None` where no list has such a page.
    pub(crate) number: Option<u64>,
}

/// Looks for what is at the address `asked`: what an address says by itself first, and then a page with that path.
pub(crate) async fn at(facts: &Facts, asked: Asked<'_>) -> laravel::Result<Found> {
    let found = look(facts, asked).await?;
    // An address that somebody typed with capitals. What is stored with some is found as it is before this.
    let small = asked.path.to_lowercase();
    if matches!(found, Found::Nothing) && small != asked.path {
        let asked = Asked { path: &small, ..asked };

        return look(facts, asked).await;
    }

    Ok(found)
}

async fn look(facts: &Facts, asked: Asked<'_>) -> laravel::Result<Found> {
    if asked.path == FRONT {
        return front(facts, asked).await;
    }
    if let Some(search) = facts.engine.addresses.the_search(asked.path) {
        // Whoever looks for something there is answered before this: see `serve`.
        return Ok(match asked.number {
            _ if asked.written != search => Found::There(search.to_owned()),
            Some(1) => searching::empty(facts).into(),
            _ => Found::Nothing,
        });
    }
    if let Some(file) = File::at(asked.path) {
        return if asked.written == asked.path {
            written(facts, file).await
        } else {
            Ok(Found::There(asked.path.to_owned()))
        };
    }
    let mut elsewhere = None;
    for named in facts.engine.addresses.named(asked.path) {
        let found = match named {
            Named::Term(kind, slug) => term(facts, asked, kind, &slug).await?,
            Named::Entry(kinds, path) => match find_by_path(&kinds, &path).await? {
                Some(path::Found { entry, path, moved, .. }) => {
                    let there = moved.then(|| moved_to(facts, &entry, &path)).flatten();
                    // A page under others that is at its own slug alone was found where it is.
                    let is_here = |there: &String| plain(there).as_deref() == Some(asked.path);
                    if moved && !there.as_ref().is_some_and(is_here) {
                        // What is here comes before what was here once.
                        elsewhere = elsewhere.or(there);
                        Found::Nothing
                    } else {
                        entry_at(facts, asked, entry, &path).await?
                    }
                }
                None => Found::Nothing,
            },
            Named::List(kind) => archive(facts, asked, kind).await?,
        };
        if !matches!(found, Found::Nothing) {
            return Ok(found);
        }
    }

    Ok(elsewhere.map_or(Found::Nothing, Found::There))
}

/// Where `entry` is, which was asked for at an address that it had once.
fn moved_to(facts: &Facts, entry: &Entry, path: &str) -> Option<String> {
    let address = match &facts.posts {
        Some(posts) if posts.id == entry.id => facts.posts_url()?,
        _ => facts.url_of(entry.kind, entry.id, path),
    };

    (!address.is_empty()).then_some(address)
}

async fn written(facts: &Facts, file: File) -> laravel::Result<Found> {
    Ok(match file {
        File::Feed => Found::File(RSS, feed(facts).await?),
        File::Sitemap(number) => sitemap(facts, number)
            .await?
            .map_or(Found::Nothing, |text| Found::File(XML, text)),
        File::Robots => Found::File(TEXT, robots(facts)),
    })
}

/// `page`, where it was asked for at its own address. Whoever asked for it in another spelling is sent to that one: a page has
/// one address.
fn here(asked: Asked<'_>, address: &str, page: Page) -> Found {
    if asked.written == address {
        page.into()
    } else {
        Found::There(address.to_owned())
    }
}

async fn front(facts: &Facts, asked: Asked<'_>) -> laravel::Result<Found> {
    let Some(chosen) = &facts.front else {
        let posts = Page::of(What::Front, String::new());

        return list(facts, asked, FRONT, posts, List::Of(Kind::Post)).await;
    };
    let page = published(Kind::Page).filter(Entry::id.eq(chosen.id)).get().await?;

    match page.into_iter().next() {
        Some(page) => Ok(here(
            asked,
            FRONT,
            shown(facts, page, What::Front, FRONT.to_owned()).await?,
        )),
        None => Ok(Found::Nothing),
    }
}

/// The page of `entry`, which was asked for at its own path.
async fn entry_at(facts: &Facts, asked: Asked<'_>, entry: Entry, path: &str) -> laravel::Result<Found> {
    if let Some(posts) = facts.posts.as_ref().filter(|posts| posts.id == entry.id) {
        let Some(address) = facts.posts_url() else {
            return Ok(Found::Nothing);
        };
        let page = Page {
            title: Some(posts.title.clone()),
            ..Page::of(What::Posts, String::new())
        };

        return list(facts, asked, &address, page, List::Of(Kind::Post)).await;
    }
    let address = facts.url_of(entry.kind, entry.id, path);
    if address.is_empty() {
        return Ok(Found::Nothing);
    }

    Ok(here(
        asked,
        &address,
        shown(facts, entry, What::Entry, address.clone()).await?,
    ))
}

/// The page that `entry` would have, as somebody types it: its own, or the list of posts where it is the page for those.
pub(crate) async fn preview(facts: &Facts, entry: Entry) -> laravel::Result<Page> {
    let is = |chosen: &Option<Chosen>| chosen.as_ref().is_some_and(|chosen| chosen.id == entry.id);
    if is(&facts.posts) {
        let address = facts.posts_url().unwrap_or_default();
        let asked = Asked {
            written: &address,
            path: &address,
            number: Some(1),
        };
        let page = Page {
            title: Some(entry.title.clone()),
            ..Page::of(What::Posts, String::new())
        };
        if let Found::Page(page) = list(facts, asked, &address, page, List::Of(Kind::Post)).await? {
            return Ok(*page);
        }
    }
    let what = if is(&facts.front) { What::Front } else { What::Entry };
    // Nobody finds a draft, and it has no address.
    let name = match (entry.kind, entry.is_public()) {
        (_, false) => None,
        (Kind::Post, true) => entry.public_slug.clone(),
        (_, true) => path_of(&entry).await?,
    };
    let url = name.map_or_else(String::new, |name| facts.url_of(entry.kind, entry.id, &name));

    shown(facts, entry, what, url).await
}

/// The page of `entry`, with the template that was chosen for it.
async fn shown(facts: &Facts, entry: Entry, what: What, url: String) -> laravel::Result<Page> {
    let template = template_of(facts, &entry).await?;

    Ok(Page {
        title: Some(entry.title.clone()),
        entry: Some(Arc::new(Shown::from(entry))),
        template,
        ..Page::of(what, url)
    })
}

/// The template that somebody chose for `entry`. One that the theme doesn't have any more counts as none.
pub(crate) async fn template_of(facts: &Facts, entry: &Entry) -> laravel::Result<Option<String>> {
    if entry.kind != Kind::Page || facts.definition.templates.is_empty() {
        return Ok(None);
    }
    let chosen = chosen_for(entry.id).await?;

    Ok(chosen.filter(|template| facts.definition.templates.has(template)))
}

async fn term(facts: &Facts, asked: Asked<'_>, kind: TermKind, slug: &str) -> laravel::Result<Found> {
    let (Some(term), Some(address)) = (find_term(kind, slug).await?, facts.engine.addresses.term(kind, slug)) else {
        return Ok(Found::Nothing);
    };
    let posts = List::Under(kind, term.slug.clone());
    let page = Page {
        title: Some(term.name.clone()),
        term: Some(term),
        ..Page::of(What::Term, String::new())
    };

    list(facts, asked, &address, page, posts).await
}

async fn archive(facts: &Facts, asked: Asked<'_>, kind: Kind) -> laravel::Result<Found> {
    let of = facts.engine.types.iter().find(|of| of.kind == kind);
    let (Some(of), Some(address)) = (of, facts.engine.addresses.list(kind)) else {
        return Ok(Found::Nothing);
    };
    let page = Page::of(What::Archive(Type::clone(of)), String::new());
    if facts.stands_under_others(kind) {
        return in_reading_order(facts, asked, address, page, kind).await;
    }

    list(facts, asked, address, page, List::Of(kind)).await
}

/// The page that is asked for of `list`, which is at `address`.
async fn list(facts: &Facts, asked: Asked<'_>, address: &str, page: Page, list: List) -> laravel::Result<Found> {
    let Some(number) = asked.number else {
        return Ok(Found::Nothing);
    };
    let (all, each) = (list.entries(), facts.settings.per_page);
    let mut counted = facts.number_of(&list, &all).await?;
    if number > Listed::pages(counted.entries, each) {
        return Ok(Found::Nothing);
    }
    let before = (number - 1) * each;
    let on_it = (counted.entries - before).min(each);
    let entries = if on_it == 0 {
        Vec::new()
    } else {
        all.clone().limit(each).offset(before).in_brief().await?
    };
    // Something went or came since they were counted, and nobody told of it. The page may be gone with what was on it.
    if u64::try_from(entries.len())? != on_it {
        counted = facts.count(&list, &all).await?;
    }
    let total = counted.entries;
    let last = Listed::pages(total, each);
    if number > last {
        return Ok(Found::Nothing);
    }
    let list = Listed {
        entries: entries
            .into_iter()
            .filter_map(|brief| by_its_slug(facts, brief))
            .collect(),
        number,
        last,
        total,
    };

    Ok(here(
        asked,
        address,
        Page {
            url: page_of(address, number),
            list: Some(list),
            until: Some(counted.until),
            ..page
        },
    ))
}

/// The same for a type whose entries stand under each other: they are listed as one reads them.
async fn in_reading_order(
    facts: &Facts,
    asked: Asked<'_>,
    address: &str,
    page: Page,
    kind: Kind,
) -> laravel::Result<Found> {
    let Some(number) = asked.number else {
        return Ok(Found::Nothing);
    };
    let each = facts.settings.per_page;
    let mut tree = facts.tree(kind).await?;
    let mut entries = in_their_order(kind, &tree.page(number, each)).await?;
    // Something went since the tree was read, and nobody told of it. The page may be gone with what was on it.
    if entries.len() != tree.page(number, each).len() {
        tree = facts.tree_as_it_is(kind).await?;
        entries = in_their_order(kind, &tree.page(number, each)).await?;
    }
    let total = u64::try_from(tree.len())?;
    let last = Listed::pages(total, each);
    if number > last {
        return Ok(Found::Nothing);
    }
    let list = Listed {
        entries,
        number,
        last,
        total,
    };

    Ok(here(
        asked,
        address,
        Page {
            url: page_of(address, number),
            list: Some(list),
            ..page
        },
    ))
}

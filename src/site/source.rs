//! Where what a page shows is read: a question for each sort of things, however many of them a page has.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;

use laravel::db::{self, AssertSqlSafe, Builder, col};
use otwdesign_admin::{Attachment, Library};

use crate::brief::Brief;
use crate::entry::{Entry, Kind, TABLE, published};
use crate::menus::{Menus, at_the_places, first_pages};
use crate::path::tree_of;
use crate::reading::{self, Filed, Term, filed_by_key, post_counts};
use crate::term::TERMS;

use super::drawing::Filing;
use super::engine::Names;
use super::facts::Facts;
use super::html::first_words;
use super::page::{Listing, Shown};
use super::tree::{Node, Tree};

/// How much of a text is read for its first words, in characters. Where it isn't enough the whole text is.
const START: i64 = 8_000;

/// How many files the library is asked for at once.
const FILES: usize = 200;

/// The entries a template asks for: `latest(3, category="news")`, and `latest(6, type="page", parent=entry)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Latest {
    pub(crate) most: u64,
    pub(crate) kind: Kind,
    pub(crate) category: Option<String>,
    pub(crate) tag: Option<String>,
    /// Those right below this one, of a type whose entries stand under each other.
    pub(crate) parent: Option<i64>,
}

/// What is read, once it is there.
pub(crate) type Reading<'a, T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send + 'a>>;

/// Where the answers come from: the site's database, or a site that is made up to see how a theme draws it.
pub(crate) trait Source: Send + Sync {
    /// The names of the users `ids`. Whoever is gone has none.
    fn authors(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>>;

    /// What each of the posts `ids` is filed under.
    fn filing(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, Arc<Filing>>>;

    /// What the categories and tags `ids` say about themselves.
    fn descriptions(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>>;

    /// The files of the library with these ids that visitors may see.
    fn pictures(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, Arc<Attachment>>>;

    /// The texts of the entries `ids`, which this page has from a list of public ones.
    fn bodies(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>>;

    /// The first words of the texts of `ids`.
    fn summaries(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>>;

    /// The public entry before `shown`, and the one behind it.
    fn beside<'a>(&'a self, facts: &'a Facts, shown: &'a Shown) -> Reading<'a, [Option<Listing>; 2]>;

    /// All public entries of `kind` as they stand under each other.
    fn tree<'a>(&'a self, facts: &'a Facts, kind: Kind) -> Reading<'a, Tree>;

    /// What `latest(..)` gives a template.
    fn latest<'a>(&'a self, facts: &'a Facts, latest: &'a Latest) -> Reading<'a, Vec<Listing>>;

    /// Every category that has posts, or has one below it that does, each behind the one it is under.
    fn categories(&self) -> Reading<'_, Vec<(Term, usize)>>;

    /// The `most` tags that the most posts have.
    fn tags(&self, most: u64) -> Reading<'_, Vec<Term>>;

    /// The menus that the pages show, by their places. One that has none isn't among them.
    fn menus<'a>(&'a self, facts: &'a Facts) -> Reading<'a, Menus>;
}

/// The site's database, and who finds its users' names there.
pub(crate) struct Database(pub(crate) Names);

impl Source for Database {
    fn authors(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        (self.0)(ids)
    }

    fn filing(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, Arc<Filing>>> {
        let links =
            |links: Vec<reading::TermLink>| links.into_iter().map(|link| (link.id, link.name, link.slug)).collect();

        Box::pin(async move {
            Ok(filed_by_key(&ids)
                .await?
                .into_iter()
                .map(|(id, Filed { categories, tags })| {
                    let filing = Filing {
                        categories: links(categories),
                        tags: links(tags),
                    };

                    (id, Arc::new(filing))
                })
                .collect())
        })
    }

    fn descriptions(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        Box::pin(async move {
            let said: Vec<(i64, String)> = db::table(TERMS)
                .filter(col("tag_id").is_in(ids))
                .select(["tag_id", "description"])
                .get()
                .await?;

            Ok(said.into_iter().collect())
        })
    }

    fn pictures(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, Arc<Attachment>>> {
        Box::pin(async move {
            let mut pictures = BTreeMap::new();
            for ids in ids.chunks(FILES) {
                let found = Library::for_visitors(ids).await?;
                pictures.extend(found.into_iter().map(|(id, file)| (id, Arc::new(file))));
            }

            Ok(pictures)
        })
    }

    fn bodies(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        Box::pin(async move {
            let bodies: Vec<(i64, String)> = entries(ids).select(["id", "body"]).get().await?;

            Ok(bodies.into_iter().collect())
        })
    }

    fn summaries(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        Box::pin(async move {
            // In the statement's own words: as a value it has a type that PostgreSQL takes no length in.
            let start = db::raw!(AssertSqlSafe(format!("substr(body, 1, {START})")));
            let starts: Vec<(i64, String)> = entries(ids)
                .select(["id"])
                .add_select([start.alias("start")])
                .get()
                .await?;
            let mut summaries = BTreeMap::new();
            let mut unfinished = Vec::new();
            for (id, start) in starts {
                let said = first_words(&start);
                let is_all_of_it = i64::try_from(start.chars().count()).is_ok_and(|length| length < START);
                if is_all_of_it || said.as_ref().is_some_and(|said| said.ends_with('\u{2026}')) {
                    summaries.insert(id, said.unwrap_or_default());
                } else {
                    unfinished.push(id);
                }
            }
            // A text that begins with a picture written into it, or with a long script.
            if !unfinished.is_empty() {
                for (id, body) in self.bodies(unfinished).await? {
                    summaries.insert(id, first_words(&body).unwrap_or_default());
                }
            }

            Ok(summaries)
        })
    }

    fn beside<'a>(&'a self, facts: &'a Facts, shown: &'a Shown) -> Reading<'a, [Option<Listing>; 2]> {
        Box::pin(async move {
            let Some(shown) = &shown.stored else {
                return Ok([None, None]);
            };
            let beside = published(shown.kind).next_to(shown).await?;

            Ok([beside.older, beside.newer].map(|brief| brief.and_then(|brief| by_its_slug(facts, brief))))
        })
    }

    fn tree<'a>(&'a self, facts: &'a Facts, kind: Kind) -> Reading<'a, Tree> {
        Box::pin(async move {
            Ok(tree_of(kind)
                .await?
                .into_iter()
                .map(|entry| Node {
                    url: facts.url_of(kind, entry.id, &entry.path),
                    id: entry.id,
                    title: entry.title,
                    level: entry.level,
                    updated_at: Some(entry.updated_at),
                })
                .collect())
        })
    }

    fn latest<'a>(&'a self, facts: &'a Facts, latest: &'a Latest) -> Reading<'a, Vec<Listing>> {
        Box::pin(async move {
            if facts.stands_under_others(latest.kind) {
                let tree = facts.tree(latest.kind).await?;
                let first: Vec<&Node> = tree
                    .right_below(latest.parent)
                    .take(usize::try_from(latest.most)?)
                    .collect();

                return in_their_order(latest.kind, &first).await;
            }
            let mut entries = published(latest.kind).limit(latest.most);
            if let Some(category) = &latest.category {
                entries = entries.in_category(category);
            }
            if let Some(tag) = &latest.tag {
                entries = entries.tagged(tag);
            }

            Ok(entries
                .in_brief()
                .await?
                .into_iter()
                .filter_map(|brief| by_its_slug(facts, brief))
                .collect())
        })
    }

    fn categories(&self) -> Reading<'_, Vec<(Term, usize)>> {
        Box::pin(async {
            let all = reading::categories().await?;
            let counts = post_counts(&all.iter().map(|(term, _)| term.id).collect::<Vec<_>>()).await?;
            let mut kept: Vec<(Term, usize)> = Vec::new();
            // From the last one up: what is kept keeps the one it is under, which is the next that stands higher.
            let mut kept_at = 0;
            for (term, depth) in all.into_iter().rev() {
                if counts.contains_key(&term.id) || depth < kept_at {
                    kept_at = depth;
                    kept.push((term, depth));
                }
            }
            kept.reverse();

            Ok(kept)
        })
    }

    fn tags(&self, most: u64) -> Reading<'_, Vec<Term>> {
        Box::pin(reading::tags(most))
    }

    fn menus<'a>(&'a self, facts: &'a Facts) -> Reading<'a, Menus> {
        Box::pin(async {
            let ways = facts.ways();
            let mut menus = if facts.settings.has_menus {
                at_the_places(facts.menu_places(), &ways).await?
            } else {
                Menus::new()
            };
            // Until somebody puts a menu there.
            if let Some(first) = facts.first_place()
                && !menus.contains_key(first)
            {
                menus.insert(first.to_owned(), first_pages(&ways).await?);
            }

            Ok(menus)
        })
    }
}

fn entries(ids: Vec<i64>) -> Builder {
    db::table(TABLE).filter(Entry::id.is_in(ids))
}

/// An entry of a type whose entries stand under no other, where its slug leads to it. One that no address leads to is given to no
/// template: a link to it would lead nowhere.
pub(crate) fn by_its_slug(facts: &Facts, brief: Brief) -> Option<Listing> {
    let slug = brief.public_slug.clone();

    at_its_path(facts, brief, &slug)
}

/// An entry that is found by `path`, where an address leads to it.
pub(crate) fn at_its_path(facts: &Facts, brief: Brief, path: &str) -> Option<Listing> {
    let url = facts.url_of(brief.kind, brief.id, path);

    (!url.is_empty()).then_some(Listing { brief, url })
}

/// The entries of `nodes` of a tree of `kind`, in the order of the tree.
pub(crate) async fn in_their_order(kind: Kind, nodes: &[&Node]) -> laravel::Result<Vec<Listing>> {
    if nodes.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = nodes.iter().map(|node| node.id).collect();
    let mut read: BTreeMap<i64, Brief> = published(kind)
        .filter(Entry::id.is_in(ids))
        .in_brief()
        .await?
        .into_iter()
        .map(|brief| (brief.id, brief))
        .collect();

    Ok(nodes
        .iter()
        .filter_map(|node| {
            Some(Listing {
                brief: read.remove(&node.id)?,
                url: node.url.clone(),
            })
        })
        .collect())
}

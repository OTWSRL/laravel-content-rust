//! Where what a page shows is read: a question for each sort of things, however many of them a page has.

use std::collections::BTreeMap;
use std::sync::Arc;

use laravel::db::{self, AssertSqlSafe, Builder, col};
use otwdesign_admin::{Attachment, Library};

use crate::brief::Brief;
use crate::entry::{Entry, Kind, TABLE, published};
use crate::path::tree_of;
use crate::reading::{self, Filed, Term, filed_by_key, post_counts};
use crate::term::TERMS;

use super::drawing::Filing;
use super::engine::Names;
use super::facts::Facts;
use super::html::first_words;
use super::page::Listing;
use super::tree::{Node, Tree};

/// How much of a text is read for its first words, in characters. Where it isn't enough the whole text is.
const START: i64 = 8_000;

/// How many files the library is asked for at once.
const FILES: usize = 200;

/// The latest entries a template asks for: `latest(3, category="news")`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Latest {
    pub(crate) most: u64,
    pub(crate) kind: Kind,
    pub(crate) category: Option<String>,
    pub(crate) tag: Option<String>,
}

/// Where the answers come from.
#[derive(Clone)]
pub(crate) enum Source {
    /// The site's database.
    Database(Names),
}

impl Source {
    /// The names of the users `ids`. Whoever is gone has none.
    pub(crate) async fn authors(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, String>> {
        let Self::Database(names) = self;

        names(ids).await
    }

    /// What each of the posts `ids` is filed under.
    pub(crate) async fn filing(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, Arc<Filing>>> {
        let links =
            |links: Vec<reading::TermLink>| links.into_iter().map(|link| (link.id, link.name, link.slug)).collect();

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
    }

    /// What the categories and tags `ids` say about themselves.
    pub(crate) async fn descriptions(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, String>> {
        let said: Vec<(i64, String)> = db::table(TERMS)
            .filter(col("tag_id").is_in(ids))
            .select(["tag_id", "description"])
            .get()
            .await?;

        Ok(said.into_iter().collect())
    }

    /// The files of the library with these ids that visitors may see.
    pub(crate) async fn pictures(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, Arc<Attachment>>> {
        let mut pictures = BTreeMap::new();
        for ids in ids.chunks(FILES) {
            let found = Library::for_visitors(ids).await?;
            pictures.extend(found.into_iter().map(|(id, file)| (id, Arc::new(file))));
        }

        Ok(pictures)
    }

    /// The texts of the entries `ids`, which this page has from a list of public ones.
    pub(crate) async fn bodies(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, String>> {
        let bodies: Vec<(i64, String)> = entries(ids).select(["id", "body"]).get().await?;

        Ok(bodies.into_iter().collect())
    }

    /// The first words of the texts of `ids`.
    pub(crate) async fn summaries(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, String>> {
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
    }

    /// The public entry before `shown`, and the one behind it.
    pub(crate) async fn beside(&self, facts: &Facts, shown: &Entry) -> laravel::Result<[Option<Listing>; 2]> {
        let beside = published(shown.kind).next_to(shown).await?;

        Ok([beside.older, beside.newer].map(|brief| brief.map(|brief| by_its_slug(facts, brief))))
    }

    /// All public entries of `kind` as they stand under each other.
    pub(crate) async fn tree(&self, facts: &Facts, kind: Kind) -> laravel::Result<Tree> {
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
    }

    /// What `latest(..)` gives a template.
    pub(crate) async fn latest(&self, facts: &Facts, latest: &Latest) -> laravel::Result<Vec<Listing>> {
        if facts.stands_under_others(latest.kind) {
            let tree = facts.tree(latest.kind).await?;
            let first: Vec<&Node> = tree.top().take(usize::try_from(latest.most)?).collect();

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
            .map(|brief| by_its_slug(facts, brief))
            .collect())
    }

    /// Every category that has posts, or has one below it that does, each behind the one it is under.
    pub(crate) async fn categories(&self) -> laravel::Result<Vec<(Term, usize)>> {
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
    }

    /// The `most` tags that the most posts have.
    pub(crate) async fn tags(&self, most: u64) -> laravel::Result<Vec<Term>> {
        reading::tags(most).await
    }
}

fn entries(ids: Vec<i64>) -> Builder {
    db::table(TABLE).filter(Entry::id.is_in(ids))
}

/// An entry of a type whose entries stand under no other, where its slug leads to it.
pub(crate) fn by_its_slug(facts: &Facts, brief: Brief) -> Listing {
    Listing {
        url: facts.url_of(brief.kind, brief.id, &brief.public_slug),
        brief,
    }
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

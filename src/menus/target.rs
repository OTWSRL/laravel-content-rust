//! What an item of a menu leads to, as the screen shows it: what it is called, where it is on the site, or why it isn't there.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use laravel::db::{self, Builder, Json, col};
use laravel::prelude::Request;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::Value;

use crate::actor::Actor;
use crate::entry::{Entry, Kind, Loose, Status, TABLE, known_as};
use crate::form::called;
use crate::hidden::Place;
use crate::path::Step;
use crate::reading::tags_with_a_page;
use crate::registry::{Registry, Type};
use crate::rules::Standing;
use crate::screen::found_at;
use crate::site::FRONT;
use crate::term::{self, TAGS, TERMS, TermKind};

use super::eyes::Eyes;
use super::item::{Leads, Ways};
use super::menu::ways;

/// What one request of the screen goes by: who looks, and what there is on the site.
pub(super) struct Look {
    pub(super) registry: Arc<Registry>,
    pub(super) ways: Ways,
    pub(super) eyes: Eyes,
    pub(super) now: Timestamp,
}

impl Look {
    pub(super) async fn of(request: &Request) -> laravel::Result<Self> {
        let registry: Arc<Registry> = laravel::resolve::<Registry>().await?.into();

        Ok(Self {
            ways: ways(&registry).await?,
            eyes: Eyes::of(&Actor::of(request)?, &registry).await?,
            now: laravel::now().timestamp(),
            registry,
        })
    }
}

/// Something that an item leads to, or can lead to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(super) struct Target {
    /// What a save is told of it: these three.
    pub(super) leads_to: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) of: Option<String>,
    /// What it is: `Page`, `Category`.
    pub(super) sort: String,
    /// `None` where whoever looks isn't shown it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) title: Option<String>,
    /// Its address. `None` where it isn't on the site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) url: Option<String>,
    /// Why it isn't there: in a word or two, and as the end of a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) state: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) why: Option<String>,
}

const NOT_ON_THE_SITE: &str = "Not on the site";

impl Target {
    fn new(leads_to: &'static str, sort: impl Into<String>) -> Self {
        Self {
            leads_to,
            sort: sort.into(),
            ..Self::default()
        }
    }

    fn called(self, title: impl Into<String>) -> Self {
        Self {
            title: Some(title.into()),
            ..self
        }
    }

    /// Where it is, or the reason why it is nowhere.
    fn at(self, url: Option<String>, why_not: &str) -> Self {
        match url {
            Some(_) => Self { url, ..self },
            None => self.hidden(NOT_ON_THE_SITE, why_not),
        }
    }

    fn hidden(self, state: &'static str, why: impl Into<String>) -> Self {
        Self {
            state: Some(state),
            why: Some(why.into()),
            ..self
        }
    }

    /// An entry, a category or a tag that isn't there any more.
    pub(super) fn gone(leads: &Leads) -> Self {
        let sort = match leads {
            Leads::Term(_) => "Category or tag",
            _ => "Content",
        };

        Self {
            id: leads.target(),
            ..Self::new(leads.name(), sort)
        }
        .hidden("Deleted", "it was deleted")
    }

    /// What a row of the table leads to that this version doesn't know.
    pub(super) fn unknown() -> Self {
        Self::new("unknown", "Unknown").hidden("Unknown", "this version of the site doesn't know what it leads to")
    }

    pub(super) fn front(look: &Look) -> Self {
        Self::new(Leads::Front.name(), "Front page")
            .called(look.ways.home.clone())
            .at(Some(FRONT.to_owned()), "")
    }

    pub(super) fn posts(look: &Look) -> Self {
        let target = Self::new(Leads::Posts.name(), "Latest posts");
        match &look.ways.posts {
            Some((title, url)) => target.called(title.clone()).at(Some(url.clone()), ""),
            None if look.ways.front.is_some() => target.called("Latest posts").at(
                None,
                "the homepage is a page, and no page was chosen for the latest posts",
            ),
            None => target
                .called("Latest posts")
                .at(None, "the site has no page with the latest posts"),
        }
    }

    /// The list of all entries of the type with the key `key`.
    pub(super) fn list(key: &str, look: &Look) -> Self {
        let its = look.registry.types().iter().find(|of_type| of_type.kind.name() == key);
        let (title, url) = match look.ways.list(key) {
            Some((title, url)) => (title, Some(url)),
            None => (its.map_or(key, |of_type| &*of_type.label).to_owned(), None),
        };

        Self {
            of: Some(key.to_owned()),
            ..Self::new("list", "List")
        }
        .called(title)
        .at(url, "the site has no page with all of these")
    }

    /// A link of one's own, or a word that leads nowhere itself. What it is called is the item's.
    pub(super) fn link(address: &str) -> Self {
        let target = Self::new("link", if address.is_empty() { "Heading" } else { "Custom Link" });
        match super::link::kept(address) {
            Ok(kept) => Self {
                url: Some(kept).filter(|kept| !kept.is_empty()),
                ..target
            },
            Err(_) => target.hidden(NOT_ON_THE_SITE, "its address is none that a menu has"),
        }
    }
}

/// An entry as the screen reads it, whatever something else wrote into its row.
#[derive(db::FromRow)]
pub(super) struct Read {
    id: i64,
    r#type: Loose<String>,
    title: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    parent_id: Loose<Option<i64>>,
    public_slug: Loose<Option<String>>,
    known: Loose<bool>,
}

/// `entries` with what is read of each.
pub(super) fn columns(entries: Builder) -> Builder {
    entries
        .select([
            "id",
            "type",
            "title",
            "status",
            "trashed_status",
            "author_id",
            "published_at",
            "parent_id",
            "public_slug",
        ])
        .add_select([known_as()])
}

/// The entries `ids`, by their keys. One that isn't there has no place in the answer.
pub(super) async fn entries_by_key(ids: BTreeSet<i64>, look: &Look) -> laravel::Result<BTreeMap<i64, Target>> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let ids: Vec<i64> = ids.into_iter().collect();
    let read = columns(db::table(TABLE).filter(Entry::id.is_in(ids))).get().await?;

    Ok(entries(read, look)
        .await?
        .into_iter()
        .filter_map(|target| Some((target.id?, target)))
        .collect())
}

/// What each of `read` is to a menu, in the same order.
pub(super) async fn entries(read: Vec<Read>, look: &Look) -> laravel::Result<Vec<Target>> {
    let mut places = BTreeMap::new();
    for of_type in look.registry.types() {
        places.extend(places_of(of_type, &read, look).await?);
    }

    Ok(read
        .iter()
        .map(|row| row.target(places.remove(&row.id), look))
        .collect())
}

/// Where a visitor finds those of `read` that are public and of this type, or why none does.
async fn places_of(of_type: &Type, read: &[Read], look: &Look) -> laravel::Result<BTreeMap<i64, Place>> {
    let public: Vec<Step> = read
        .iter()
        .filter(|row| row.kind() == Some(of_type.kind) && row.standing().is_public(look.now))
        .filter_map(|row| {
            Some(Step {
                id: row.id,
                parent_id: row.parent_id.0,
                public_slug: row.public_slug.0.clone()?,
            })
        })
        .collect();
    if public.is_empty() {
        return Ok(BTreeMap::new());
    }

    found_at(of_type, public, true, look.now).await
}

impl Read {
    fn kind(&self) -> Option<Kind> {
        Kind::named(&self.r#type.0)
    }

    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }

    fn target(&self, place: Option<Place>, look: &Look) -> Target {
        let of_type = self.kind().and_then(|kind| look.registry.of(kind));
        let Some(of_type) = of_type else {
            return self
                .of_sort("Content")
                .hidden(NOT_ON_THE_SITE, "this site doesn't have its type any more");
        };
        let (kind, standing) = (of_type.kind, self.standing());
        let target = self.of_sort(&of_type.singular);
        let Some(editing) = look
            .eyes
            .editing(kind)
            .filter(|editing| editing.sees(&standing, look.now))
        else {
            return target.hidden("Not published", "it isn't published");
        };
        let target = target.called(called(&self.title.0));
        if !standing.is_public(look.now) {
            let (state, why) = match standing.status {
                Status::Draft | Status::Unknown => ("Draft", "it is a draft"),
                Status::Pending => ("Pending", "it waits for a review"),
                Status::Publish => ("Scheduled", "it is scheduled for later"),
                Status::Trash => ("Trash", "it is in the Trash"),
            };

            return target.hidden(state, why);
        }

        match place {
            Some(Ok(path)) => target.at(
                look.ways.entry(kind, self.id, &path),
                "its type has no page on this site",
            ),
            Some(Err(why)) => target.hidden(NOT_ON_THE_SITE, why.said(editing, look.now)),
            None => target.hidden(NOT_ON_THE_SITE, "it has no address until it is saved"),
        }
    }

    fn of_sort(&self, sort: &str) -> Target {
        Target {
            id: Some(self.id),
            ..Target::new(Leads::Entry(self.id).name(), sort)
        }
    }
}

/// A category or a tag as the screen reads it.
#[derive(Debug, Clone)]
pub(super) struct Term {
    pub(super) id: i64,
    pub(super) kind: TermKind,
    pub(super) name: String,
    /// `None` for one that has no address yet, since something else made it.
    pub(super) slug: Option<String>,
}

/// The categories and tags `ids`, by their keys. What isn't there, and a tag of the application's own, has no place in the
/// answer.
pub(super) async fn terms_by_key(ids: BTreeSet<i64>, look: &Look) -> laravel::Result<BTreeMap<i64, Target>> {
    #[derive(db::FromRow)]
    struct Row {
        id: i64,
        r#type: Loose<Option<String>>,
        name: Loose<Json<Value>>,
        kind: Loose<Option<String>>,
        slug: Loose<Option<String>>,
    }

    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let ids: Vec<i64> = ids.into_iter().collect();
    let rows: Vec<Row> = db::table(TAGS)
        .left_join(TERMS, col("content_terms.tag_id").eq(col("tags.id")))
        .filter(col("tags.id").is_in(ids))
        .select([
            "tags.id",
            "tags.type",
            "tags.name",
            "content_terms.kind",
            "content_terms.slug",
        ])
        .get()
        .await?;
    let locale = term::locale();
    let read = rows
        .into_iter()
        .filter_map(|row| {
            let kind = TermKind::named(row.r#type.0.as_deref()?)?;
            let is_kept = row.kind.0.as_deref() == Some(kind.name());

            Some(Term {
                id: row.id,
                kind,
                name: term::called(&row.name.0.0, &locale),
                slug: row.slug.0.filter(|_| is_kept),
            })
        })
        .collect();

    Ok(terms(read, look)
        .await?
        .into_iter()
        .filter_map(|target| Some((target.id?, target)))
        .collect())
}

/// What each of `read` is to a menu, in the same order.
pub(super) async fn terms(read: Vec<Term>, look: &Look) -> laravel::Result<Vec<Target>> {
    let tags = read
        .iter()
        .filter(|term| term.kind == TermKind::Tag)
        .map(|term| term.id);
    let with_a_page = tags_with_a_page(tags.collect()).await?;
    let has_a_page = |term: &Term| term.kind == TermKind::Category || with_a_page.contains(&term.id);

    Ok(read
        .into_iter()
        .map(|term| {
            let sort = match term.kind {
                TermKind::Category => "Category",
                TermKind::Tag => "Tag",
            };
            let target = Target {
                id: Some(term.id),
                ..Target::new(Leads::Term(term.id).name(), sort)
            };
            let has_a_page = has_a_page(&term);
            if !has_a_page && !look.eyes.every_tag {
                return target.hidden(NOT_ON_THE_SITE, "it has no page yet");
            }
            let target = target.called(term.name);
            let Some(slug) = term.slug else {
                return target.hidden(NOT_ON_THE_SITE, "it has no address until it is opened and saved");
            };
            if !has_a_page {
                return target.hidden(NOT_ON_THE_SITE, "no published post has this tag yet");
            }

            target.at(look.ways.term(term.kind, &slug), "this site has no pages for these")
        })
        .collect())
}

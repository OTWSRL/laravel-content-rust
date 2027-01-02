//! What the boxes beside a menu offer: `GET {admin}/nav-menus/choices`.
//!
//! Somebody is offered what the lists of the admin show them, the Trash left out, and of a type whose list they may not open
//! what is on the site.

use laravel::db::{self, Builder, col};
use laravel::prelude::{Json, Request};
use otwdesign_admin::{authorize, look_in_turn, searched};
use serde::Serialize;
use serde_json::Value;

use crate::capability::EDIT_THEME_OPTIONS;
use crate::entry::{Entry, Kind, Loose, Status, TABLE, not_in_the_column, of_kind, public_now, shown_to, stands};
use crate::reading::{self, addressed_tags};
use crate::registry::Type;
use crate::term::{self, Category, TermKind, name_holds, name_in_small_letters};
use crate::terms::counted;

use super::target::{self, Look, Target, Term, columns};

/// How many of all there are on one page. WordPress's own numbers, this and the next two.
const ON_A_PAGE: u64 = 50;
/// How many of the latest.
const LATEST: u64 = 15;
/// How many of the most used categories or tags.
const MOST_USED: usize = 10;
/// How many a search gives.
const FOUND: u64 = 20;
/// How many characters are typed before anything is looked for. WordPress's own number too.
const LEAST: usize = 2;

/// The name that a search is sent with, where the boxes of the admin's forms send the key of their field.
const SEARCHED: &str = "choices";

/// Which box asks, and for what of it.
#[laravel::query]
struct Asked {
    /// The type whose entries it offers, by its key.
    of: Option<String>,
    /// `category` or `tag`, for the two boxes with those.
    terms: Option<String>,
    /// `all`, or nothing for the latest and the most used.
    show: Option<String>,
    page: Option<u32>,
    /// That something is looked for: [`searched`] says what.
    lookup: Option<String>,
}

/// What a box shows.
#[derive(Debug, Default, Serialize)]
pub(super) struct Offered {
    choices: Vec<Choice>,
    /// Which page of all there are this is, and how many pages there are.
    page: u64,
    pages: u64,
}

#[derive(Debug, Serialize)]
struct Choice {
    #[serde(flatten)]
    target: Target,
    /// How many categories stand above this one.
    #[serde(skip_serializing_if = "is_at_the_top")]
    depth: usize,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde hands it over so")]
const fn is_at_the_top(depth: &usize) -> bool {
    *depth == 0
}

impl From<Target> for Choice {
    fn from(target: Target) -> Self {
        Self { target, depth: 0 }
    }
}

impl Offered {
    fn of(targets: Vec<Target>) -> Self {
        Self {
            choices: targets.into_iter().map(Choice::from).collect(),
            page: 1,
            pages: 1,
        }
    }

    /// The same as the page `page` of `all`.
    fn on_page(self, page: u64, all: u64) -> Self {
        Self {
            page,
            pages: all.div_ceil(ON_A_PAGE).max(1),
            ..self
        }
    }
}

/// What a box is to show.
#[derive(Debug, Clone)]
enum Show {
    /// The latest entries, or the most used categories or tags.
    First,
    All(u64),
    Found(String),
}

pub(super) async fn choices(request: Request) -> laravel::Result<Json<Offered>> {
    authorize(&request, EDIT_THEME_OPTIONS).await?;
    let asked = request.query::<Asked>().await?;
    let show = match searched(&request, SEARCHED) {
        Some(typed) if typed.chars().count() >= LEAST => Show::Found(typed),
        // Too short, or a text that nothing is called.
        _ if asked.lookup.is_some() => return Ok(Json(Offered::default())),
        _ if asked.show.as_deref() == Some("all") => Show::All(asked.page.unwrap_or(1).max(1).into()),
        _ => Show::First,
    };
    let look = Look::of(&request).await?;
    let kind = asked.of.as_deref().and_then(Kind::named);
    let of_type = kind.and_then(|kind| look.registry.of(kind)).cloned();
    let terms = asked.terms.as_deref().and_then(|name| {
        [TermKind::Category, TermKind::Tag]
            .into_iter()
            .find(|kind| kind.noun().0 == name)
    });

    let offered = match (of_type, terms) {
        // The one of these that an index answers.
        (Some(of_type), _) if matches!(show, Show::First) => of_a_type(&of_type, &show, &look).await?,
        // No index has the titles and the names: every one there is, is read.
        (Some(of_type), _) => look_in_turn(&request, async move { of_a_type(&of_type, &show, &look).await }).await?,
        (None, Some(TermKind::Category)) => {
            look_in_turn(&request, async move { categories(&show, &look).await }).await?
        }
        (None, Some(TermKind::Tag)) => look_in_turn(&request, async move { tags(&show, &look).await }).await?,
        (None, None) => laravel::abort!(404),
    };

    Ok(Json(offered))
}

/// The entries of a type that somebody is offered.
fn entries_offered(of_type: &Type, look: &Look) -> Builder {
    let kind = of_type.kind;
    let Some(editing) = look.eyes.editing(kind).filter(|editing| editing.own) else {
        return db::table(TABLE).filter(public_now(kind, look.now));
    };
    let entries = db::table(TABLE).filter(of_kind(kind) & !stands(Status::Trash));

    match shown_to(editing.sight(), look.now) {
        Some(theirs) => entries.filter(theirs),
        None => entries,
    }
}

async fn of_a_type(of_type: &Type, show: &Show, look: &Look) -> laravel::Result<Offered> {
    let offered = entries_offered(of_type, look);
    let by_title = |entries: Builder| columns(entries).order_by(Entry::title.asc()).order_by(Entry::id.asc());
    let (asked, page) = match show {
        Show::First => {
            let latest = columns(offered)
                .order_by(Entry::published_at.desc())
                .order_by(Entry::id.desc())
                .limit(LATEST);

            (latest, None)
        }
        Show::All(page) => {
            let all = offered.clone().count().await?;

            (by_title(offered).for_page(*page, ON_A_PAGE), Some((*page, all)))
        }
        // The framework escapes `%`, `_` and its escape character: what was typed is text.
        Show::Found(typed) => (
            by_title(offered.filter(Entry::title.contains(typed))).limit(FOUND),
            None,
        ),
    };
    let read = match asked.get().await {
        Ok(read) => read,
        // What was typed is text that the column can't hold: no title has it.
        Err(error) if matches!(show, Show::Found(_)) && not_in_the_column(&error) => Vec::new(),
        Err(error) => return Err(error),
    };
    let offered = Offered::of(target::entries(read, look).await?);

    Ok(match page {
        Some((page, all)) => offered.on_page(page, all),
        None => offered,
    })
}

/// Of the categories somebody is offered all: each has a page on the site from the start. They are read whole, as their tree is.
async fn categories(show: &Show, look: &Look) -> laravel::Result<Offered> {
    let tree = term::tree().await?;
    let all: Vec<&Category> = tree.0.iter().collect();
    let some = |categories: &[&Category]| {
        let read = categories.iter().map(|category| Term::from(*category)).collect();

        async move { target::terms(read, look).await }
    };
    match show {
        Show::First => {
            let posts = counted(&all.iter().map(|category| category.id).collect::<Vec<_>>()).await?;
            let mut used: Vec<&Category> = all
                .into_iter()
                .filter(|category| posts.contains_key(&category.id))
                .collect();
            // The order of the others stays, where two have as many.
            used.sort_by_key(|category| std::cmp::Reverse(posts.get(&category.id).copied()));
            used.truncate(MOST_USED);

            Ok(Offered::of(some(&used).await?))
        }
        Show::All(page) => {
            let before = usize::try_from((page - 1).saturating_mul(ON_A_PAGE)).unwrap_or(usize::MAX);
            let on_it = usize::try_from(ON_A_PAGE).unwrap_or(usize::MAX);
            let of_the_page: Vec<&Category> = all.iter().copied().skip(before).take(on_it).collect();
            let choices = some(&of_the_page)
                .await?
                .into_iter()
                .zip(&of_the_page)
                .map(|(target, category)| Choice {
                    target,
                    depth: category.depth,
                })
                .collect();
            let offered = Offered {
                choices,
                ..Offered::default()
            };

            Ok(offered.on_page(*page, u64::try_from(all.len())?))
        }
        Show::Found(typed) => {
            let typed = typed.to_lowercase();
            let most = usize::try_from(FOUND).unwrap_or(usize::MAX);
            let holds = |category: &&Category| category.name.to_lowercase().contains(&typed);
            let found: Vec<&Category> = all.into_iter().filter(holds).take(most).collect();

            Ok(Offered::of(some(&found).await?))
        }
    }
}

impl From<&Category> for Term {
    fn from(category: &Category) -> Self {
        Self {
            id: category.id,
            kind: TermKind::Category,
            name: category.name.clone(),
            slug: Some(category.slug.clone()),
        }
    }
}

/// Of the tags somebody who is shown them all is offered all, and anybody else those that are on the site.
async fn tags(show: &Show, look: &Look) -> laravel::Result<Offered> {
    #[derive(db::FromRow)]
    struct Row {
        id: i64,
        name: Loose<db::Json<Value>>,
        slug: Loose<Option<String>>,
    }

    let (rows, page) = match show {
        Show::First => {
            let used = reading::tags(u64::try_from(MOST_USED)?).await?;
            let used = used.into_iter().map(|tag| Term {
                id: tag.id,
                kind: TermKind::Tag,
                name: tag.name,
                slug: Some(tag.slug),
            });

            return Ok(Offered::of(target::terms(used.collect(), look).await?));
        }
        Show::All(page) => {
            let offered = addressed_tags(!look.eyes.every_tag);
            let all = offered.clone().count().await?;

            (offered.for_page(*page, ON_A_PAGE), Some((*page, all)))
        }
        Show::Found(typed) => {
            let found = addressed_tags(!look.eyes.every_tag).filter(name_holds(typed));

            (found.limit(FOUND), None)
        }
    };
    let rows: Vec<Row> = rows
        .select(["tags.id", "tags.name", "content_terms.slug"])
        .order_by(name_in_small_letters().asc())
        .order_by(col("tags.id").asc())
        .get()
        .await?;
    let locale = term::locale();
    let read = rows
        .into_iter()
        .map(|row| Term {
            id: row.id,
            kind: TermKind::Tag,
            name: term::called(&row.name.0.0, &locale),
            slug: row.slug.0,
        })
        .collect();
    let offered = Offered::of(target::terms(read, look).await?);

    Ok(match page {
        Some((page, all)) => offered.on_page(page, all),
        None => offered,
    })
}

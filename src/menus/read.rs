//! What the menus have on the site at one moment, read for its pages.
//!
//! One statement reads the menus of all places with what each item leads to, by its key. A second one is asked where an entry
//! in them stands under another, whose slug is in its address too.

use std::collections::BTreeMap;

use laravel::db::{self, Condition, Driver, Json, Source, col};
use serde_json::Value;

use crate::entry::{Kind, Loose, TABLE, driver, public_at};
use crate::path::{self, is_a_part, links_to};
use crate::reading::on_the_site;
use crate::term::{self, TermKind, called};

use super::item::{Item, Leads, Menus, Ways};
use super::link;
use super::outline::{end_below, without};
use super::places::FIRST_PAGES;
use super::stored::{ITEMS, PLACES};

/// A place and an item of its menu, with what was found of what the item leads to. A menu without an item is one row with
/// nothing but its place.
#[derive(Debug, Clone, Default, db::FromRow)]
struct Row {
    place: String,
    level: Option<i32>,
    leads_to: Option<String>,
    target_id: Option<i64>,
    of_type: Option<String>,
    words: Option<String>,
    address: Option<String>,
    new_tab: Option<bool>,
    /// The entry, where it is public.
    entry_type: Option<String>,
    entry_title: Option<String>,
    entry_slug: Option<String>,
    entry_parent: Option<i64>,
    /// The category or the tag, where it has a page.
    term_kind: Option<String>,
    term_names: Loose<Option<Json<Value>>>,
    term_slug: Option<String>,
}

/// The items of the menu at each of `places` that has one.
pub(crate) async fn at_the_places(places: Vec<String>, ways: &Ways) -> laravel::Result<Menus> {
    if places.is_empty() {
        return Ok(Menus::new());
    }
    let rows: Vec<Row> = rows_of(places).get().await?;
    let under_others: Vec<i64> = rows
        .iter()
        .filter(|row| row.entry_parent.is_some())
        .filter_map(|row| row.target_id)
        .collect();
    let paths = links_to(&under_others).await?;
    let paths = paths.into_iter().map(|(id, link)| (id, link.path)).collect();

    Ok(on_the_pages(rows, &paths, ways))
}

/// The first pages of the site, as the first place of a theme has them until somebody puts a menu there.
pub(crate) async fn first_pages(ways: &Ways) -> laravel::Result<Vec<Item>> {
    let pages = path::first_pages(FIRST_PAGES.into()).await?;

    Ok(pages
        .into_iter()
        .filter(|page| is_a_part(&page.public_slug))
        .filter_map(|page| {
            let url = ways.entry(Kind::Page, page.id, &page.public_slug)?;

            Some(Item {
                title: ways.titled(&page.title),
                at: ways.addresses.at(&url),
                url,
                new_tab: false,
                level: 0,
                is_a_category: false,
            })
        })
        .collect())
}

fn rows_of(places: Vec<String>) -> db::Builder {
    let of = |column: &str| col(format!("{ITEMS}.{column}"));
    let leads_to = |what: &str| of("leads_to").eq(what);

    db::table(PLACES)
        .left_join(ITEMS, of("menu_id").eq(col("content_menu_places.menu_id")))
        .left_join(the_entry(), is_the_entry() & leads_to("entry"))
        .left_join(
            db::sub(
                on_the_site(db::table(ITEMS).filter(leads_to("term")).select(["target_id"])),
                "term",
            ),
            col("term.term_id").eq(of("target_id")) & leads_to("term"),
        )
        .filter(col("content_menu_places.place").is_in(places) & col("content_menu_places.menu_id").is_not_null())
        .order_by(col("content_menu_places.place").asc())
        .order_by(of("position").asc())
        .select([
            col("content_menu_places.place").alias("place"),
            of("level").alias("level"),
            of("leads_to").alias("leads_to"),
            of("target_id").alias("target_id"),
            of("of_type").alias("of_type"),
            of("words").alias("words"),
            of("address").alias("address"),
            of("new_tab").alias("new_tab"),
            col("content_entries.type").alias("entry_type"),
            col("content_entries.title").alias("entry_title"),
            col("content_entries.public_slug").alias("entry_slug"),
            col("content_entries.parent_id").alias("entry_parent"),
            col("term.term_kind").alias("term_kind"),
            col("term.term_names").alias("term_names"),
            col("term.term_slug").alias("term_slug"),
        ])
}

/// The entries, for one to be looked up by its key and judged after that. PostgreSQL is told by the statement's form: where
/// nothing was ever counted of the menus, it takes them to be many, and goes through every entry there is.
fn the_entry() -> Source {
    if driver() == Some(Driver::Postgres) {
        return db::raw!(
            "lateral (select id, type, title, public_slug, parent_id, status, trashed_status, published_at, created_at, \
             updated_at from content_entries where id = content_menu_items.target_id offset 0) content_entries"
        )
        .into();
    }

    TABLE.into()
}

fn is_the_entry() -> Condition {
    col("content_entries.id").eq(col("content_menu_items.target_id")) & public_at(laravel::now().timestamp())
}

/// The items that are on the site, of what was read. `paths` are those of the entries that stand under others.
fn on_the_pages(rows: Vec<Row>, paths: &BTreeMap<i64, String>, ways: &Ways) -> Menus {
    let locale = term::locale();
    let mut by_place: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for row in rows {
        by_place.entry(row.place.clone()).or_default().push(row);
    }

    by_place
        .into_iter()
        .map(|(place, rows)| {
            let of_the_menu: Vec<&Row> = rows.iter().filter(|row| row.leads_to.is_some()).collect();
            let found = of_the_menu.iter().map(|row| row.shown(paths, ways, &locale)).collect();
            let levels = of_the_menu
                .iter()
                .map(|row| usize::try_from(row.level.unwrap_or(0)).unwrap_or(0))
                .collect();

            (place, those_there(found, levels))
        })
        .collect()
}

/// The items of `found` that are there, each as high as it stands without the others. A word that leads nowhere is there as
/// long as something below it is.
fn those_there(found: Vec<Option<Item>>, mut levels: Vec<usize>) -> Vec<Item> {
    let mut items: Vec<Option<Item>> = found;
    let stays: Vec<bool> = items.iter().map(Option::is_some).collect();
    levels = without(&levels, |place| stays[place]);
    items.retain(Option::is_some);
    // From the last one up, so that a word above nothing but such words goes with them.
    let mut stays = vec![true; items.len()];
    for place in (0..items.len()).rev() {
        let leads_nowhere = items[place].as_ref().is_some_and(|item| item.url.is_empty());
        let has_some_below = || (place + 1..end_below(&levels, place)).any(|below| stays[below]);
        stays[place] = !leads_nowhere || has_some_below();
    }
    let kept = without(&levels, |place| stays[place]);

    items
        .into_iter()
        .flatten()
        .zip(stays)
        .filter_map(|(item, stays)| stays.then_some(item))
        .zip(kept)
        .map(|(item, level)| Item { level, ..item })
        .collect()
}

impl Row {
    /// The item as the site shows it. `None` where what it leads to isn't there.
    fn shown(&self, paths: &BTreeMap<i64, String>, ways: &Ways, locale: &str) -> Option<Item> {
        let leads = Leads::stored(
            self.leads_to.as_deref()?,
            self.target_id,
            self.of_type.clone(),
            self.address.clone(),
        )?;
        let (title, url) = match &leads {
            Leads::Entry(id) => self.entry(*id, paths, ways)?,
            Leads::Term(_) => {
                let kind = TermKind::named(self.term_kind.as_deref()?)?;
                let names = self.term_names.0.as_ref().map(|names| &names.0)?;

                (called(names, locale), ways.term(kind, self.term_slug.as_deref()?)?)
            }
            Leads::Front => (ways.home.clone(), crate::site::FRONT.to_owned()),
            Leads::Posts => ways.posts.clone()?,
            Leads::List(key) => ways.list(key)?,
            // It was looked at when it was saved, and something else may have written it since.
            Leads::Link(address) => (String::new(), link::kept(address).ok()?),
        };
        let words = self.words.as_deref().filter(|words| !words.trim().is_empty());
        let title = words.map_or(title, str::to_owned);
        let is_a_category = self.term_kind.as_deref() == Some(TermKind::Category.name());

        Some(Item {
            // A link that something else stored without a word is its address.
            title: if title.is_empty() { url.clone() } else { title },
            at: ways.addresses.at(&url),
            new_tab: self.new_tab.unwrap_or(false) && !url.is_empty(),
            url,
            level: 0,
            is_a_category,
        })
        .filter(|item| !item.title.is_empty())
    }

    fn entry(&self, id: i64, paths: &BTreeMap<i64, String>, ways: &Ways) -> Option<(String, String)> {
        let kind = Kind::named(self.entry_type.as_deref()?)?;
        let slug = self.entry_slug.as_deref()?;
        let path = match self.entry_parent {
            Some(_) => paths.get(&id).map(String::as_str)?,
            None => Some(slug).filter(|slug| is_a_part(slug))?,
        };
        let url = ways.entry(kind, id, path)?;

        Some((ways.titled(self.entry_title.as_deref().unwrap_or_default()), url))
    }
}

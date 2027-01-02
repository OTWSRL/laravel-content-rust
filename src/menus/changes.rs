//! Saving and deleting a menu, and choosing the menu of each place.
//!
//! Each of these holds all it goes by before it reads anything else, and in one order, which is the order of every change of
//! this package: entries, then categories and tags, then menus, then places, each by its key. So two of them never wait for each
//! other in a circle. On MySQL and MariaDB the first reading decides what a whole change sees, so what is read behind the last
//! hold is what stands until the change is kept.
//!
//! Those two hold every row that a statement passes, and the gaps between them as well: whoever puts a row into such a gap waits.
//! So the rows of a menu and of a place are held, written and taken out by their whole keys ([`super::stored`]): what is beside
//! them, the next menu, is left alone.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use laravel::db::{self, col, values};
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, Made};

use crate::actor::{self, Door, Entered};
use crate::bulk::{or_begin_again, rows_held_with_others};
use crate::entry::{Kind, Loose, known_as};
use crate::filing::name_key;
use crate::reading::tags_with_a_page;
use crate::registry::Registry;
use crate::rules::Standing;
use crate::site::redraw_pages;
use crate::term::{self, TermKind};

use super::asked::{Asked, Tick, Wanted};
use super::eyes::Eyes;
use super::item::Leads;
use super::outline::without;
use super::places;
use super::stored::{ITEMS, MENUS, PLACES, by_key, menus_by_key, take_off};

/// What the site has, by which a menu is judged beside what is in the tables.
#[derive(Debug, Clone, Default)]
pub(super) struct Site {
    /// The names of the places that show a menu.
    pub(super) places: BTreeSet<String>,
    /// The types with a page that lists their entries, by their keys.
    pub(super) lists: BTreeSet<String>,
}

impl Site {
    /// What this site has. It is known without a statement, so a change may ask for it.
    pub(super) async fn of(registry: &Registry) -> laravel::Result<Self> {
        let places = places::all(registry).await?;
        let lists = match &registry.menus.theme {
            Some(theme) => theme.lists().await?,
            // Nothing says that a site without a theme has a page with all entries of a type.
            None => Vec::new(),
        };

        Ok(Self {
            places: places.into_iter().map(|place| place.name).collect(),
            lists: lists.into_iter().map(|kind| kind.name().to_owned()).collect(),
        })
    }
}

/// What came of a save. Nothing was written unless it is the first of these.
#[derive(Debug)]
pub(super) enum Ended {
    Saved(Saved),
    /// Somebody else has saved this menu since the page was drawn: how often it has been by now.
    Stale(i64),
    /// The menu isn't there any more.
    Gone,
    /// Another menu has the name.
    NameTaken,
    /// Somebody else has chosen a menu for these places since.
    Taken(Vec<Taken>),
}

/// A menu that was saved.
#[derive(Debug)]
pub(super) struct Saved {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) is_new: bool,
    pub(super) items: usize,
    /// How many items were left out: what they lead to isn't there, or isn't shown to whoever saved the menu.
    pub(super) left_out: usize,
    /// The places that show it from now on, and those that do no longer.
    places: BTreeMap<String, bool>,
    /// Who saved it. `None` for a program.
    actor: Option<i64>,
}

/// A place that somebody else has chosen a menu for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Taken {
    pub(super) place: String,
    /// The menu that is shown there now, and what it is called.
    pub(super) now: Option<(i64, String)>,
}

/// Saves a menu, inside a change. All that is wrong with it is found before anything is written.
pub(super) async fn save<U: AdminUser>(
    entered: &Entered,
    asked: &Asked,
    site: &Site,
    registry: &Registry,
) -> laravel::Result<Ended> {
    let there = There::held(&asked.items).await?;
    let version = match asked.menu {
        Some(menu) => held(menu.id).await?,
        None => None,
    };
    let ticks: BTreeMap<&String, &Tick> = asked
        .places
        .iter()
        .filter(|(place, _)| site.places.contains(*place))
        .collect();
    let shown = places_held(ticks.keys().map(|place| (*place).clone()).collect()).await?;
    let actor = actor::now::<U>(entered, Kind::Post, Door::Menus).await?;

    let menu = asked.menu.map(|menu| menu.id);
    if let Some(known) = asked.menu {
        match version {
            None => return Ok(Ended::Gone),
            Some(version) if version != known.version => return Ok(Ended::Stale(version)),
            Some(_) => {}
        }
    }
    if called(&asked.name).await?.is_some_and(|other| Some(other) != menu) {
        return Ok(Ended::NameTaken);
    }
    let mut places = BTreeMap::new();
    let mut taken = BTreeMap::new();
    for (place, tick) in ticks {
        let now = shown.get(place).copied().flatten();
        let is_here = now.is_some() && now == menu;
        match (tick.ticked, is_here) {
            // Somebody else has done it already, or has given the place to another menu since.
            (true, true) | (false, false) => {}
            (true, false) if now != tick.shown => {
                taken.insert(place.clone(), now);
            }
            (ticked, _) => {
                places.insert(place.clone(), ticked);
            }
        }
    }
    if !taken.is_empty() {
        return Ok(Ended::Taken(named(taken).await?));
    }
    let had = match menu {
        Some(menu) => Had::read(menu).await?,
        None => Had::default(),
    };
    let eyes = Eyes::of(&actor, registry).await?;
    let items = there.of(&asked.items, &had.leads, &eyes, site).await?;
    let left_out = asked.items.len() - items.len();

    let id = keep(menu, &asked.name).await?;
    put(id, &items, &had.positions).await?;
    for (place, is_shown) in &places {
        show(place, is_shown.then_some(id)).await?;
    }
    redraw_pages().await?;

    Ok(Ended::Saved(Saved {
        id,
        name: asked.name.clone(),
        is_new: menu.is_none(),
        items: items.len(),
        left_out,
        places,
        actor: Some(actor.id),
    }))
}

/// Makes a menu that isn't there yet, for a program and inside a change. What is wrong is an error that says all of it, and with
/// an error nothing of the change is kept.
///
/// One that is made only `once` is made where none has its name and it is for a place that never had a menu, or for none. Gives
/// `None` otherwise: what is there is what somebody has made of it.
pub(super) async fn make(asked: &Asked, site: &Site, once: bool) -> laravel::Result<Option<Saved>> {
    if once && !is_to_be_made(asked).await? {
        return Ok(None);
    }
    let there = There::held(&asked.items).await?;
    let places: Vec<String> = asked.places.keys().cloned().collect();
    let mut wrong = Vec::new();
    let places = if once {
        let for_none = places.is_empty();
        let first = never_given_one(places).await?;
        if first.is_empty() && !for_none {
            return Ok(None);
        }

        first
    } else {
        let shown = places_held(places.clone()).await?;
        let taken = named(shown.into_iter().filter(|(_, menu)| menu.is_some()).collect()).await?;
        wrong.extend(taken.iter().map(Taken::as_a_program_is_told));
        if called(&asked.name).await?.is_some() {
            wrong.push("Another menu has this name.".to_owned());
        }

        places
    };
    let lacking = (0..).zip(&asked.items).filter_map(|(position, item)| {
        let why = there.lacks(item, site)?;

        Some(of_the_item(position, item.words.as_deref(), &why))
    });
    wrong.extend(lacking);
    if !wrong.is_empty() {
        return Err(not_made(&asked.name, &wrong));
    }

    let id = keep(None, &asked.name).await?;
    put(id, &asked.items, &[]).await?;
    for place in &places {
        show(place, Some(id)).await?;
    }
    redraw_pages().await?;

    Ok(Some(Saved {
        id,
        name: asked.name.clone(),
        is_new: true,
        items: asked.items.len(),
        left_out: 0,
        places: places.into_iter().map(|place| (place, true)).collect(),
        actor: None,
    }))
}

/// The error for a program whose menu `name` isn't made, with all that is `wrong` with it.
pub(super) fn not_made(name: &str, wrong: &[String]) -> laravel::Error {
    laravel::Error::msg(format!("the menu “{name}” isn't made. {}", wrong.join(" ")))
}

/// What is wrong with the item at `position`, which is called `words`, for whoever wrote it in a program: they count from one.
pub(super) fn of_the_item(position: usize, words: Option<&str>, why: &str) -> String {
    let number = position + 1;
    match words {
        Some(words) => format!("Item {number}, “{words}”: {why}"),
        None => format!("Item {number}: {why}"),
    }
}

/// Whether a menu that is made once still is to be: none has its name, and one of its places never had any.
async fn is_to_be_made(asked: &Asked) -> laravel::Result<bool> {
    if called(&asked.name).await?.is_some() {
        return Ok(false);
    }
    if asked.places.is_empty() {
        return Ok(true);
    }
    let places: Vec<String> = asked.places.keys().cloned().collect();
    let given = db::table(PLACES).filter(col("place").is_in(places)).count().await?;

    Ok(usize::try_from(given).is_ok_and(|given| given < asked.places.len()))
}

/// Those of `places` that nobody has ever given a menu. Each is given its row by this, and holds it. One that had a menu has a row,
/// and keeps it when the menu is taken from there or is deleted.
async fn never_given_one(places: Vec<String>) -> laravel::Result<Vec<String>> {
    let mut first = Vec::new();
    // One after the other: of several rows at once the database says how many it has added, and not which.
    for place in places {
        let row = values! { place: place.clone() };
        if db::table(PLACES).insert_or_ignore(row).await? > 0 {
            first.push(place);
        }
    }

    Ok(first)
}

/// Writes the menu's own row: that of the menu `menu`, or a new one. Gives its key.
async fn keep(menu: Option<i64>, name: &str) -> laravel::Result<i64> {
    let key = name_key(name);
    let Some(id) = menu else {
        return db::table(MENUS)
            .insert_get_id(values! { name: name, name_key: key }, "id")
            .await
            .map_err(or_begin_again);
    };
    db::table(MENUS)
        .filter(col("id").eq(id))
        .update(values! { name: name, name_key: key, version: db::raw!("version + 1") })
        .await
        .map_err(or_begin_again)?;

    Ok(id)
}

/// Has the menu `id` hold `items`, and nothing else of what it had at `positions`.
async fn put(id: i64, items: &[Wanted], positions: &[i32]) -> laravel::Result<()> {
    let rows: Vec<db::Values> = (0_i32..)
        .zip(items)
        .map(|(position, item)| item.row(id, position))
        .collect();
    let behind: Vec<i32> = positions
        .iter()
        .copied()
        .filter(|position| usize::try_from(*position).is_ok_and(|position| position >= rows.len()))
        .collect();
    take_off(id, behind).await?;
    if !rows.is_empty() {
        db::table(ITEMS)
            .upsert(rows, ["menu_id", "position"], WHAT_AN_ITEM_IS)
            .await?;
    }

    Ok(())
}

/// The columns of an item, beside the two that say where it is.
const WHAT_AN_ITEM_IS: [&str; 7] = [
    "level",
    "leads_to",
    "target_id",
    "of_type",
    "words",
    "address",
    "new_tab",
];

impl Taken {
    fn as_a_program_is_told(&self) -> String {
        let menu = self.now.as_ref().map_or("", |(_, name)| name);

        format!(
            "`{}` shows the menu “{menu}”, and a place keeps what was chosen for it.",
            self.place
        )
    }
}

impl Wanted {
    /// The item as the table has it.
    fn row(&self, menu: i64, position: i32) -> db::Values {
        let leads = self.leads.as_ref();

        values! {
            menu_id: menu,
            position: position,
            level: i32::try_from(self.level).unwrap_or(0),
            leads_to: leads.map_or("", Leads::name),
            target_id: leads.and_then(Leads::target),
            of_type: leads.and_then(|leads| match leads {
                Leads::List(key) => Some(key.clone()),
                _ => None,
            }),
            words: self.words.clone(),
            address: leads.and_then(|leads| match leads {
                Leads::Link(address) if !address.is_empty() => Some(address.clone()),
                _ => None,
            }),
            new_tab: self.new_tab,
        }
    }
}

/// What the items of a menu lead to and is there. It is held, with others, until the change is over: whoever deletes one of
/// these for good comes before the menu is read or after it is kept, and takes its item out then.
struct There {
    entries: BTreeMap<i64, (Option<Kind>, Standing)>,
    terms: BTreeMap<i64, TermKind>,
}

/// What of a held entry says who may see it.
#[derive(db::FromRow)]
struct Entry {
    id: i64,
    r#type: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
}

impl There {
    async fn held(items: &[Wanted]) -> laravel::Result<Self> {
        let of = |choose: fn(&Leads) -> Option<i64>| -> BTreeSet<i64> {
            items.iter().filter_map(|item| choose(item.leads.as_ref()?)).collect()
        };
        let entries = of(|leads| match leads {
            Leads::Entry(id) => Some(*id),
            _ => None,
        });
        let terms = of(|leads| match leads {
            Leads::Term(id) => Some(*id),
            _ => None,
        });
        let entries: Vec<Entry> = if entries.is_empty() {
            Vec::new()
        } else {
            rows_held_with_others(entries.into_iter().collect())
                .select(["id", "type", "status", "trashed_status", "author_id", "published_at"])
                .add_select([known_as()])
                .get()
                .await?
        };
        let terms = if terms.is_empty() {
            BTreeMap::new()
        } else {
            term::held(term::rows_by_key(terms).shared_lock()).await?
        };

        Ok(Self {
            entries: entries.into_iter().map(|entry| (entry.id, entry.standing())).collect(),
            terms,
        })
    }

    /// Those of `items` that a menu can have by the hand of whoever has these `eyes`: what they lead to is there and is shown to
    /// them, or the menu `had` it before. What stood below another one takes its place.
    async fn of(
        &self,
        items: &[Wanted],
        had: &HashSet<Leads>,
        eyes: &Eyes,
        site: &Site,
    ) -> laravel::Result<Vec<Wanted>> {
        let now = laravel::now().timestamp();
        let tags = self.tags_to_ask_about(had, eyes);
        let with_a_page = tags_with_a_page(tags).await?;
        let stays: Vec<bool> = items
            .iter()
            .map(|item| {
                let Some(leads) = &item.leads else {
                    return false;
                };
                let had = had.contains(leads);
                match leads {
                    Leads::Front | Leads::Posts | Leads::Link(_) => true,
                    Leads::List(key) => had || site.lists.contains(key),
                    Leads::Entry(id) => self
                        .entries
                        .get(id)
                        .is_some_and(|(kind, standing)| had || kind.is_some_and(|kind| eyes.sees(kind, standing, now))),
                    Leads::Term(id) => self.terms.get(id).is_some_and(|kind| {
                        had || eyes.every_tag || *kind == TermKind::Category || with_a_page.contains(id)
                    }),
                }
            })
            .collect();
        let levels: Vec<usize> = items.iter().map(|item| item.level).collect();
        let levels = without(&levels, |place| stays[place]);

        Ok(items
            .iter()
            .zip(&stays)
            .filter_map(|(item, stays)| stays.then_some(item))
            .zip(levels)
            .map(|(item, level)| Wanted { level, ..item.clone() })
            .collect())
    }

    /// What `item` leads to and this site doesn't have. `None` where it has it.
    fn lacks(&self, item: &Wanted, site: &Site) -> Option<String> {
        match item.leads.as_ref()? {
            Leads::Front | Leads::Posts | Leads::Link(_) => None,
            Leads::List(key) => (!site.lists.contains(key)).then(|| {
                format!(
                    "there is no page with all entries of the type `{}`.",
                    key.escape_debug()
                )
            }),
            Leads::Entry(id) => match self.entries.get(id) {
                Some((Some(_), _)) => None,
                Some((None, _)) => Some(format!(
                    "the entry {id} is of a type that this application doesn't have."
                )),
                None => Some(format!("there is no entry {id}.")),
            },
            Leads::Term(id) => (!self.terms.contains_key(id)).then(|| format!("there is no category or tag {id}.")),
        }
    }

    /// The tags that are to have a page on the site for whoever has these `eyes` to know of them.
    fn tags_to_ask_about(&self, had: &HashSet<Leads>, eyes: &Eyes) -> Vec<i64> {
        if eyes.every_tag {
            return Vec::new();
        }
        let tags = self.terms.iter().filter(|(_, kind)| **kind == TermKind::Tag);

        tags.map(|(id, _)| *id)
            .filter(|id| !had.contains(&Leads::Term(*id)))
            .collect()
    }
}

impl Entry {
    /// Its type, where this program knows it, and how it stands.
    fn standing(&self) -> (Option<Kind>, Standing) {
        let standing = Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        );

        (Kind::named(&self.r#type.0), standing)
    }
}

/// What a menu has before it is saved.
#[derive(Debug, Default)]
struct Had {
    leads: HashSet<Leads>,
    positions: Vec<i32>,
}

impl Had {
    async fn read(menu: i64) -> laravel::Result<Self> {
        #[derive(db::FromRow)]
        struct Row {
            position: i32,
            leads_to: String,
            target_id: Option<i64>,
            of_type: Option<String>,
        }

        let rows: Vec<Row> = db::table(ITEMS)
            .filter(col("menu_id").eq(menu))
            .select(["position", "leads_to", "target_id", "of_type"])
            .get()
            .await?;

        Ok(Self {
            positions: rows.iter().map(|row| row.position).collect(),
            leads: rows
                .into_iter()
                .filter_map(|row| Leads::stored(&row.leads_to, row.target_id, row.of_type, None))
                .collect(),
        })
    }
}

/// Holds the menu `id`, and says how often it has been saved. `None` where there is none.
async fn held(id: i64) -> laravel::Result<Option<i64>> {
    #[derive(db::FromRow)]
    struct Held {
        version: i64,
    }

    let held: Option<Held> = db::table(MENUS)
        .filter(col("id").eq(id))
        .lock_for_update()
        .select(["version"])
        .first()
        .await?;

    Ok(held.map(|held| held.version))
}

/// The menu that goes by `name`, whatever the capitals.
async fn called(name: &str) -> laravel::Result<Option<i64>> {
    #[derive(db::FromRow)]
    struct Found {
        id: i64,
    }

    let found: Option<Found> = db::table(MENUS)
        .filter(col("name_key").eq(name_key(name)))
        .select(["id"])
        .first()
        .await?;

    Ok(found.map(|found| found.id))
}

/// Holds the places `places`, and says which menu each shows. One that nobody has chosen a menu for yet is given its row with it.
///
/// A row that is there is held by being written as it is. Asked for with a hold, one that isn't there would leave the gap it
/// belongs into held on MySQL and MariaDB: by two people at once, each of whom then waits for the other to put it there. They are
/// read only then, and by their keys with the hold that they have: on those two whatever else reads in a transaction that has read
/// before, as a program's own may have, is told what was so at that time.
async fn places_held(places: Vec<String>) -> laravel::Result<BTreeMap<String, Option<i64>>> {
    #[derive(db::FromRow)]
    struct Held {
        place: String,
        menu_id: Option<i64>,
    }

    if places.is_empty() {
        return Ok(BTreeMap::new());
    }
    let rows: Vec<db::Values> = places.iter().map(|place| values! { place: place.clone() }).collect();
    db::table(PLACES).upsert(rows, ["place"], ["place"]).await?;
    let held: Vec<Held> = by_key(PLACES)
        .filter(col("place").is_in(places))
        .order_by(col("place").asc())
        .lock_for_update()
        .select(["place", "menu_id"])
        .get()
        .await?;

    Ok(held.into_iter().map(|row| (row.place, row.menu_id)).collect())
}

/// Has the place `place`, whose row is held, show `menu`, or none.
async fn show(place: &str, menu: Option<i64>) -> laravel::Result<()> {
    db::table(PLACES)
        .filter(col("place").eq(place))
        .update(values! { menu_id: menu })
        .await?;

    Ok(())
}

/// Each of `places` with what the menu that it shows is called.
async fn named(places: BTreeMap<String, Option<i64>>) -> laravel::Result<Vec<Taken>> {
    let names = names_of(places.values().flatten().copied().collect()).await?;

    Ok(places
        .into_iter()
        .map(|(place, menu)| Taken {
            place,
            now: menu.map(|menu| (menu, names.get(&menu).cloned().unwrap_or_default())),
        })
        .collect())
}

/// What the menus `menus` are called.
async fn names_of(menus: BTreeSet<i64>) -> laravel::Result<BTreeMap<i64, String>> {
    #[derive(db::FromRow)]
    struct Found {
        id: i64,
        name: String,
    }

    if menus.is_empty() {
        return Ok(BTreeMap::new());
    }
    let found: Vec<Found> = db::table(MENUS)
        .filter(col("id").is_in(menus.into_iter().collect::<Vec<_>>()))
        .select(["id", "name"])
        .get()
        .await?;

    Ok(found.into_iter().map(|menu| (menu.id, menu.name)).collect())
}

/// Says in the log what a save did.
pub(super) fn save_told(ended: laravel::Result<Made<Ended>>) -> laravel::Result<Ended> {
    ended?.said(|ended, kept| {
        if let Ended::Saved(saved) = ended {
            saved.told(kept);
        }
    })
}

impl Saved {
    /// Writes the line of the log. `kept` is what it says of a change that may not be kept.
    pub(super) fn told(&self, kept: Option<&'static str>) {
        let actor = self
            .actor
            .map_or_else(|| "the application".to_owned(), |id| id.to_string());

        tracing::info!(
            actor = %actor,
            menu = %self.id,
            new = self.is_new,
            items = self.items,
            left_out = self.left_out,
            shown_at = ?names(&self.places, true),
            no_longer_at = ?names(&self.places, false),
            kept,
            "Content: a menu was saved"
        );
    }
}

fn names(places: &BTreeMap<String, bool>, shown: bool) -> Vec<&str> {
    let those = places.iter().filter(|(_, is_shown)| **is_shown == shown);

    those.map(|(place, _)| &**place).collect()
}

/// A menu that was deleted.
#[derive(Debug)]
pub(super) struct Deleted {
    pub(super) id: i64,
    pub(super) name: String,
    /// The places that showed it, and show none now.
    places: Vec<String>,
    actor: i64,
}

/// Deletes the menu `id` with its items, inside a change. `None` where there is none.
pub(super) async fn delete<U: AdminUser>(entered: &Entered, id: i64) -> laravel::Result<Option<Deleted>> {
    #[derive(db::FromRow)]
    struct Shown {
        place: String,
        menu_id: Option<i64>,
    }

    let is_there = held(id).await?.is_some();
    // Every place there is, and there are a few: whoever gives one another menu now holds that place and not this menu.
    let places: Vec<Shown> = by_key(PLACES)
        .order_by(col("place").asc())
        .lock_for_update()
        .select(["place", "menu_id"])
        .get()
        .await?;
    let actor = actor::now::<U>(entered, Kind::Post, Door::Menus).await?;
    if !is_there {
        return Ok(None);
    }
    let name = names_of(BTreeSet::from([id])).await?.remove(&id).unwrap_or_default();
    let places: Vec<String> = places
        .into_iter()
        .filter(|shown| shown.menu_id == Some(id))
        .map(|shown| shown.place)
        .collect();
    for place in &places {
        show(place, None).await?;
    }
    let had = Had::read(id).await?;
    put(id, &[], &had.positions).await?;
    db::table(MENUS).filter(col("id").eq(id)).delete().await?;
    redraw_pages().await?;

    Ok(Some(Deleted {
        id,
        name,
        places,
        actor: actor.id,
    }))
}

/// Says in the log what a deletion did.
pub(super) fn deletion_told(ended: laravel::Result<Made<Option<Deleted>>>) -> laravel::Result<Option<Deleted>> {
    ended?.said(|deleted, kept| {
        if let Some(deleted) = deleted {
            tracing::info!(
                actor = %deleted.actor,
                menu = %deleted.id,
                no_longer_at = ?deleted.places,
                kept,
                "Content: a menu was deleted"
            );
        }
    })
}

/// The menu that somebody chose for a place, and the one that their page said is shown there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) menu: Option<i64>,
    pub(super) was: Option<i64>,
}

/// What came of choosing the menus of the places. Nothing was written unless it is the first of these.
#[derive(Debug)]
pub(super) enum Chosen {
    /// The places that were changed, each with its menu.
    Kept {
        places: BTreeMap<String, Option<i64>>,
        actor: i64,
    },
    /// Somebody else has chosen another menu for these since.
    Taken(Vec<Taken>),
    /// A menu that was chosen isn't there any more.
    Gone,
}

/// Has each place show the menu that was chosen for it, inside a change.
pub(super) async fn choose<U: AdminUser>(
    entered: &Entered,
    choices: &BTreeMap<String, Choice>,
    places: &BTreeSet<String>,
) -> laravel::Result<Chosen> {
    #[derive(db::FromRow)]
    struct Held {
        id: i64,
    }

    let wanted: BTreeMap<&String, &Choice> = choices
        .iter()
        .filter(|(place, choice)| places.contains(*place) && choice.menu != choice.was)
        .collect();
    let menus: BTreeSet<i64> = wanted.values().filter_map(|choice| choice.menu).collect();
    let there: Vec<Held> = if menus.is_empty() {
        Vec::new()
    } else {
        // Nobody deletes one of them until this is kept.
        menus_by_key(menus.iter().copied().collect())
            .shared_lock()
            .get()
            .await?
    };
    let shown = places_held(wanted.keys().map(|place| (*place).clone()).collect()).await?;
    let actor = actor::now::<U>(entered, Kind::Post, Door::Menus).await?;
    let there: BTreeSet<i64> = there.into_iter().map(|menu| menu.id).collect();
    if there != menus {
        return Ok(Chosen::Gone);
    }
    let now = |place: &String| shown.get(place).copied().flatten();
    let taken: BTreeMap<String, Option<i64>> = wanted
        .iter()
        .filter(|(place, choice)| now(place) != choice.was && now(place) != choice.menu)
        .map(|(place, _)| ((*place).clone(), now(place)))
        .collect();
    if !taken.is_empty() {
        return Ok(Chosen::Taken(named(taken).await?));
    }
    let places: BTreeMap<String, Option<i64>> = wanted
        .into_iter()
        .filter(|(place, choice)| now(place) != choice.menu)
        .map(|(place, choice)| (place.clone(), choice.menu))
        .collect();
    for (place, menu) in &places {
        show(place, *menu).await?;
    }
    if !places.is_empty() {
        redraw_pages().await?;
    }

    Ok(Chosen::Kept {
        places,
        actor: actor.id,
    })
}

/// Says in the log which menus were chosen.
pub(super) fn choice_told(ended: laravel::Result<Made<Chosen>>) -> laravel::Result<Chosen> {
    ended?.said(|chosen, kept| {
        if let Chosen::Kept { places, actor } = chosen
            && !places.is_empty()
        {
            tracing::info!(actor = %actor, ?places, kept, "Content: the menus of places were chosen");
        }
    })
}

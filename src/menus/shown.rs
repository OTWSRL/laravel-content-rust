//! What the screen shows of the menus: every one there is, the place of each, and the items of the one that is worked on.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, col};
use serde::Serialize;

use crate::term::in_order;

use super::item::Leads;
use super::outline::without;
use super::stored::{ITEMS, MENUS, PLACES};
use super::target::{Look, Target, entries_by_key, terms_by_key};

/// A menu, without what is in it.
#[derive(Debug, Clone, Serialize, db::FromRow)]
pub(super) struct Menu {
    pub(super) id: i64,
    pub(super) name: String,
    /// How often it was saved.
    pub(super) version: i64,
}

/// Every menu there is, by name.
pub(super) async fn every_menu() -> laravel::Result<Vec<Menu>> {
    let mut menus: Vec<Menu> = db::table(MENUS).select(["id", "name", "version"]).get().await?;
    menus.sort_by_cached_key(|menu| (in_order(&menu.name), menu.id));

    Ok(menus)
}

/// The menu of each place that has one.
pub(super) async fn at_each_place() -> laravel::Result<BTreeMap<String, i64>> {
    #[derive(db::FromRow)]
    struct Row {
        place: String,
        menu_id: i64,
    }

    let rows: Vec<Row> = db::table(PLACES)
        .filter(col("menu_id").is_not_null())
        .select(["place", "menu_id"])
        .get()
        .await?;

    Ok(rows.into_iter().map(|row| (row.place, row.menu_id)).collect())
}

/// An item of the menu that is worked on.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Item {
    #[serde(flatten)]
    target: Target,
    /// What somebody has called it, where that isn't the title of what it leads to.
    #[serde(skip_serializing_if = "Option::is_none")]
    words: Option<String>,
    /// What somebody has typed for a link of their own. It is empty for a word that leads nowhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    new_tab: bool,
    /// How many items stand above it.
    level: usize,
}

/// The items of the menu `menu`, in their order, each with what it leads to.
pub(super) async fn items_of(menu: i64, look: &Look) -> laravel::Result<Vec<Item>> {
    #[derive(db::FromRow)]
    struct Row {
        level: i32,
        leads_to: String,
        target_id: Option<i64>,
        of_type: Option<String>,
        words: Option<String>,
        address: Option<String>,
        new_tab: bool,
    }

    let rows: Vec<Row> = db::table(ITEMS)
        .filter(col("menu_id").eq(menu))
        .order_by(col("position").asc())
        .select([
            "level",
            "leads_to",
            "target_id",
            "of_type",
            "words",
            "address",
            "new_tab",
        ])
        .get()
        .await?;
    let levels: Vec<usize> = rows.iter().map(|row| usize::try_from(row.level).unwrap_or(0)).collect();
    let levels = without(&levels, |_| true);
    let leads: Vec<Option<Leads>> = rows
        .iter()
        .map(|row| Leads::stored(&row.leads_to, row.target_id, row.of_type.clone(), row.address.clone()))
        .collect();
    let keys = |choose: fn(&Leads) -> Option<i64>| -> BTreeSet<i64> {
        leads.iter().filter_map(|leads| choose(leads.as_ref()?)).collect()
    };
    let entries = entries_by_key(
        keys(|leads| match leads {
            Leads::Entry(id) => Some(*id),
            _ => None,
        }),
        look,
    )
    .await?;
    let terms = terms_by_key(
        keys(|leads| match leads {
            Leads::Term(id) => Some(*id),
            _ => None,
        }),
        look,
    )
    .await?;
    let target = |leads: &Leads| match leads {
        Leads::Entry(id) => entries.get(id).cloned().unwrap_or_else(|| Target::gone(leads)),
        Leads::Term(id) => terms.get(id).cloned().unwrap_or_else(|| Target::gone(leads)),
        Leads::Front => Target::front(look),
        Leads::Posts => Target::posts(look),
        Leads::List(key) => Target::list(key, look),
        Leads::Link(address) => Target::link(address),
    };

    Ok(rows
        .into_iter()
        .zip(leads)
        .zip(levels)
        .map(|((row, leads), level)| Item {
            target: leads.as_ref().map_or_else(Target::unknown, target),
            words: row.words,
            address: matches!(leads, Some(Leads::Link(_))).then(|| row.address.unwrap_or_default()),
            new_tab: row.new_tab,
            level,
        })
        .collect())
}

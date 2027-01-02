//! What is deleted for good takes its items out of the menus, in the same change.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, col, values};
use laravel::event::Event;

use crate::changes::{About, Change, ContentChanged};
use crate::entry::TABLE;
use crate::term::{MOST_ASKED, TAGS};

use super::item::Leads;
use super::outline::without;
use super::stored::{ITEMS, MENUS};

/// An item of a menu that something was deleted from.
#[derive(Debug, db::FromRow)]
struct Row {
    menu_id: i64,
    position: i32,
    level: i32,
    leads_to: String,
    target_id: Option<i64>,
}

/// Hears of a deletion, inside it, and takes the items that led to what is gone out of their menus. What stood below one of them
/// takes its place.
///
/// Where no menu has any of it, that is one statement, by the index on what items lead to.
///
/// The menu's number stays as it is: nobody has changed the menu, and whoever is at it now goes on. Their save leaves the item out.
/// No page is drawn anew for it either: what a visitor could see of the record is gone from the site already, and what
/// stood below its item stood in its place wherever it wasn't shown.
pub(super) async fn takes_its_items_along(event: Event<ContentChanged>) -> laravel::Result<()> {
    if event.change != Change::Deleted {
        return Ok(());
    }
    // How an item names what it leads to, and where that is.
    let (leads, table) = match event.about {
        About::Entries(_) => (Leads::Entry(0).name(), TABLE),
        About::Terms(_) => (Leads::Term(0).name(), TAGS),
    };
    let mut menus = BTreeSet::new();
    for ids in event.ids.chunks(MOST_ASKED) {
        menus.extend(menus_with(leads, ids).await?);
    }
    if menus.is_empty() {
        return Ok(());
    }

    take_out(&menus, leads, table, &event.ids.iter().copied().collect()).await
}

/// The menus with an item that leads to one of `ids`.
async fn menus_with(leads: &str, ids: &[i64]) -> laravel::Result<Vec<i64>> {
    #[derive(db::FromRow)]
    struct Found {
        menu_id: i64,
    }

    let found: Vec<Found> = db::table(ITEMS)
        .filter(col("leads_to").eq(leads) & col("target_id").is_in(ids.to_vec()))
        .distinct()
        .select(["menu_id"])
        .get()
        .await?;

    Ok(found.into_iter().map(|found| found.menu_id).collect())
}

/// Takes the items out of `menus` that lead to one of `deleted`, where that isn't in `table` any more: an entry that a program
/// gave another type is told of as deleted and as added, and is still there.
///
/// The menus are held first, each by its key. Somebody who saves one of them holds it too, and so what is read of their items is
/// what stays. It is read with a hold for the same reason: on MySQL and MariaDB this change may see the menus as they were when it
/// began, and a hold is given what is there now.
async fn take_out(
    menus: &BTreeSet<i64>,
    leads: &'static str,
    table: &'static str,
    deleted: &BTreeSet<i64>,
) -> laravel::Result<()> {
    #[derive(db::FromRow)]
    struct There {
        id: i64,
    }

    let menus: Vec<i64> = menus.iter().copied().collect();
    let _: Vec<There> = db::table(MENUS)
        .filter(col("id").is_in(menus.clone()))
        .order_by(col("id").asc())
        .lock_for_update()
        .select(["id"])
        .get()
        .await?;
    let rows: Vec<Row> = db::table(ITEMS)
        .filter(col("menu_id").is_in(menus))
        .order_by(col("menu_id").asc())
        .order_by(col("position").asc())
        .lock_for_update()
        .select(["menu_id", "position", "level", "leads_to", "target_id"])
        .get()
        .await?;
    let led_to: BTreeSet<i64> = rows
        .iter()
        .filter(|row| row.leads_to == leads)
        .filter_map(|row| row.target_id)
        .filter(|id| deleted.contains(id))
        .collect();
    if led_to.is_empty() {
        return Ok(());
    }
    let still_there: Vec<There> = db::table(table)
        .filter(col("id").is_in(led_to.iter().copied().collect::<Vec<_>>()))
        .select(["id"])
        .get()
        .await?;
    let still_there: BTreeSet<i64> = still_there.into_iter().map(|row| row.id).collect();
    let goes = |row: &Row| {
        row.leads_to == leads
            && row
                .target_id
                .is_some_and(|id| led_to.contains(&id) && !still_there.contains(&id))
    };
    for of_a_menu in rows.chunk_by(|one, next| one.menu_id == next.menu_id) {
        take_out_of_one(of_a_menu, goes).await?;
    }

    Ok(())
}

/// Takes those items of one menu out that `goes` holds for, and puts what stood below them where it stands now.
async fn take_out_of_one(rows: &[Row], goes: impl Fn(&Row) -> bool) -> laravel::Result<()> {
    let Some(menu) = rows.first().map(|row| row.menu_id) else {
        return Ok(());
    };
    let of_the_menu = || db::table(ITEMS).filter(col("menu_id").eq(menu));
    let gone: Vec<i32> = rows.iter().filter(|row| goes(row)).map(|row| row.position).collect();
    if gone.is_empty() {
        return Ok(());
    }
    of_the_menu()
        .filter(col("position").is_in(gone.clone()))
        .delete()
        .await?;

    let levels: Vec<usize> = rows.iter().map(|row| usize::try_from(row.level).unwrap_or(0)).collect();
    let left = rows.iter().filter(|row| !goes(row));
    let mut moved: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    for (row, level) in left.zip(without(&levels, |place| !goes(&rows[place]))) {
        let level = i32::try_from(level)?;
        if level != row.level {
            moved.entry(level).or_default().push(row.position);
        }
    }
    // A statement for each level there is, and not for each item.
    for (level, positions) in moved {
        of_the_menu()
            .filter(col("position").is_in(positions))
            .update(values! { level: level })
            .await?;
    }
    let items = gone.len();
    db::after_commit(move || async move {
        tracing::info!(%menu, items, "Content: what was deleted was taken out of a menu");

        Ok(())
    })
    .await
}

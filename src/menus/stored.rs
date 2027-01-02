//! The three tables the menus are in, and how a change holds rows of them.
//!
//! MySQL and MariaDB hold every row that a statement passes, and choose for themselves what it passes: the whole of a small
//! table, or another index than the key. Left to them, whoever saves one long menu holds the items of every other. So each
//! statement here that holds or writes rows is told to go by the key, as those on the entries are (`bulk::by_key`).

use laravel::db::{self, AssertSqlSafe, Builder, col, values};

use crate::bulk::holds_what_it_passes;

/// A row for each menu: its name, and how often it was saved.
pub(crate) const MENUS: &str = "content_menus";

/// A row for each place that ever had a menu, with the one it has now.
pub(crate) const PLACES: &str = "content_menu_places";

/// The items of all menus, each at its position in its own.
pub(crate) const ITEMS: &str = "content_menu_items";

/// The table `table`, to hold rows of it by their keys.
pub(super) fn by_key(table: &'static str) -> Builder {
    if holds_what_it_passes() {
        // The table's own name and a hint: nothing here was typed by anyone.
        db::table(db::raw!(AssertSqlSafe(format!("{table} force index (primary)"))))
    } else {
        db::table(table)
    }
}

/// The menus `ids`, to be held in the order of their keys. How often each was saved is read with it: for a statement that
/// wants nothing but the keys MySQL reads the whole of a small table, whatever it is told.
pub(super) fn menus_by_key(ids: Vec<i64>) -> Builder {
    by_key(MENUS)
        .filter(col("id").is_in(ids))
        .order_by(col("id").asc())
        .select(["id", "version"])
}

/// Has the items at `positions` of the menu `menu`, which is held, stand below `level` others.
pub(super) async fn put_below(menu: i64, positions: Vec<i32>, level: i32) -> laravel::Result<()> {
    if holds_what_it_passes() {
        db::query!(
            "update content_menu_items force index (primary) set level = {level} \
             where menu_id = {menu} and position in ({...positions})"
        )
        .update()
        .await?;
    } else {
        db::table(ITEMS)
            .filter(col("menu_id").eq(menu) & col("position").is_in(positions))
            .update(values! { level: level })
            .await?;
    }

    Ok(())
}

/// Takes the items at `positions` out of the menu `menu`, which is held.
///
/// For a deletion that names many of a small table's rows MySQL reads all of it, whatever it is told. So there the positions
/// are a table of their own, and an item is looked up for each.
pub(super) async fn take_off(menu: i64, positions: Vec<i32>) -> laravel::Result<()> {
    if positions.is_empty() {
        return Ok(());
    }
    if !holds_what_it_passes() {
        db::table(ITEMS)
            .filter(col("menu_id").eq(menu) & col("position").is_in(positions))
            .delete()
            .await?;

        return Ok(());
    }
    let gone = vec!["select cast(? as signed) as position"; positions.len()].join(" union all ");
    let deletion = db::default_connection()?.query(AssertSqlSafe(format!(
        "delete items from ({gone}) gone straight_join content_menu_items items force index (primary) \
         on items.menu_id = ? and items.position = gone.position"
    )));
    positions
        .into_iter()
        .fold(deletion, |deletion, position| deletion.bind(position))
        .bind(menu)
        .delete()
        .await?;

    Ok(())
}

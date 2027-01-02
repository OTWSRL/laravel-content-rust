//! The menus of the site, which somebody puts together in the admin, and the place of a theme that each is shown at.
//!
//! An item says what it leads to by a name and a key, and no foreign key holds it to that: with one, whoever saves a page that
//! is in a menu and whoever saves the menu would wait for each other, and a query that deletes an entry would take its item
//! along with what stands below it left in the air. What is deleted takes its items with it through the models.
//!
//! Three new tables. Nothing that was there is changed, so a copy of the version before goes on with its work meanwhile.

use laravel::db::{Driver, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    crate::begin_again(tx, &["content_menus", "content_menu_places", "content_menu_items"]).await?;

    tx.schema()
        .create("content_menus", |table| {
            // Whatever character set the database has for a new table, a name can be in any letters.
            table.charset("utf8mb4");
            table.id();
            table.string("name").length(200);
            // The SHA-256 of the name in small letters, in hexadecimal: no two menus have one name, whatever the capitals.
            table.string("name_key").length(64).charset("ascii").unique();
            // One more with each save: by it a save learns that somebody else's was made since its page was opened.
            table.big_integer("version").default(1);
        })
        .await?;
    // PostgreSQL has the order of the database's language otherwise, and `aa` before `a_b`.
    let has_a_language = tx.driver() == Driver::Postgres;
    tx.schema()
        .create("content_menu_places", |table| {
            // A place is named by a theme or by the application's code, in small letters, digits and `_`. They are in the order of
            // their bytes, which is the one that every change holds them in.
            table.charset("ascii");
            table.collation("ascii_bin");
            let place = table.string("place").length(40).primary();
            if has_a_language {
                place.collation("C");
            }
            // The one menu that is shown there. A place whose menu was deleted keeps its row, with nothing in it.
            table.foreign_id("menu_id").nullable().index();
            table
                .foreign(["menu_id"])
                .references("content_menus", ["id"])
                .null_on_delete();
        })
        .await?;
    tx.schema()
        .create("content_menu_items", |table| {
            table.charset("ascii");
            table.collation("ascii_bin");
            table.foreign_id("menu_id");
            table
                .foreign(["menu_id"])
                .references("content_menus", ["id"])
                .cascade_on_delete();
            // The items in the order one reads them, and how many stand above each.
            table.integer("position");
            table.integer("level");
            // `entry`, `term`, `front`, `posts`, `list` or `link`.
            table.string("leads_to").length(20);
            // The entry's key, or that of the category or the tag.
            table.big_integer("target_id").nullable();
            // The type whose list it leads to.
            table.string("of_type").length(20).nullable();
            // What the item is called, where that isn't the title of what it leads to.
            table.string("words").length(200).charset("utf8mb4").nullable();
            // The address of a link of one's own. Without one it is a word for what stands below it.
            table.string("address").length(2_000).charset("utf8mb4").nullable();
            table.boolean("new_tab").default(false);
            table.primary(["menu_id", "position"]);
            // What is deleted is looked for here.
            table.index(["leads_to", "target_id"]);
        })
        .await
}

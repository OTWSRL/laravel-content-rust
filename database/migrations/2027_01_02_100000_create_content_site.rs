//! What a site that is drawn by a theme keeps.
//!
//! What was chosen for it under Settings > Reading and under Appearance > Theme is in columns of the one row of
//! `content_settings`, so that a page of the site learns all of it in one question. `content_templates` has the template that
//! was chosen for a page, and `content_changes` tells every copy of the site that something a visitor sees was changed.
//!
//! A site without a theme has the tables and never asks them.

use laravel::db::schema::Blueprint;
use laravel::db::{self, Driver, Transaction, values};

/// How many rows `content_changes` has: as many changes as can say so at one moment without waiting for each other.
const ROWS: i64 = 64;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    crate::begin_again(tx, &["content_templates", "content_changes"]).await?;

    let key: fn(&mut Blueprint, &str) = |table, column| {
        table.big_integer(column).nullable();
    };
    // Whatever character set the database has for a new table, a title can be in any letters.
    let text: fn(&mut Blueprint, &str) = |table, column| {
        table.string(column).charset("utf8mb4").nullable();
    };
    for (column, adds) in [
        ("front_page_id", key),
        ("posts_page_id", key),
        ("posts_per_page", |table: &mut Blueprint, column: &str| {
            table.integer(column).nullable();
        }),
        ("site_title", text),
        ("tagline", text),
        ("logo_id", key),
        ("icon_id", key),
        // What was chosen for each setting of a theme, by its name.
        ("theme", |table: &mut Blueprint, column: &str| {
            table.medium_text(column).charset("utf8mb4").nullable();
        }),
    ] as [(&str, fn(&mut Blueprint, &str)); 8]
    {
        // MySQL and MariaDB keep a column as soon as it is made, whether or not the run gets to its end. The others undo
        // it with the run.
        let keeps_it = matches!(tx.driver(), Driver::MySql | Driver::MariaDb);
        if !keeps_it || !tx.schema().has_column("content_settings", column).await? {
            tx.schema().alter("content_settings", |table| adds(table, column)).await?;
        }
    }

    tx.schema()
        .create("content_templates", |table| {
            table.charset("utf8mb4");
            table.foreign_id("entry_id").primary();
            table
                .foreign(["entry_id"])
                .references("content_entries", ["id"])
                .cascade_on_delete();
            // The name of a file of the theme, such as `wide.html`.
            table.string("template");
        })
        .await?;
    tx.schema()
        .create("content_changes", |table| {
            table.big_integer("id").primary();
            // How many changes said so in this row. What counts is the sum of all rows.
            table.big_integer("changes").default(0);
        })
        .await?;
    tx.scope(async |_| {
        db::table("content_changes")
            .insert((1..=ROWS).map(|id| values! { id: id, changes: 0 }).collect::<Vec<_>>())
            .await
    })
    .await?;

    Ok(())
}

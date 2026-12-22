//! Runs between the package's two migrations: the table as the second review's probe made it, by
//! hand. On PostgreSQL the first version's unique index is there a plain index, where the first
//! migration makes a constraint of the table; elsewhere the two are one thing.

#[path = "../rows.rs"]
mod rows;

use laravel::db::{self, Driver, Transaction};
use rows::{PAST, in_the_first_shape, old_row};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    in_the_first_shape(tx).await?;
    if tx.driver() == Driver::Postgres {
        db::query!("alter table otw_content_entries drop constraint otw_content_entries_type_slug_unique")
            .statement()
            .await?;
        db::query!("create unique index otw_content_entries_type_slug_unique on otw_content_entries (type, slug)")
            .statement()
            .await?;
    }
    old_row("post", "By hand", "by-hand", "publish", PAST).await?;
    old_row("post", "By hand draft", "by-hand-draft", "draft", PAST).await?;

    Ok(())
}

//! What the package's settings screens keep. `content_settings` holds one row, and a column for each setting: what
//! nobody ever saved has no row, and is as its column's default says.
//!
//! It is a table of its own and not `content_state`, whose row every change of the tree of categories holds for as
//! long as it takes: a save of the settings would wait for those.

use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    crate::begin_again(tx, &["content_settings"]).await?;

    tx.schema()
        .create("content_settings", |table| {
            table.id();
            table.boolean("discourages_search_engines").default(false);
        })
        .await
}

//! Runs between the package's two migrations: the rows a site of the first version had.

#[path = "../rows.rs"]
mod rows;

use laravel::db::Transaction;
use rows::{AHEAD, PAST, in_the_first_shape, old_row};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    in_the_first_shape(tx).await?;
    for (kind, title, slug, status, at) in [
        ("post", "Old published", "old-published", "publish", PAST),
        ("post", "Old scheduled", "old-scheduled", "publish", AHEAD),
        ("post", "Old draft", "old-draft", "draft", PAST),
        ("post", "Old pending", "old-pending", "pending", PAST),
        ("post", "Old trashed", "old-trashed", "trash", PAST),
        // A page under a post's slug: the two kinds never shared an index.
        ("page", "Old page", "old-published", "publish", PAST),
        // Under a status of something else's making: public before and after on no database.
        ("post", "Old odd", "old-odd", "Publish", PAST),
    ] {
        old_row(kind, title, slug, status, at).await?;
    }

    Ok(())
}

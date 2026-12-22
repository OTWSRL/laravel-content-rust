//! Runs between the package's two migrations: a row of the first version, and the table as a run
//! of the second migration leaves it when it stops after adding the column, which MySQL and
//! MariaDB can't undo.

#[path = "../rows.rs"]
mod rows;

use laravel::db::Transaction;
use rows::{PAST, TABLE, in_the_first_shape, old_row};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    in_the_first_shape(tx).await?;
    old_row("post", "Half way", "half-way", "publish", PAST).await?;
    old_row("post", "Half way draft", "half-way-draft", "draft", PAST).await?;
    tx.schema()
        .alter(TABLE, |table| {
            table.string("public_slug").length(200).nullable();
        })
        .await
}

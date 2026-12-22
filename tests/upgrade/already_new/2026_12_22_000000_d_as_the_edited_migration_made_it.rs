//! Runs between the package's two migrations: the table as the first migration made it for a few
//! hours of 22 December 2026, when the change was written into it, with rows such a database
//! could hold.

#[path = "../rows.rs"]
mod rows;

use laravel::db::{self, Transaction, col, values};
use rows::{PAST, TABLE, in_the_first_shape, old_row};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    in_the_first_shape(tx).await?;
    tx.schema()
        .alter(TABLE, |table| {
            table.string("public_slug").length(200).nullable();
            table.drop_unique(["type", "slug"]);
            table.unique(["type", "public_slug"]);
        })
        .await?;
    old_row("post", "Has it", "has-it", "publish", PAST).await?;
    db::table(TABLE)
        .filter(col("slug").eq("has-it"))
        .update(values! { public_slug: "has-it" })
        .await?;
    // Published, under the same slug, and without the slug the public finds it by: only
    // something else could have written it. Given one, it would break the index.
    old_row("post", "Written by something else", "has-it", "publish", PAST).await?;

    Ok(())
}

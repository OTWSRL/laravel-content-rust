//! Slugs become unique among what is published or scheduled, and no longer among every entry.
//!
//! The first migration gave the table a unique index on the kind and the slug, so a draft took
//! its slug away from everyone. This one adds `public_slug`: the slug while the entry is
//! published or scheduled, and nothing otherwise, which every database lets any number of rows
//! hold. The rows already stored are given theirs, the unique index moves to the new column, and
//! drafts, entries waiting for review and entries in the Trash may from here on share a slug.
//!
//! Each step looks first at what is there, for two reasons. On MySQL and MariaDB a change to a
//! table can't be undone, so a run that stopped half way is finished by the next. And for a few
//! hours of 22 December 2026 the first migration itself made the table in the new shape: a
//! database made then has the column and the index already, and is left as it is.

use laravel::db::{self, Transaction, col, values};

const TABLE: &str = "otw_content_entries";

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let as_first_made = tx.schema().has_unique(TABLE, ["type", "slug"]).await?;
    let had_column = tx.schema().has_column(TABLE, "public_slug").await?;
    if !had_column {
        tx.schema()
            .alter(TABLE, |table| {
                table.string("public_slug").length(200).nullable();
            })
            .await?;
    }
    // The rows a table of the first shape holds: each published or scheduled one is public under
    // the slug it has. No two of a kind share one, by the index that is about to go. The status
    // is asked by its own spelling as well, as everywhere: MySQL and MariaDB read `Publish` as
    // `publish`, and a row under a status of something else's making is public nowhere.
    if as_first_made || !had_column {
        db::table(TABLE)
            .filter(col("status").eq("publish") & col("status").like_case_sensitive("publish"))
            .filter(col("public_slug").is_null())
            .update(values! { public_slug: col("slug") })
            .await?;
    }
    if as_first_made {
        tx.schema()
            .alter(TABLE, |table| {
                table.drop_unique(["type", "slug"]);
            })
            .await?;
    }
    if !tx.schema().has_unique(TABLE, ["type", "public_slug"]).await? {
        tx.schema()
            .alter(TABLE, |table| {
                // Two published entries of one type never share a slug, whatever two saves at
                // once decide.
                table.unique(["type", "public_slug"]);
            })
            .await?;
    }

    Ok(())
}

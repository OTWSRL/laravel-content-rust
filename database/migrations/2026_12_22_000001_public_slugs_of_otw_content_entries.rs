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

use laravel::db::{self, Driver, Transaction, col, values};

const TABLE: &str = "otw_content_entries";
/// The name the first migration's unique index has.
const FIRST_INDEX: &str = "otw_content_entries_type_slug_unique";

/// Whether the first version's unique index is a constraint of the table, as the first migration
/// makes it. On PostgreSQL a unique index can also stand by itself, and is then dropped as an
/// index: a table put into the first shape by hand has one (the second review's probe made its
/// table that way).
async fn is_a_constraint(tx: &mut Transaction<'_>) -> laravel::Result<bool> {
    if tx.driver() != Driver::Postgres {
        return Ok(true);
    }
    let found = db::query!(
        "select 1 from pg_constraint \
         where conname = 'otw_content_entries_type_slug_unique' and conrelid = 'otw_content_entries'::regclass"
    )
    .select_one()
    .await?;

    Ok(found.is_some())
}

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
        let constraint = is_a_constraint(tx).await?;
        tx.schema()
            .alter(TABLE, |table| {
                if constraint {
                    table.drop_unique(["type", "slug"]);
                } else {
                    table.drop_index(FIRST_INDEX);
                }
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

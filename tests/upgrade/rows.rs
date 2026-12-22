// Rows as the first version of the table held them: no `public_slug`. Shared by the fixtures of
// `tests/upgrade.rs`, each of which includes this file and uses what it needs of it.
#![allow(dead_code)]

use laravel::db::{self, Transaction, values};
use laravel::time::Timestamp;

pub const TABLE: &str = "otw_content_entries";

fn moment(text: &str) -> Timestamp {
    text.parse().expect("a moment in time")
}

/// The table has to be as the first migration alone makes it: the fixture is of no use on any
/// other, and says so instead of passing.
pub async fn in_the_first_shape(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let column = tx.schema().has_column(TABLE, "public_slug").await?;
    let old_index = tx.schema().has_unique(TABLE, ["type", "slug"]).await?;
    if column || !old_index {
        return Err(laravel::Error::msg(
            "the first migration no longer makes the table as the first version did: it is history, and is never edited",
        ));
    }

    Ok(())
}

pub async fn old_row(kind: &str, title: &str, slug: &str, status: &str, at: &str) -> laravel::Result<()> {
    let at = moment(at);
    db::table(TABLE)
        .insert(values! {
            "type": kind,
            title: title,
            slug: slug,
            body: format!("<p>{title}</p>"),
            excerpt: "",
            status: status,
            trashed_status: (status == "trash").then_some("publish"),
            author_id: 1,
            menu_order: 0,
            published_at: at,
            month: 202_612,
            created_at: at,
            updated_at: at,
        })
        .await?;

    Ok(())
}

pub const PAST: &str = "2026-12-01T00:00:00Z";
pub const AHEAD: &str = "2026-12-25T00:00:00Z";

//! Categories and tags.
//!
//! The categories and tags themselves, and which post carries which, are in the two tables of
//! Spatie's tags package. An application that uses that package has them already and nothing
//! about them changes here; in any other they are made, by the package's own function.
//!
//! `content_terms` holds what those tables have no place for: a row for each category and each
//! tag, by the tag's own key. It goes when the tag goes, whoever deletes it. `content_state` is one
//! row for all of them.

use laravel::db::{AssertSqlSafe, Transaction};

/// Drops `table`, one of this package's own, when it is there, so that it is made again. MySQL and MariaDB keep each table
/// as it is made, so a run that was cut short has left some, perhaps without their indexes. Nothing is
/// written to one before a run is over, so one with more rows than the run writes itself (`written_here`) is
/// something else's.
async fn begin_again(tx: &mut Transaction<'_>, table: &'static str, written_here: i64) -> laravel::Result<()> {
    if !tx.schema().has_table(table).await? {
        return Ok(());
    }
    let counted = AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}"));
    let there: Option<i64> = tx.query(counted).scalar().await?;
    if there > Some(written_here) {
        return Err(laravel::Error::msg(format!(
            "`{table}`, which categories and tags are to be kept in, is there and has rows, though `migrate` has never \
             made it to the end. Look at what it holds. Rename it, and run `migrate` again: it then makes the table."
        )));
    }

    tx.schema().drop(table).await
}

/// The columns of Spatie's `tags` table that are read and written through its package.
const OF_A_TAG: [&str; 5] = ["id", "name", "slug", "type", "order_column"];

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let config = laravel::config()
        .get::<spatie_tags::Config>()
        .cloned()
        .unwrap_or_default();
    let (tags, carried) = (
        tx.schema().has_table("tags").await?,
        tx.schema().has_table(&config.table).await?,
    );
    if tags || carried {
        // A `tags` table is a common thing for an application to have of its own.
        let owner = [
            "tag_id".to_owned(),
            format!("{}_id", config.morph_name),
            format!("{}_type", config.morph_name),
        ];
        let theirs = tags
            && carried
            && tx.schema().has_columns("tags", OF_A_TAG).await?
            && tx.schema().has_columns(&config.table, owner).await?;
        if !theirs {
            return Err(laravel::Error::msg(format!(
                "categories and tags are kept in the tables `tags` and `{table}` of the spatie-laravel-tags \
                 package. This database has a table of one of those names that is not that package's, or only one \
                 of the two. Rename the table that is in the way and run `migrate` again: it then makes both. \
                 (Another name for `{table}` can be set with TAGS_TABLE. `tags` has no other name.) Where an earlier \
                 `migrate` was cut short, which leaves one of the two on MySQL and MariaDB, that one is empty and can \
                 be dropped instead.",
                table = config.table,
            )));
        }
    } else {
        spatie_tags::migrate(tx).await?;
    }

    begin_again(tx, "content_terms", 0).await?;
    tx.schema()
        .create("content_terms", |table| {
            // A table made on MySQL or MariaDB takes its database's character set unless it
            // names one, and a description may hold any character.
            table.charset("utf8mb4");
            table.foreign_id("tag_id").primary();
            table.foreign(["tag_id"]).references("tags", ["id"]).cascade_on_delete();
            // `content_category` or `content_tag`: the tag's own type again, so that the indexes on
            // the slug and on the name can begin with it. These four columns hold nothing but small
            // letters, digits, `-` and `_`, and in ASCII their indexes fit every row format those
            // servers have.
            table.string("kind").length(20).charset("ascii");
            table.string("slug").length(200).charset("ascii");
            // The SHA-256 of the name in small letters, in hexadecimal: Spatie's table has no index
            // to find a name by.
            table.string("name_key").length(64).charset("ascii");
            // The category a category is under.
            table.foreign_id("parent_id").nullable();
            table.foreign(["parent_id"]).references("tags", ["id"]).null_on_delete();
            table.text("description");
            // `content_category` on the category a post is given when none was chosen for it, and
            // nothing on every other row: the unique index then allows one.
            table.string("default_of").length(20).charset("ascii").nullable();

            // Two copies of the application that add one name in the same moment end with one.
            table.unique(["kind", "slug"]);
            table.unique(["default_of"]);
            table.index(["kind", "name_key"]);
            table.index(["parent_id"]);
        })
        .await?;

    // One row, which is there from the start. Every change to the tree of categories holds it, so that no two of
    // them are made at once and a post that is saved waits for none.
    begin_again(tx, "content_state", 1).await?;
    tx.schema()
        .create("content_state", |table| {
            table.id();
            // From the deletion of a category that left posts without one until each has the default one: when
            // somebody last worked on that, in microseconds since 1970. It is written and compared to the last
            // digit, which a time isn't on every database.
            table.big_integer("unfiled_at").nullable();
        })
        .await?;
    tx.query("INSERT INTO content_state (id) VALUES (1)").insert().await?;

    Ok(())
}

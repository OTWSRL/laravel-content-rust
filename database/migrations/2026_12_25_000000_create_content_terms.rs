//! Categories and tags.
//!
//! The categories and tags themselves, and which post carries which, are in the two tables of
//! Spatie's tags package. An application that uses that package has them already and nothing
//! about them changes here; in any other they are made, by the package's own function.
//!
//! `content_terms` holds what those tables have no place for: a row for each category and each
//! tag, by the tag's own key. It goes when the tag goes, whoever deletes it. `content_state` is one
//! row for all of them.

use laravel::db::Transaction;

/// The columns of Spatie's `tags` table that are read and written through its package.
const OF_A_TAG: [&str; 5] = ["id", "name", "slug", "type", "order_column"];

/// Makes the indexes Spatie's second table lacks. That package makes two after the table, and on MySQL and MariaDB a
/// run that was cut short has kept the table without them: a tag could be on one record twice, and each look at what
/// one carries would read all there is. An index with the same columns in another order is the application's own, and
/// does.
async fn with_their_indexes(tx: &mut Transaction<'_>, config: &spatie_tags::Config) -> laravel::Result<()> {
    let table = &config.table;
    let (id, of) = (
        format!("{}_id", config.morph_name),
        format!("{}_type", config.morph_name),
    );
    let indexes = tx.schema().indexes(table).await?;
    let has = |columns: &[&String], unique: bool| {
        indexes.iter().any(|index| {
            (index.unique || index.primary || !unique)
                && index.columns.len() >= columns.len()
                && (!unique || index.columns.len() == columns.len())
                && columns.iter().all(|column| {
                    index.columns[..columns.len()]
                        .iter()
                        .any(|has| has.eq_ignore_ascii_case(column))
                })
        })
    };
    if !has(&[&of, &id], false) {
        tx.schema()
            .alter(table, |table| {
                table.index([of.clone(), id.clone()]);
            })
            .await?;
    }
    let tag = "tag_id".to_owned();
    if !has(&[&tag, &id, &of], true) {
        let made = tx
            .schema()
            .alter(table, |table| {
                table.unique([tag.clone(), id.clone(), of.clone()]);
            })
            .await;
        made.map_err(|error| {
            if !laravel::db::is_unique_violation(&error) {
                return error;
            }
            laravel::Error::msg(format!(
                "the table `{table}` has no unique index on `tag_id`, `{id}` and `{of}`, which the spatie-laravel-tags \
                 package gives it, and holds a tag on one record more than once. Delete the rows that are there twice and run `migrate` \
                 again: it then makes the index."
            ))
        })?;
    }

    Ok(())
}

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
        let are_theirs = (
            tx.schema().has_columns("tags", OF_A_TAG).await?,
            tx.schema().has_columns(&config.table, owner).await?,
        );
        if are_theirs != (true, true) {
            let mut in_the_way = Vec::new();
            in_the_way.extend((tags && !are_theirs.0).then_some("tags"));
            in_the_way.extend((carried && !are_theirs.1).then_some(config.table.as_str()));
            if in_the_way.is_empty() {
                in_the_way.push(if tags { "tags" } else { &config.table });
            }
            let Err(what_to_do) = crate::begin_again(tx, &in_the_way).await else {
                return Err(laravel::Error::msg("a table was dropped just now: run `migrate` again"));
            };

            return Err(laravel::Error::msg(format!(
                "Categories and tags are kept in the tables `tags` and `{table}` of the spatie-laravel-tags package. This \
                 database has a table of one of those names that is not that package's, or only one of the two. (Where the \
                 application uses that package with another name for `{table}`, set TAGS_TABLE to it. `tags` has no other name.) \
                 {what_to_do}",
                table = config.table,
            )));
        }
    }
    // Before any is made: MySQL and MariaDB keep each as it is made. A run that was cut short there has left the first
    // of these, and perhaps the second, which is taken as it is. Another `content_state` is the application's own.
    let has_the_state = tx.schema().has_column("content_state", "unfiled_at").await?;
    let made = ["content_terms", "content_state"];
    crate::begin_again(tx, if has_the_state { &made[..1] } else { &made }).await?;

    if tags {
        with_their_indexes(tx, &config).await?;
    } else {
        spatie_tags::migrate(tx).await?;
    }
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
    if !has_the_state {
        tx.schema()
            .create("content_state", |table| {
                table.id();
                // From the deletion of a category that left posts without one until each has the default one: when
                // somebody last worked on that, in microseconds since 1970. It is written and compared to the last
                // digit, which a time isn't on every database.
                table.big_integer("unfiled_at").nullable();
            })
            .await?;
    }
    let row: Option<i64> = tx.query("SELECT id FROM content_state WHERE id = 1").scalar().await?;
    if row.is_none() {
        tx.query("INSERT INTO content_state (id) VALUES (1)").insert().await?;
    }

    Ok(())
}

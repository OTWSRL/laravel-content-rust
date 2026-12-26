//! What entries said before, and what somebody typed into an entry's form and hasn't saved.
//!
//! `content_revisions` holds the title, the text and the excerpt an entry had until a save changed them, with who
//! wrote that and when. `content_autosaves` holds one row for each person and entry: the form as they left it. Both
//! go with the entry, whoever deletes it.
//!
//! Who wrote the words an entry has now is in three new columns of `content_entries`. They take nothing, and say so of
//! every entry there is: adding them writes no row on any of the four databases, however many there are.

use laravel::db::Transaction;

const REVISIONS: [&str; 8] = [
    "id",
    "entry_id",
    "title",
    "body",
    "excerpt",
    "written_by",
    "written_at",
    "written_mark",
];
const AUTOSAVES: [&str; 9] = [
    "id",
    "entry_id",
    "user_id",
    "title",
    "body",
    "excerpt",
    "saved_at",
    "written_mark",
    "mark",
];

/// Whether the table is still to be made. One that is there with these columns is this migration's own: on MySQL
/// and MariaDB a run that was cut short keeps what it had made. Any other is the application's.
async fn is_missing<const N: usize>(
    tx: &mut Transaction<'_>,
    table: &str,
    columns: [&str; N],
) -> laravel::Result<bool> {
    if !tx.schema().has_table(table).await? {
        return Ok(true);
    }
    if tx.schema().has_columns(table, columns).await? {
        return Ok(false);
    }

    Err(laravel::Error::msg(format!(
        "what posts and pages said before is kept in the tables `content_revisions` and `content_autosaves`, and this \
         database has another table called `{table}`. Nothing was changed. Rename that table and run `migrate` again."
    )))
}

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Both are asked before anything is made: a refusal leaves nothing behind.
    let revisions = is_missing(tx, "content_revisions", REVISIONS).await?;
    let autosaves = is_missing(tx, "content_autosaves", AUTOSAVES).await?;
    if revisions {
        tx.schema()
            .create("content_revisions", |table| {
                // A table made on MySQL or MariaDB takes its database's character set unless it names one.
                table.charset("utf8mb4");
                table.id();
                table.foreign_id("entry_id");
                table
                    .foreign(["entry_id"])
                    .references("content_entries", ["id"])
                    .cascade_on_delete();
                // The three as `content_entries` has them.
                table.string("title");
                table.medium_text("body");
                table.text("excerpt");
                // The application's user, and nothing where it isn't known. No foreign key: the users' table is the
                // application's.
                table.big_integer("written_by").nullable();
                table.timestamp("written_at").nullable();
                // What the three say, in short: words that were changed on their way here are not shown.
                table.big_integer("written_mark");
                table.index(["entry_id", "id"]);
            })
            .await?;
    }
    if autosaves {
        tx.schema()
            .create("content_autosaves", |table| {
                table.charset("utf8mb4");
                // The entry's key and the user's, as `12-7`: one row for each person and entry, whatever two windows
                // send at once.
                table.string("id").length(41).charset("ascii").primary();
                table.foreign_id("entry_id").index();
                table
                    .foreign(["entry_id"])
                    .references("content_entries", ["id"])
                    .cascade_on_delete();
                table.big_integer("user_id").index();
                table.string("title");
                table.medium_text("body");
                table.text("excerpt");
                table.timestamp("saved_at");
                // As a revision's: words that were changed on their way here are not shown, and the ones the entry has
                // are nobody's news.
                table.big_integer("written_mark");
                // Another at each autosave: a save lets go of the one its own window made, and of no newer one.
                table.string("mark").length(20).charset("ascii");
            })
            .await?;
    }
    if !tx.schema().has_column("content_entries", "written_mark").await? {
        tx.schema()
            .alter("content_entries", |table| {
                // Who wrote the title, the text and the excerpt the entry has, and when. They hold as long as the
                // mark fits the three: something else may have written them since.
                table.big_integer("written_by").nullable();
                table.timestamp("written_at").nullable();
                table.big_integer("written_mark").nullable();
            })
            .await?;
    }
    if !tx.schema().has_column("content_state", "revisions_kept").await? {
        tx.schema()
            .alter("content_state", |table| {
                // No entry has more revisions than this: what was above it was deleted. Nothing while all are kept.
                table.big_integer("revisions_kept").nullable();
            })
            .await?;
    }

    Ok(())
}

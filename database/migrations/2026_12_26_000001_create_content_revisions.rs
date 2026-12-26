//! What entries said before, and what somebody typed into an entry's form and hasn't saved.
//!
//! `content_revisions` holds the title, the text and the excerpt an entry had until a save changed them, with who
//! wrote that and when. `content_autosaves` holds one row for each person and entry: the form as they left it. Both
//! go with the entry, whoever deletes it.
//!
//! Who wrote the words an entry has now is in three new columns of `content_entries`. They take nothing, and say so of
//! every entry there is: adding them writes no row on any of the four databases, however many there are.

use laravel::db::schema::Blueprint;
use laravel::db::{Driver, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Before anything is made: a refusal leaves nothing behind.
    crate::begin_again(tx, &["content_revisions", "content_autosaves"]).await?;

    // The columns come before the tables. Each waits for whoever is reading or writing the entries, which is where a run
    // is most likely to be cut short, and the next run goes on there by itself. And on PostgreSQL the entries are the
    // migration's alone from the first of them on: a table that points at them, made first, holds them against writers
    // only, and a save that has read its entry by then and the migration wait for each other.
    let number: fn(&mut Blueprint, &str) = |table, column| {
        table.big_integer(column).nullable();
    };
    let moment: fn(&mut Blueprint, &str) = |table, column| {
        table.timestamp(column).nullable();
    };
    for (table, column, adds) in [
        // Who wrote the title, the text and the excerpt the entry has, and when. They hold as long as the mark fits the
        // three: something else may have written them since.
        ("content_entries", "written_by", number),
        ("content_entries", "written_at", moment),
        ("content_entries", "written_mark", number),
        // No entry has more revisions than this: what was above it was deleted. Nothing while all are kept.
        ("content_state", "revisions_kept", number),
    ] {
        // MySQL and MariaDB keep a column as soon as it is made, whether or not the run gets to its end. The others undo
        // it with the run.
        let keeps_it = matches!(tx.driver(), Driver::MySql | Driver::MariaDb);
        if !keeps_it || !tx.schema().has_column(table, column).await? {
            tx.schema().alter(table, |table| adds(table, column)).await?;
        }
    }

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
        .await
}

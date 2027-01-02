//! The words of every entry that is published, for the search. Only an application that switches the search on has it.

use laravel::db::{AssertSqlSafe, Driver, Transaction};

/// What the words are found by.
const INDEX: &str = "content_search_words_index";

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let driver = tx.driver();
    let tables: &[&str] = match driver {
        Driver::Sqlite => &["content_search", "content_search_words"],
        _ => &["content_search"],
    };
    crate::begin_again(tx, tables).await?;
    if driver == Driver::Postgres {
        has_every_letter(tx).await?;
    }

    tx.schema()
        .create("content_search", |table| {
            // MySQL's and MariaDB's words are written in ASCII, and this collation tells `A` from `a`.
            table.charset("ascii");
            table.collation("ascii_bin");
            table.foreign_id("entry_id").primary();
            table
                .foreign(["entry_id"])
                .references("content_entries", ["id"])
                .cascade_on_delete();
            // What the words come to: a save that changes none of them writes nothing.
            table.string("made_of").length(32);
            match driver {
                Driver::MySql | Driver::MariaDb => {
                    table.medium_text("words");
                    table.full_text("words").name(INDEX);
                }
                Driver::Postgres => {
                    table.text("words");
                }
                // They are in a table of their own.
                Driver::Sqlite => {}
            }
        })
        .await?;
    let more: &[String] = match driver {
        Driver::MySql | Driver::MariaDb => &[],
        // The words as they are written, each once: nothing of PostgreSQL's own languages, and no second copy of them in the row.
        // New words wait in a list until there are 512 kB of them, and the save that fills it puts them in their places. The
        // server's own 4 MB would take that one save four times as long.
        Driver::Postgres => &[format!(
            "create index {INDEX} on content_search using gin ((words::tsvector)) with (gin_pending_list_limit = 512)"
        )],
        // It keeps no text and no places of words, so it is small. What is taken out of the one table is taken out of the other,
        // also where the entry is deleted.
        Driver::Sqlite => &[
            "create virtual table content_search_words using fts5 \
             (words, content = '', contentless_delete = 1, detail = none, tokenize = \"ascii tokenchars '+='\")"
                .to_owned(),
            "create trigger content_search_is_gone after delete on content_search begin \
             delete from content_search_words where rowid = old.entry_id; end"
                .to_owned(),
        ],
    };
    for statement in more {
        // Written above, every letter of it.
        tx.query(AssertSqlSafe(statement.clone())).statement().await?;
    }

    Ok(())
}

/// Refuses a database whose encoding has some of the letters alone. A text may be written in those, and a word of it need not
/// be: `µ` is the Greek letter in a word.
async fn has_every_letter(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let encoding: Option<String> = tx.query("select current_setting('server_encoding')").scalar().await?;
    match encoding.as_deref() {
        // The second keeps whatever it is given, letter for letter.
        None | Some("UTF8" | "SQL_ASCII") => Ok(()),
        Some(encoding) => Err(laravel::Error::msg(format!(
            "The search keeps the words of every entry, in letters of any language, and the encoding of this database is \
             {encoding}, which doesn't have them all. Nothing was changed. Move the site to a database in UTF8, or take \
             `.search(..)` out of its providers."
        ))),
    }
}

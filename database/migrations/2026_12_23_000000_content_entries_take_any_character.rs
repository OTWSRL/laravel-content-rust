//! On MySQL and MariaDB a table takes the character set of the database it is made in, and the
//! migration that made `content_entries` named none. In a database whose character set is the
//! three-byte `utf8mb3`, or `latin1`, the table could not hold every character a title or a
//! body may have: an emoji was refused with an error, or, where the server is told not to be
//! strict, stored as `?`.
//!
//! This converts the table to `utf8mb4`, which holds them all, when the table or one of its
//! text columns is in another character set. A table that is in `utf8mb4` already is left
//! exactly as it is, and so is every table on PostgreSQL and SQLite, which keep any character
//! whatever the table says.
//!
//! The conversion keeps every row as it reads: each character set these two servers have maps
//! into `utf8mb4`. The columns take the collation the server gives `utf8mb4`. It rewrites the
//! table, so on a large one it takes as long as a copy of it takes.
//!
//! A table whose rows are in InnoDB's COMPACT or REDUNDANT format is given DYNAMIC rows in the
//! same statement. In those two formats an index may hold 767 bytes of a column, the unique
//! index on the public slug needs 800 in `utf8mb4`, and the conversion alone was refused there
//! on every run of `migrate`, which then ran nothing that came after it (the fourth review).
//! DYNAMIC is what both servers give a new table unless they are told otherwise.

use laravel::db::{Driver, Transaction};

/// How many of the table's text columns, and the table's own default, are in another character
/// set than `utf8mb4`. The table is looked for in the database the connection is on.
///
/// Each is asked by a name and by nothing else. A pattern here once read `utf8mb4\_%`, and on
/// a server whose `sql_mode` holds `NO_BACKSLASH_ESCAPES` that matches no collation: a table
/// that was `utf8mb4` already was converted, and took another collation (the fourth review).
/// A collation's name begins with its character set's and an underscore.
const NOT_UTF8MB4: &str = "select \
     (select count(*) from information_schema.columns \
      where table_schema = database() and table_name = 'content_entries' \
      and character_set_name is not null and character_set_name <> 'utf8mb4') \
     + (select count(*) from information_schema.tables \
        where table_schema = database() and table_name = 'content_entries' \
        and left(table_collation, 8) <> 'utf8mb4_')";

/// Whether the table's rows are in a format whose indexes are too short for the public slug in
/// `utf8mb4`.
const SHORT_ROWS: &str = "select count(*) from information_schema.tables \
     where table_schema = database() and table_name = 'content_entries' \
     and lower(row_format) in ('compact', 'redundant')";

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !matches!(tx.driver(), Driver::MySql | Driver::MariaDb) {
        return Ok(());
    }
    let others: Option<i64> = tx.query(NOT_UTF8MB4).scalar().await?;
    if others.unwrap_or_default() == 0 {
        return Ok(());
    }

    let short: Option<i64> = tx.query(SHORT_ROWS).scalar().await?;
    let conversion = if short.unwrap_or_default() == 0 {
        "alter table content_entries convert to character set utf8mb4"
    } else {
        "alter table content_entries row_format = dynamic, convert to character set utf8mb4"
    };
    tx.query(conversion).statement().await?;

    Ok(())
}

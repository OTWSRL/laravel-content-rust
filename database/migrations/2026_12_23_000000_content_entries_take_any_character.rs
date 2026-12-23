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

use laravel::db::{Driver, Transaction};

/// How many of the table's text columns, and the table's own default, are in another character
/// set than `utf8mb4`. The table is looked for in the database the connection is on.
const NOT_UTF8MB4: &str = "select \
     (select count(*) from information_schema.columns \
      where table_schema = database() and table_name = 'content_entries' \
      and character_set_name is not null and character_set_name <> 'utf8mb4') \
     + (select count(*) from information_schema.tables \
        where table_schema = database() and table_name = 'content_entries' \
        and table_collation not like 'utf8mb4\\_%')";

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !matches!(tx.driver(), Driver::MySql | Driver::MariaDb) {
        return Ok(());
    }
    let others: Option<i64> = tx.query(NOT_UTF8MB4).scalar().await?;
    if others.unwrap_or_default() == 0 {
        return Ok(());
    }

    tx.query("alter table content_entries convert to character set utf8mb4")
        .statement()
        .await?;

    Ok(())
}

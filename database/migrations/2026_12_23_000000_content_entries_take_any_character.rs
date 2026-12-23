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
//! into `utf8mb4`. It rewrites the table, so on a large one it takes as long as a copy of it
//! takes.
//!
//! Which collation the columns take is the table's own to say. A table that is in `utf8mb4`
//! itself, with one of its columns in another character set, keeps the collation its owner gave
//! it: its text columns are converted to that one. (Converted with no collation named, every
//! column of such a table took the server's own, and a table its owner had made `utf8mb4_bin`
//! came out with a unique index on the public slug that folds capitals and accents; the fifth
//! review.) A table in another character set has no collation of `utf8mb4` to keep, and its
//! columns take the one the server gives `utf8mb4`.
//!
//! A table whose rows are in InnoDB's COMPACT or REDUNDANT format is given DYNAMIC rows in the
//! same statement. In those two formats an index may hold 767 bytes of a column, the unique
//! index on the public slug needs 800 in `utf8mb4`, and the conversion alone was refused there
//! on every run of `migrate`, which then ran nothing that came after it (the fourth review).
//! DYNAMIC is what both servers give a new table unless they are told otherwise.

use laravel::db::{AssertSqlSafe, Driver, Transaction};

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

/// The table's own collation.
const TABLE_COLLATION: &str = "select table_collation from information_schema.tables \
     where table_schema = database() and table_name = 'content_entries'";

/// `collation` when it is a collation of `utf8mb4` by its name, written as the servers write
/// their collations' names: small letters, digits and underscores, sixty-four at most. It is
/// read from the server's own catalogue and goes into a statement as a name, which no statement
/// takes as a value: so it is held to that alphabet first.
fn of_utf8mb4(collation: &str) -> Option<&str> {
    let plain = collation.len() <= 64
        && collation
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');

    (plain && collation.starts_with("utf8mb4_")).then_some(collation)
}

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !matches!(tx.driver(), Driver::MySql | Driver::MariaDb) {
        return Ok(());
    }
    let others: Option<i64> = tx.query(NOT_UTF8MB4).scalar().await?;
    if others.unwrap_or_default() == 0 {
        return Ok(());
    }

    let short: Option<i64> = tx.query(SHORT_ROWS).scalar().await?;
    let rows = if short.unwrap_or_default() == 0 {
        ""
    } else {
        "row_format = dynamic, "
    };
    let own: Option<String> = tx.query(TABLE_COLLATION).scalar().await?;
    let collation = match own.as_deref().and_then(of_utf8mb4) {
        Some(own) => format!(" collate {own}"),
        None => String::new(),
    };
    // Two fixed texts and a collation's name held to its alphabet: nothing anyone typed.
    tx.query(AssertSqlSafe(format!(
        "alter table content_entries {rows}convert to character set utf8mb4{collation}"
    )))
    .statement()
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::of_utf8mb4;

    #[test]
    fn only_a_collation_of_utf8mb4_by_its_plain_name_is_named_in_the_statement() {
        for own in [
            "utf8mb4_bin",
            "utf8mb4_0900_ai_ci",
            "utf8mb4_uca1400_ai_ci",
            "utf8mb4_general_ci",
        ] {
            assert_eq!(of_utf8mb4(own), Some(own));
        }
        let long = format!("utf8mb4_{}", "a".repeat(60));
        for other in [
            "latin1_swedish_ci",
            "utf8mb3_bin",
            "utf8_general_ci",
            "utf8mb4",
            "",
            "utf8mb4_bin, engine = memory",
            "utf8mb4_bin;",
            "utf8mb4_BIN",
            "utf8mb4_bin ",
            "utf8mb4_`x`",
            long.as_str(),
        ] {
            assert_eq!(of_utf8mb4(other), None, "{other:?}");
        }
    }
}

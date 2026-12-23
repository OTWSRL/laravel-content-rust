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
//! No column that is `utf8mb4` already is given another collation. The conversion names one
//! collation for every text column, so it names the one those columns have: a table of a
//! collation its owner chose, with one column in another character set, comes out with that
//! collation on every text column, and so does a table whose own character set is another one
//! while its columns are `utf8mb4` already. (Converted with no collation named, such a table's
//! columns took the server's own, and a table its owner had made `utf8mb4_bin` came out with a
//! unique index on the public slug that folds capitals and accents; the fifth review, and the
//! check of its fix.) Where no column is `utf8mb4` yet, the table's own collation is named when
//! the table is `utf8mb4`, and otherwise none: the columns take the one the server gives
//! `utf8mb4`. Where the `utf8mb4` columns have more than one collation among them there is no
//! one collation to name: the migration changes nothing, and says which columns are left for
//! their owner to convert.
//!
//! Where every text column is `utf8mb4` already and only the table's own default is another
//! character set, the default is all that is changed: no column and no row is rewritten.
//!
//! A table whose rows are in InnoDB's COMPACT or REDUNDANT format is given DYNAMIC rows in the
//! same statement. In those two formats an index may hold 767 bytes of a column, the unique
//! index on the public slug needs 800 in `utf8mb4`, and the conversion alone was refused there
//! on every run of `migrate`, which then ran nothing that came after it (the fourth review).
//! DYNAMIC is what both servers give a new table unless they are told otherwise.

use laravel::db::{AssertSqlSafe, Driver, Transaction};

/// The table's text columns that are in another character set than `utf8mb4`, by name, and
/// whether the table's own default is. The table is looked for in the database the connection
/// is on.
///
/// Each is asked by a name and by nothing else. A pattern here once read `utf8mb4\_%`, and on
/// a server whose `sql_mode` holds `NO_BACKSLASH_ESCAPES` that matches no collation: a table
/// that was `utf8mb4` already was converted, and took another collation (the fourth review).
/// A collation's name begins with its character set's and an underscore.
const OTHER_COLUMNS: &str = "select coalesce(group_concat(column_name order by ordinal_position separator ', '), '') \
     from information_schema.columns \
     where table_schema = database() and table_name = 'content_entries' \
     and character_set_name is not null and character_set_name <> 'utf8mb4'";
const OTHER_DEFAULT: &str = "select count(*) from information_schema.tables \
     where table_schema = database() and table_name = 'content_entries' \
     and left(table_collation, 8) <> 'utf8mb4_'";

/// Whether the table's rows are in a format whose indexes are too short for the public slug in
/// `utf8mb4`.
const SHORT_ROWS: &str = "select count(*) from information_schema.tables \
     where table_schema = database() and table_name = 'content_entries' \
     and lower(row_format) in ('compact', 'redundant')";

/// The table's own collation.
const TABLE_COLLATION: &str = "select table_collation from information_schema.tables \
     where table_schema = database() and table_name = 'content_entries'";

/// The collation of the text columns that are `utf8mb4` already: nothing when there is none,
/// the collation when they share one, and `*` when they have more than one among them.
const COLUMNS_COLLATION: &str = "select case count(distinct collation_name) \
     when 0 then '' when 1 then min(collation_name) else '*' end \
     from information_schema.columns \
     where table_schema = database() and table_name = 'content_entries' \
     and character_set_name = 'utf8mb4'";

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
    let others: Option<String> = tx.query(OTHER_COLUMNS).scalar().await?;
    let others = others.unwrap_or_default();
    let default: Option<i64> = tx.query(OTHER_DEFAULT).scalar().await?;
    if others.is_empty() && default.unwrap_or_default() == 0 {
        return Ok(());
    }
    // The one collation that leaves every column that is utf8mb4 already as it is: the one
    // those columns have. `*` says they have more than one among them.
    let columns: Option<String> = tx.query(COLUMNS_COLLATION).scalar().await?;
    let columns = columns.unwrap_or_default();
    let shared = of_utf8mb4(&columns);
    if others.is_empty() {
        // Every text column is utf8mb4 already, and only the table's own default is another
        // character set: the default is all that is changed, and no column and no row with it.
        let collation = shared.map(|shared| format!(" collate {shared}")).unwrap_or_default();
        tx.query(AssertSqlSafe(format!(
            "alter table content_entries default character set utf8mb4{collation}"
        )))
        .statement()
        .await?;
        return Ok(());
    }
    let named = match (columns.as_str(), shared) {
        // No column is utf8mb4 yet: the table's own collation, when the table is.
        ("", _) => {
            let own: Option<String> = tx.query(TABLE_COLLATION).scalar().await?;
            own.as_deref().and_then(of_utf8mb4).map(str::to_owned)
        }
        (_, Some(shared)) => Some(shared.to_owned()),
        // More than one collation among them, or a name this can't write into a statement:
        // nothing is converted on a guess.
        (_, None) => {
            return Err(laravel::Error::msg(format!(
                "content_entries has text columns in utf8mb4 with more than one collation among them, and these \
                 in another character set: {others}. Converting the table would give every text column one \
                 collation, and so change columns their owner set. Convert the named columns to utf8mb4 by hand \
                 (`alter table content_entries modify ...`), each in the collation it should have, and run \
                 `migrate` again: it then has nothing left to do."
            )));
        }
    };
    let short: Option<i64> = tx.query(SHORT_ROWS).scalar().await?;
    let rows = if short.unwrap_or_default() == 0 {
        ""
    } else {
        "row_format = dynamic, "
    };
    let collation = match named {
        Some(named) => format!(" collate {named}"),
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

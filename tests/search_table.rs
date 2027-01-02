//! The table the search looks in: made where the search is switched on, refused in words where something is in its way, and
//! gone with all there is.

mod common;

/// The migration itself, as the crate ships it: the tests run its function.
#[path = "../database/search/2027_01_02_200000_create_content_search.rs"]
mod table;

use std::sync::{Arc, Mutex};

use common::searching::{content, having_word};
use common::server::{with_a_host, with_any_host};
use common::types::under;
use common::*;
use laravel::db::{self, AssertSqlSafe};
use laravel::testing::prelude::*;
// The migration calls it by this crate's name, as it does in the package.
use otwdesign_admin::begin_again;
use otwdesign_content::{Kind, Search};

fn on_mysql() -> bool {
    ["mysql", "mariadb"].contains(&driver().as_str())
}

async fn run(sql: &'static str) -> laravel::Result<()> {
    db::default_connection()?.query(sql).statement().await?;

    Ok(())
}

async fn drop_it() -> laravel::Result<()> {
    for table in ["content_search_words", "content_search"] {
        db::default_connection()?.schema().drop_if_exists(table).await?;
    }

    Ok(())
}

/// Runs the migration as `migrate` does, and gives what it says where it refuses.
async fn refused() -> laravel::Result<String> {
    let migrated = db::transaction(async |tx| table::migrate(tx).await).await;

    Ok(migrated.expect_err("something is in its way").to_string())
}

#[laravel::test]
async fn a_table_in_its_way_is_left_and_named() -> laravel::Result<()> {
    with_any_host(
        "content_search_in_its_way",
        content(Search::new(), []),
        |app| app,
        async |_| {
            drop_it().await?;
            run("create table content_search (word varchar(20))").await?;
            run("insert into content_search (word) values ('mine')").await?;
            let said = refused().await?;
            assert!(
                said.starts_with("This migration makes tables that are there already (content_search)"),
                "{said}"
            );
            let mine: Vec<String> = db::table("content_search").pluck("word").await?;
            assert_eq!(mine, ["mine"]);
            drop_it().await?;

            if driver() == "sqlite" {
                run("create table content_search_words (word varchar(20))").await?;
                let said = refused().await?;
                assert!(said.contains("(content_search_words)"), "{said}");
                let made = db::default_connection()?.schema().has_table("content_search").await?;
                assert!(!made, "nothing is made where not all can be");
                drop_it().await?;
            }
            // What a run that was cut short leaves on MySQL and MariaDB, which keep each table as it is made. Whoever does what
            // is said has the table.
            if on_mysql() {
                run("create table content_search (entry_id bigint unsigned primary key)").await?;
                let said = refused().await?;
                assert!(
                    said.contains("drop them, in this order: `content_search`. Then run `migrate` again"),
                    "{said}"
                );
                drop_it().await?;
            }
            db::transaction(async |tx| table::migrate(tx).await).await?;
            let eve = account_as("Eve", "editor").await?;
            let post = under(Kind::Post, &eve, "Hello", None).await?;
            assert_eq!(having_word("hello").await?, [post.id]);

            Ok(())
        },
    )
    .await
}

/// `migrate:fresh` drops what there is, a table for words of SQLite's among it, and makes it again.
#[laravel::test]
async fn it_goes_with_every_other_table_and_comes_again() -> laravel::Result<()> {
    with_any_host(
        "content_search_fresh",
        content(Search::new(), []),
        |app| app,
        async |app| {
            for _ in 0..2 {
                let eve = account_as("Eve", "editor").await?;
                let post = under(Kind::Post, &eve, "Hello", None).await?;
                assert_eq!(having_word("hello").await?, [post.id]);
                app.command("migrate:fresh --force").await.assert_exit_code(0);
                assert_eq!(having_word("hello").await?, Vec::<i64>::new());
            }

            Ok(())
        },
    )
    .await
}

/// An application that switches the search on later has the table with its next `migrate`, whatever was made meanwhile.
#[laravel::test]
async fn it_is_made_when_the_search_is_switched_on() -> laravel::Result<()> {
    with_any_host(
        "content_search_later",
        otwdesign_content::service_provider(),
        |app| app,
        async |app| {
            let has = async || db::default_connection()?.schema().has_table("content_search").await;
            assert!(!has().await?);
            let with_it = server::another_host(app, content(Search::new(), []), |app| app);
            with_it
                .scope(async || {
                    with_it.command("migrate --force").await.assert_exit_code(0);
                    assert!(has().await?);
                    with_it.command("migrate --force").await.assert_exit_code(0);

                    Ok::<_, laravel::Error>(())
                })
                .await?;
            // And one that takes the line out again goes on as before.
            app.command("migrate --force").await.assert_exit_code(0);

            Ok(())
        },
    )
    .await
}

/// MySQL and MariaDB keep each statement that changes a table, whatever becomes of the run it is in. Wherever one ended, whoever
/// runs `migrate` again and does what it says has the table whole.
#[laravel::test]
async fn a_run_that_was_cut_short_is_made_good_wherever_it_ended() -> laravel::Result<()> {
    if !on_mysql() {
        return Ok(());
    }
    with_any_host(
        "content_search_cut_short",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let as_it_is = async || -> laravel::Result<String> {
                let rows = db::default_connection()?
                    .query("show create table content_search")
                    .select()
                    .await?;

                rows[0].try_get("Create Table")
            };
            let is_to_run = async || {
                drop_it().await?;
                db::table("migrations")
                    .filter(db::col("migration").ends_with("create_content_search"))
                    .delete()
                    .await
            };
            let whole = as_it_is().await?;
            assert!(
                whole.contains("FULLTEXT KEY `content_search_words_index` (`words`)") && whole.contains("ascii_bin"),
                "{whole}"
            );
            let ran = Arc::new(Mutex::new(Vec::new()));
            let heard = Arc::clone(&ran);
            db::listen(move |query| heard.lock().unwrap().push(query.sql.clone()));
            is_to_run().await?;
            app.command("migrate --force").await.assert_exit_code(0);
            let made: Vec<String> = std::mem::take(&mut *ran.lock().unwrap());
            let made: Vec<String> = made
                .into_iter()
                .filter(|sql| ["create ", "alter "].iter().any(|verb| sql.starts_with(verb)))
                .collect();
            assert!(!made.is_empty());
            for ended in 1..=made.len() {
                is_to_run().await?;
                for sql in &made[..ended] {
                    db::default_connection()?
                        .query(AssertSqlSafe(sql.clone()))
                        .statement()
                        .await?;
                }
                let again = app.command("migrate --force").await;
                again.assert_exit_code(1);
                again.assert_error_output_contains(
                    "drop them, in this order: `content_search`. Then run `migrate` again",
                );
                drop_it().await?;
                app.command("migrate --force").await.assert_exit_code(0);
                assert_eq!(as_it_is().await?, whole, "after {:?}", made[ended - 1]);
            }

            Ok(())
        },
    )
    .await
}

#[laravel::test]
async fn an_encoding_without_every_letter_is_refused() -> laravel::Result<()> {
    if driver() != "postgres" {
        return Ok(());
    }
    with_a_host(
        "content_search_encodings",
        str::to_owned,
        content(Search::new(), []),
        |app| app,
        async |_| {
            for (name, encoding) in [
                ("content_search_latin1", "LATIN1"),
                ("content_search_ascii", "SQL_ASCII"),
            ] {
                let unprepared = async |sql: String| {
                    db::default_connection()?
                        .query(AssertSqlSafe(sql))
                        .unprepared()
                        .await
                        .map(drop)
                };
                unprepared(format!("drop database if exists {name}")).await?;
                unprepared(format!(
                    "create database {name} encoding '{encoding}' lc_collate 'C' lc_ctype 'C' template template0"
                ))
                .await?;
                let there = server::on_the_database(name, content(Search::new(), []));
                let migrated = there
                    .scope(async || {
                        let migrated = there.command("migrate --force").await;
                        let has = db::default_connection()?.schema().has_table("content_search").await?;
                        db::manager().shutdown().await;

                        Ok::<_, laravel::Error>((migrated, has))
                    })
                    .await?;
                let (answer, has) = migrated;
                if encoding == "LATIN1" {
                    answer.assert_exit_code(1);
                    answer.assert_error_output_contains(
                        "the encoding of this database is LATIN1, which doesn't have them all",
                    );
                } else {
                    answer.assert_exit_code(0);
                }
                assert_eq!(has, encoding != "LATIN1");
                unprepared(format!("drop database {name}")).await?;
            }

            Ok(())
        },
    )
    .await
}

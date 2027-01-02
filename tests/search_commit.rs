//! `content:search` on a server that takes long over a commit. Alone in its file: the whole server is held for it.

mod common;

use std::time::Duration;

use common::searching::{content, post, rows};
use common::server::with_any_host;
use common::*;
use laravel::db::{self, Transaction};
use laravel::task;
use laravel::testing::prelude::*;
use otwdesign_content::Search;

/// Waits until somebody is at `what`, a condition on the sessions of the server.
async fn until_somebody(tx: &mut Transaction<'_>, what: &'static str) -> laravel::Result<()> {
    for _ in 0..600 {
        let sessions = format!("select id from information_schema.processlist where db = database() and {what}");
        if !tx.query(db::AssertSqlSafe(sessions)).select().await?.is_empty() {
            return Ok(());
        }
        task::sleep(Duration::from_millis(50)).await;
    }

    panic!("nobody was at {what}");
}

/// A small server writes its index of the words in the commit, which has taken longer than a change of the command's may. Nobody knows then
/// whether the words were kept: each entry is looked at again, and the command goes on.
#[laravel::test]
async fn a_commit_that_takes_too_long_ends_nothing() -> laravel::Result<()> {
    if !matches!(driver().as_str(), "mysql" | "mariadb") {
        return Ok(());
    }
    with_any_host(
        "content_search_commit",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let ada = account_as("Ada", "administrator").await?;
            let water = post(&ada, "Water", "").await?;
            let ice = post(&ada, "Ice", "").await?;
            db::table("content_search").delete().await?;
            db::default_connection()?
                .query("create trigger slow before insert on content_search for each row do sleep(1)")
                .unprepared()
                .await?;
            // It is let through once the rows are written, and every commit waits for it then.
            let holds = task::spawn(async {
                db::transaction(async |tx| {
                    until_somebody(tx, "state = 'User sleep'").await?;
                    tx.query("flush tables with read lock").unprepared().await?;
                    until_somebody(
                        tx,
                        "state like 'Waiting for%lock' and info like 'insert into content_search%'",
                    )
                    .await?;
                    tx.query("unlock tables").unprepared().await.map(drop)
                })
                .await
            });
            let ran = app.command("content:search").await;
            let said = format!("{}{}", ran.output(), ran.error_output());
            holds.await??;
            assert_eq!(ran.exit_code(), 0, "{said}");
            assert!(
                said.contains("Entries that had no words in the search, and have them now: 2."),
                "{said}"
            );
            assert_eq!(rows().await?, [water.id, ice.id]);

            Ok(())
        },
    )
    .await
}

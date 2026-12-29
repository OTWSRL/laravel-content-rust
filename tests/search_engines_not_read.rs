//! Whether search engines are discouraged, where the database can't be asked. It reads the log, so it is alone in its file:
//! a look of another test's whose database is dropped under it leaves a line too.

mod common;

use std::time::Duration;

use common::log::{keep_the_log, logged};
use common::reading::*;
use common::server::{another, with_any_site};
use common::*;
use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use otwdesign_content::discourages_search_engines;

/// Renames the table, so that every look at it fails, or gives it its name back.
async fn renamed(from: &str, to: &str) -> laravel::Result<()> {
    db::connection(&driver())?.schema().rename(from, to).await
}

/// A copy that can't read the setting keeps the last value it knew, and one that never could says nothing. The log
/// hears of it once, and once more when it can be read again.
#[laravel::test]
async fn what_cant_be_read_leaves_what_was_known() -> laravel::Result<()> {
    keep_the_log();
    with_any_site("content_not_read", with_a_page, async |app| {
        account_as("Ada", "administrator").await?;
        let adas = enter(app, "Ada").await;
        tick(app, &adas, true).await.assert_redirect_to(SCREEN);
        let new = another(app, with_a_page);

        renamed("content_settings", "elsewhere").await?;
        for _ in 0..3 {
            app.tick(TICK).await?;
            new.tick(TICK).await?;
        }
        assert_eq!(told(&app.get("/front/page").await), DISCOURAGED);
        assert_eq!(told(&new.get("/front/page").await), NOTHING);
        // Where nothing is kept in memory, not knowing is an error and no answer.
        assert!(app.scope(discourages_search_engines).await.is_err());
        let said = |words: &str| logged().iter().filter(|line| line.contains(words)).count();
        assert_eq!(
            said("whether search engines are discouraged can't be read"),
            2,
            "once for each copy"
        );

        // A visit has it tried again a minute later, and the ones after it don't.
        new.travel(60.seconds());
        assert_eq!(told(&new.get("/front/page").await), NOTHING);
        tokio::time::sleep(Duration::from_millis(300)).await;
        renamed("elsewhere", "content_settings").await?;
        new.travel(59.seconds());
        for _ in 0..5 {
            assert_eq!(told(&new.get("/front/page").await), NOTHING);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        new.travel(1.second());
        follows(&new, &DISCOURAGED).await;
        for _ in 0..2 {
            app.tick(TICK).await?;
            new.tick(TICK).await?;
        }
        assert_eq!(said("can be read again"), 2, "{:?}", logged());

        Ok(())
    })
    .await
}

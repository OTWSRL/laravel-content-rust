//! What the page says after a save, and what it calls the state of the entry.

mod common;

use std::time::{Duration, Instant};

use common::server::with_a_database;
use common::*;
use laravel::db::{self, col};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};
use serde_json::{Value, json};

const NOW: &str = "2026-12-20T09:00:00Z";
const LATER: &str = "2026-12-22T10:30";

/// The address of the form that an added entry leads into.
fn form_of(added: &TestResponse) -> String {
    let to = added.header("location").unwrap();

    to[to.find("/admin/").unwrap()..].to_owned()
}

async fn words(app: &Application, sent: &TestResponse, edit: &str) -> String {
    let said = notice(app, sent, edit).await;
    assert_eq!(said["kind"], "success", "{said}");

    said["message"].as_str().unwrap().to_owned()
}

/// What the form calls the state that a published entry is in.
async fn called(app: &Application, session: &TestResponse, edit: &str) -> Value {
    let form = page(app, session, edit).await;
    let fields = form["fields"].as_array().unwrap();
    let status = fields.iter().find(|field| field["key"] == "status").unwrap();
    let options = status["options"].as_array().unwrap();

    options.iter().find(|option| option[0] == "publish").unwrap()[1].clone()
}

#[laravel::test(app = create)]
async fn the_page_says_where_a_save_has_taken_the_entry(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let on = |date: &'static str| [("title", "Minutes"), ("status", "publish"), ("published_at", date)];
    let as_a = |status: &'static str| [("title", "Minutes"), ("status", status), ("published_at", "")];
    for (screen, entry) in [("posts", "Post"), ("pages", "Page")] {
        let scheduled = format!("{entry} scheduled for: 2026/12/22 at 10:30 am.");
        let added = add(&app, &eves, screen, &as_a("draft")).await;
        added.assert_added(screen);
        let edit = form_of(&added);
        assert_eq!(words(&app, &added, &edit).await, format!("{entry} draft updated."));
        let id = edit.split('/').nth(3).unwrap().parse().unwrap();
        for (sent, says) in [
            (as_a("draft"), format!("{entry} draft updated.")),
            (as_a("pending"), format!("{entry} submitted.")),
            (as_a("pending"), format!("{entry} submitted.")),
            (as_a("publish"), format!("{entry} published.")),
            (as_a("publish"), format!("{entry} updated.")),
            (on(LATER), scheduled.clone()),
            (as_a("publish"), scheduled.clone()),
            (on("2026-12-19T10:30"), format!("{entry} published.")),
            (on("2026-12-18T10:30"), format!("{entry} updated.")),
            (as_a("draft"), format!("{entry} draft updated.")),
        ] {
            let saved = save(&app, &eves, screen, id, &sent).await;
            assert_eq!(words(&app, &saved, &edit).await, says, "{sent:?}");
        }
        for (sent, says) in [
            (as_a("pending"), format!("{entry} submitted.")),
            (as_a("publish"), format!("{entry} published.")),
            (on(LATER), scheduled),
        ] {
            let added = add(&app, &eves, screen, &sent).await;
            assert_eq!(words(&app, &added, &form_of(&added)).await, says, "{sent:?}");
        }
    }

    Ok(())
}

/// Until its time has come an entry that is published for later is called that, in its own form and in no other.
#[laravel::test(app = create)]
async fn a_scheduled_entry_is_called_so_until_its_time(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let later = plant(
        Kind::Post,
        &eve,
        "Later",
        Status::Publish,
        moment("2026-12-22T10:30:00Z"),
    )
    .await?;
    let edit = format!("/admin/posts/{}/edit", later.id);
    assert_eq!(called(&app, &eves, &edit).await, "Scheduled");
    assert_eq!(called(&app, &eves, "/admin/posts/new").await, "Published");

    // Saved as it stands it is scheduled still: it is the same state under another name.
    let saved = save(
        &app,
        &eves,
        "posts",
        later.id,
        &[("title", "Later"), ("status", "publish")],
    )
    .await;
    assert_eq!(
        words(&app, &saved, &edit).await,
        "Post scheduled for: 2026/12/22 at 10:30 am."
    );
    app.travel_to(moment("2026-12-22T10:30:00Z"));
    let eves = enter(&app, "Eve").await;
    assert_eq!(called(&app, &eves, &edit).await, "Published");

    Ok(())
}

/// Two people publish the same draft at one moment. The save that comes second finds it published.
#[laravel::test]
async fn of_two_who_publish_it_the_first_is_told_that_it_is_published() -> laravel::Result<()> {
    with_a_database("content_published_twice", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        account_as("Ada", "administrator").await?;
        let (eves, adas) = (enter(app, "Eve").await, enter(app, "Ada").await);
        let post = plant(Kind::Post, &eve, "Minutes", Status::Draft, moment(NOW)).await?.id;
        let edit = format!("/admin/posts/{post}/edit");

        // Something holds the post until both of them have come for it.
        let mut held = db::begin().await?;
        let row = db::table("content_entries")
            .filter(col("id").eq(post))
            .lock_for_update();
        assert_eq!(held.scope(async |_| row.pluck::<i64>("id").await).await?, [post]);
        let both_wait = async {
            let begun = Instant::now();
            let mut waited = 0;
            while waited != 2 && begun.elapsed() < Duration::from_secs(5) {
                waited = waiting().await?;
            }
            held.rollback().await?;

            Ok::<_, laravel::Error>(waited)
        };
        let publish = [("title", "Minutes"), ("status", "publish")];
        let (hers, others, waited) = tokio::join!(
            save(app, &eves, "posts", post, &publish),
            save(app, &adas, "posts", post, &publish),
            both_wait
        );
        assert_eq!(waited?, 2, "both came while it was a draft");
        let mut said = [words(app, &hers, &edit).await, words(app, &others, &edit).await];
        said.sort();
        assert_eq!(json!(said), json!(["Post published.", "Post updated."]));

        Ok(())
    })
    .await
}

/// How many sessions wait for a lock in this database.
async fn waiting() -> laravel::Result<i64> {
    let asks = if driver() == "postgres" {
        "select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'"
    } else {
        "select count(*) from information_schema.innodb_trx t join information_schema.processlist p \
         on p.id = t.trx_mysql_thread_id where t.trx_state = 'LOCK WAIT' and p.db = database()"
    };
    // MySQL and MariaDB answer from a copy, which is made anew once nobody has asked for a tenth of a second.
    tokio::time::sleep(Duration::from_millis(150)).await;
    let many: Option<i64> = db::default_connection()?.query(asks).scalar().await?;

    Ok(many.unwrap_or_default())
}

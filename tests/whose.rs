//! What becomes of the posts and pages of somebody who is deleted from the Users screen: the page that asks once more says how
//! many there are, and gives them to somebody else or leaves them.

mod common;

use common::server::with_any_site;
use common::*;
use laravel::db::{self, col};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};
use serde_json::{Value, json};

const THEN: &str = "2026-12-01T00:00:00Z";

/// What the page says is theirs.
async fn said_of(app: &Application, session: &TestResponse, who: &[&Account]) -> Vec<String> {
    let props = page(app, session, &address(who)).await;
    let parts = props["options"]["sections"][0]["card"]["parts"]
        .as_array()
        .unwrap()
        .clone();
    let texts: Vec<&str> = parts.iter().filter_map(|part| part["text"].as_str()).collect();
    let owned = texts.iter().position(|text| text.starts_with("Content owned by"));

    owned
        .map(|place| texts[place + 1].split(", ").map(str::to_owned).collect())
        .unwrap_or_default()
}

fn address(who: &[&Account]) -> String {
    let ids: Vec<String> = who.iter().map(|account| account.id.to_string()).collect();

    format!("/admin/users/delete?ids={}", ids.join(","))
}

/// Presses "Confirm Deletion", with what is theirs for `to` or with "Nobody: leave it as it is", and returns the answer.
async fn confirm(app: &Application, session: &TestResponse, who: &[&Account], to: Option<&Account>) -> Value {
    let to = to.map_or_else(|| ":nobody".to_owned(), |to| to.id.to_string());
    let answer = app
        .post(address(who))
        .with_cookies_from(session)
        .header("accept", "application/json")
        .json(json!({ "action": "delete", "values": { "to": to } }))
        .await;
    answer.assert_ok();

    answer.json()
}

/// The dates aren't looked at, which would take SQLite seconds with many entries.
#[laravel::test(app = create)]
async fn one_in_the_trash_counts_there_whatever_its_dates_are(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let post = plant(Kind::Post, &people.author, "Old", Status::Trash, moment(THEN)).await?;
    db::query!("update content_entries set published_at = '9999-12-31 23:59:59' where id = {post.id}")
        .update()
        .await?;
    assert_eq!(
        said_of(&app, &session, &[&people.author]).await,
        ["1 post in the Trash"]
    );

    Ok(())
}

/// What the list of users says after it.
async fn told(app: &Application, session: &TestResponse) -> String {
    page(app, session, "/admin/users").await["admin"]["notice"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

async fn how_many(author: i64) -> laravel::Result<u64> {
    Entry::query().filter(Entry::author_id.eq(author)).count().await
}

#[laravel::test(app = create)]
async fn what_the_page_counts_is_what_the_lists_count_and_what_is_given(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let art = &people.author;
    assert!(said_of(&app, &session, &[art]).await.is_empty());

    let later = moment("2030-01-01T00:00:00Z");
    for (kind, title, status, at) in [
        (Kind::Post, "Out", Status::Publish, moment(THEN)),
        (Kind::Post, "To come", Status::Publish, later),
        (Kind::Post, "Draft", Status::Draft, moment(THEN)),
        (Kind::Post, "Waiting", Status::Pending, moment(THEN)),
        (Kind::Post, "Binned", Status::Trash, moment(THEN)),
        (Kind::Page, "About", Status::Publish, moment(THEN)),
        (Kind::Page, "Old", Status::Trash, moment(THEN)),
        (Kind::Page, "Older", Status::Trash, moment(THEN)),
    ] {
        plant(kind, art, title, status, at).await?;
    }
    // One in a status of something else's, which the list has among the drafts, and one of another type, which no list has.
    let odd = plant(Kind::Post, art, "Odd", Status::Draft, moment(THEN)).await?.id;
    let elsewhere = plant(Kind::Post, art, "Elsewhere", Status::Draft, moment(THEN))
        .await?
        .id;
    db::query!("update content_entries set status = 'archived' where id = {odd}")
        .update()
        .await?;
    db::query!("update content_entries set type = 'product' where id = {elsewhere}")
        .update()
        .await?;
    plant(Kind::Post, &people.editor, "Hers", Status::Draft, moment(THEN)).await?;

    // Nothing of anybody else is on the lists but one draft of hers. "All" is every view but the Trash.
    let all = |views: &std::collections::BTreeMap<String, u64>| {
        ["publish", "future", "draft", "pending"]
            .iter()
            .map(|view| views[*view])
            .sum::<u64>()
    };
    let (posts, pages) = (
        counts(&page(&app, &session, "/admin/posts").await),
        counts(&page(&app, &session, "/admin/pages").await),
    );
    assert_eq!(
        (all(&posts) - 1, posts["trash"], all(&pages), pages["trash"]),
        (5, 1, 1, 2)
    );
    assert_eq!(
        said_of(&app, &session, &[art]).await,
        [
            "5 posts",
            "1 post in the Trash",
            "1 page",
            "2 pages in the Trash",
            "1 other entry"
        ]
    );
    assert_eq!(said_of(&app, &session, &[art, &people.editor]).await[0], "6 posts");

    let before = as_they_are().await?;
    confirm(&app, &session, &[art], Some(&people.contributor)).await;
    assert_eq!(told(&app, &session).await, "1 user deleted. 10 items were given to Cy.");
    assert_eq!(
        (how_many(art.id).await?, how_many(people.contributor.id).await?),
        (0, 10)
    );
    // Whose it is and nothing else: not even when it was changed.
    assert_eq!(as_they_are().await?, before);

    Ok(())
}

/// Every entry as it is stored, but for its author.
async fn as_they_are() -> laravel::Result<Vec<Value>> {
    #[derive(laravel::db::FromRow)]
    struct Stored {
        id: i64,
        title: String,
        slug: String,
        body: String,
        status: String,
        published_at: laravel::time::Timestamp,
        created_at: Option<laravel::time::Timestamp>,
        updated_at: Option<laravel::time::Timestamp>,
    }
    let rows: Vec<Stored> = db::table(TABLE).order_by(col("id").asc()).get().await?;

    Ok(rows
        .iter()
        .map(|row| {
            json!([
                row.id,
                row.title,
                row.slug,
                row.body,
                row.status,
                row.published_at.to_string(),
                row.created_at.map(|at| at.to_string()),
                row.updated_at.map(|at| at.to_string())
            ])
        })
        .collect())
}

/// What was so before there was a choice: the entries stay, and nobody has them.
#[laravel::test(app = create)]
async fn left_as_they_are_they_have_nobody(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let art = people.author.id;
    plant(Kind::Post, &people.author, "Minutes", Status::Publish, moment(THEN)).await?;
    confirm(&app, &session, &[&people.author], None).await;
    assert_eq!(told(&app, &session).await, "1 user deleted.");
    assert_eq!(how_many(art).await?, 1);
    let list = page(&app, &session, "/admin/posts").await;
    assert_eq!(column(&list, "author"), ["—"]);

    Ok(())
}

/// What was said of an entry before it was somebody else's keeps the name of whoever wrote it.
#[laravel::test(app = create)]
async fn an_earlier_version_stays_whose_it_was(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (session, arts) = (enter(&app, "Ada").await, enter(&app, "Art").await);
    let words = [("title", "Minutes"), ("body", "<p>one</p>"), ("status", "draft")];
    add(&app, &arts, "posts", &words).await;
    let post = titled("Minutes").await?.id;
    let words = [("title", "Minutes"), ("body", "<p>two</p>"), ("status", "draft")];
    save(&app, &arts, "posts", post, &words).await;
    let versions = db::table("content_revisions").count().await?;
    assert!(versions > 0);

    confirm(&app, &session, &[&people.author], Some(&people.editor)).await;
    assert_eq!(stored(post).await?.unwrap().author_id, people.editor.id);
    assert_eq!(db::table("content_revisions").count().await?, versions);
    let by: Vec<i64> = db::table("content_revisions").pluck(col("written_by")).await?;
    assert!(by.iter().all(|by| *by == people.author.id), "{by:?}");

    Ok(())
}

/// The words it was added with too, which nobody has saved again since. The next version they become has the name of whoever
/// typed them, through however many hands the entry goes.
#[laravel::test(app = create)]
async fn the_words_it_was_added_with_stay_whose_they_were(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (session, arts) = (enter(&app, "Ada").await, enter(&app, "Art").await);
    let words = |title, body, status| [("title", title), ("body", body), ("status", status)];
    let (one, other) = ("Minutes", "Agenda");
    for title in [one, other] {
        add(&app, &arts, "posts", &words(title, "<p>one</p>", "draft")).await;
    }

    confirm(&app, &session, &[&people.author], Some(&people.editor)).await;
    confirm(&app, &session, &[&people.editor], Some(&people.contributor)).await;
    // One is saved with other words at once, and one with the same before that.
    let (one, other) = (titled(one).await?, titled(other).await?);
    assert_eq!([one.author_id, other.author_id], [people.contributor.id; 2]);
    save(
        &app,
        &session,
        "posts",
        other.id,
        &words("Agenda", "<p>one</p>", "pending"),
    )
    .await;
    save(
        &app,
        &session,
        "posts",
        one.id,
        &words("Minutes", "<p>two</p>", "draft"),
    )
    .await;
    save(
        &app,
        &session,
        "posts",
        other.id,
        &words("Agenda", "<p>two</p>", "draft"),
    )
    .await;
    let by: Vec<Option<i64>> = db::table("content_revisions").pluck(col("written_by")).await?;
    assert_eq!(by, [Some(people.author.id); 2]);

    Ok(())
}

/// More than one deletion gives with it goes in pieces before it, and all of it.
#[laravel::test]
async fn a_lot_is_given_whole() -> laravel::Result<()> {
    with_any_site(
        "content_whose_many",
        |app| app,
        async |app| {
            let people = people().await?;
            let session = enter(app, "Ada").await;
            for part in 0..13 {
                let rows: Vec<db::Values> = (0..500)
                    .map(|nth| {
                        let title = format!("Post {part}-{nth}");
                        db::values! {
                            r#type: "post", title: title.clone(), slug: title.clone(), body: "<p>x</p>", excerpt: "",
                            status: "draft", author_id: people.author.id, published_at: moment(THEN), month: 202_612,
                            created_at: moment(THEN), updated_at: moment(THEN),
                        }
                    })
                    .collect();
                db::table(TABLE).insert(rows).await?;
            }
            assert_eq!(said_of(app, &session, &[&people.author]).await, ["6500 posts"]);
            let answer = confirm(app, &session, &[&people.author], Some(&people.editor)).await;
            assert_eq!(answer["leave"], "/admin/users", "{answer}");
            assert_eq!(
                told(app, &session).await,
                "1 user deleted. 6500 items were given to Eve."
            );
            assert_eq!(
                (how_many(people.author.id).await?, how_many(people.editor.id).await?),
                (0, 6_500)
            );

            Ok(())
        },
    )
    .await
}

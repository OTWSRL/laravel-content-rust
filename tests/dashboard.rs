//! The package's boxes on the Dashboard, "At a Glance" and "Activity": what they count and name, for whom, and what they
//! ask the database.

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::{Value, json};

const NOW: &str = "2026-12-22T10:00:00Z";
const BOXES: &str = "/admin/dashboard.boxes";
const GLANCE: &str = "at-a-glance";
const ACTIVITY: &str = "activity";

/// What the boxes hold for somebody, by the box's id. One that failed is `null`.
async fn boxes(app: &Application, session: &TestResponse) -> BTreeMap<String, Value> {
    let answer = app.get(BOXES).with_cookies_from(session).await;
    answer.assert_ok();

    answer
        .text()
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line is JSON of its own"))
        .map(|line: Value| (line["id"].as_str().unwrap().to_owned(), line["card"]["parts"].clone()))
        .collect()
}

/// The items of a box, each with where it leads.
fn items(parts: &Value) -> Vec<(String, Option<String>)> {
    let text = |value: &Value| value.as_str().map(ToOwned::to_owned);

    parts
        .as_array()
        .expect("the box is there")
        .iter()
        .flat_map(|part| match part["part"].as_str() {
            Some("items") => part["items"].as_array().unwrap().clone(),
            Some("item") => vec![part["item"].clone()],
            _ => Vec::new(),
        })
        .map(|item| (text(&item["label"]).unwrap(), text(&item["href"])))
        .collect()
}

fn leads(label: &str, to: &str) -> (String, Option<String>) {
    (label.to_owned(), Some(to.to_owned()))
}

fn says(label: &str) -> (String, Option<String>) {
    (label.to_owned(), None)
}

/// Every statement that reads or writes rows, since the last `take`.
#[derive(Clone, Default)]
struct Statements(Arc<Mutex<Vec<String>>>);

impl Statements {
    fn listen() -> Self {
        let statements = Self::default();
        let seen = statements.clone();
        db::listen(move |query| {
            seen.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(query.sql.clone());
        });

        statements
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
            .into_iter()
            .filter(|sql| sql.trim_start().to_lowercase().starts_with("select"))
            .collect()
    }
}

/// Only what the public finds is counted: no draft, nothing that waits, nothing in the Trash, nothing for later, and no
/// row that something else wrote. The number leads to that list for whoever has it.
#[laravel::test]
async fn at_a_glance_counts_what_is_published_and_nothing_else() -> laravel::Result<()> {
    let app = create();
    app.travel_to(moment(NOW));
    app.scope(async || {
        let people = people().await?;
        let (adas, arts) = (enter(&app, "Ada").await, enter(&app, "Art").await);
        assert_eq!(
            boxes(&app, &adas).await[GLANCE],
            json!([{ "part": "text", "text": "Nothing is published yet." }])
        );

        let (past, later) = (moment("2026-12-01T00:00:00Z"), moment("2027-01-01T00:00:00Z"));
        let ada = &people.administrator;
        plant(Kind::Post, ada, "One", Status::Publish, past).await?;
        plant(Kind::Post, ada, "Sketch", Status::Draft, past).await?;
        plant(Kind::Post, ada, "Waits", Status::Pending, past).await?;
        plant(Kind::Post, ada, "Gone", Status::Trash, past).await?;
        plant(Kind::Post, ada, "Later", Status::Publish, later).await?;
        plant(Kind::Page, ada, "Home", Status::Publish, past).await?;
        plant(Kind::Page, ada, "About", Status::Publish, moment(NOW)).await?;
        for (number, status) in ["Publish", "private"].into_iter().enumerate() {
            let odd = plant(Kind::Post, ada, &format!("Odd {number}"), Status::Publish, past).await?;
            db::table("content_entries")
                .filter(col("id").eq(odd.id))
                .update(values! { status: status })
                .await?;
        }
        assert_eq!(
            boxes(&app, &adas).await[GLANCE],
            json!([{ "part": "items", "items": [
                { "label": "1 Published post", "href": "/admin/posts?view=publish", "icon": "post" },
                { "label": "2 Published pages", "href": "/admin/pages?view=publish", "icon": "page" },
            ] }])
        );
        // An author has no list of pages.
        assert_eq!(
            items(&boxes(&app, &arts).await[GLANCE]),
            [
                leads("1 Published post", "/admin/posts?view=publish"),
                says("2 Published pages")
            ]
        );
        // What the number leads to holds as many.
        for (screen, entries) in [("posts", 1), ("pages", 2)] {
            let list = page(&app, &adas, &format!("/admin/{screen}?view=publish")).await;
            assert_eq!(titles(&list).len(), entries, "{screen}");
        }

        Ok(())
    })
    .await
}

/// Each person has the boxes WordPress shows them: At a Glance is for whoever writes posts, Activity for everybody who may
/// enter the admin.
#[laravel::test]
async fn a_reader_has_activity_and_whoever_writes_has_both() -> laravel::Result<()> {
    let app = create();
    app.scope(async || {
        people().await?;
        role_with("pages-only", &["access_admin", "edit_pages"]).await?;
        account_as("Pat", "pages-only").await?;
        for (name, theirs) in [
            ("Ada", vec!["At a Glance", "Activity"]),
            ("Eve", vec!["At a Glance", "Activity"]),
            ("Art", vec!["At a Glance", "Activity"]),
            ("Cy", vec!["At a Glance", "Activity"]),
            ("Pat", vec!["Activity"]),
            ("Sue", vec!["Activity"]),
        ] {
            let session = enter(&app, name).await;
            let props = page(&app, &session, "/admin").await;
            let shown: Vec<&str> = props["boxes"]["boxes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|one| one["title"].as_str().unwrap())
                .collect();
            assert_eq!(shown, theirs, "{name}");
            assert_eq!(boxes(&app, &session).await.len(), theirs.len(), "{name}");
        }

        Ok(())
    })
    .await
}

/// WordPress's line under the numbers, for whoever may change the setting, and for nobody else.
#[laravel::test]
async fn whoever_may_change_it_reads_that_search_engines_are_discouraged() -> laravel::Result<()> {
    let app = create();
    app.scope(async || {
        people().await?;
        role_with(
            "reads-settings",
            &["access_admin", "edit_posts", "manage_reading_settings"],
        )
        .await?;
        account_as("Rae", "reads-settings").await?;
        let line = leads("Search engines discouraged", "/admin/settings/reading");
        for (on, shown) in [(false, false), (true, true), (false, false)] {
            db::table("content_settings")
                .upsert(
                    values! { id: 1_i64, discourages_search_engines: on },
                    ["id"],
                    ["discourages_search_engines"],
                )
                .await?;
            for (name, may) in [("Ada", true), ("Rae", true), ("Eve", false), ("Art", false)] {
                let session = enter(&app, name).await;
                let glance = boxes(&app, &session).await[GLANCE].clone();
                assert_eq!(items(&glance).contains(&line), shown && may, "{name} {on}");
                let red = json!([{ "label": line.0, "href": line.1, "warns": true }]);
                assert_eq!(glance[1]["items"] == red, shown && may, "{name} {on}");
            }
        }

        Ok(())
    })
    .await
}

/// The next five and the last five, each led by when. A post leads to its form for whoever may edit it, and to its page on
/// the site for everybody else.
#[laravel::test]
async fn activity_names_what_is_published_next_and_last() -> laravel::Result<()> {
    let app = on_site().with_env("CONTENT_TIMEZONE", "Europe/Rome").create();
    app.travel_to(moment(NOW));
    app.scope(async || {
        let people = people().await?;
        let adas = enter(&app, "Ada").await;
        assert_eq!(
            boxes(&app, &adas).await[ACTIVITY],
            json!([{ "part": "text", "text": "No activity yet!" }])
        );

        let mut ids = BTreeMap::new();
        for (author, title, status, at) in [
            (&people.administrator, "Oldest", Status::Publish, "2025-11-01T08:00:00Z"),
            (&people.administrator, "Old", Status::Publish, "2025-12-31T23:30:00Z"),
            (&people.editor, "Eves", Status::Publish, "2026-12-01T08:05:00Z"),
            (&people.author, "Arts", Status::Publish, "2026-12-02T08:00:00Z"),
            (&people.contributor, "Cys", Status::Publish, "2026-12-03T08:00:00Z"),
            (&people.administrator, "Fresh", Status::Publish, "2026-12-22T09:59:00Z"),
            (&people.administrator, "Draft", Status::Draft, "2026-12-22T09:58:00Z"),
            (&people.administrator, "Bin", Status::Trash, "2026-12-22T09:58:00Z"),
            (
                &people.administrator,
                "Tonight",
                Status::Publish,
                "2026-12-22T22:00:00Z",
            ),
            (&people.author, "Arts next", Status::Publish, "2026-12-23T08:00:00Z"),
            (&people.administrator, "Next 3", Status::Publish, "2026-12-24T08:00:00Z"),
            (&people.administrator, "Next 4", Status::Publish, "2026-12-25T08:00:00Z"),
            (&people.administrator, "Next 5", Status::Publish, "2027-01-01T08:00:00Z"),
            (&people.administrator, "Next 6", Status::Publish, "2027-01-02T08:00:00Z"),
        ] {
            let entry: Entry = plant(Kind::Post, author, title, status, moment(at)).await?;
            ids.insert(title, entry.id);
        }
        // A page is no activity.
        plant(
            Kind::Page,
            &people.administrator,
            "A page",
            Status::Publish,
            moment("2026-12-22T09:59:30Z"),
        )
        .await?;
        let edit = |title: &str| format!("/admin/posts/{}/edit", ids[title]);

        let row = |when: &str, title: &str| {
            json!({ "part": "item", "label": when,
                "item": { "label": title, "href": edit(title), "says": format!("Edit “{title}”") } })
        };
        assert_eq!(
            boxes(&app, &adas).await[ACTIVITY],
            json!([
                { "part": "heading", "text": "Publishing Soon" },
                row("Today, 11:00 pm", "Tonight"),
                row("Tomorrow, 9:00 am", "Arts next"),
                row("Dec 24th, 9:00 am", "Next 3"),
                row("Dec 25th, 9:00 am", "Next 4"),
                row("Jan 1st 2027, 9:00 am", "Next 5"),
                { "part": "heading", "text": "Recently Published" },
                row("Today, 10:59 am", "Fresh"),
                row("Dec 3rd, 9:00 am", "Cys"),
                row("Dec 2nd, 9:00 am", "Arts"),
                row("Dec 1st, 9:05 am", "Eves"),
                row("Jan 1st, 12:30 am", "Old"),
            ])
        );

        // An author reads of no post that somebody else has for later. A contributor may not change what is published,
        // not even their own; a subscriber nothing.
        let recent = |theirs: &[&str]| -> Vec<_> {
            ["Fresh", "Cys", "Arts", "Eves", "Old"]
                .into_iter()
                .map(|title| match theirs.contains(&title) {
                    true => leads(title, &edit(title)),
                    false => leads(title, &format!("/blog/{}", title.to_lowercase())),
                })
                .collect()
        };
        let arts = items(&boxes(&app, &enter(&app, "Art").await).await[ACTIVITY]);
        assert_eq!(arts[0], leads("Arts next", &edit("Arts next")));
        assert_eq!(arts[1..], recent(&["Arts"]));
        for name in ["Cy", "Sue"] {
            let session = enter(&app, name).await;
            assert_eq!(items(&boxes(&app, &session).await[ACTIVITY]), recent(&[]), "{name}");
        }

        Ok(())
    })
    .await
}

/// Where the site hasn't said where its posts are, there is nothing to lead a reader to. A title that says nothing is
/// called what the list calls it, and what somebody typed is text.
#[laravel::test]
async fn a_title_stands_alone_where_nothing_is_behind_it() -> laravel::Result<()> {
    let app = create();
    app.travel_to(moment(NOW));
    app.scope(async || {
        let people = people().await?;
        let at = moment("2026-12-01T08:00:00Z");
        plant(Kind::Post, &people.administrator, "<b>News</b>", Status::Publish, at).await?;
        let blank = plant(Kind::Post, &people.administrator, "Blank", Status::Publish, at).await?;
        db::table("content_entries")
            .filter(col("id").eq(blank.id))
            .update(values! { title: " " })
            .await?;
        let sues = enter(&app, "Sue").await;
        assert_eq!(
            items(&boxes(&app, &sues).await[ACTIVITY]),
            [says("(no title)"), says("<b>News</b>")]
        );

        Ok(())
    })
    .await
}

/// The Dashboard itself runs the two statements of every admin page. What the boxes ask comes behind it: one statement
/// for the numbers, one for what was published last and one, for whoever writes, for what is next. It is as many however
/// much there is.
#[laravel::test]
async fn the_boxes_ask_three_statements_behind_the_page() -> laravel::Result<()> {
    let app = create();
    app.scope(async || {
        let people = people().await?;
        let (adas, sues) = (enter(&app, "Ada").await, enter(&app, "Sue").await);
        for posts in [0, 12] {
            for number in 0..posts {
                let at = moment(if number % 2 == 0 {
                    "2026-01-01T00:00:00Z"
                } else {
                    "2100-01-01T00:00:00Z"
                });
                plant(
                    Kind::Post,
                    &people.administrator,
                    &format!("Post {number}"),
                    Status::Publish,
                    at,
                )
                .await?;
            }
            // What an account holds is read once and then known.
            visit(&app, &adas, "/admin").await;
            visit(&app, &sues, "/admin").await;
            let statements = Statements::listen();
            for (name, session, asked) in [("Ada", &adas, 2 + 3), ("Sue", &sues, 2 + 1)] {
                statements.take();
                visit(&app, session, "/admin").await.assert_ok();
                let page = statements.take();
                assert_eq!(page.len(), 2, "{name} {page:?}");
                boxes(&app, session).await;
                let mut behind = statements.take();
                // Whether search engines are discouraged is asked of the database in a test. A server knows it.
                behind.retain(|sql| !sql.contains("content_settings"));
                assert_eq!(behind.len(), asked, "{name} {behind:?}");
            }
        }

        Ok(())
    })
    .await
}

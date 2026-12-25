//! What an entry said before, and what somebody typed into its form and hasn't saved: who is shown it, who may put
//! it back, what is left of it, and that nothing the site shows changes by it.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::*;
use laravel::db::{self, AssertSqlSafe, col};
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use otwdesign_content::{Entry, Kind, Status, find_published, published};
use serde_json::{Value, json};

const NOW: &str = "2026-12-20T10:00:00Z";
/// A name as the admin's page makes one up for a form.
const FORM: &str = "0123456789abcdef0123456789abcdef";

/// The compare screen of the entry `id`, as it is told what there is.
async fn compare(app: &Application, session: &TestResponse, screen: &str, id: i64) -> Value {
    page(app, session, &format!("/admin/{screen}/{id}/revisions")).await["options"].clone()
}

/// The versions the compare screen offers, the oldest first: each one's key, and who wrote it.
async fn offered(app: &Application, session: &TestResponse, screen: &str, id: i64) -> Vec<(String, Option<String>)> {
    compare(app, session, screen, id).await["versions"]
        .as_array()
        .expect("versions")
        .iter()
        .map(|version| {
            (
                version["id"].as_str().expect("a key").to_owned(),
                version["by"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

/// Who wrote each version there is, the oldest first.
async fn writers(app: &Application, session: &TestResponse, screen: &str, id: i64) -> Vec<Option<String>> {
    offered(app, session, screen, id)
        .await
        .into_iter()
        .map(|(_, by)| by)
        .collect()
}

fn names(names: &[&str]) -> Vec<Option<String>> {
    names
        .iter()
        .map(|name| (!name.is_empty()).then(|| (*name).to_owned()))
        .collect()
}

/// Asks for the words of the version `which`.
async fn words(app: &Application, session: &TestResponse, screen: &str, id: i64, which: &str) -> TestResponse {
    app.get(format!("/admin/{screen}/{id}/revisions/{which}"))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await
}

/// Presses the button that restores the version `which`, as the compare screen shows it.
async fn restore(app: &Application, session: &TestResponse, screen: &str, id: i64, which: &str) -> TestResponse {
    let seen = compare(app, session, screen, id).await["seen"].clone();
    let mark = words(app, session, screen, id, which).await.json()["mark"].clone();

    app.post(format!("/admin/{screen}/{id}/revisions/{which}/restore"))
        .json(json!({ "seen": seen, "mark": mark }))
        .with_cookies_from(session)
        .await
}

/// Keeps what was typed into the form of the entry `id`, as the page does once a minute.
async fn typed(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    id: i64,
    [title, body, excerpt]: [&str; 3],
) -> TestResponse {
    app.post(format!("/admin/{screen}/{id}/autosave"))
        .json(json!({ "values": { "title": title, "body": body, "excerpt": excerpt } }))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await
}

/// The same for the form that adds an entry.
async fn typed_anew(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    form: &str,
    [title, body, excerpt]: [&str; 3],
) -> TestResponse {
    app.post(format!("/admin/{screen}/autosave"))
        .json(json!({ "form": form, "values": { "title": title, "body": body, "excerpt": excerpt } }))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await
}

/// The keys of the earlier versions the table holds of the entry `id`, the oldest first.
async fn revisions(id: i64) -> laravel::Result<Vec<i64>> {
    db::table("content_revisions")
        .filter(col("entry_id").eq(id))
        .order_by(col("id").asc())
        .pluck("id")
        .await
}

/// Waits until the entry `id` has `count` earlier versions: what is beyond the setting goes a moment after the save.
async fn until(id: i64, count: usize) -> laravel::Result<Vec<i64>> {
    let mut there = revisions(id).await?;
    for _ in 0..200 {
        if there.len() == count {
            return Ok(there);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
        there = revisions(id).await?;
    }

    panic!("{} versions are there, and {count} should be", there.len());
}

/// The autosaves there are, as the entry's and the user's key.
async fn autosaves() -> laravel::Result<Vec<(i64, i64)>> {
    db::table("content_autosaves")
        .select(["entry_id", "user_id"])
        .order_by(col("entry_id").asc())
        .order_by(col("user_id").asc())
        .get()
        .await
}

/// Every column of the entry `id`, those the model doesn't have among them, as texts.
async fn whole(id: i64) -> laravel::Result<BTreeMap<String, String>> {
    let sql = format!("select * from content_entries where id = {id}");
    let rows = db::connection(&driver())?.query(AssertSqlSafe(sql)).select().await?;
    let row = rows.first().expect("the entry is there");
    let mut all = BTreeMap::new();
    for name in row.column_names() {
        let text = row
            .try_get::<Option<String>>(name)
            .map(|text| format!("{text:?}"))
            .or_else(|_| row.try_get::<Option<i64>>(name).map(|number| format!("{number:?}")))
            .or_else(|_| {
                row.try_get::<Option<Timestamp>>(name)
                    .map(|moment| format!("{moment:?}"))
            })?;
        all.insert(name.to_owned(), text);
    }

    Ok(all)
}

/// A save that changes the title, the text or the excerpt leaves what was there, with who wrote that and when. A
/// save that changes anything else leaves nothing.
#[laravel::test(app = create)]
async fn a_save_leaves_what_the_entry_said_before(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
    let id = plant(Kind::Post, &people.author, "First", Status::Draft, moment(NOW))
        .await?
        .id;
    let edit = format!("/admin/posts/{id}/edit");
    let props = page(&app, &arts, &edit).await;
    assert_eq!(props["history"]["revisions"], Value::Null, "{}", props["history"]);
    assert_eq!(props["history"]["keeps"], json!(["title", "body", "excerpt"]));
    let entry = stored(id).await?.unwrap();

    // Everything but its words.
    for pairs in [
        vec![("title", "First"), ("body", "<p>First</p>"), ("status", "pending")],
        vec![
            ("title", "First"),
            ("body", "<p>First</p>"),
            ("status", "publish"),
            ("slug", "elsewhere"),
            ("tags", "One, two"),
            ("published_at", "2026-12-01T09:00"),
        ],
    ] {
        save(&app, &eves, "posts", id, &pairs).await.assert_redirect_to(&edit);
    }
    assert_eq!(revisions(id).await?, Vec::<i64>::new());

    // Each of the three, by one and then by another.
    let rest = [("status", "publish"), ("slug", "elsewhere"), ("tags", "One, two")];
    for (session, words) in [
        (&eves, ["Second", "<p>First</p>", ""]),
        (&arts, ["Second", "<p>Other</p>", ""]),
        (&eves, ["Second", "<p>Other</p>", "In short"]),
    ] {
        let pairs = [("title", words[0]), ("body", words[1]), ("excerpt", words[2])];
        save(&app, session, "posts", id, &[&pairs, &rest[..]].concat())
            .await
            .assert_redirect_to(&edit);
    }
    let kept = until(id, 3).await?;
    assert_eq!(
        writers(&app, &eves, "posts", id).await,
        names(&["Art", "Eve", "Art", "Eve"]),
        "who wrote each, and who wrote what it says now"
    );
    for (version, [title, body, excerpt]) in kept.iter().zip([
        ["First", "<p>First</p>", ""],
        ["Second", "<p>First</p>", ""],
        ["Second", "<p>Other</p>", ""],
    ]) {
        assert_eq!(
            words(&app, &arts, "posts", id, &version.to_string()).await.json()["values"],
            json!({ "title": title, "body": body, "excerpt": excerpt })
        );
    }
    // The first was written when the entry was added, whenever it was saved meanwhile.
    let first: Option<Timestamp> = db::table("content_revisions")
        .filter(col("id").eq(kept[0]))
        .value("written_at")
        .await?;
    assert_eq!(first, Some(entry.created_at));
    assert_eq!(page(&app, &eves, &edit).await["history"]["revisions"], 3);

    Ok(())
}

/// What something else than a form wrote is nobody's: the name on a version is never a guess.
#[laravel::test(app = create)]
async fn a_version_names_whoever_wrote_it_or_nobody(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let rename = async |id: i64, title: &str| {
        save(&app, &eves, "pages", id, &[("title", title), ("status", "draft")])
            .await
            .assert_redirect();
    };

    // The application's own code changes the words of an entry that a form wrote.
    let mut written = plant(Kind::Page, &people.author, "One", Status::Draft, moment(NOW)).await?;
    let id = written.id;
    rename(id, "Two").await;
    written = stored(id).await?.unwrap();
    update!(written {
        title: "By the application"
    })
    .await?;
    let changed = stored(id).await?.unwrap().updated_at;
    // A save that changes no word is no writer, and doesn't make its own moment that of the words.
    save(
        &app,
        &eves,
        "pages",
        id,
        &[("title", "By the application"), ("status", "pending")],
    )
    .await
    .assert_redirect();
    rename(id, "Three").await;
    let kept = until(id, 2).await?;
    assert_eq!(writers(&app, &eves, "pages", id).await, names(&["Art", "", "Eve"]));
    let at: Option<Timestamp> = db::table("content_revisions")
        .filter(col("id").eq(kept[1]))
        .value("written_at")
        .await?;
    assert_eq!(at, Some(changed));

    // An entry from before anybody was noted, which was saved since it was added: by whom isn't known.
    let old = plant(Kind::Page, &people.author, "Old", Status::Draft, moment(NOW)).await?;
    db::table("content_entries")
        .filter(col("id").eq(old.id))
        .update(db::values! { updated_at: moment("2026-12-21T10:00:00Z") })
        .await?;
    rename(old.id, "New").await;
    assert_eq!(writers(&app, &eves, "pages", old.id).await, names(&["", "Eve"]));

    // Somebody who is gone has no name, and what they wrote stays.
    let post = plant(Kind::Post, &people.contributor, "By Cy", Status::Draft, moment(NOW)).await?;
    save(
        &app,
        &eves,
        "posts",
        post.id,
        &[("title", "By Eve"), ("status", "draft")],
    )
    .await
    .assert_redirect();
    assert_eq!(writers(&app, &eves, "posts", post.id).await, names(&["Cy", "Eve"]));
    people.contributor.delete().await?;
    assert_eq!(writers(&app, &eves, "posts", post.id).await, names(&["", "Eve"]));

    Ok(())
}

fn keeps(number: &'static str) -> Application {
    bare().with_env("CONTENT_REVISIONS", number).create()
}

/// Saves the post `id` as somebody whose session is `session`, `times` times, each with another title.
async fn reworded(app: &Application, session: &TestResponse, id: i64, times: usize) {
    for time in 0..times {
        let title = format!("{id} in its version {time}");
        save(app, session, "posts", id, &[("title", &title), ("status", "draft")])
            .await
            .assert_redirect_to(format!("/admin/posts/{id}/edit"));
    }
}

/// The newest are kept, as many as the setting says, and nobody is shown more in the moment until the others are
/// deleted.
#[laravel::test]
async fn as_many_versions_are_kept_as_the_setting_says() -> laravel::Result<()> {
    let app = keeps("3");
    app.scope(async || {
        let people = people().await?;
        let eves = enter(&app, "Eve").await;
        let post = plant(Kind::Post, &people.editor, "A post", Status::Draft, moment(NOW)).await?;
        let other = plant(Kind::Post, &people.editor, "Another", Status::Draft, moment(NOW)).await?;
        reworded(&app, &eves, other.id, 2).await;
        for time in 0..6 {
            reworded(&app, &eves, post.id, 1).await;
            save(
                &app,
                &eves,
                "posts",
                post.id,
                &[("title", &format!("Between {time}")), ("status", "draft")],
            )
            .await
            .assert_redirect();
            let props = page(&app, &eves, &format!("/admin/posts/{}/edit", post.id)).await;
            assert_eq!(props["history"]["revisions"], (2 * (time + 1)).min(3), "{time}");
            assert!(offered(&app, &eves, "posts", post.id).await.len() <= 4);
        }
        until(post.id, 3).await?;
        assert_eq!(revisions(other.id).await?.len(), 2, "each entry has its own");
        let mut said = Vec::new();
        for (version, _) in offered(&app, &eves, "posts", post.id).await {
            let words = words(&app, &eves, "posts", post.id, &version).await;
            said.push(words.json()["values"]["title"].as_str().unwrap().to_owned());
        }
        let between = format!("{} in its version 0", post.id);
        assert_eq!(said, [&*between, "Between 4", &*between, "Between 5"]);

        Ok(())
    })
    .await
}

/// Puts `count` versions of the entry `id` there, as a larger setting left them.
async fn left_by_a_larger_setting(id: i64, count: usize) -> laravel::Result<Vec<i64>> {
    let old = vec![db::values! { entry_id: id, title: "Old", body: "", excerpt: "", written_mark: 0 }; count];
    db::table("content_revisions").insert(old).await?;

    revisions(id).await
}

/// The first text that is changed under a lowered setting has every entry gone through, and not only its own.
#[laravel::test]
async fn a_lowered_setting_deletes_what_is_there_already() -> laravel::Result<()> {
    let app = keeps("4");
    app.scope(async || {
        let people = people().await?;
        let eves = enter(&app, "Eve").await;
        let mut posts = Vec::new();
        for number in 0..4 {
            let title = format!("Post {number}");
            posts.push(
                plant(Kind::Post, &people.editor, &title, Status::Draft, moment(NOW))
                    .await?
                    .id,
            );
        }
        // More than one statement deletes, exactly as many as are kept, and less.
        let many = left_by_a_larger_setting(posts[1], 125).await?;
        let just = left_by_a_larger_setting(posts[2], 4).await?;
        let few = left_by_a_larger_setting(posts[3], 2).await?;
        db::table("content_state")
            .update(db::values! { revisions_kept: 200 })
            .await?;
        // Nobody is shown more than the setting says, whatever is still there.
        let edit = format!("/admin/posts/{}/edit", posts[1]);
        assert_eq!(page(&app, &eves, &edit).await["history"]["revisions"], 4);
        assert_eq!(offered(&app, &eves, "posts", posts[1]).await.len(), 5);
        let older = format!("/admin/posts/{}/revisions?before={}", posts[1], many[121]);
        let older = page(&app, &eves, &older).await["options"]["versions"].clone();
        assert!(
            older
                .as_array()
                .unwrap()
                .iter()
                .all(|version| version["id"] == "current"),
            "{older}"
        );

        // A save that changes no word has nothing to do with it.
        save(
            &app,
            &eves,
            "posts",
            posts[0],
            &[("title", "Post 0"), ("body", "<p>Post 0</p>"), ("status", "pending")],
        )
        .await
        .assert_redirect();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(noted().await?, Some(200));

        reworded(&app, &eves, posts[0], 1).await;
        until_noted(Some(4)).await?;
        assert_eq!(revisions(posts[1]).await?, many[121..], "the newest stay");
        assert_eq!(revisions(posts[2]).await?, just);
        assert_eq!(revisions(posts[3]).await?, few);
        assert_eq!(revisions(posts[0]).await?.len(), 1);

        Ok(())
    })
    .await
}

/// Gives a column another name, so that whatever names it fails.
async fn renamed(table: &str, column: &str, to: &str) -> laravel::Result<()> {
    db::connection(&driver())?
        .query(AssertSqlSafe(format!(
            "alter table {table} rename column {column} to {to}"
        )))
        .unprepared()
        .await?;

    Ok(())
}

/// The save is made before anything is deleted: where that can't be done, the person is told what happened to their
/// save, and the next save tries again.
#[laravel::test]
async fn a_save_is_made_whatever_becomes_of_the_older_versions() -> laravel::Result<()> {
    let app = keeps("1");
    app.scope(async || {
        let people = people().await?;
        let eves = enter(&app, "Eve").await;
        let id = plant(Kind::Post, &people.editor, "A post", Status::Draft, moment(NOW))
            .await?
            .id;
        renamed("content_state", "revisions_kept", "elsewhere").await?;
        renamed("content_revisions", "id", "key_of_it").await?;
        let kept = async || db::table("content_revisions").count().await;
        reworded(&app, &eves, id, 3).await;
        assert_eq!(stored(id).await?.unwrap().title, format!("{id} in its version 2"));
        assert_eq!(kept().await?, 3);
        renamed("content_revisions", "key_of_it", "id").await?;
        // As a process that starts now, which looks for what is over once more.
        renamed("content_state", "elsewhere", "revisions_kept").await?;
        reworded(&app, &eves, id, 1).await;
        until(id, 1).await?;

        Ok(())
    })
    .await
}

/// With `none`, a save leaves nothing, and the command deletes at once what is there. Autosaves don't count.
#[laravel::test]
async fn with_none_nothing_is_kept_but_what_is_being_typed() -> laravel::Result<()> {
    let app = keeps("none");
    app.scope(async || {
        let people = people().await?;
        let eves = enter(&app, "Eve").await;
        let id = plant(Kind::Post, &people.editor, "A post", Status::Draft, moment(NOW))
            .await?
            .id;
        left_by_a_larger_setting(id, 9).await?;
        let edit = format!("/admin/posts/{id}/edit");
        assert_eq!(page(&app, &eves, &edit).await["history"]["revisions"], Value::Null);
        assert_eq!(offered(&app, &eves, "posts", id).await.len(), 1);
        for said in ["9 earlier versions were deleted", "0 earlier versions were deleted"] {
            let ran = app.command("content:prune-revisions").await;
            ran.assert_exit_code(0);
            ran.assert_error_output_contains(&format!("{said}: no entry has more than 0 now."));
            assert_eq!(revisions(id).await?, Vec::<i64>::new());
        }
        reworded(&app, &eves, id, 2).await;
        assert_eq!(db::table("content_revisions").count().await?, 0);
        typed(&app, &eves, "posts", id, ["Typed", "", ""]).await.assert_ok();
        assert_eq!(autosaves().await?, [(id, people.editor.id)]);
        assert!(page(&app, &eves, &edit).await["history"]["autosave"].is_string());

        Ok(())
    })
    .await
}

/// With `all`, every version is kept, and the compare screen offers them a hundred at a time.
#[laravel::test]
async fn with_all_every_version_is_kept() -> laravel::Result<()> {
    let app = keeps("all");
    app.scope(async || {
        let people = people().await?;
        let eves = enter(&app, "Eve").await;
        let id = plant(Kind::Post, &people.editor, "A post", Status::Draft, moment(NOW))
            .await?
            .id;
        db::table("content_state")
            .update(db::values! { revisions_kept: 25 })
            .await?;
        let there = left_by_a_larger_setting(id, 210).await?;
        reworded(&app, &eves, id, 1).await;
        // A setting that is lowered again has something to delete by then.
        until_noted(None).await?;
        assert_eq!(revisions(id).await?.len(), 211);
        let edit = format!("/admin/posts/{id}/edit");
        assert_eq!(page(&app, &eves, &edit).await["history"]["revisions"], 211);
        let newest = compare(&app, &eves, "posts", id).await;
        assert_eq!(newest["versions"].as_array().unwrap().len(), 101);
        let older = newest["older"].as_str().expect("there are older ones");
        let older = page(&app, &eves, older).await["options"].clone();
        let keys: Vec<i64> = older["versions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|version| version["id"].as_str()?.parse().ok())
            .collect();
        assert_eq!(keys, there[11..111]);
        app.command("content:prune-revisions")
            .await
            .assert_error_output_contains("every version is kept");
        assert_eq!(revisions(id).await?.len(), 211);

        Ok(())
    })
    .await
}

/// The number no entry is above, as it is written down.
async fn noted() -> laravel::Result<Option<i64>> {
    Ok(db::table("content_state")
        .value::<Option<i64>>("revisions_kept")
        .await?
        .flatten())
}

async fn until_noted(most: Option<i64>) -> laravel::Result<()> {
    for _ in 0..200 {
        if noted().await? == most {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    panic!("{:?} is written down, and {most:?} should be", noted().await?);
}

#[laravel::test]
async fn a_setting_that_says_no_number_stops_the_application() -> laravel::Result<()> {
    for setting in ["-1", "true", "ten", "All", "4294967296"] {
        let refused = bare().with_env("CONTENT_REVISIONS", setting).create().boot().await;
        let said = refused.expect_err(setting).to_string();
        assert!(said.contains(&format!("CONTENT_REVISIONS is `{setting}`")), "{said}");
    }

    Ok(())
}

/// Whoever may not edit an entry now is shown nothing of what it said, by no address.
#[laravel::test(app = create)]
async fn only_whoever_may_edit_an_entry_now_sees_what_it_said(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let mut sessions = BTreeMap::new();
    for name in ["Ada", "Eve", "Art", "Cy", "Sue"] {
        sessions.insert(name, enter(&app, name).await);
    }
    let eves = &sessions["Eve"];
    // Cy's draft, which he may edit until somebody publishes it; and another entry of the same kind, a page, and
    // one in the Trash.
    let cys = plant(Kind::Post, &people.contributor, "Of Cy", Status::Draft, moment(NOW))
        .await?
        .id;
    let others = plant(Kind::Post, &people.author, "Of Art", Status::Draft, moment(NOW))
        .await?
        .id;
    let a_page = plant(Kind::Page, &people.editor, "A page", Status::Draft, moment(NOW))
        .await?
        .id;
    for (screen, id) in [("posts", cys), ("posts", others), ("pages", a_page)] {
        save(
            &app,
            eves,
            screen,
            id,
            &[("title", "Secret words"), ("status", "draft")],
        )
        .await
        .assert_redirect();
        save(&app, eves, screen, id, &[("title", "Said since"), ("status", "draft")])
            .await
            .assert_redirect();
    }
    let secret = revisions(cys).await?[1];
    let asked = async |name: &str, screen: &str, id: i64, version: i64| {
        let session = &sessions[name];
        let screen_of = visit(&app, session, &format!("/admin/{screen}/{id}/revisions")).await;
        let words = words(&app, session, screen, id, &version.to_string()).await;
        let button = app
            .post(format!("/admin/{screen}/{id}/revisions/{version}/restore"))
            .json(json!({ "seen": "x", "mark": "x" }))
            .with_cookies_from(session)
            .await;
        let kept = typed(&app, session, screen, id, ["Typed", "", ""]).await;
        for answer in [&screen_of, &words, &button, &kept] {
            assert!(
                !answer.text().contains("Secret words") || words.status() == 200,
                "{name}"
            );
        }

        [&screen_of, &words, &button, &kept].map(|answer| answer.status().as_u16())
    };

    // 200, and a button whose form is out of date sends back to the screen.
    let open = [200, 200, 302, 200];
    assert_eq!(asked("Cy", "posts", cys, secret).await, open);
    assert_eq!(asked("Eve", "posts", cys, secret).await, open);
    assert_eq!(asked("Ada", "posts", cys, secret).await, open);
    // An entry of somebody else's is not there for whoever isn't shown it, and the screen isn't for a subscriber.
    assert_eq!(asked("Art", "posts", cys, secret).await, [404; 4]);
    assert_eq!(asked("Sue", "posts", cys, secret).await, [403; 4]);
    assert_eq!(
        asked("Cy", "pages", a_page, revisions(a_page).await?[0]).await,
        [403; 4]
    );
    // A version is asked for with its own entry and its entry's own screen.
    let words_of = async |name: &str, screen: &str, id: i64, version: &str| {
        words(&app, &sessions[name], screen, id, version)
            .await
            .status()
            .as_u16()
    };
    for (screen, id, version) in [
        ("posts", others, secret.to_string()),
        ("pages", a_page, secret.to_string()),
        ("pages", cys, secret.to_string()),
        ("posts", cys, format!("0{secret}")),
        ("posts", cys, format!("%2B{secret}")),
        ("posts", cys, format!("%20{secret}")),
        ("posts", cys, "0".to_owned()),
        ("posts", cys, "9223372036854775808".to_owned()),
        ("posts", cys, format!("{cys}-{}", people.editor.id)),
    ] {
        assert_eq!(
            words_of("Eve", screen, id, &version).await,
            404,
            "{screen} {id} {version}"
        );
    }

    // Published by an editor it is no longer his to edit: what it said isn't either, nor what he typed himself.
    save(
        &app,
        eves,
        "posts",
        cys,
        &[("title", "Said since"), ("status", "publish")],
    )
    .await
    .assert_redirect();
    assert_eq!(asked("Cy", "posts", cys, secret).await, [403; 4]);
    assert_eq!(words_of("Cy", "posts", cys, "autosave").await, 403);
    // In the Trash it has no form, for anybody.
    bulk(&app, eves, "posts", "trash", &[cys]).await.assert_redirect();
    assert_eq!(asked("Eve", "posts", cys, secret).await, [404; 4]);

    // A guest is sent to sign in, or told so.
    let guest = app.get(format!("/admin/posts/{others}/revisions")).await;
    assert_eq!(guest.status().as_u16(), 302);
    let guest = app
        .get(format!("/admin/posts/{others}/revisions/current"))
        .header("accept", "application/json")
        .await;
    assert_eq!(guest.status().as_u16(), 401);

    Ok(())
}

/// Restoring puts the three texts back and nothing else, by the same rules as a save.
#[laravel::test(app = create)]
async fn restoring_is_a_save_of_the_three_texts(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, cys) = (enter(&app, "Eve").await, enter(&app, "Cy").await);
    let id = plant(Kind::Post, &people.contributor, "First", Status::Draft, moment(NOW))
        .await?
        .id;
    let edit = format!("/admin/posts/{id}/edit");
    let scripted = "<p>By Eve</p><script>steal()</script>";
    save(
        &app,
        &eves,
        "posts",
        id,
        &[
            ("title", "Second"),
            ("body", scripted),
            ("excerpt", "Short"),
            ("status", "draft"),
            ("tags", "One"),
        ],
    )
    .await
    .assert_redirect();
    save(
        &app,
        &eves,
        "posts",
        id,
        &[
            ("title", "Third"),
            ("body", "<p>Clean</p>"),
            ("status", "pending"),
            ("tags", "One, two"),
        ],
    )
    .await
    .assert_redirect();
    let [first, second] = until(id, 2).await?[..] else {
        panic!()
    };
    let before = whole(id).await?;
    let tagged = carried(id).await?;

    // Cy puts back what Eve wrote with a script in it: it is his save now, and he may write none.
    let done = restore(&app, &cys, "posts", id, &second.to_string()).await;
    done.assert_redirect_to(&edit);
    let said = notice(&app, &done, &edit).await["message"].as_str().unwrap().to_owned();
    assert!(said.starts_with("Post restored to revision from "), "{said}");
    let entry = stored(id).await?.unwrap();
    assert_eq!((entry.title.as_str(), entry.excerpt.as_str()), ("Second", "Short"));
    assert!(!entry.body.contains("<script"), "{}", entry.body);
    assert_eq!(
        writers(&app, &eves, "posts", id).await,
        names(&["Cy", "Eve", "Eve", "Cy"])
    );
    // Where it stands, its address, its date and what it is filed under are as they were.
    let after = whole(id).await?;
    let changed: Vec<&str> = after
        .iter()
        .filter(|(key, value)| before[*key] != **value)
        .map(|(key, _)| key.as_str())
        .collect();
    let theirs = [
        "title",
        "body",
        "excerpt",
        "updated_at",
        "written_by",
        "written_at",
        "written_mark",
    ];
    assert!(
        changed.iter().all(|key| theirs.contains(key) || *key == "published_at"),
        "{changed:?}"
    );
    assert_eq!((entry.status, carried(id).await?), (Status::Pending, tagged));

    // Eve puts it back as she wrote it.
    restore(&app, &eves, "posts", id, &second.to_string())
        .await
        .assert_redirect_to(&edit);
    assert_eq!(stored(id).await?.unwrap().body, scripted);

    // Cy presses the button on a screen from before Eve's change: nothing is lost by it.
    let seen = compare(&app, &cys, "posts", id).await["seen"].clone();
    let mark = words(&app, &cys, "posts", id, &first.to_string()).await.json()["mark"].clone();
    save(&app, &eves, "posts", id, &[("title", "Eve's"), ("status", "pending")])
        .await
        .assert_redirect();
    let late = app
        .post(format!("/admin/posts/{id}/revisions/{first}/restore"))
        .json(json!({ "seen": seen, "mark": mark }))
        .with_cookies_from(&cys)
        .await;
    let screen = format!("/admin/posts/{id}/revisions");
    late.assert_redirect_to(format!("{screen}?revision={first}"));
    let said = notice(&app, &late, &screen).await["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(said.contains("nothing was restored"), "{said}");
    assert_eq!(stored(id).await?.unwrap().title, "Eve's");

    Ok(())
}

/// What a version holds is what the entry held, or nobody is shown it.
#[laravel::test(app = create)]
async fn words_that_were_changed_on_their_way_are_shown_to_nobody(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let id = plant(Kind::Post, &people.editor, "First", Status::Draft, moment(NOW))
        .await?
        .id;
    let long = format!("<p>First</p><a title=\"{}\">x</a>", "x".repeat(60));
    save(
        &app,
        &eves,
        "posts",
        id,
        &[("title", "Second"), ("body", &long), ("status", "draft")],
    )
    .await
    .assert_redirect();
    save(
        &app,
        &eves,
        "posts",
        id,
        &[("title", "Third"), ("body", ""), ("status", "draft")],
    )
    .await
    .assert_redirect();
    let kept = until(id, 2).await?[1];
    assert_eq!(
        words(&app, &eves, "posts", id, &kept.to_string()).await.json()["values"]["body"],
        *long
    );
    let mark = words(&app, &eves, "posts", id, &kept.to_string()).await.json()["mark"].clone();
    // As a column that was made shorter keeps it, on a server that isn't strict: the tag is left open.
    db::table("content_revisions")
        .filter(col("id").eq(kept))
        .update(db::values! { body: &long[..40] })
        .await?;
    assert_eq!(
        words(&app, &eves, "posts", id, &kept.to_string())
            .await
            .status()
            .as_u16(),
        500
    );
    let seen = compare(&app, &eves, "posts", id).await["seen"].clone();
    let pressed = app
        .post(format!("/admin/posts/{id}/revisions/{kept}/restore"))
        .json(json!({ "seen": seen, "mark": mark }))
        .with_cookies_from(&eves)
        .await;
    assert_eq!(pressed.status().as_u16(), 500);
    assert_eq!(stored(id).await?.unwrap().title, "Third");

    // The same of what somebody typed: each of the three texts, not the formatted one alone.
    typed(&app, &eves, "posts", id, ["Typed", &long, "In short"])
        .await
        .assert_ok();
    let shown = words(&app, &eves, "posts", id, "autosave").await.json();
    assert_eq!(shown["values"]["body"], *long);
    for (column, cut) in [("body", &long[..40]), ("title", "Typ"), ("excerpt", "In")] {
        typed(&app, &eves, "posts", id, ["Typed", &long, "In short"])
            .await
            .assert_ok();
        let damaged = db::Values::new().set(column, cut);
        db::table("content_autosaves").update(damaged).await?;
        let shown = words(&app, &eves, "posts", id, "autosave").await;
        assert_eq!(shown.status().as_u16(), 500, "{column}");
        let pressed = app
            .post(format!("/admin/posts/{id}/revisions/autosave/restore"))
            .json(json!({ "seen": seen, "mark": mark }))
            .with_cookies_from(&eves)
            .await;
        assert_eq!(pressed.status().as_u16(), 500, "{column}");
    }
    assert_eq!(stored(id).await?.unwrap().title, "Third");

    Ok(())
}

/// What the site shows of the entries that are published: the whole of what an application reads through this
/// package.
async fn shown_by_the_site() -> laravel::Result<String> {
    let mut shown = String::new();
    for kind in [Kind::Post, Kind::Page] {
        let entries: Vec<Entry> = published(kind).get().await?;
        for entry in &entries {
            let slug = entry.public_slug.as_deref().unwrap_or_default();
            shown.push_str(&format!("{entry:?} {:?}", find_published(kind, slug).await?));
        }
    }

    Ok(shown)
}

/// An autosave changes nothing of the entry, whatever it stands as and whoever typed it, and the site shows nothing
/// of it.
#[laravel::test(app = create)]
async fn what_is_typed_changes_nothing_of_the_entry(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
    let later = moment("2199-01-01T00:00:00Z");
    let mut entries = Vec::new();
    for (kind, status, at) in [
        (Kind::Post, Status::Draft, moment(NOW)),
        (Kind::Post, Status::Pending, moment(NOW)),
        (Kind::Post, Status::Publish, moment(NOW)),
        (Kind::Post, Status::Publish, later),
        (Kind::Page, Status::Publish, moment(NOW)),
    ] {
        let title = format!("Entry {}", entries.len());
        entries.push((kind, plant(kind, &people.author, &title, status, at).await?.id));
    }
    let site = shown_by_the_site().await?;
    let list = titles(&page(&app, &eves, "/admin/posts").await);
    for (kind, id) in &entries {
        let screen = if *kind == Kind::Post { "posts" } else { "pages" };
        let before = whole(*id).await?;
        // Art writes posts and no pages; what he typed is his alone, and Eve's hers.
        let writers = if *kind == Kind::Post {
            vec![("Art", &arts), ("Eve", &eves)]
        } else {
            vec![("Eve", &eves)]
        };
        for (name, session) in &writers {
            for round in 0..2 {
                let text = format!("Typed by {name}, {round}");
                let kept = typed(&app, session, screen, *id, [&text, &format!("<p>{text}</p>"), &text]).await;
                kept.assert_ok();
                assert!(kept.json()["mark"].is_string(), "{}", kept.text());
            }
        }
        for (name, session) in &writers {
            let own = words(&app, session, screen, *id, "autosave").await.json();
            assert_eq!(own["values"]["title"], *format!("Typed by {name}, 1"));
            assert_eq!(
                offered(&app, session, screen, *id).await,
                [("current".to_owned(), "Art"), ("autosave".to_owned(), *name)]
                    .map(|(id, by)| (id, Some(by.to_owned())))
            );
        }
        assert_eq!(whole(*id).await?, before);
        assert_eq!(revisions(*id).await?, Vec::<i64>::new());
    }
    assert_eq!(shown_by_the_site().await?, site);
    assert_eq!(titles(&page(&app, &eves, "/admin/posts").await), list);
    assert_eq!(
        titles(&page(&app, &eves, "/admin/posts?s=Typed").await),
        Vec::<String>::new()
    );
    // One for each person and entry, however often they typed.
    assert_eq!(autosaves().await?.len(), 9);

    Ok(())
}

/// An autosave is news while it is newer than the words of the entry, and ends when its person saves.
#[laravel::test(app = create)]
async fn an_autosave_is_said_until_its_person_saves(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
    let id = plant(Kind::Post, &people.author, "A post", Status::Draft, moment(NOW))
        .await?
        .id;
    let edit = format!("/admin/posts/{id}/edit");
    let said = async |session: &TestResponse| page(&app, session, &edit).await["history"]["autosave"].clone();
    assert_eq!(said(&arts).await, Value::Null);

    // The words of the entry are nobody's news, and take away what was kept.
    let kept = typed(&app, &arts, "posts", id, ["Typed", "<p>A post</p>", ""])
        .await
        .json();
    assert_eq!(said(&arts).await, kept["mark"]);
    assert_eq!(said(&eves).await, Value::Null, "nobody else's");
    let same = typed(&app, &arts, "posts", id, ["A post", "<p>A post</p>", ""]).await;
    assert_eq!(same.json(), json!({}));
    assert_eq!((said(&arts).await, autosaves().await?), (Value::Null, vec![]));

    // A save that changes no words leaves it news: what was typed is said nowhere else.
    typed(&app, &arts, "posts", id, ["Typed", "<p>A post</p>", ""])
        .await
        .assert_ok();
    let unchanged = [("title", "A post"), ("body", "<p>A post</p>"), ("status", "pending")];
    save(&app, &eves, "posts", id, &unchanged).await.assert_redirect();
    assert!(said(&arts).await.is_string());
    // One that changes them is newer.
    save(&app, &eves, "posts", id, &[("title", "Eve's"), ("status", "pending")])
        .await
        .assert_redirect();
    assert_eq!(said(&arts).await, Value::Null);

    // The save of the form that was kept takes along what was kept of it, and nobody else's.
    typed(&app, &eves, "posts", id, ["Typed by Eve", "", ""])
        .await
        .assert_ok();
    let first = typed(&app, &arts, "posts", id, ["Typed again", "", ""]).await.json()["mark"].clone();
    let second = typed(&app, &arts, "posts", id, ["In another window", "", ""])
        .await
        .json()["mark"]
        .clone();
    assert_ne!(first, second);
    for (mark, left) in [(first, 2), (second, 1)] {
        let mut sent = form(&[("title", "Art's"), ("status", "pending")]);
        sent.push(("autosave".to_owned(), mark.as_str().unwrap().to_owned()));
        app.put(&edit)
            .with_cookies_from(&arts)
            .form(sent)
            .await
            .assert_redirect_to(&edit);
        assert_eq!(autosaves().await?.len(), left);
    }
    assert_eq!(autosaves().await?, [(id, people.editor.id)]);

    // One that arrives beside the save of its own window is written after it, and says what the entry says by then.
    typed(&app, &eves, "posts", id, ["The same", "", ""]).await.assert_ok();
    assert!(said(&eves).await.is_string());
    save(
        &app,
        &eves,
        "posts",
        id,
        &[("title", "The same"), ("status", "pending")],
    )
    .await
    .assert_redirect();
    db::table("content_autosaves")
        .update(db::values! { saved_at: moment("2199-01-01T00:00:00Z") })
        .await?;
    assert_eq!(said(&eves).await, Value::Null, "it is nobody's news");
    let there = offered(&app, &eves, "posts", id).await;
    assert!(there.iter().all(|(which, _)| which != "autosave"), "{there:?}");

    // Restored, it is the entry, and there is none any more.
    typed(&app, &arts, "posts", id, ["Typed last", "<p>Last</p>", ""])
        .await
        .assert_ok();
    let done = restore(&app, &arts, "posts", id, "autosave").await;
    done.assert_redirect_to(&edit);
    let told = notice(&app, &done, &edit).await["message"].as_str().unwrap().to_owned();
    assert!(told.starts_with("Post restored to autosave from "), "{told}");
    let entry = stored(id).await?.unwrap();
    assert_eq!(
        (entry.title.as_str(), entry.body.as_str()),
        ("Typed last", "<p>Last</p>")
    );
    assert_eq!(autosaves().await?, [(id, people.editor.id)]);

    Ok(())
}

/// What somebody typed into the form of a new entry is a draft of theirs, and one however often it is sent.
#[laravel::test(app = create)]
async fn what_is_typed_into_a_new_form_becomes_a_draft(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, cys, sues) = (
        enter(&app, "Art").await,
        enter(&app, "Cy").await,
        enter(&app, "Sue").await,
    );
    let props = page(&app, &cys, "/admin/posts/new").await;
    assert_eq!(props["history"], json!({ "keeps": ["title", "body", "excerpt"] }));

    // A form nobody typed in is nothing.
    for empty in [["", "", ""], ["", "<p></p>", " "]] {
        assert_eq!(
            typed_anew(&app, &cys, "posts", FORM, empty).await.status().as_u16(),
            422
        );
    }
    assert_eq!(Entry::query().count().await?, 0);
    // The screen isn't his, or isn't anybody's of hers.
    assert_eq!(
        typed_anew(&app, &cys, "pages", FORM, ["x", "", ""])
            .await
            .status()
            .as_u16(),
        403
    );
    assert_eq!(
        typed_anew(&app, &sues, "posts", FORM, ["x", "", ""])
            .await
            .status()
            .as_u16(),
        403
    );

    let script = "<p>Text</p><script>steal()</script>";
    let first = typed_anew(&app, &cys, "posts", FORM, ["", script, ""]).await;
    first.assert_ok();
    let id: i64 = first.json()["id"].as_str().unwrap().parse().unwrap();
    let entry = stored(id).await?.unwrap();
    assert_eq!(
        (
            entry.kind,
            entry.status,
            entry.author_id,
            entry.title.as_str(),
            entry.slug.as_str()
        ),
        (Kind::Post, Status::Draft, people.contributor.id, "", "")
    );
    assert_eq!(entry.public_slug, None);
    assert!(!entry.body.contains("<script"), "{}", entry.body);
    let default = term("content_category", "Uncategorized").await?;
    assert_eq!(carried(id).await?, [default]);
    // Sent again, since the answer was lost: it is the same draft, and what was typed since is kept beside it.
    let again = typed_anew(&app, &cys, "posts", FORM, ["Now with a title", "<p>Text</p>", ""]).await;
    assert_eq!(again.json()["id"], id.to_string());
    assert!(again.json()["mark"].is_string());
    assert_eq!(Entry::query().count().await?, 1);
    // The same name from somebody else's form is another form.
    let others = typed_anew(&app, &arts, "posts", FORM, ["By Art", "", ""]).await;
    assert_ne!(others.json()["id"], id.to_string());

    // The list has a way into it, and its form opens.
    let list = page(&app, &cys, "/admin/posts").await;
    assert_eq!(titles(&list), ["(no title)"]);
    let edit = format!("/admin/posts/{id}/edit");
    let props = page(&app, &cys, &edit).await;
    assert_eq!(
        (&props["values"]["title"], &props["values"]["slug"]),
        (&json!(""), &json!(""))
    );
    // It takes no save without a title, and one with a title names it.
    let refused = save(&app, &arts, "posts", id, &[("title", ""), ("status", "draft")]).await;
    assert_eq!(refused.status().as_u16(), 404, "it isn't his");
    let refused = save(&app, &cys, "posts", id, &[("title", " "), ("status", "draft")]).await;
    assert!(errors(&app, &refused, &edit).await["title"].is_string());
    save(
        &app,
        &cys,
        "posts",
        id,
        &[("title", "A title at last"), ("status", "pending")],
    )
    .await
    .assert_redirect_to(&edit);
    let entry = stored(id).await?.unwrap();
    assert_eq!(
        (entry.slug.as_str(), entry.status),
        ("a-title-at-last", Status::Pending)
    );
    // What the first autosave held is its first version.
    assert_eq!(writers(&app, &cys, "posts", id).await, names(&["Cy", "Cy", "Cy"]));

    // A page without a title is named so where a parent is chosen, too.
    let eves = enter(&app, "Eve").await;
    let draft = typed_anew(&app, &eves, "pages", FORM, ["\u{200b}", "<p>Text</p>", ""]).await;
    draft.assert_ok();
    let props = page(&app, &eves, "/admin/pages/new").await;
    let parents = props["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == "parent")
        .unwrap()["options"]
        .clone();
    assert_eq!(parents, json!([[draft.json()["id"], "(no title)"]]));

    Ok(())
}

/// With the entry goes what it said and what was typed into it, whoever deletes it and however. With a user goes
/// what they typed and never saved.
#[laravel::test(app = create)]
async fn deleted_means_gone(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts, adas) = (
        enter(&app, "Eve").await,
        enter(&app, "Art").await,
        enter(&app, "Ada").await,
    );
    let mut ids = Vec::new();
    for number in 0..6 {
        let title = format!("Post {number}");
        let id = plant(Kind::Post, &people.author, &title, Status::Draft, moment(NOW))
            .await?
            .id;
        reworded(&app, &eves, id, 2).await;
        for session in [&eves, &arts] {
            typed(&app, session, "posts", id, ["Typed", "", ""]).await.assert_ok();
        }
        ids.push(id);
    }
    let left = async || -> laravel::Result<(u64, usize)> {
        Ok((db::table("content_revisions").count().await?, autosaves().await?.len()))
    };
    assert_eq!(left().await?, (12, 12));
    // In the Trash it keeps them, and restored it has them.
    bulk(&app, &eves, "posts", "trash", &ids[..2]).await.assert_redirect();
    assert_eq!(left().await?, (12, 12));
    bulk(&app, &eves, "posts", "delete", &ids[..2]).await.assert_redirect();
    assert_eq!(left().await?, (8, 8));
    // By the application's own code: one through the model, one by a query, one by a statement.
    stored(ids[2]).await?.unwrap().delete().await?;
    assert_eq!(left().await?, (6, 6));
    Entry::query().filter(Entry::id.eq(ids[3])).delete().await?;
    db::table("content_entries")
        .filter(col("id").eq(ids[4]))
        .delete()
        .await?;
    assert_eq!(left().await?, (2, 2));
    // An autosave that comes after: there is no such entry, and none is made.
    let late = typed(&app, &arts, "posts", ids[3], ["Typed late", "", ""]).await;
    assert_eq!((late.status().as_u16(), left().await?), (404, (2, 2)));

    // A user deleted on the admin's screen, and one by the application's own code.
    let deleted = app
        .post("/admin/users/bulk")
        .with_cookies_from(&adas)
        .form(vec![
            ("action".to_owned(), "delete".to_owned()),
            ("ids[]".to_owned(), people.author.id.to_string()),
        ])
        .await;
    deleted.assert_redirect();
    assert!(Account::find(people.author.id).await?.is_none(), "{}", deleted.text());
    assert_eq!(autosaves().await?, [(ids[5], people.editor.id)]);
    people.editor.delete().await?;
    assert_eq!(left().await?, (2, 0));

    Ok(())
}

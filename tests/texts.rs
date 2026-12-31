//! The texts of posts, pages and their terms, gone through and changed by something that knows nothing of this
//! package: here a site that moved to another address.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use laravel::config::database::Database;
use laravel::db::{self, SqlSafeStr, col};
use laravel::testing::prelude::*;
use otwdesign_admin::Admin;
use otwdesign_content::{Kind, Status};
use serde_json::json;

const NOW: &str = "2026-12-20T10:00:00Z";
const OLD: &str = "http://old.example.com/";
const NEW: &str = "https://www.example.com/";

/// Gives every text that names the old address the new one, and says which they were, in their order.
async fn moved() -> laravel::Result<Vec<String>> {
    let mut changed = Vec::new();
    let mut texts = laravel::resolve::<Admin>().await?.texts_holding(OLD);
    while let Some(found) = texts.next().await? {
        for text in found {
            assert_eq!(text.package(), "content");
            if text.rewrite(&text.text().replace(OLD, NEW)).await? {
                changed.push(text.title().to_owned());
            }
        }
    }

    Ok(changed)
}

async fn column(table: &'static str, name: &'static str) -> laravel::Result<Vec<String>> {
    db::table(table).order_by(col(name).asc()).pluck(name).await
}

/// Every text there is, in one string.
async fn everything() -> laravel::Result<String> {
    let mut all = Vec::new();
    for table in ["content_entries", "content_revisions", "content_autosaves"] {
        for name in ["title", "body", "excerpt"] {
            all.extend(column(table, name).await?);
        }
    }
    all.extend(column("content_terms", "description").await?);

    Ok(all.join("\n"))
}

/// A post, a page and one in the Trash, an earlier version, what somebody typed and didn't save, and a category's
/// description: each is found and changed. An earlier version and an autosave are shown afterwards as before, and
/// nobody has edited anything.
#[laravel::test(app = create)]
async fn every_text_somebody_wrote_is_found_and_changed(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let link = |path: &str| format!("<p><a href=\"{OLD}{path}\">here</a> or {OLD}</p>");
    let post = plant(Kind::Post, &people.author, "Hours", Status::Draft, moment(NOW))
        .await?
        .id;
    let short = format!("More at {OLD}hours");
    for (title, body, excerpt) in [
        ("Hours", link("a"), &*short),
        (&*format!("Hours, {OLD}"), link("b"), ""),
    ] {
        let pairs = [
            ("title", title),
            ("body", &body),
            ("excerpt", excerpt),
            ("status", "publish"),
        ];
        save(&app, &eves, "posts", post, &pairs).await.assert_redirect();
    }
    let page = plant(Kind::Page, &people.editor, "About", Status::Publish, moment(NOW))
        .await?
        .id;
    let binned = plant(Kind::Post, &people.editor, "Gone", Status::Draft, moment(NOW))
        .await?
        .id;
    for id in [page, binned] {
        db::table("content_entries")
            .filter(col("id").eq(id))
            .update(db::values! { body: link("c") })
            .await?;
    }
    bulk(&app, &eves, "posts", "trash", &[binned]).await.assert_redirect();
    typed(&app, &eves, "posts", post, ["Hours", &link("typed"), "Nothing of it"])
        .await
        .assert_ok();
    let category = add_category(&app, &eves, "News", None).await?;
    db::table("content_terms")
        .filter(col("tag_id").eq(category))
        .update(db::values! { description: format!("All of {OLD}news") })
        .await?;
    let user = people.editor.id;
    let before: Vec<_> = db::table("content_entries")
        .order_by(col("id").asc())
        .pluck::<laravel::time::Timestamp>("updated_at")
        .await?;
    let (versions, said) = (column("content_revisions", "title").await?.len(), everything().await?);
    app.travel(3.days());

    let changed = moved().await?;

    assert_eq!(
        changed,
        [
            format!("The text of post {post} (Hours, {OLD})"),
            format!("The text of page {page} (About)"),
            format!("The text of post {binned} (Gone)"),
            format!("The title of post {post} (Hours, {OLD})"),
            format!("The text of an earlier version of post {post} (Hours, {NEW})"),
            format!("The excerpt of an earlier version of post {post} (Hours, {NEW})"),
            format!("The text that user {user} typed into post {post} (Hours, {NEW}) and didn't save"),
            format!("The description of category {category}"),
        ]
    );
    assert_eq!(everything().await?, said.replace(OLD, NEW));
    assert_eq!(moved().await?, Vec::<String>::new());
    let after: Vec<_> = db::table("content_entries")
        .order_by(col("id").asc())
        .pluck::<laravel::time::Timestamp>("updated_at")
        .await?;
    assert_eq!(
        (after, column("content_revisions", "title").await?.len()),
        (before, versions)
    );
    // Whoever is shown an earlier version, or what they typed, is shown it with the new address.
    let eves = enter(&app, "Eve").await;
    let kept: Vec<i64> = db::table("content_revisions")
        .order_by(col("id").asc())
        .pluck("id")
        .await?;
    let shown = words(&app, &eves, "posts", post, &kept[1].to_string()).await;
    let new = |text: String| text.replace(OLD, NEW);
    assert_eq!(
        shown.json()["values"],
        json!({ "title": "Hours", "body": new(link("a")), "excerpt": new(short) })
    );
    let shown = words(&app, &eves, "posts", post, "autosave").await;
    assert_eq!(shown.json()["values"]["body"], new(link("typed")));
    // And whoever wrote what the post says is still known.
    let versions =
        common::page(&app, &eves, &format!("/admin/posts/{post}/revisions")).await["options"]["versions"].clone();
    let current = versions
        .as_array()
        .and_then(|all| all.last())
        .cloned()
        .unwrap_or_default();
    assert_eq!(current["by"], "Eve", "{versions}");

    Ok(())
}

/// A form that was opened before the change and is saved after it: it doesn't put the old address back.
#[laravel::test(app = create)]
async fn a_form_that_was_open_meanwhile_is_not_saved_over_the_change(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let post = plant(Kind::Post, &people.author, "Hours", Status::Draft, moment(NOW))
        .await?
        .id;
    let body = format!("<p>{OLD}</p>");
    save(
        &app,
        &eves,
        "posts",
        post,
        &[("title", "Hours"), ("body", &body), ("status", "draft")],
    )
    .await
    .assert_redirect();
    let edit = format!("/admin/posts/{post}/edit");
    let seen = common::page(&app, &eves, &edit).await["seen"]
        .as_str()
        .expect("what the form showed")
        .to_owned();

    assert_eq!(moved().await?.len(), 1);
    let mut sent = form(&[("title", "Hours"), ("body", &body), ("status", "draft")]);
    sent.push(("seen".to_owned(), seen));
    let saved = app.put(&edit).with_cookies_from(&eves).form(sent).await;

    let said = notice(&app, &saved, &edit).await["message"].to_string();
    assert!(said.contains("after you opened it, so yours isn't saved yet"), "{said}");
    assert_eq!(stored(post).await?.unwrap().body, body.replace(OLD, NEW));

    Ok(())
}

/// Somebody saves an entry, types into it, or writes a category's description between the finding of a text and its
/// writing: theirs stays, and whoever writes is told so.
#[laravel::test(app = create)]
async fn a_text_that_was_changed_since_it_was_found_is_not_written_over(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let post = plant(Kind::Post, &people.author, "Hours", Status::Draft, moment(NOW))
        .await?
        .id;
    let pairs = [("title", "Hours"), ("body", OLD), ("status", "draft")];
    save(&app, &eves, "posts", post, &pairs).await.assert_redirect();
    typed(&app, &eves, "posts", post, ["Hours", &format!("Typed {OLD}"), ""])
        .await
        .assert_ok();
    let category = add_category(&app, &eves, "News", None).await?;
    let described = db::table("content_terms").filter(col("tag_id").eq(category));
    described.clone().update(db::values! { description: OLD }).await?;
    let mut texts = laravel::resolve::<Admin>().await?.texts_holding(OLD);
    let mut found = Vec::new();
    while let Some(some) = texts.next().await? {
        found.extend(some);
    }
    let theirs = format!("{OLD} and theirs");

    let pairs = [("title", "Hours"), ("body", &*theirs), ("status", "draft")];
    save(&app, &eves, "posts", post, &pairs).await.assert_redirect();
    typed(&app, &eves, "posts", post, ["Hours", &format!("Typed {theirs}"), ""])
        .await
        .assert_ok();
    described.update(db::values! { description: &*theirs }).await?;
    let mut written = Vec::new();
    for text in &found {
        written.push((text.title().to_owned(), text.rewrite("Ours").await?));
    }

    let of_a_version = |title: &str| title.contains("an earlier version");
    assert!(
        written.iter().filter(|(title, _)| !of_a_version(title)).count() == 3
            && written
                .iter()
                .all(|(title, is_written)| *is_written == of_a_version(title)),
        "{written:?}"
    );
    assert_eq!(stored(post).await?.unwrap().body, theirs);
    let kept = everything().await?;
    assert!(kept.contains(&format!("Typed {theirs}")), "{kept}");
    // The category every entry is in has none.
    assert_eq!(column("content_terms", "description").await?, [String::new(), theirs]);

    Ok(())
}

/// Words that something else changed on their way to the table are changed with the rest, and still shown to nobody: the
/// mark that says so isn't made theirs. An entry that something else has written since its last save still says so.
#[laravel::test(app = create)]
async fn a_mark_that_was_not_theirs_is_not_made_theirs(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let post = plant(Kind::Post, &people.author, "Hours", Status::Draft, moment(NOW))
        .await?
        .id;
    for body in [format!("<p>{OLD}</p>"), "<p>Now</p>".to_owned()] {
        save(
            &app,
            &eves,
            "posts",
            post,
            &[("title", "Hours"), ("body", &body), ("status", "draft")],
        )
        .await
        .assert_redirect();
    }
    let kept: Vec<i64> = db::table("content_revisions")
        .order_by(col("id").asc())
        .pluck("id")
        .await?;
    let version = kept[1].to_string();
    words(&app, &eves, "posts", post, &version).await.assert_ok();
    let cut = db::values! { body: format!("<a href=\"{OLD}") };
    db::table("content_revisions")
        .filter(col("id").eq(kept[1]))
        .update(cut)
        .await?;
    let outside = db::values! { body: format!("<p>From outside, {OLD}</p>") };
    db::table("content_entries")
        .filter(col("id").eq(post))
        .update(outside)
        .await?;

    assert_eq!(moved().await?.len(), 2);

    assert!(!everything().await?.contains(OLD));
    assert_eq!(words(&app, &eves, "posts", post, &version).await.status().as_u16(), 500);
    let versions =
        common::page(&app, &eves, &format!("/admin/posts/{post}/revisions")).await["options"]["versions"].clone();
    let current = versions
        .as_array()
        .and_then(|all| all.last())
        .cloned()
        .unwrap_or_default();
    assert!(current["by"].is_null(), "{versions}");

    Ok(())
}

/// More of each than are read at once, and all of them come.
#[laravel::test(app = create)]
async fn however_many_there_are_each_is_found_once(_app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let mut expected = Vec::new();
    for nth in 0..23 {
        let id = plant(
            Kind::Post,
            &people.author,
            &format!("Post {nth}"),
            Status::Publish,
            moment(NOW),
        )
        .await?
        .id;
        let texts = db::values! { body: format!("{nth} {OLD}"), excerpt: format!("{OLD} {nth}") };
        db::table("content_entries")
            .filter(col("id").eq(id))
            .update(texts)
            .await?;
        expected.push(format!("The text of post {id} (Post {nth})"));
    }
    let excerpts: Vec<String> = expected
        .iter()
        .map(|title| title.replace("The text", "The excerpt"))
        .collect();
    expected.extend(excerpts);

    assert_eq!(moved().await?, expected);

    Ok(())
}

/// Texts are looked for in a hundred rows at a time, and each of them is looked at once. A database that is asked for the
/// first ten of a whole table, in their order, may read all of it for each ten.
#[laravel::test(app = create)]
async fn no_statement_looks_through_a_whole_table(_app: Application) -> laravel::Result<()> {
    let people = people().await?;
    for nth in 0..230 {
        let title = format!("Post {nth}");
        let id = plant(Kind::Post, &people.author, &title, Status::Publish, moment(NOW))
            .await?
            .id;
        if nth % 70 == 0 {
            db::table("content_entries")
                .filter(col("id").eq(id))
                .update(db::values! { body: format!("{nth} {OLD}") })
                .await?;
        }
    }
    let looks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&looks);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase();
        if sql.contains("like") || sql.contains("strpos") || sql.contains("instr") {
            seen.lock().expect("the statements").push(sql);
        }
    });

    let changed = moved().await?;

    let looks = looks.lock().expect("the statements").clone();
    assert_eq!(changed.len(), 4, "{changed:?}");
    assert!(looks.iter().all(|sql| sql.contains("<=")), "{looks:#?}");
    // Two hundred and thirty rows: three looks, and one more behind each that found something.
    let bodies = looks
        .iter()
        .filter(|sql| sql.contains("content_entries") && names(sql, "body"))
        .count();
    assert!((3..=3 + 4).contains(&bodies), "{bodies}: {looks:#?}");

    Ok(())
}

/// Whether `sql` looks for words in the column `column`.
fn names(sql: &str, column: &str) -> bool {
    let plain = sql.replace(['`', '"'], "");
    let (_, asked) = plain.split_once(" where ").unwrap_or_default();

    asked.contains(column)
}

/// A column that doesn't hold the new text whole, on a server that would cut it and say nothing: the text stays as it was, and
/// it is an error. SQLite's columns have no such end.
#[laravel::test]
async fn a_text_that_would_be_cut_is_left_as_it_was() -> laravel::Result<()> {
    let app = bare()
        .with_config(|config, _| {
            for connection in config.section_mut::<Database>().connections.values_mut() {
                if matches!(driver().as_str(), "mysql" | "mariadb") {
                    connection.init_sql.push("set session sql_mode = ''".into_sql_str());
                }
            }
        })
        .create();
    app.scope(async || {
        let people = people().await?;
        let post = plant(Kind::Post, &people.author, "Hours", Status::Draft, moment(NOW))
            .await?
            .id;
        let title = format!("{OLD}{}", "x".repeat(255 - OLD.len()));
        db::table("content_entries")
            .filter(col("id").eq(post))
            .update(db::values! { title: &title })
            .await?;
        let mut texts = laravel::resolve::<Admin>().await?.texts_holding(OLD);
        let found = texts.next().await?.expect("the title");
        let longer = title.replace(OLD, NEW);

        let written = found[0].rewrite(&longer).await;

        let now = stored(post).await?.unwrap().title;
        if driver() == "sqlite" {
            assert!(written? && now == longer);
        } else {
            let said = format!("{:#}", written.expect_err("it doesn't fit"));
            assert!(
                said.contains(&format!("the text `2.{post}` of `content` can't be written")),
                "{said}"
            );
            assert_eq!(now, title);
        }

        Ok(())
    })
    .await
}

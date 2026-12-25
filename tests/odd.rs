//! Rows in Spatie's table that its package can't have written, or can't read: an import's, a script's. None closes a
//! screen, stops a change of another, or can't be got rid of.

mod common;

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status, TermKind, categories, filed, find_term, post_counts, tags};
use serde_json::json;

const NOW: &str = "2026-12-22T10:00:00Z";
const TAG: &str = "content_tag";
const CATEGORY: &str = "content_category";

/// What an import may have left as a name, and whether Spatie's package can give it another.
const NAMES: [(&str, bool); 23] = [
    ("News", false),
    ("", false),
    ("\"News\"", false),
    ("null", true),
    ("7", false),
    ("[\"News\"]", false),
    ("{}", true),
    (r#"{"it":"Notizie"}"#, true),
    (r#"{"en":"","it":"Notizie"}"#, true),
    (r#"{"en":"News","it":null}"#, true),
    (r#"{"en":"News","it":7}"#, false),
    (r#"{"en":"News","it IT":"x"}"#, false),
    (r#"{"en":"News \ud83d"}"#, false),
    (r#"{"en":"News \ude00"}"#, false),
    (r#"{"en":"News \ud83d\ud83d\ude00"}"#, false),
    (r#"{"en":"News","it":"x \uD83D"}"#, false),
    (r#"{"en":"News \\\ud83d"}"#, false),
    (r#"{"en":"News \ud83d\ude00"}"#, true),
    (r#"{"en":"News \\ud83d \\u0000"}"#, true),
    (r#"{"en":"Ne\u0000ws"}"#, true),
    (r#"{"en":"News","it":"x\u0000"}"#, true),
    (r#"{"en":{"a":"b"}}"#, true),
    (r#"{"en":"One\r\nTwo\u202eevil"}"#, true),
];

/// Writes a tag as an import does, its name as it is. None where the server refuses it.
async fn imported(kind: &str, name: &str) -> laravel::Result<Option<i64>> {
    let sql = if driver() == "postgres" {
        "insert into tags (name, slug, type, order_column) values (cast($1 as json), '{\"en\":\"x\"}', $2, 1)"
    } else {
        "insert into tags (name, slug, type, order_column) values (?, '{\"en\":\"x\"}', ?, 1)"
    };
    let written = db::transaction(async |tx| tx.query(sql).bind(name.to_owned()).bind(kind.to_owned()).update().await);
    if written.await.is_err() {
        assert_ne!(driver(), "sqlite", "SQLite keeps any text: {name}");
        return Ok(None);
    }

    db::table("tags").max("id").await
}

/// Opens every screen that reads names, and calls every function of the site's pages.
async fn everything_opens(app: &Application, eves: &TestResponse, id: i64, what: &str) -> laravel::Result<()> {
    for path in [
        "/admin/tags".to_owned(),
        "/admin/tags?s=rust".to_owned(),
        "/admin/tags?orderby=name&order=desc".to_owned(),
        "/admin/tags?orderby=slug".to_owned(),
        "/admin/categories".to_owned(),
        "/admin/categories?s=rust".to_owned(),
        "/admin/categories?orderby=name&order=desc".to_owned(),
        "/admin/posts".to_owned(),
        "/admin/posts/new".to_owned(),
        "/admin/tags/names?lookup=tags&s=rus".to_owned(),
        "/admin/tags/names?lookup=tags".to_owned(),
    ] {
        let answered = visit(app, eves, &path).await;
        assert_eq!(answered.status().as_u16(), 200, "{what}: {path}");
    }
    categories().await?;
    assert!(tags(45).await?.iter().any(|tag| tag.name == "Rust"), "{what}");
    find_term(TermKind::Tag, "rust").await?.expect("the good one");
    post_counts(&[id]).await?;

    Ok(())
}

#[laravel::test(app = create)]
async fn a_name_that_cannot_be_read_closes_nothing_and_can_be_deleted(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    add(&app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term(TAG, "Rust").await?;
    let post = plant(Kind::Post, &eve, "Public", Status::Publish, moment(NOW)).await?;
    let carry = async |tag: i64| {
        db::table("taggables")
            .insert(values! { tag_id: tag, taggable_type: "content_entry", taggable_id: post.id })
            .await
    };
    carry(rust).await?;
    for (kind, screen, one) in [(TAG, "tags", "tag"), (CATEGORY, "categories", "category")] {
        for (number, (name, can_be_renamed)) in NAMES.into_iter().enumerate() {
            let what = format!("{kind} {name}");
            let Some(id) = imported(kind, name).await? else {
                continue;
            };
            carry(id).await?;
            everything_opens(&app, &eves, id, &what).await?;
            filed(std::slice::from_ref(&post)).await?;
            let edit = format!("/admin/{screen}/{id}/edit");
            assert_eq!(visit(&app, &eves, &edit).await.status().as_u16(), 200, "{what}");

            // Another name, or the reason why it can't have one.
            let mended = format!("Mended {number}");
            let sent = save(&app, &eves, screen, id, &[("name", &mended)]).await;
            let said = errors(&app, &sent, &edit).await;
            if can_be_renamed {
                assert_eq!(said, json!({}), "{what}");
            } else {
                assert_eq!(
                    said["name"],
                    format!(
                        "The names of this {one} are stored in a way that can't be read, so it can't be given another. \
                         Delete it and add it again."
                    ),
                    "{what}"
                );
            }

            // Deleted with another beside it.
            let beside = format!("Beside {number}");
            add(&app, &eves, screen, &[("name", &beside)]).await.assert_redirect();
            let slug = beside.to_lowercase().replace(' ', "-");
            let other = db::table("content_terms")
                .filter(col("slug").eq(slug))
                .value::<i64>("tag_id")
                .await?
                .expect("the other");
            let sent = bulk(&app, &eves, screen, "delete", &[id, other]).await;
            assert_eq!(
                notice(&app, &sent, &format!("/admin/{screen}")).await["kind"],
                "success",
                "{what}"
            );
            let left = db::table("tags").filter(col("id").is_in([id, other])).count().await?;
            assert_eq!(left, 0, "{what}");
        }
    }

    Ok(())
}

/// A date that MySQL and MariaDB keep and nobody can read: the tag can't be handed to anybody as a model, and goes with
/// the one beside it.
#[laravel::test(app = create)]
async fn a_tag_with_no_date_that_can_be_read_can_be_deleted(app: Application) -> laravel::Result<()> {
    if !["mysql", "mariadb"].contains(&driver().as_str()) {
        return Ok(());
    }
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for (screen, kind) in [("tags", TAG), ("categories", CATEGORY)] {
        for name in ["Old", "Beside"] {
            add(&app, &eves, screen, &[("name", name)]).await.assert_redirect();
        }
        let (old, beside) = (term(kind, "Old").await?, term(kind, "Beside").await?);
        db::transaction(async |tx| {
            tx.query("set session sql_mode = ''").unprepared().await?;
            tx.query("update tags set created_at = '0000-00-00 00:00:00' where id = ?")
                .bind(old)
                .update()
                .await
                .map(drop)
        })
        .await?;
        let edit = format!("/admin/{screen}/{old}/edit");
        assert_eq!(visit(&app, &eves, &edit).await.status().as_u16(), 200);
        let sent = save(&app, &eves, screen, old, &[("name", "New")]).await;
        let said = errors(&app, &sent, &edit).await["name"].to_string();
        assert!(said.contains("stored in a way that can't be read"), "{said}");
        let sent = bulk(&app, &eves, screen, "delete", &[old, beside]).await;
        assert_eq!(
            notice(&app, &sent, &format!("/admin/{screen}")).await["kind"],
            "success"
        );
        let left = db::table("tags").filter(col("id").is_in([old, beside])).count().await?;
        assert_eq!(left, 0);
    }

    Ok(())
}

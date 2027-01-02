//! What a site asks of an entry before it is saved in the admin: once, with what would be saved, and with nothing held.

mod common;

use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use common::types::{doc, docs, having, nested_docs, under};
use common::*;
use laravel::db;
use laravel::model::update;
use laravel::testing::prelude::*;
use otwdesign_admin::Invalid;
use otwdesign_content::{ContentType, Entry, Kind, Status, Unsaved};
use serde_json::json;

const NOW: &str = "2026-12-22T10:00:00Z";
const REFUSED: &str = "The link to /gone leads nowhere.";

type Answer = Pin<Box<dyn Future<Output = laravel::Result<Result<(), Invalid>>> + Send>>;

/// What the function was asked about, in order.
#[derive(Clone, Default)]
struct Asked(Arc<Mutex<Vec<Unsaved>>>);

impl Asked {
    fn taken(&self) -> Vec<Unsaved> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The site's function: what it says is in the text it is asked about.
    fn judges(&self) -> impl Fn(Unsaved) -> Answer + Send + Sync + 'static {
        let asked = Arc::clone(&self.0);

        move |entry| {
            asked.lock().unwrap_or_else(PoisonError::into_inner).push(entry.clone());

            Box::pin(async move {
                let says = |word: &str| entry.body.contains(word);
                if says("waits") {
                    tokio::time::sleep(Duration::from_millis(1_200)).await;
                }
                assert!(!says("panics"), "the site's own function gives up");
                if says("fails") {
                    return Err(laravel::Error::msg("the list of addresses can't be read"));
                }

                Ok(if says("/gone") {
                    Err(Invalid::field("body", REFUSED))
                } else if says("not today") {
                    Err(Invalid::form("Nothing is saved today."))
                } else if says("without a word") {
                    Err(Invalid::default())
                } else {
                    Ok(())
                })
            })
        }
    }
}

/// Documents that stand under each other and are checked, and products that aren't.
fn site(asked: &Asked) -> Application {
    having([
        nested_docs().checks(asked.judges()),
        ContentType::new("products", "Products").singular("Product"),
    ])
    .create()
}

#[laravel::test]
async fn it_is_asked_once_with_what_would_be_saved() -> laravel::Result<()> {
    let asked = Asked::default();
    let app = site(&asked);
    app.scope(async || {
        app.travel_to(moment(NOW));
        let people = people().await?;
        let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
        role_with("author", &["edit_docs", "publish_docs", "edit_published_docs"]).await?;
        let above = under(doc(), &people.editor, "Guides", None).await?.id;
        let parent = above.to_string();
        let typed = [
            ("title", "  Install  "),
            ("slug", "Set It Up"),
            ("body", "<p>One</p><script>alert(1)</script>"),
            ("excerpt", "In short"),
            ("parent", &*parent),
            ("status", "publish"),
            ("published_at", "2026-12-24T09:30"),
        ];
        add(&app, &eves, "docs", &typed).await.assert_added("docs");
        let about = asked.taken();
        assert_eq!(about.len(), 1);
        let about = &about[0];
        assert_eq!(
            (about.id, about.kind, &*about.title, &*about.slug, &*about.excerpt),
            (None, doc(), "Install", "Set It Up", "In short")
        );
        assert_eq!(
            (about.parent_id, about.status, about.published_at, about.saved_by),
            (
                Some(above),
                Status::Publish,
                Some(moment("2026-12-24T09:30:00Z")),
                people.editor.id
            )
        );
        // An editor may write a script. What an author writes is asked about as it will be stored.
        let entry = titled("Install").await?;
        assert_eq!((&about.body, about.body.contains("<script>")), (&entry.body, true));
        let typed = [
            ("title", "Mine"),
            ("body", "<p>One</p><script>alert(1)</script>"),
            ("status", "draft"),
        ];
        add(&app, &arts, "docs", &typed).await.assert_added("docs");
        let (about, mine) = (asked.taken(), titled("Mine").await?);
        assert_eq!(
            (
                about.len(),
                &about[0].body,
                &*mine.body,
                about[0].published_at,
                about[0].saved_by
            ),
            (1, &mine.body, "<p>One</p>alert(1)", None, people.author.id)
        );

        // A save names the entry.
        let typed = [("title", "Mine"), ("body", "<p>Two</p>"), ("status", "draft")];
        save(&app, &arts, "docs", mine.id, &typed).await.assert_redirect();
        let about = asked.taken();
        assert_eq!(
            (about.len(), about[0].id, &*about[0].body),
            (1, Some(mine.id), "<p>Two</p>")
        );

        Ok(())
    })
    .await
}

#[laravel::test]
async fn what_it_refuses_is_not_saved_and_said_where_it_belongs() -> laravel::Result<()> {
    let asked = Asked::default();
    let app = site(&asked);
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(&app, "Eve").await;
        let id = under(doc(), &eve, "Install", None).await?.id;
        let edit = format!("/admin/docs/{id}/edit");
        let before = serde_json::to_value(stored(id).await?)?;
        for (body, said) in [
            ("<a href=\"/gone\">There</a>", json!({ "body": REFUSED })),
            ("not today", json!({ "_form": "Nothing is saved today." })),
            (
                "without a word",
                json!({ "_form": "This was not saved: the site refused it and didn't say why." }),
            ),
        ] {
            let typed = [("title", "Changed"), ("body", body), ("status", "publish")];
            let refused = save(&app, &eves, "docs", id, &typed).await;
            refused.assert_redirect_to(&edit);
            assert_eq!(errors(&app, &refused, &edit).await, said);
            let refused = add(&app, &eves, "docs", &typed).await;
            refused.assert_redirect_to("/admin/docs/new");
            assert_eq!(errors(&app, &refused, "/admin/docs/new").await, said);
            assert_eq!(asked.taken().len(), 2);
        }
        // One that fails is the site's to mend: nothing is saved, and the log says what it was.
        for body in ["it fails", "it panics"] {
            let typed = [("title", "Changed"), ("body", body), ("status", "publish")];
            save(&app, &eves, "docs", id, &typed).await.assert_status(500);
            add(&app, &eves, "docs", &typed).await.assert_status(500);
        }
        assert_eq!(serde_json::to_value(stored(id).await?)?, before);
        assert_eq!(Entry::query().count().await?, 1);
        assert_eq!(db::table("content_revisions").count().await?, 0);

        Ok(())
    })
    .await
}

/// It is for what somebody sends in the form of an entry of that type, and may send.
#[laravel::test]
async fn it_is_asked_of_nothing_else() -> laravel::Result<()> {
    let asked = Asked::default();
    let app = site(&asked);
    app.scope(async || {
        app.travel_to(moment(NOW));
        let people = people().await?;
        let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
        role_with("author", &["edit_docs"]).await?;
        let gone = "<a href=\"/gone\">There</a>";
        // A program.
        let mut entry = under(doc(), &people.editor, "Install", None).await?;
        update!(entry { body: gone }).await?;
        let id = entry.id;
        // What is kept while somebody types, of an entry and of one that is being added.
        typed(&app, &eves, "docs", id, ["Install", gone, ""]).await.assert_ok();
        let kept = app
            .post("/admin/docs/autosave")
            .with_cookies_from(&eves)
            .header("accept", "application/json")
            .json(json!({ "form": "f".repeat(32), "values": { "title": "New", "body": gone, "excerpt": "" } }))
            .await;
        kept.assert_ok();
        // Its place among the others, and its way into the Trash and back.
        for action in ["trash", "restore"] {
            bulk(&app, &eves, "docs", action, &[id]).await.assert_redirect();
        }
        // Another type, somebody who may not save this entry, and one without a title, which is no entry.
        let typed = [("title", "Product"), ("body", gone), ("status", "publish")];
        add(&app, &eves, "products", &typed).await.assert_added("products");
        let typed = [("title", "Changed"), ("body", gone), ("status", "draft")];
        save(&app, &arts, "docs", id, &typed).await.assert_status(404);
        let typed = [("title", ""), ("body", gone), ("status", "draft")];
        let refused = save(&app, &eves, "docs", id, &typed).await;
        assert!(errors(&app, &refused, &format!("/admin/docs/{id}/edit")).await["title"].is_string());
        assert!(asked.taken().is_empty());

        Ok(())
    })
    .await
}

/// An earlier version is put back as any other save is made: with a link that leads nowhere by now it isn't.
#[laravel::test]
async fn an_earlier_version_is_judged_as_it_is_put_back() -> laravel::Result<()> {
    let asked = Asked::default();
    let app = site(&asked);
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(&app, "Eve").await;
        let mut entry = under(doc(), &eve, "Install", None).await?;
        update!(entry {
            body: "<a href=\"/gone\">There</a>"
        })
        .await?;
        let id = entry.id;
        let mended = [("title", "Install"), ("body", "<p>Mended</p>"), ("status", "publish")];
        save(&app, &eves, "docs", id, &mended).await.assert_redirect();
        let version: i64 = db::table("content_revisions").value("id").await?.expect("a version");
        let screen = format!("/admin/docs/{id}/revisions/{version}");
        let mark = words(&app, &eves, "docs", id, &version.to_string()).await.json()["mark"].clone();
        let seen = page(&app, &eves, &format!("/admin/docs/{id}/edit")).await["seen"].clone();
        let restored = app
            .post(format!("{screen}/restore"))
            .with_cookies_from(&eves)
            .form([
                ("seen", seen.as_str().unwrap_or_default()),
                ("mark", mark.as_str().unwrap_or_default()),
            ])
            .await;
        restored.assert_redirect();
        let said = notice(&app, &restored, &format!("/admin/docs/{id}/edit")).await;
        assert_eq!(said["message"], format!("Nothing was restored. {REFUSED}"));
        assert_eq!(stored(id).await?.expect("it is there").body, "<p>Mended</p>");

        Ok(())
    })
    .await
}

/// While the site's function takes its time, somebody else saves the very entry. What was drawn before that is then refused, as
/// every save of a form that is out of date.
#[laravel::test]
async fn nothing_is_held_while_it_is_asked() -> laravel::Result<()> {
    let asked = Asked::default();
    let app = site(&asked);
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        account_as("Ada", "administrator").await?;
        let (eves, adas) = (enter(&app, "Eve").await, enter(&app, "Ada").await);
        let id = under(doc(), &eve, "Install", None).await?.id;
        let edit = format!("/admin/docs/{id}/edit");
        let drawn = page(&app, &eves, &edit).await;
        let mut values = drawn["values"].clone();
        values["body"] = json!("<p>It waits</p>");
        let slow = async {
            app.put(&edit)
                .json(json!({ "values": values, "seen": drawn["seen"] }))
                .header("accept", "text/html")
                .with_cookies_from(&eves)
                .await
        };
        let quick = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let began = Instant::now();
            let typed = [("title", "Install"), ("body", "<p>Quick</p>"), ("status", "publish")];
            save(&app, &adas, "docs", id, &typed).await.assert_redirect_to(&edit);

            began.elapsed()
        };
        let (slow, quick) = tokio::join!(slow, quick);
        assert!(quick < Duration::from_millis(700), "{quick:?}");
        assert_eq!(asked.taken().len(), 2);
        slow.assert_redirect_to(&edit);
        assert_eq!(stored(id).await?.expect("it is there").body, "<p>Quick</p>");

        Ok(())
    })
    .await
}

/// Posts and pages are checked by what the provider is given, and so is a type that another package added.
#[laravel::test]
async fn posts_and_pages_are_checked_too() -> laravel::Result<()> {
    let asked = Asked::default();
    let content = otwdesign_content::service_provider()
        .content_type(docs().checks(async |_| Ok(Err(Invalid::form("The type's own.")))))
        .checks(Kind::Post, asked.judges())
        .checks(Kind::Page, asked.judges())
        .checks(doc(), asked.judges());
    let app = seen_at("", "", content).create();
    app.scope(async || {
        account_as("Eve", "editor").await?;
        let eves = enter(&app, "Eve").await;
        for screen in ["posts", "pages", "docs"] {
            let typed = [
                ("title", "Out"),
                ("body", "<a href=\"/gone\">There</a>"),
                ("status", "publish"),
            ];
            let refused = add(&app, &eves, screen, &typed).await;
            assert_eq!(
                errors(&app, &refused, &format!("/admin/{screen}/new")).await,
                json!({ "body": REFUSED })
            );
            let typed = [("title", "Out"), ("body", "<p>There</p>"), ("status", "publish")];
            add(&app, &eves, screen, &typed).await.assert_added(screen);
        }
        assert_eq!(asked.taken().len(), 6);

        Ok(())
    })
    .await
}

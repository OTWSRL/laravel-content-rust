//! The box another package has on the forms of posts, pages, a type that was added, categories and tags: what is typed into
//! it is kept in the change that writes the record or neither is, and it goes with a record that is deleted.

mod common;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use common::types::docs;
use common::*;
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_admin::{Extension, Field, Invalid, Person, RegistersAdmin, Values};
use otwdesign_content::{Kind, RegistersContent, Status};
use serde_json::{Value, json};

laravel::db::migrations!(fn kept_words = "tests/boxes");

/// The four screens this package adds, and the one of a type that the application added.
const SCREENS: [&str; 5] = ["posts", "pages", "docs", "categories", "tags"];

/// Whether `screen` is one of entries, and not one of what they are filed under.
fn has_entries(screen: &str) -> bool {
    !matches!(screen, "categories" | "tags")
}

#[derive(Default)]
struct State {
    /// What was asked of the extension, in order.
    asked: Vec<String>,
    /// How many of the next saves the database ends, as it ends one of two that wait for each other.
    ends: usize,
    fails: bool,
    /// How long a save takes.
    takes: Duration,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<State>>);

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.state().asked)
    }
}

struct Words {
    screen: &'static str,
    shared: Shared,
}

fn key(id: &str) -> i64 {
    id.parse().unwrap_or_default()
}

/// The words kept for the record `id` of `screen`.
async fn kept(screen: &str, id: i64) -> laravel::Result<Option<String>> {
    db::table("kept_words")
        .filter(db::col("screen").eq(screen.to_owned()) & db::col("record").eq(id))
        .value("words")
        .await
}

/// Ends the transaction it is asked in as the server ends one of two that wait for each other, by the server's own
/// error.
async fn is_ended() -> laravel::Result<()> {
    let sql = if driver() == "postgres" {
        "do $$ begin raise exception 'met another' using errcode = '40P01'; end $$"
    } else {
        "signal sqlstate '40001' set mysql_errno = 1213, message_text = 'met another'"
    };

    db::default_connection()?.query(sql).unprepared().await.map(drop)
}

impl Extension for Words {
    fn id(&self) -> &str {
        "words"
    }

    fn title(&self) -> Option<&str> {
        Some("Kept words")
    }

    async fn fields(&self, _: &Request, _: Option<&str>) -> laravel::Result<Vec<Field>> {
        Ok(vec![Field::text("words", "Words").max(30)])
    }

    async fn load(&self, id: &str) -> laravel::Result<Values> {
        let words = kept(self.screen, key(id)).await?;

        Ok(words
            .map(|words| Values::from([("words".to_owned(), words)]))
            .unwrap_or_default())
    }

    async fn save(&self, id: &str, values: &Values, by: &Person) -> laravel::Result<Result<(), Invalid>> {
        let (ends, fails, takes) = {
            let mut state = self.shared.state();
            state
                .asked
                .push(format!("save {} {} by {}", self.screen, values["words"], by.name()));
            let ends = state.ends > 0;
            state.ends = state.ends.saturating_sub(1);

            (ends, state.fails, state.takes)
        };
        db::table("kept_words")
            .upsert(
                db::values! { screen: self.screen, record: key(id), words: values["words"].clone() },
                ["screen", "record"],
                ["words"],
            )
            .await?;
        if ends {
            is_ended().await?;
        }
        if !takes.is_zero() {
            tokio::time::sleep(takes).await;
        }
        if fails {
            return Err(laravel::Error::msg("the drawer is stuck"));
        }

        Ok(if values["words"] == "no" {
            Err(Invalid::field("words", "Not that."))
        } else {
            Ok(())
        })
    }

    async fn gone(&self, ids: &[String]) -> laravel::Result<()> {
        let fails = {
            let mut state = self.shared.state();
            state.asked.push(format!("gone {} {}", self.screen, ids.join(",")));

            state.fails
        };
        db::table("kept_words")
            .filter(
                db::col("screen").eq(self.screen)
                    & db::col("record").is_in(ids.iter().map(|id| key(id)).collect::<Vec<_>>()),
            )
            .delete()
            .await?;
        if fails {
            return Err(laravel::Error::msg("the drawer is stuck"));
        }

        Ok(())
    }
}

fn with(builder: ApplicationBuilder, shared: &Shared) -> ApplicationBuilder {
    let shared = shared.clone();

    builder.with_migrations(kept_words()).with_services(move |app| {
        app.content().content_type(docs());
        for screen in SCREENS {
            app.admin().extend(
                screen,
                Words {
                    screen,
                    shared: shared.clone(),
                },
            );
        }
    })
}

fn create_with(shared: &Shared) -> Application {
    with(bare(), shared).create()
}

fn words(words: &str) -> Value {
    json!(json!({ "words": words }).to_string())
}

/// Sends a form as its page does: `values`, with `seen` of the page it was drawn on when there is one.
async fn send(
    app: &Application,
    session: &TestResponse,
    to: &str,
    values: Value,
    seen: Option<&Value>,
) -> TestResponse {
    let is_edit = to.ends_with("/edit");
    let request = if is_edit { app.put(to) } else { app.post(to) };

    request
        .json(json!({ "values": values, "seen": seen }))
        .header("accept", "text/html")
        .header("x-inertia", "true")
        .header("x-inertia-version", admin_version(app).await)
        .with_cookies_from(session)
        .await
}

/// The newest record of `screen`.
async fn newest(screen: &str) -> laravel::Result<i64> {
    let (table, by) = if has_entries(screen) {
        ("content_entries", "id")
    } else {
        ("content_terms", "tag_id")
    };

    Ok(db::table(table).max(by).await?.unwrap_or_default())
}

fn named(screen: &str, name: &str) -> Value {
    if has_entries(screen) {
        json!({ "title": name, "status": "draft" })
    } else {
        json!({ "name": name })
    }
}

fn beside(mut values: Value, typed: Value) -> Value {
    values["box-words"] = typed;

    values
}

async fn count(table: &str) -> laravel::Result<i64> {
    Ok(db::table(table).count().await?.try_into()?)
}

#[laravel::test]
async fn a_box_is_kept_with_a_record_of_every_screen_and_goes_with_it() -> laravel::Result<()> {
    let shared = Shared::default();
    let app = create_with(&shared);
    app.scope(async || {
        account_as("Ada", "administrator").await?;
        let ada = enter(&app, "Ada").await;
        for screen in SCREENS {
            let list = format!("/admin/{screen}");
            let added = send(&app, &ada, &list, beside(named(screen, "One"), words("first")), None).await;
            assert_eq!(added.status(), 302, "{screen}");
            let id = newest(screen).await?;
            assert_eq!(kept(screen, id).await?.as_deref(), Some("first"), "{screen}");

            // The box alone, and the record alone.
            let edit = format!("{list}/{id}/edit");
            let drawn = page(&app, &ada, &edit).await;
            let mut values = drawn["values"].clone();
            assert_eq!(values["box-words"], "");
            values["box-words"] = words("second");
            let saved = send(&app, &ada, &edit, values, Some(&drawn["seen"])).await;
            assert_eq!(notice(&app, &saved, &edit).await["kind"], "success", "{screen}");
            assert_eq!(kept(screen, id).await?.as_deref(), Some("second"), "{screen}");
            shared.asked();
            let drawn = page(&app, &ada, &edit).await;
            let mut values = drawn["values"].clone();
            let name = if values.get("title").is_some() { "title" } else { "name" };
            values[name] = json!("Two");
            let saved = send(&app, &ada, &edit, values, Some(&drawn["seen"])).await;
            assert_eq!(notice(&app, &saved, &edit).await["kind"], "success", "{screen}");
            assert_eq!(page(&app, &ada, &edit).await["values"][name], "Two");
            assert_eq!(shared.asked(), Vec::<String>::new(), "{screen}: a box nobody touched");

            if name == "title" {
                bulk(&app, &ada, screen, "trash", &[id]).await.assert_redirect();
                assert_eq!(
                    kept(screen, id).await?.as_deref(),
                    Some("second"),
                    "{screen}: the Trash"
                );
            }
            bulk(&app, &ada, screen, "delete", &[id]).await.assert_redirect();
            assert_eq!(shared.asked(), [format!("gone {screen} {id}")]);
            assert_eq!(kept(screen, id).await?, None, "{screen}");
        }

        Ok(())
    })
    .await
}

/// What was written for the record is undone with it: a category or a tag the save made on its way, too.
#[laravel::test]
async fn a_box_that_is_refused_or_fails_leaves_nothing_of_the_save() -> laravel::Result<()> {
    let shared = Shared::default();
    let app = create_with(&shared);
    app.scope(async || {
        account_as("Ada", "administrator").await?;
        let ada = enter(&app, "Ada").await;
        let mut ids = Vec::new();
        for screen in SCREENS {
            send(&app, &ada, &format!("/admin/{screen}"), beside(named(screen, "One"), words("first")), None).await;
            ids.push((screen, newest(screen).await?));
        }
        let before = (count("content_entries").await?, count("content_terms").await?);
        for (typed, fails, wrong) in [
            ("no", false, json!({ "box-words-words": "Not that." })),
            (
                "yes",
                true,
                json!({
                    "_form": "What stands in “Kept words” couldn't be saved, so nothing was saved. Try again in a minute."
                }),
            ),
        ] {
            shared.state().fails = fails;
            for &(screen, id) in &ids {
                let edit = format!("/admin/{screen}/{id}/edit");
                let drawn = page(&app, &ada, &edit).await;
                let mut values = drawn["values"].clone();
                for (key, value) in [("title", "Two"), ("name", "Two"), ("tags", "never, kept"), ("excerpt", "Two")] {
                    if values.get(key).is_some() {
                        values[key] = json!(value);
                    }
                }
                values["box-words"] = words(typed);
                let refused = send(&app, &ada, &edit, values, Some(&drawn["seen"])).await;
                assert_eq!(errors(&app, &refused, &edit).await, wrong, "{screen}");
                let now = page(&app, &ada, &edit).await;
                assert_eq!((&now["values"], &now["seen"]), (&drawn["values"], &drawn["seen"]), "{screen}");
                assert_eq!(kept(screen, id).await?.as_deref(), Some("first"), "{screen}");

                let mut values = named(screen, "Three");
                if screen == "posts" {
                    values["tags"] = json!("never, kept");
                }
                let refused = send(&app, &ada, &format!("/admin/{screen}"), beside(values, words(typed)), None).await;
                let path = if has_entries(screen) {
                    format!("/admin/{screen}/new")
                } else {
                    format!("/admin/{screen}")
                };
                assert_eq!(errors(&app, &refused, &path).await, wrong, "{screen}");
            }
            assert_eq!((count("content_entries").await?, count("content_terms").await?), before);
            assert_eq!(terms_called("content_tag", "never").await?, Vec::<i64>::new());
            assert_eq!(count("kept_words").await?, 5);
        }

        Ok(())
    })
    .await
}

#[laravel::test]
async fn nothing_is_deleted_while_what_is_kept_for_it_cannot_be() -> laravel::Result<()> {
    let shared = Shared::default();
    let app = create_with(&shared);
    app.scope(async || {
        let ada = account_as("Ada", "administrator").await?;
        let session = enter(&app, "Ada").await;
        for screen in ["categories", "tags"] {
            send(
                &app,
                &session,
                &format!("/admin/{screen}"),
                beside(named(screen, "One"), words("first")),
                None,
            )
            .await;
        }
        let post = plant(Kind::Post, &ada, "One", Status::Trash, moment("2026-12-01T00:00:00Z")).await?;
        let failed = "Nothing was deleted: what “Kept words” keeps for it couldn't be deleted. Try again in a minute.";
        for fails in [true, false] {
            shared.state().fails = fails;
            for (screen, id) in [
                ("posts", post.id),
                ("categories", newest_of("content_category").await?),
                ("tags", newest_of("content_tag").await?),
            ] {
                let table = if screen == "posts" {
                    "content_entries"
                } else {
                    "content_terms"
                };
                let before = count(table).await?;
                let done = bulk(&app, &session, screen, "delete", &[id]).await;
                let said = notice(&app, &done, &format!("/admin/{screen}")).await["message"].clone();
                assert_eq!(said == failed, fails, "{screen}: {said}");
                assert_eq!(count(table).await?, before - i64::from(!fails), "{screen}");
            }
        }

        // One the application deletes itself, through the model, and through Spatie's package.
        let post = plant(Kind::Page, &ada, "Two", Status::Draft, moment("2026-12-01T00:00:00Z")).await?;
        let id = post.id;
        let category = add_category(&app, &session, "Two", None).await?;
        shared.asked();
        post.delete().await?;
        spatie_tags::Tag::query()
            .find(category)
            .await?
            .expect("it is there")
            .delete()
            .await?;
        assert_eq!(
            shared.asked(),
            [format!("gone pages {id}"), format!("gone categories {category}")]
        );

        Ok(())
    })
    .await
}

async fn newest_of(kind: &str) -> laravel::Result<i64> {
    let newest: Option<i64> = db::table("content_terms")
        .filter(db::col("kind").eq(kind.to_owned()))
        .max("tag_id")
        .await?;

    Ok(newest.unwrap_or_default())
}

/// What is typed is kept without the box: a draft it makes has none, an earlier version that is restored leaves it as
/// it is and says so by its name.
#[laravel::test]
async fn an_autosave_and_a_restored_version_leave_the_box_alone() -> laravel::Result<()> {
    let shared = Shared::default();
    let app = create_with(&shared);
    app.scope(async || {
        account_as("Ada", "administrator").await?;
        let ada = enter(&app, "Ada").await;
        let typed = beside(
            json!({ "title": "Tea", "body": "<p>One</p>", "excerpt": "" }),
            words("typed"),
        );
        let kept_draft = app
            .post("/admin/posts/autosave")
            .json(json!({ "form": "0123456789abcdef0123456789abcdef", "values": typed }))
            .with_cookies_from(&ada)
            .await;
        kept_draft.assert_ok();
        let id = key(kept_draft.json()["id"].as_str().expect("a draft was made"));
        assert_eq!(shared.asked(), Vec::<String>::new());
        assert_eq!(kept("posts", id).await?, None);

        // The form goes on as the draft's, with the words in its box, and saves them.
        let edit = format!("/admin/posts/{id}/edit");
        for (body, typed) in [("<p>Two</p>", "typed"), ("<p>Three</p>", "typed later")] {
            let drawn = page(&app, &ada, &edit).await;
            let mut values = drawn["values"].clone();
            values["body"] = json!(body);
            values["box-words"] = words(typed);
            let saved = send(&app, &ada, &edit, values, Some(&drawn["seen"])).await;
            assert_eq!(notice(&app, &saved, &edit).await["kind"], "success");
            assert_eq!(kept("posts", id).await?.as_deref(), Some(typed));
        }
        shared.asked();
        let compared = page(&app, &ada, &format!("/admin/posts/{id}/revisions")).await;
        let versions = db::table("content_revisions")
            .max::<i64>("id")
            .await?
            .expect("an earlier version");
        let version = app
            .get(format!("/admin/posts/{id}/revisions/{versions}"))
            .header("accept", "application/json")
            .with_cookies_from(&ada)
            .await
            .json();
        let restored = app
            .post(format!("/admin/posts/{id}/revisions/{versions}/restore"))
            .json(json!({ "seen": compared["options"]["seen"], "mark": version["mark"] }))
            .with_cookies_from(&ada)
            .await;
        let said = notice(&app, &restored, &edit).await["message"].clone();
        let said = said.as_str().unwrap_or_default();
        assert!(said.starts_with("Post restored to revision from "), "{said}");
        assert!(said.ends_with(". “Kept words” was left as it is."), "{said}");
        assert_eq!(stored(id).await?.expect("it is there").body, "<p>Two</p>");
        assert_eq!(kept("posts", id).await?.as_deref(), Some("typed later"));
        assert_eq!(shared.asked(), Vec::<String>::new());

        Ok(())
    })
    .await
}

/// A box is for whoever may save the entry: of somebody else's, nothing is asked and nothing is kept.
#[laravel::test]
async fn a_box_on_an_entry_that_is_not_theirs_is_not_theirs_either() -> laravel::Result<()> {
    let shared = Shared::default();
    let app = create_with(&shared);
    app.scope(async || {
        let people = people().await?;
        let cy = enter(&app, &people.contributor.name).await;
        let post = plant(
            Kind::Post,
            &people.editor,
            "Minutes",
            Status::Draft,
            moment("2026-12-01T00:00:00Z"),
        )
        .await?;
        let edit = format!("/admin/posts/{}/edit", post.id);
        let values = beside(named("posts", "Mine"), words("mine"));
        let refused = send(&app, &cy, &edit, values, None).await;
        assert!([403, 404].contains(&refused.status().as_u16()), "{}", refused.status());
        assert_eq!(shared.asked(), Vec::<String>::new());
        assert_eq!(kept("posts", post.id).await?, None);

        Ok(())
    })
    .await
}

/// A change that the database ends is made again from its start, up to five times: the box is asked again with it, and
/// kept once.
#[laravel::test]
async fn a_change_the_database_ends_in_the_box_is_made_again() -> laravel::Result<()> {
    if driver() == "sqlite" {
        return Ok(());
    }
    let shared = Shared::default();
    let its = shared.clone();
    let test = async |app: &Application| {
        account_as("Ada", "administrator").await?;
        let ada = enter(app, "Ada").await;
        for screen in SCREENS {
            for (ends, name, tries) in [(2, "Twice", 3), (5, "Never", 5)] {
                its.state().ends = ends;
                let before = newest(screen).await?;
                let new = beside(named(screen, name), words("yes"));
                send(app, &ada, &format!("/admin/{screen}"), new, None).await;
                assert_eq!(its.asked().len(), tries, "{screen}: {name}");
                its.state().ends = 0;
                let id = newest(screen).await?;
                assert_eq!(id > before, ends == 2, "{screen}: {name}");
                assert_eq!(kept(screen, id).await?.as_deref(), Some("yes"), "{screen}: {name}");
            }
            let id = newest(screen).await?;
            let edit = format!("/admin/{screen}/{id}/edit");
            let drawn = page(app, &ada, &edit).await;
            its.state().ends = 1;
            let values = beside(drawn["values"].clone(), words("again"));
            let saved = send(app, &ada, &edit, values, Some(&drawn["seen"])).await;
            assert_eq!(notice(app, &saved, &edit).await["kind"], "success", "{screen}");
            assert_eq!(kept(screen, id).await?.as_deref(), Some("again"), "{screen}");
            assert_eq!(its.asked().len(), 2, "{screen}");
        }
        assert_eq!(count("kept_words").await?, 5);

        Ok(())
    };

    server::with_a_site(
        "content_tests_boxes_again",
        str::to_owned,
        |builder| with(builder, &shared),
        test,
    )
    .await
}

/// Two people save the same box at the same moment and leave the record as it is. Its row is held all the same, so the
/// second waits, finds what the first one stored, and is told.
#[laravel::test]
async fn of_two_who_save_one_box_at_once_the_second_is_told() -> laravel::Result<()> {
    let shared = Shared::default();
    let its = shared.clone();
    let test = async |app: &Application| {
        account_as("Ada", "administrator").await?;
        account_as("Eve", "administrator").await?;
        let (ada, eve) = (enter(app, "Ada").await, enter(app, "Eve").await);
        for screen in SCREENS {
            send(
                app,
                &ada,
                &format!("/admin/{screen}"),
                beside(named(screen, "One"), words("first")),
                None,
            )
            .await;
            let id = newest(screen).await?;
            let edit = format!("/admin/{screen}/{id}/edit");
            let drawn = page(app, &ada, &edit).await;
            let typed = |by: &str| beside(drawn["values"].clone(), words(by));
            its.state().takes = Duration::from_millis(700);
            let began = std::time::Instant::now();
            let first = send(app, &ada, &edit, typed("Ada's"), Some(&drawn["seen"]));
            let second = async {
                tokio::time::sleep(Duration::from_millis(250)).await;

                send(app, &eve, &edit, typed("Eve's"), Some(&drawn["seen"])).await
            };
            let (first, second) = tokio::join!(first, second);
            let took = began.elapsed();
            its.state().takes = Duration::ZERO;
            let said = async |answer: &TestResponse| notice(app, answer, &edit).await["message"].to_string();
            let (first, second) = (said(&first).await, said(&second).await);
            println!("{screen}: {took:?}; {first} {second}");
            assert!(first.contains("updated."), "{screen}: {first}");
            assert!(
                second.contains("after you opened it, so yours isn't saved yet"),
                "{screen}: {second}"
            );
            assert_eq!(kept(screen, id).await?.as_deref(), Some("Ada's"), "{screen}");
        }

        Ok(())
    };
    if driver() == "sqlite" {
        return Ok(());
    }

    server::with_a_site(
        "content_tests_boxes",
        str::to_owned,
        |builder| with(builder, &shared),
        test,
    )
    .await
}

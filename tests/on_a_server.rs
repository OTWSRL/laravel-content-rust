//! What only a server shows, with sessions and a database of a test's own: what the application does in a transaction
//! keeps nobody from their work, what somebody else holds keeps the application no longer than one wait, and neither
//! the filing nor the command goes on and on where the database takes nothing.

mod common;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use common::log::{keep_the_log, logged};
use common::proxy::{Does, holds, in_front_of};
use common::server::with_a_database;
use common::*;
use laravel::db::{self, AssertSqlSafe, col, values};
use laravel::foundation::Application;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};
use serde_json::{Value, json};
use spatie_tags::{HasTags, Tag, Tags};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TAG: &str = "content_tag";
const NOW: &str = "2026-12-22T10:00:00Z";

/// Something of the application's deletes the newest posts, those with tags and those without, in a transaction that
/// then goes on: posts are added and saved beside it, and it does what it set out to do.
///
/// MySQL and MariaDB lock what is behind the last row where they look for the links of an entry, and that is where
/// every new post's links go. In a small table they read all there is for a statement that names many of them.
///
/// Changed words are another matter: [`changed_words_wait_for_a_deletion_beside_them_and_for_no_other`].
#[laravel::test]
async fn a_post_deleted_in_a_long_transaction_stops_nobody() -> laravel::Result<()> {
    with_a_database("content_long_transaction", str::to_owned, deletes_and_goes_on).await
}

/// Somebody puts a tag on a post while the application's transaction that deletes it is under way, and has read something
/// already: on MySQL and MariaDB it doesn't see that one. It is gone with the post all the same.
#[laravel::test]
async fn a_tag_put_on_a_post_that_is_being_deleted_goes_with_it() -> laravel::Result<()> {
    with_a_database("content_tag_meanwhile", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        let post = plant(Kind::Post, &eve, "Goes", Status::Draft, moment(NOW)).await?;
        let id = post.id;
        let mut goes_on = db::begin().await?;
        goes_on
            .scope(async |_| db::table("content_entries").count().await)
            .await?;
        let form = [("title", "Goes"), ("status", "draft"), ("tags", "Go, Rust")];
        save(app, &eves, "posts", id, &form).await.assert_redirect();
        assert_eq!(names_on(id).await?, ["Go", "Rust"]);
        goes_on.scope(async |_| post.delete().await).await?;
        goes_on.commit().await?;

        let left = async || db::table("taggables").filter(col("taggable_id").eq(id)).count().await;
        for _ in 0..50 {
            if left().await? == 0 {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        panic!("{} links are left of a post that is gone", left().await?);
    })
    .await
}

async fn deletes_and_goes_on(app: &Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    account_as("Cy", "contributor").await?;
    let (cys, eves) = (enter(app, "Cy").await, enter(app, "Eve").await);
    add(app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term(TAG, "Rust").await?;
    let mut posts = Vec::new();
    let mut many = vec![rust];
    for number in 0..40 {
        many.push(
            Tags::new("en")?
                .create(json!({ "en": format!("Of many {number}") }), Some(TAG))
                .await?
                .id,
        );
    }
    for title in ["Stays", "With many tags", "With none"] {
        let post = plant(Kind::Post, &eve, title, Status::Draft, moment(NOW)).await?;
        match title {
            "Stays" => drop(post.taggable().attach(&[rust]).await?),
            "With many tags" => drop(post.taggable().attach(&many).await?),
            _ => {}
        }
        posts.push(post);
    }
    let (with_none, with_many, stays) = (posts.pop().unwrap(), posts.pop().unwrap(), posts.pop().unwrap().id);
    let gone = [with_many.id, with_none.id];
    let begun = Instant::now();
    let holds = laravel::task::spawn(async move {
        db::transaction(async move |_| {
            with_many.delete().await?;
            with_none.delete().await?;
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(())
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let new = add(
        app,
        &cys,
        "posts",
        &[("title", "New"), ("status", "draft"), ("tags", "Rust, Go")],
    )
    .await;
    new.assert_redirect_to("/admin/posts");
    save(
        app,
        &eves,
        "posts",
        stays,
        &[
            ("title", "Stays"),
            ("body", "<p>Stays</p>"),
            ("status", "pending"),
            ("tags", "Go"),
        ],
    )
    .await
    .assert_redirect();
    assert_eq!(names_on(titled("New").await?.id).await?, ["Go", "Rust"]);
    let saved = titled("Stays").await?;
    assert_eq!(saved.status, Status::Pending);
    assert_eq!(names_on(stays).await?, ["Go"]);
    assert!(
        begun.elapsed() < Duration::from_secs(4),
        "they waited: {:?}",
        begun.elapsed()
    );
    holds.await??;
    let left = db::table("taggables").filter(col("taggable_id").is_in(gone));
    assert_eq!(left.count().await?, 0);

    Ok(())
}

/// The database takes the versions of a post along with it, whoever deletes it. MySQL and MariaDB lock the place where
/// they look for them until the deletion's transaction is through, and the next versions of the posts beside it go into
/// that place. Whoever changes the words of one of these is told so after eight seconds, loses nothing and can do it
/// again. All others go on, and so does everybody on PostgreSQL. What somebody types and hasn't saved has such a place
/// of its own, among the entries that somebody has such words of: here there are none.
#[laravel::test]
async fn changed_words_wait_for_a_deletion_beside_them_and_for_no_other() -> laravel::Result<()> {
    // Without a version of its own the place begins behind the versions of the older post that has some.
    with_a_database("content_long_deletion", str::to_owned, async |app| {
        let versions = ["Older", "Next"];
        deletes_beside(
            app,
            &versions,
            &["Older", "Beside", "Newer"],
            &["First", "Next", "Last"],
        )
        .await
    })
    .await?;

    // With one, behind that.
    with_a_database("content_long_deletion_2", str::to_owned, async |app| {
        let versions = ["Older", "Goes", "Next"];
        deletes_beside(
            app,
            &versions,
            &["Newer"],
            &["First", "Older", "Beside", "Next", "Last"],
        )
        .await
    })
    .await?;

    // Where no post has any, as right after the update, it is the whole table, from the oldest post to the newest.
    for (database, wait) in [
        ("content_long_deletion_3", ["First", "Older", "Beside"]),
        ("content_long_deletion_4", ["Newer", "Next", "Last"]),
    ] {
        with_a_database(database, str::to_owned, async |app| {
            deletes_beside(app, &[], &wait, &[]).await
        })
        .await?;
    }

    Ok(())
}

/// Deletes one of seven posts, of which those of `versions` have one, in a transaction that goes on, and changes the
/// words of the others beside it: those of `wait` do where the server locks places, and those of `go` nowhere.
async fn deletes_beside(app: &Application, versions: &[&str], wait: &[&str], go: &[&str]) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let mut sessions = vec![enter(app, "Eve").await];
    for name in ["Edith", "Emil", "Erin"] {
        account_as(name, "editor").await?;
        sessions.push(enter(app, name).await);
    }
    let mut posts = BTreeMap::new();
    for title in ["First", "Older", "Beside", "Goes", "Newer", "Next", "Last"] {
        let post = plant(Kind::Post, &eve, title, Status::Draft, moment(NOW)).await?;
        if versions.contains(&title) {
            db::table("content_revisions")
                .insert(values! { entry_id: post.id, title: "Old", body: "", excerpt: "", written_mark: 0 })
                .await?;
        }
        posts.insert(title, post);
    }
    let goes = posts.remove("Goes").unwrap();
    let (let_go, waits) = oneshot::channel::<()>();
    let holds = laravel::task::spawn(async move {
        db::transaction(async move |_| {
            goes.delete().await?;
            let _ = waits.await;
            Ok(())
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(500)).await;

    let says = async |session: &TestResponse, title: &str| {
        let id = posts[title].id;
        let words = format!("{title}, said anew");
        let begun = Instant::now();
        let saved = save(app, session, "posts", id, &[("title", &words), ("status", "draft")]).await;
        let after = begun.elapsed();
        let said = errors(app, &saved, &format!("/admin/posts/{id}/edit")).await["_form"].clone();

        (said, after)
    };
    let at_once = Duration::from_secs(3);
    let begun = Instant::now();
    add(app, &sessions[0], "posts", &[("title", "New"), ("status", "draft")])
        .await
        .assert_redirect_to("/admin/posts");
    assert!(begun.elapsed() < at_once, "an add waited");
    for title in go {
        let (said, after) = says(&sessions[0], title).await;
        assert_eq!(said, Value::Null, "{title}");
        assert!(after < at_once, "{title} waited: {after:?}");
    }
    let types = async |session: &TestResponse| types(app, session, posts["First"].id).await;
    // At once, each by somebody else: a person has two places, and each may wait eight seconds.
    let one = async |number: usize| match wait.get(number) {
        Some(title) => Some(says(&sessions[number], title).await),
        None => None,
    };
    let (first, second, third, typed) = tokio::join!(one(0), one(1), one(2), types(&sessions[3]));
    if driver() == "postgres" {
        assert_eq!(typed.0, 200, "{typed:?}");
        assert!(typed.2 < at_once, "what is typed waited: {typed:?}");
    } else {
        assert!(typed.0 == 422 && typed.1.contains(TOO_LONG), "{typed:?}");
        assert!(typed.2 < Duration::from_secs(12), "what is typed waited: {typed:?}");
    }
    for (title, (said, after)) in wait.iter().zip([first, second, third].into_iter().flatten()) {
        if driver() == "postgres" {
            assert_eq!(said, Value::Null, "{title}");
            assert!(after < at_once, "{title} waited: {after:?}");
        } else {
            assert_eq!(said, TOO_LONG, "{title}");
            assert!(after < Duration::from_secs(12), "{title} waited: {after:?}");
            assert_eq!(titled(title).await?.id, posts[title].id, "nothing is changed");
        }
    }
    let _ = let_go.send(());
    holds.await??;
    assert_eq!(types(&sessions[3]).await.0, 200);
    for title in wait {
        let (said, after) = says(&sessions[0], title).await;
        assert_eq!(said, Value::Null, "{title}");
        assert!(after < at_once, "{title} waited: {after:?}");
        assert_eq!(titled(&format!("{title}, said anew")).await?.id, posts[title].id);
    }

    Ok(())
}

/// Something is typed into the post `id` and not saved: what the answer is, and after how long.
async fn types(app: &Application, session: &TestResponse, id: i64) -> (u16, String, Duration) {
    let begun = Instant::now();
    let kept = app
        .post(format!("/admin/posts/{id}/autosave"))
        .json(json!({ "values": { "title": "Typed", "body": "", "excerpt": "" } }))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await;

    (kept.status().as_u16(), kept.text().to_string(), begun.elapsed())
}

/// The application deletes a user in a transaction that goes on: whoever types meanwhile has it kept at once, and typed
/// on it is kept too. What the deleted one had typed goes with them, and where they had nothing the place of it is
/// nobody's to wait for. Neither are a few words of others among many of theirs: for a statement that names many keys
/// MySQL reads a small table whole.
#[laravel::test]
async fn a_user_deleted_in_a_long_transaction_stops_nobody() -> laravel::Result<()> {
    for (database, has_typed) in [("content_long_farewell", false), ("content_long_farewell_2", true)] {
        with_a_database(database, str::to_owned, async |app| {
            let before = account_as("Before", "editor").await?;
            let goes = account_as("Goes", "editor").await?;
            account_as("After", "editor").await?;
            let post = plant(Kind::Post, &before, "Stays", Status::Draft, moment(NOW))
                .await?
                .id;
            let others = [enter(app, "Before").await, enter(app, "After").await];
            if has_typed {
                for session in &others {
                    assert_eq!(types(app, session, post).await.0, 200);
                }
                for number in 0..40 {
                    let title = format!("Typed into {number}");
                    let post = plant(Kind::Post, &before, &title, Status::Draft, moment(NOW)).await?.id;
                    db::table("content_autosaves")
                        .insert(values! {
                            id: format!("{post}-{}", goes.id), entry_id: post, user_id: goes.id, title: "Typed",
                            body: "", excerpt: "", saved_at: moment(NOW), written_mark: 0, mark: "0123456789abcdef"
                        })
                        .await?;
                }
            }
            let (let_go, waits) = oneshot::channel::<()>();
            let holds = laravel::task::spawn(async move {
                db::transaction(async move |_| {
                    goes.delete().await?;
                    let _ = waits.await;
                    Ok(())
                })
                .await
            });
            tokio::time::sleep(Duration::from_millis(500)).await;
            for session in &others {
                let typed = types(app, session, post).await;
                assert_eq!(typed.0, 200, "{typed:?}");
                assert!(typed.2 < Duration::from_secs(3), "it waited: {typed:?}");
            }
            let _ = let_go.send(());
            holds.await??;
            assert_eq!(db::table("content_autosaves").count().await?, 2);

            Ok(())
        })
        .await?;
    }

    Ok(())
}

/// What a person typed is kept while a transaction is on its way that deletes them and has read before: it doesn't see
/// the words on MySQL and MariaDB, and they go all the same.
#[laravel::test]
async fn what_is_typed_as_its_person_is_deleted_goes_with_them() -> laravel::Result<()> {
    with_a_database("content_last_words", str::to_owned, async |app| {
        let stays = account_as("Stays", "editor").await?;
        let goes = account_as("Goes", "editor").await?;
        let post = plant(Kind::Post, &stays, "Stays", Status::Draft, moment(NOW)).await?.id;
        let there = db::table("content_autosaves");
        db::transaction(async |_| {
            assert_eq!(there.count().await?, 0);
            let app = app.clone();
            let typed = laravel::task::spawn(async move { types(&app, &enter(&app, "Goes").await, post).await });
            let typed = typed.await?;
            assert_eq!(typed.0, 200, "{typed:?}");
            goes.delete().await
        })
        .await?;
        assert_eq!(there.count().await?, 0);

        Ok(())
    })
    .await
}

const TOO_LONG: &str = "This took too long and was given up. Nothing was changed: send it again.";

/// Two posts are saved with one new tag, whose address other names have, the first as well as all with a number behind
/// it or the first alone. The first of the two waits for its category once it has looked for the name, and the other
/// makes the tag meanwhile: it is one tag, on both.
#[laravel::test]
async fn a_tag_that_is_made_meanwhile_is_not_made_beside_it() -> laravel::Result<()> {
    with_a_database("content_made_meanwhile", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        let news = add_category(app, &eves, "News", None).await?;
        let filed = news.to_string();
        let vowels = |plain: &'static str| {
            [plain; 5]
                .into_iter()
                .zip(["\u{300}", "\u{301}", "\u{302}", "\u{303}", "\u{308}"])
                .map(|(plain, accent)| format!("{plain}{accent}"))
        };
        let every: Vec<String> = vowels("a")
            .flat_map(|first| vowels("o").map(move |second| format!("m{first}ng{second}")))
            .take(21)
            .collect();
        for (name, others) in [("rio", vec!["ri\u{f3}".to_owned()]), ("mango", every)] {
            for other in &others {
                add(app, &eves, "tags", &[("name", other)]).await.assert_redirect();
            }
            let waits = format!("Waits with {name}");
            let post = plant(Kind::Post, &eve, &waits, Status::Draft, moment(NOW)).await?;
            let (let_go, until) = oneshot::channel::<()>();
            let holds = laravel::task::spawn(async move {
                db::transaction(async |_| {
                    let row = db::table("tags").filter(col("id").eq(news));
                    row.lock_for_update().pluck::<i64>("id").await?;
                    let _ = until.await;
                    Ok(())
                })
                .await
            });
            tokio::time::sleep(Duration::from_millis(300)).await;
            let first = [
                ("title", &*waits),
                ("status", "draft"),
                ("tags", name),
                ("categories", &*filed),
            ];
            let first = save(app, &eves, "posts", post.id, &first);
            let second = async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let title = format!("Goes with {name}");
                let second = [("title", &*title), ("status", "draft"), ("tags", name)];
                add(app, &eves, "posts", &second).await.assert_redirect();
                let _ = let_go.send(());

                titled(&title).await
            };
            let (first, second) = tokio::join!(first, second);
            first.assert_redirect();
            holds.await??;
            let made = terms_called(TAG, name).await?;
            assert_eq!(made.len(), 1, "{name} was made twice: {made:?}");
            for post in [post.id, second?.id] {
                assert_eq!(names_on(post).await?, [name], "{name}");
            }
        }

        Ok(())
    })
    .await
}

/// Something holds this package's table for long, as the making of an index does, while the application makes tags: it
/// waits once for all of them, and not at all for the next.
#[laravel::test]
async fn a_table_that_is_held_is_waited_for_once() -> laravel::Result<()> {
    with_a_database("content_held_table", str::to_owned, makes_tags_beside_it).await
}

async fn makes_tags_beside_it(app: &Application) -> laravel::Result<()> {
    let holds = laravel::task::spawn(async {
        db::transaction(async |tx| {
            let hold = if driver() == "postgres" {
                "lock table content_terms in access exclusive mode"
            } else {
                "select tag_id from content_terms for update"
            };
            tx.query(hold).unprepared().await?;
            tokio::time::sleep(Duration::from_secs(12)).await;
            Ok(())
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let made = async |names: [&'static str; 3]| -> laravel::Result<Duration> {
        let begun = Instant::now();
        db::transaction(async |_| {
            let spatie = Tags::new("en")?;
            for name in names {
                spatie.create(json!({ "en": name }), Some(TAG)).await?;
            }
            Ok(())
        })
        .await?;

        Ok(begun.elapsed())
    };
    let first = made(["Alpha", "Beta", "Gamma"]).await?;
    assert!(first > Duration::from_secs(4), "nothing was held: {first:?}");
    assert!(first < Duration::from_secs(8), "each was waited for: {first:?}");
    let next = made(["Delta", "Epsilon", "Zeta"]).await?;
    assert!(next < Duration::from_secs(1), "the next are waited for again: {next:?}");
    holds.await??;
    app.command("content:mend-tags").await.assert_exit_code(0);
    for name in ["Alpha", "Gamma", "Zeta"] {
        let id = term(TAG, name).await?;
        let rows = db::table("content_terms").filter(col("tag_id").eq(id));
        assert_eq!(rows.count().await?, 1, "{name}");
    }

    Ok(())
}

/// Whoever deletes a category holds the note that posts are left while it does. The filing waits for that no longer
/// than its signs may take, and says so: otherwise it would be nobody's work for as long as something holds it.
#[laravel::test]
async fn a_note_that_is_held_is_not_waited_for_for_long() -> laravel::Result<()> {
    keep_the_log();
    with_a_database("content_held_note", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        plant(Kind::Post, &eve, "One", Status::Draft, moment(NOW)).await?;
        let at = laravel::now().timestamp().as_microsecond() - 61_000_000;
        db::table("content_state").update(values! { unfiled_at: at }).await?;
        let holds = laravel::task::spawn(async {
            db::transaction(async |_| {
                db::table("content_state").lock_for_update().pluck::<i64>("id").await?;
                tokio::time::sleep(Duration::from_secs(15)).await;
                Ok(())
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let begun = Instant::now();
        visit(app, &eves, "/admin/posts").await.assert_ok();
        line_of("the change was not through in the time it has, 10 s").await;
        assert!(begun.elapsed() < Duration::from_secs(13), "{:?}", begun.elapsed());
        holds.await??;
        has_them_filed(app, &eves).await?;

        until_all_are_filed().await
    })
    .await
}

/// Eight searches at once through all the tags there are, by four people, which the database takes long over: here it
/// doesn't answer one of them. Three are at it, and everybody else still gets in and is shown what needs none of it.
#[laravel::test]
async fn searches_that_take_long_keep_nobody_out() -> laravel::Result<()> {
    with_a_database("content_searches", str::to_owned, searches_beside_a_guest).await
}

async fn searches_beside_a_guest(app: &Application) -> laravel::Result<()> {
    account_as("Ada", "administrator").await?;
    let mut people = Vec::new();
    for number in 0..4 {
        let name = format!("Editor{number}");
        account_as(&name, "editor").await?;
        people.push(enter(app, &name).await);
    }
    let (let_go, holds) = the_tags_are_held().await;
    let searches = async |person: usize| {
        let search = |path| visit(app, &people[person], path);

        <[_; 2]>::from(tokio::join!(
            search("/admin/tags?s=ru"),
            search("/admin/tags/names?lookup=tags&s=ru")
        ))
    };
    let beside = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let at_it = at_the_tags("content_searches").await?;
        let begun = Instant::now();
        let adas = enter(app, "Ada").await;
        visit(app, &adas, "/admin/pages").await.assert_ok();
        let entered = begun.elapsed();
        let _ = let_go.send(());
        assert_eq!(at_it, 3);
        assert!(entered < Duration::from_secs(3), "it took {entered:?} to get in");

        laravel::Result::<()>::Ok(())
    };
    let (first, second, third, fourth, beside) =
        tokio::join!(searches(0), searches(1), searches(2), searches(3), beside);
    beside?;
    holds.await??;
    for answer in [first, second, third, fourth].into_iter().flatten() {
        answer.assert_ok();
    }

    Ok(())
}

/// Has something hold the table of the tags until it is told to let go.
async fn the_tags_are_held() -> (oneshot::Sender<()>, JoinHandle<laravel::Result<()>>) {
    let (let_go, waits) = oneshot::channel::<()>();
    let holds = laravel::task::spawn(async {
        db::transaction(async |tx| {
            let (hold, end) = if driver() == "postgres" {
                ("lock table tags in access exclusive mode", "select 1")
            } else {
                ("lock tables tags write", "unlock tables")
            };
            tx.query(hold).unprepared().await?;
            let _ = waits.await;
            tx.query(end).unprepared().await.map(drop)
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(500)).await;

    (let_go, holds)
}

/// A client that leaves in the middle of its search, as every letter that is typed has one do, leaves the statement at
/// the server, and that has its connection until it is through.
#[laravel::test]
async fn a_search_that_nobody_waits_for_any_more_keeps_its_place() -> laravel::Result<()> {
    with_a_database("content_hung_up", str::to_owned, async |app| {
        account_as("Ada", "administrator").await?;
        account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        let adas = enter(app, "Ada").await;
        visit(app, &adas, "/admin/pages").await.assert_ok();
        let (let_go, holds) = the_tags_are_held().await;
        for path in [
            "/admin/tags?s=ru",
            "/admin/tags/names?lookup=tags&s=ru",
            "/admin/categories?s=ru",
        ] {
            for _ in 0..4 {
                let left = tokio::time::timeout(Duration::from_millis(150), visit(app, &eves, path)).await;
                assert!(left.is_err(), "{path} was answered");
            }
        }
        let at_it = at_the_tags("content_hung_up").await?;
        let begun = Instant::now();
        let entered = tokio::time::timeout(Duration::from_secs(5), async {
            visit(app, &adas, "/admin/pages").await.assert_ok();
        });
        let entered = entered.await.map(|()| begun.elapsed());
        let _ = let_go.send(());
        holds.await??;
        assert_eq!(at_it, 1, "one search of one person's is at the table");
        assert!(entered.is_ok(), "nobody else was served");

        // The one that went on gives its place back.
        visit(app, &eves, "/admin/tags?s=ru").await.assert_ok();

        Ok(())
    })
    .await
}

/// How many sessions wait for the table of the tags in the database `of`.
async fn at_the_tags(of: &str) -> laravel::Result<u64> {
    if driver() == "postgres" {
        let waits = col("wait_event_type").eq("Lock") & col("query").like("%tags%") & col("datname").eq(of);

        return db::table("pg_stat_activity").filter(waits).count().await;
    }

    db::table("information_schema.processlist")
        .filter(col("state").like("Waiting for table%") & col("db").eq(of))
        .count()
        .await
}

/// An import deletes the tags without looking after foreign keys and begins the numbers anew. The next one that the
/// application makes has the number of one that is gone, and nothing else of it. This package makes none with such a
/// number: a backup that is being put back looks the same.
#[laravel::test]
async fn a_number_that_is_given_again_brings_nothing_with_it() -> laravel::Result<()> {
    with_a_database("content_numbers", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        let under = add_category(app, &eves, "Under it", None).await?;
        let its_row = db::table("content_terms").filter(col("tag_id").eq(under));
        for theirs in [true, false] {
            let rust = [("name", "Rust"), ("description", "About Rust")];
            add(app, &eves, "tags", &rust).await.assert_redirect();
            let rust = term(TAG, "Rust").await?;
            its_row.clone().update(values! { parent_id: rust }).await?;
            let post = plant(Kind::Post, &eve, "Of Rust", Status::Draft, moment(NOW)).await?;
            post.taggable().attach(&[rust, under]).await?;
            let (off, on, anew) = if driver() == "postgres" {
                (
                    "set local session_replication_role = replica",
                    "set local session_replication_role = origin",
                    format!("select setval('tags_id_seq', {rust}, false)"),
                )
            } else {
                (
                    "set foreign_key_checks = 0",
                    "set foreign_key_checks = 1",
                    format!("alter table tags auto_increment = {rust}"),
                )
            };
            db::transaction(async |tx| {
                tx.query(off).unprepared().await?;
                db::table("tags").filter(col("id").eq(rust)).delete().await?;
                tx.query(on).unprepared().await.map(drop)
            })
            .await?;
            run(anew).await?;
            let made = if theirs {
                let made = Tags::new("en")?.create(json!({ "en": "Pottery" }), Some(TAG)).await?.id;
                assert_eq!(made, rust, "it has the number of the one that is gone");
                made
            } else {
                refuses_the_number(app, &eves, rust).await?;
                app.command("content:mend-tags --forget --most")
                    .await
                    .assert_exit_code(0);
                add(app, &eves, "tags", &[("name", "Paint")]).await.assert_redirect();
                term(TAG, "Paint").await?
            };
            let row = db::table("content_terms").filter(col("tag_id").eq(made));
            let slug = if theirs { "pottery" } else { "paint" };
            assert_eq!(row.clone().value::<String>("slug").await?.as_deref(), Some(slug));
            assert_eq!(row.value::<String>("description").await?.as_deref(), Some(""));
            let at_the_top = its_row.clone().filter(col("parent_id").is_null());
            assert_eq!(
                at_the_top.count().await?,
                1,
                "theirs: {theirs}, it has what was under it"
            );
            // What Spatie's table says is on a post is on it. The command has taken it away before the other was made.
            let on_it = carried(post.id).await?;
            assert_eq!((on_it.contains(&rust), on_it.contains(&under)), (theirs, true));
        }

        Ok(())
    })
    .await
}

/// Posts lose their category to the application while what this package writes for its tags is left for a while, and once
/// more while something holds the row it is written down in. The application waits for none of it, and it is written down
/// all the same, once for all that it takes away together.
#[laravel::test]
async fn a_category_that_is_taken_away_is_written_down_whatever_else_goes_on() -> laravel::Result<()> {
    with_a_database("content_taken_away", str::to_owned, async |app| {
        account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        let mut many = Vec::new();
        for number in 0..30 {
            many.push(add_category(app, &eves, &format!("Category {number}"), None).await?);
        }
        let held = |words: &'static str, seconds: u64| {
            laravel::task::spawn(async move {
                db::transaction(async |tx| {
                    tx.query(words).unprepared().await?;
                    tokio::time::sleep(Duration::from_secs(seconds)).await;
                    Ok(())
                })
                .await
            })
        };
        let a_moment = || tokio::time::sleep(Duration::from_millis(500));
        let written_down = async || {
            let at = db::table("content_state").value::<Option<i64>>("unfiled_at").await?;

            Ok::<_, laravel::Error>(at.flatten())
        };
        let taken_away = async |ids: &[i64]| {
            let begun = Instant::now();
            for id in ids {
                Tag::find(*id).await?.expect("a category").delete().await?;
            }
            // Each is a change of its own, and none waits for what is written down of it.
            assert!(begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());

            Ok::<_, laravel::Error>(())
        };

        let table = if driver() == "postgres" {
            "lock table content_terms in access exclusive mode"
        } else {
            "select tag_id from content_terms for update"
        };
        let holds = held(table, 7);
        a_moment().await;
        Tags::new("en")?.create(json!({ "en": "Waits" }), Some(TAG)).await?;
        holds.await??;
        // Nothing is written for what the application makes in the next half minute.
        taken_away(&many[1..]).await?;
        until(async || Ok(written_down().await?.is_some()), 5).await?;

        db::table("content_state")
            .update(values! { unfiled_at: None::<i64> })
            .await?;
        // For longer than two tries in a row take.
        let holds = held("select id from content_state for update", 12);
        a_moment().await;
        // The one of which nothing after it reminds anybody.
        taken_away(&many[..1]).await?;
        holds.await??;
        until(async || Ok(written_down().await?.is_some()), 25).await
    })
    .await
}

/// The one that would be the default category, by its name, is deleted by somebody in the moment in which a post needs it.
/// The post is saved all the same, under one that is there.
#[laravel::test]
async fn a_default_category_that_goes_as_it_is_needed_is_made_anew() -> laravel::Result<()> {
    with_a_database("content_default_goes", str::to_owned, async |app| {
        account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        let first = [("title", "One"), ("status", "draft")];
        add(app, &eves, "posts", &first)
            .await
            .assert_redirect_to("/admin/posts");
        let category = "content_category";
        let was = term(category, "Uncategorized").await?;
        db::table("content_terms")
            .filter(col("tag_id").eq(was))
            .update(values! { default_of: None::<String> })
            .await?;
        let deletes = laravel::task::spawn(db::transaction(async move |_| {
            Tag::find(was).await?.expect("the category").delete().await?;
            tokio::time::sleep(Duration::from_secs(2)).await;

            Ok(())
        }));
        tokio::time::sleep(Duration::from_millis(500)).await;
        let second = [("title", "Two"), ("status", "draft")];
        add(app, &eves, "posts", &second)
            .await
            .assert_redirect_to("/admin/posts");
        deletes.await??;
        let now = term(category, "Uncategorized").await?;
        assert_ne!(now, was);
        assert_eq!(carried(titled("Two").await?.id).await?, [now]);
        let marked = db::table("content_terms").filter(col("default_of").eq(category));
        assert_eq!(marked.pluck::<i64>("tag_id").await?, [now]);

        Ok(())
    })
    .await
}

/// Waits until `is_so`, for `seconds` at most.
async fn until(is_so: impl AsyncFn() -> laravel::Result<bool>, seconds: u64) -> laravel::Result<()> {
    let begun = Instant::now();
    while !is_so().await? {
        if begun.elapsed() > Duration::from_secs(seconds) {
            return Err(laravel::Error::msg(format!("it isn't so after {seconds} s")));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    Ok(())
}

/// The application makes five tags at once whose names make one address. Each of them has one of its own soon: whoever
/// comes second to an address looks for the next that is free.
#[laravel::test]
async fn tags_of_one_address_that_are_made_at_once_all_have_one() -> laravel::Result<()> {
    with_a_database("content_one_address", str::to_owned, async |app| {
        for round in 0..6 {
            let names =
                ["Zeed", "Z\u{e9}ed", "Z\u{e8}ed", "Z\u{ea}ed", "Z\u{eb}ed"].map(|name| format!("{name} {round}"));
            let made = names.map(|name| {
                let app = app.clone();
                tokio::spawn(async move {
                    app.scope(async || Tags::new("en")?.create(json!({ "en": name }), Some(TAG)).await)
                        .await
                })
            });
            for one in made {
                one.await??;
            }
            let of_it = db::table("content_terms").filter(col("slug").like(format!("zeed-{round}%")));
            assert_eq!(of_it.count().await?, 5, "in round {round}");
        }

        Ok(())
    })
    .await
}

/// Counts the transactions that are begun, and ends each connection that begins one while it `is_away`, but for the
/// first `lets_through`.
#[derive(Debug, Clone, Default)]
struct Begun {
    how_many: Arc<AtomicUsize>,
    is_away: Arc<AtomicBool>,
    lets_through: Arc<AtomicUsize>,
}

impl Begun {
    fn becomes(&self, sent: &[u8]) -> Does {
        if !holds(sent, &["BEGIN", "START TRANSACTION"]) {
            return Does::Passes;
        }
        let before = self.how_many.fetch_add(1, Ordering::SeqCst);

        if self.is_away.load(Ordering::SeqCst) && before >= self.lets_through.load(Ordering::SeqCst) {
            Does::Cuts
        } else {
            Does::Passes
        }
    }

    /// How many there were since it was last asked.
    fn since(&self) -> usize {
        self.how_many.swap(0, Ordering::SeqCst)
    }
}

/// How many posts have no category.
async fn unfiled() -> laravel::Result<u64> {
    let filed = db::table("taggables").select(["taggable_id"]);

    db::table("content_entries")
        .filter(col("id").is_not_in(filed))
        .count()
        .await
}

/// Whether it is noted that some are left.
async fn is_noted() -> laravel::Result<bool> {
    let at = db::table("content_state").value::<Option<i64>>("unfiled_at").await?;

    Ok(at.flatten().is_some())
}

async fn until_all_are_filed() -> laravel::Result<()> {
    let begun = Instant::now();
    while unfiled().await? > 0 || is_noted().await? {
        assert!(
            begun.elapsed() < Duration::from_secs(20),
            "{} are left",
            unfiled().await?
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    Ok(())
}

/// Has it look as if nobody worked on them for a minute, and opens the posts: they are gone on with.
async fn has_them_filed(app: &Application, session: &laravel::testing::TestResponse) -> laravel::Result<()> {
    let at = laravel::now().timestamp().as_microsecond() - 61_000_000;
    db::table("content_state").update(values! { unfiled_at: at }).await?;
    visit(app, session, "/admin/posts").await.assert_ok();

    Ok(())
}

/// The first line of the log with `words` in it, waited for and taken from it. The tests of this file share the log.
async fn line_of(words: &str) -> String {
    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(40) {
        {
            let mut lines = LINES.lock().unwrap();
            lines.extend(logged());
            if let Some(at) = lines.iter().position(|line| line.contains(words)) {
                return lines.remove(at);
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("nothing says {words:?}");
}

/// Has the database refuse every row of `table` as it does one it has no room for, until [`takes_again`].
async fn has_no_room(table: &str) -> laravel::Result<()> {
    refuses(
        table,
        "could not extend file: No space left on device",
        "53100",
        "HY000' set mysql_errno = 1114",
    )
    .await
}

/// The same as a server does that is no use any more: another has taken its place, or it is being stopped.
async fn is_of_no_use(table: &str) -> laravel::Result<()> {
    refuses(
        table,
        "cannot execute INSERT in a read-only transaction",
        "25006",
        "08S01' set mysql_errno = 1053",
    )
    .await
}

async fn refuses(table: &str, says: &str, state: &str, of_mysql: &str) -> laravel::Result<()> {
    if driver() == "postgres" {
        run(format!(
            "create function refuses() returns trigger language plpgsql as $$ begin raise exception '{says}' \
             using errcode = '{state}'; end $$"
        ))
        .await?;
        return run(format!(
            "create trigger refuses before insert on {table} for each row execute function refuses()"
        ))
        .await;
    }

    run(format!(
        "create trigger refuses before insert on {table} for each row \
         signal sqlstate '{of_mysql}, message_text = '{says}'"
    ))
    .await
}

async fn takes_again(table: &str) -> laravel::Result<()> {
    let of = if driver() == "postgres" {
        format!(" on {table}; drop function refuses()")
    } else {
        String::new()
    };

    run(format!("drop trigger refuses{of}")).await
}

async fn run(sql: String) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql))
        .unprepared()
        .await
        .map(drop)
}

const LEFT_FOR_NOW: &str = "posts of a deleted category are left without one";

/// A database that takes nothing for a while, or is gone, is no reason of a post's own: the filing stops after a few,
/// and all that is left is gone on with later. So it is with the tags and the command.
#[laravel::test]
async fn what_the_database_refuses_everybody_is_tried_a_few_times_and_gone_on_with() -> laravel::Result<()> {
    let begun = Begun::default();
    let asked = begun.clone();
    keep_the_log();

    with_a_database(
        "content_takes_nothing",
        |server| in_front_of(server, move |sent| asked.becomes(sent)),
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let eves = enter(app, "Eve").await;
            for number in 0..130 {
                let title = format!("Post {number}");
                plant(Kind::Post, &eve, &title, Status::Draft, moment(NOW)).await?;
            }
            posts_are_left_for_later(app, &eves, &begun).await?;

            tags_are_left_for_later(app, &begun).await
        },
    )
    .await
}

async fn posts_are_left_for_later(
    app: &Application,
    eves: &laravel::testing::TestResponse,
    begun: &Begun,
) -> laravel::Result<()> {
    has_no_room("taggables").await?;
    begun.since();
    has_them_filed(app, eves).await?;
    line_of(LEFT_FOR_NOW).await;
    // One sign that it is at it. Fifty together, and five of them; the same once more; and with the next it is a
    // hundred that were held.
    assert_eq!(begun.since(), 1 + (1 + 5) + (1 + 5) + (1 + 1));
    assert!(is_noted().await?, "nobody knows that some are left");
    assert_eq!(unfiled().await?, 130);

    // The same where the default category itself can't be made. It says how it stands, and what is left stays noted.
    takes_again("taggables").await?;
    let gone = db::table("content_entries")
        .order_by(col("id").asc())
        .limit(120)
        .pluck::<i64>("id");
    db::table("content_entries")
        .filter(col("id").is_in(gone.await?))
        .delete()
        .await?;
    has_no_room("taggables").await?;
    has_them_filed(app, eves).await?;
    line_of("couldn't be put under the default one for now").await;
    // Once it is through with them.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!((is_noted().await?, unfiled().await?), (true, 10));

    // A server that is of no use any more: one sign, and one try with all of them.
    takes_again("taggables").await?;
    is_of_no_use("taggables").await?;
    begun.since();
    has_them_filed(app, eves).await?;
    line_of(LEFT_FOR_NOW).await;
    assert_eq!(begun.since(), 1 + 1);
    assert_eq!((is_noted().await?, unfiled().await?), (true, 10));

    // Gone altogether: one try, which the framework makes twice. So it is where it goes once the first sign is given,
    // with the posts themselves: none of them is asked for alone.
    takes_again("taggables").await?;
    visit(app, eves, "/admin/tags").await.assert_ok();
    for signs in [0, 1] {
        begun.lets_through.store(signs, Ordering::SeqCst);
        begun.since();
        begun.is_away.store(true, Ordering::SeqCst);
        has_them_filed(app, eves).await?;
        line_of(LEFT_FOR_NOW).await;
        begun.is_away.store(false, Ordering::SeqCst);
        assert_eq!(begun.since(), signs + 2);
        assert!(is_noted().await?);
    }
    begun.lets_through.store(0, Ordering::SeqCst);

    has_them_filed(app, eves).await?;
    until_all_are_filed().await
}

async fn tags_are_left_for_later(app: &Application, begun: &Begun) -> laravel::Result<()> {
    let spatie = Tags::new("en")?;
    for number in 0..9 {
        let name = format!("Tag {number}");
        spatie.create(json!({ "en": name }), Some(TAG)).await?;
    }
    db::table("content_terms").filter(col("kind").eq(TAG)).delete().await?;

    has_no_room("content_terms").await?;
    begun.since();
    app.command("content:mend-tags").await.assert_exit_code(1);
    assert_eq!(begun.since(), 5, "five in a row");
    takes_again("content_terms").await?;
    is_of_no_use("content_terms").await?;
    app.command("content:mend-tags").await.assert_exit_code(1);
    assert_eq!(begun.since(), 1, "a server that is of no use");
    takes_again("content_terms").await?;

    begun.is_away.store(true, Ordering::SeqCst);
    let ended = app.command("content:mend-tags").await;
    begun.is_away.store(false, Ordering::SeqCst);
    ended.assert_exit_code(1);
    assert_eq!(begun.since(), 2);

    app.command("content:mend-tags").await.assert_exit_code(0);
    let rows = db::table("content_terms").filter(col("kind").eq(TAG));
    assert_eq!(rows.count().await?, 9);

    Ok(())
}

thread_local! {
    /// Whether what goes to the server on this connection has deleted versions, and hasn't been kept yet.
    static DELETES: Cell<bool> = const { Cell::new(false) };
}

/// The deletion of old versions goes on for some seconds: all of it is deleted, and nothing is kept yet. Another entry
/// is saved meanwhile, and gets its version. For a statement that names many of them MySQL reads the whole of a small
/// table, whatever index it is told to use, and holds the end of it, where every new version goes.
#[laravel::test]
async fn a_deletion_of_old_versions_that_goes_on_stops_no_save() -> laravel::Result<()> {
    let (is_held, held) = mpsc::channel::<()>();
    let holds_it = move |sent: &[u8]| {
        if holds(sent, &["delete "]) && holds(sent, &["content_revisions"]) {
            DELETES.set(true);
        } else if holds(sent, &["COMMIT", "commit"]) && DELETES.take() {
            let _ = is_held.send(());
            std::thread::sleep(Duration::from_secs(5));
        }
        Does::Passes
    };

    with_a_database(
        "content_long_clean_up",
        |server| in_front_of(server, holds_it),
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let eves = enter(app, "Eve").await;
            let mut posts = Vec::new();
            for (title, versions) in [("Many", 50), ("Other", 9)] {
                let post = plant(Kind::Post, &eve, title, Status::Draft, moment(NOW)).await?.id;
                let old =
                    vec![values! { entry_id: post, title: "Old", body: "", excerpt: "", written_mark: 0 }; versions];
                db::table("content_revisions").insert(old).await?;
                posts.push(post);
            }
            let versions = async |of: i64| {
                let versions = db::table("content_revisions").filter(col("entry_id").eq(of));

                versions.count().await
            };
            let saves = async |post: i64| {
                let begun = Instant::now();
                save(app, &eves, "posts", post, &[("title", "Saved"), ("status", "draft")])
                    .await
                    .assert_redirect_to(format!("/admin/posts/{post}/edit"));

                begun.elapsed()
            };
            saves(posts[0]).await;
            let begun = Instant::now();
            while held.try_recv().is_err() {
                assert!(begun.elapsed() < Duration::from_secs(5), "nothing is deleted");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(versions(posts[0]).await?, 51, "it is deleted, and not kept yet");
            let waited = saves(posts[1]).await;
            assert!(waited < Duration::from_secs(3), "the save waited for it: {waited:?}");
            assert_eq!((versions(posts[0]).await?, versions(posts[1]).await?), (51, 10));
            for _ in 0..100 {
                if versions(posts[0]).await? == 25 {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }

            panic!("{} versions are left", versions(posts[0]).await?);
        },
    )
    .await
}

thread_local! {
    /// Whether what goes to the server on this connection has changed posts, or taken something off one, and hasn't
    /// been kept yet.
    static CHANGES: Cell<bool> = const { Cell::new(false) };
}

/// Changes that name many rows by their keys, each as it is about to be kept: it holds those rows and no others, and
/// somebody else adds a post meanwhile. For some statements MySQL and MariaDB read the whole of a small table where they
/// name many of its rows, whatever index they are told to use, and hold all of it, and its end too.
#[laravel::test]
async fn a_change_of_many_holds_those_and_no_others() -> laravel::Result<()> {
    let (is_held, held) = mpsc::channel::<()>();
    let (let_go, waits) = mpsc::channel::<()>();
    let waits = Arc::new(Mutex::new(waits));
    let begins = Arc::new(AtomicBool::new(false));
    let has_begun = begins.clone();
    let holds_it = move |sent: &[u8]| {
        let writes = holds(sent, &["update ", "delete "]) && holds(sent, &["content_entries", "taggables"]);
        if writes && has_begun.swap(false, Ordering::SeqCst) {
            CHANGES.set(true);
        } else if holds(sent, &["COMMIT", "commit"]) && CHANGES.take() {
            let _ = is_held.send(());
            let _ = waits.lock().unwrap().recv_timeout(Duration::from_secs(5));
        }
        Does::Passes
    };

    with_a_database(
        "content_many",
        |server| in_front_of(server, holds_it),
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            account_as("Cy", "contributor").await?;
            let (eves, cys) = (enter(app, "Eve").await, enter(app, "Cy").await);
            let (mut posts, mut tags) = (Vec::new(), Vec::new());
            for number in 0..60 {
                let post = plant(Kind::Post, &eve, &format!("Post {number}"), Status::Draft, moment(NOW)).await?;
                let tag = json!({ "en": format!("Tag {number}") });
                tags.push(Tags::new("en")?.create(tag, Some(TAG)).await?.id);
                post.taggable().attach(&tags[number..]).await?;
                posts.push(post);
            }
            let gone = json!({ "en": "Gone" });
            let gone = Tags::new("en")?.create(gone, Some(TAG)).await?.id;
            posts[50].taggable().attach(&tags[..50]).await?;
            posts[50].taggable().attach(&[gone]).await?;
            app.command("content:file-posts").await;
            delete_past_the_keys("tags", &[gone]).await?;
            let many: Vec<i64> = posts[5..45].iter().map(|post| post.id).collect();

            for (act, table, key, named) in [
                ("trash", "content_entries", "id", 40),
                ("restore", "content_entries", "id", 40),
                ("delete", "content_entries", "id", 40),
                // Its tags that are there, and its category.
                ("forget", "tags", "id", 52),
                // The first save of all: what a connection has sent once it doesn't send in words again, and the door
                // reads words.
                ("give", "tags", "id", 40),
                ("take off", "taggables", "tag_id", 49),
            ] {
                let is_free = async || {
                    let rows = db::table(table).skip_locked();
                    db::transaction(async move |_| rows.pluck::<i64>(key).await).await
                };
                if act == "delete" {
                    let restored = db::table(table).filter(col("id").is_in(many.clone()));
                    restored.update(values! { status: "trash" }).await?;
                }
                let before = is_free().await?.len();
                begins.store(true, Ordering::SeqCst);
                let acts = async {
                    if act == "forget" {
                        app.command("content:mend-tags --forget").await.assert_exit_code(0);
                    } else if act == "take off" {
                        let left = [("title", "Post 50"), ("status", "draft"), ("tags", "Tag 0, Tag 50")];
                        save(app, &eves, "posts", posts[50].id, &left).await.assert_redirect();
                    } else if act == "give" {
                        let given: Vec<String> = (0..40).chain([51]).map(|number| format!("Tag {number}")).collect();
                        let given = given.join(", ");
                        let given = [("title", "Given"), ("status", "draft"), ("tags", given.as_str())];
                        save(app, &eves, "posts", posts[51].id, &given).await.assert_redirect();
                    } else {
                        bulk(app, &eves, "posts", act, &many).await.assert_redirect();
                    }
                };
                let meanwhile = async {
                    let begun = Instant::now();
                    while held.try_recv().is_err() {
                        assert!(begun.elapsed() < Duration::from_secs(5), "{act}: nothing is changed");
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    let holds = before - is_free().await?.len();
                    let begun = Instant::now();
                    let new = [("title", "Cy's"), ("status", "draft")];
                    add(app, &cys, "posts", &new).await.assert_redirect_to("/admin/posts");
                    let waited = begun.elapsed();
                    let _ = let_go.send(());

                    Ok::<_, laravel::Error>((holds, waited))
                };
                let ((), seen) = tokio::join!(acts, meanwhile);
                let (holds, waited) = seen?;
                assert_eq!(holds, named, "{act}: the rows of {table} it holds, of {before}");
                assert!(
                    waited < Duration::from_secs(3),
                    "{act}: a new post waited for it: {waited:?}"
                );
            }

            Ok(())
        },
    )
    .await
}

/// Something holds a child page of a page that an editor deletes for good, or a version of the newest post, which goes
/// with it: the deletion waits for that. Whoever adds a post meanwhile doesn't: MySQL and MariaDB hold the place behind the
/// rows of a statement that finds them by anything but their keys, and that is where those of a new post belong.
#[laravel::test]
async fn a_deletion_that_waits_keeps_no_new_post() -> laravel::Result<()> {
    with_a_database("content_waits", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        account_as("Cy", "contributor").await?;
        let (eves, cys) = (enter(app, "Eve").await, enter(app, "Cy").await);
        plant(Kind::Post, &eve, "Before", Status::Draft, moment(NOW)).await?;
        let parent = plant(Kind::Page, &eve, "Parent", Status::Trash, moment(NOW)).await?.id;
        let child = plant(Kind::Page, &eve, "Child", Status::Draft, moment(NOW)).await?.id;
        let under = db::table("content_entries").filter(col("id").eq(child));
        under.update(values! { parent_id: parent }).await?;
        let newest = plant(Kind::Post, &eve, "Newest", Status::Draft, moment(NOW)).await?.id;
        app.command("content:file-posts").await;
        let old = values! { entry_id: newest, title: "Old", body: "", excerpt: "", written_mark: 0 };
        let version: i64 = db::table("content_revisions").insert_get_id(old, "id").await?;
        db::table("content_entries")
            .filter(col("id").eq(newest))
            .update(values! { status: "trash" })
            .await?;

        for (screen, deleted, table, held) in [
            ("posts", newest, "content_revisions", version),
            ("pages", parent, "content_entries", child),
        ] {
            let mut holds = db::begin().await?;
            let row = db::table(table).filter(col("id").eq(held)).lock_for_update();
            assert_eq!(holds.scope(async |_| row.pluck::<i64>("id").await).await?, [held]);
            let is_there = async || {
                db::table("content_entries")
                    .filter(col("id").eq(deleted))
                    .exists()
                    .await
            };
            let adds = async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                for title in ["One", "Another"] {
                    let begun = Instant::now();
                    let new = [("title", title), ("status", "draft"), ("tags", "New")];
                    add(app, &cys, "posts", &new).await.assert_redirect_to("/admin/posts");
                    assert!(begun.elapsed() < Duration::from_secs(3), "{screen}: a new post waited");
                }
                assert!(is_there().await?, "{screen}: the deletion waits");
                holds.rollback().await
            };
            let ticked = [deleted];
            let (answer, added) = tokio::join!(bulk(app, &eves, screen, "delete", &ticked), adds);
            added?;
            answer.assert_redirect();
            assert!(!is_there().await?, "{screen}: it goes on");
        }
        let left: Vec<Option<i64>> = db::table("content_entries")
            .filter(col("id").eq(child))
            .pluck("parent_id")
            .await?;
        assert_eq!(left, [None]);

        Ok(())
    })
    .await
}

/// What others change while a deletion waits for them is what it goes by. A child page that is moved elsewhere stays where
/// it was put, and a post that is given another category, since its own is being deleted, takes that one with it.
#[laravel::test]
async fn a_deletion_goes_by_what_was_changed_while_it_waited() -> laravel::Result<()> {
    with_a_database("content_waited", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(app, "Eve").await;
        let parent = plant(Kind::Page, &eve, "Parent", Status::Trash, moment(NOW)).await?.id;
        let other = plant(Kind::Page, &eve, "Other", Status::Draft, moment(NOW)).await?.id;
        let child = plant(Kind::Page, &eve, "Child", Status::Draft, moment(NOW)).await?.id;
        let child = db::table("content_entries").filter(col("id").eq(child));
        child.clone().update(values! { parent_id: parent }).await?;
        let post = plant(Kind::Post, &eve, "Post", Status::Trash, moment(NOW)).await?.id;
        app.command("content:file-posts").await;
        let carries = db::table("taggables").filter(col("taggable_id").eq(post));
        let carried: Vec<(i64, String)> = carries.clone().select(("tag_id", "taggable_type")).get().await?;
        let [(own, carrier)] = &carried[..] else {
            panic!("it is under one category: {carried:?}")
        };
        let new = add_category(app, &eves, "Other", None).await?;

        let mut moves = db::begin().await?;
        moves
            .scope(async |_| child.clone().update(values! { parent_id: other }).await)
            .await?;
        waits_for(
            moves,
            parent,
            async || Ok(()),
            bulk(app, &eves, "pages", "delete", &[parent]),
        )
        .await?;
        assert_eq!(child.pluck::<i64>("parent_id").await?, [other]);

        let mut deletes = db::begin().await?;
        let row = db::table("tags").filter(col("id").eq(*own)).lock_for_update();
        assert_eq!(deletes.scope(async |_| row.pluck::<i64>("id").await).await?, [*own]);
        let gives = async || {
            let given = values! { tag_id: new, taggable_id: post, taggable_type: carrier };

            db::table("taggables").insert(given).await.map(drop)
        };
        waits_for(deletes, post, gives, bulk(app, &eves, "posts", "delete", &[post])).await?;
        assert_eq!(carries.count().await?, 0, "the category it was given is left");

        Ok(())
    })
    .await
}

/// `deletion` of the entry `id` waits for `held`, which does the `rest` meanwhile and is kept.
async fn waits_for(
    mut held: db::Transaction<'static>,
    id: i64,
    rest: impl AsyncFnOnce() -> laravel::Result<()>,
    deletion: impl Future<Output = TestResponse>,
) -> laravel::Result<()> {
    let entry = db::table("content_entries").filter(col("id").eq(id));
    let goes_on = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(entry.exists().await?, "the deletion waits");
        held.scope(async |_| rest().await).await?;

        held.commit().await
    };
    let (answer, kept) = tokio::join!(deletion, goes_on);
    kept?;
    answer.assert_redirect();
    assert!(!entry.exists().await?, "it goes on");

    Ok(())
}

/// Something holds one of the versions that are beyond the setting, or the row where it is written down how many are
/// kept. The work that deletes them has one connection and goes through every entry's: it gives up what is held, is
/// there for the next save of another entry, and has what was held deleted after the next save of that one.
#[laravel::test]
async fn a_version_that_something_holds_keeps_no_others() -> laravel::Result<()> {
    with_a_database("content_held_version", str::to_owned, async |app| {
        holds_one_of(app, "content_revisions", 31).await
    })
    .await?;

    with_a_database("content_held_state", str::to_owned, async |app| {
        holds_one_of(app, "content_state", 25).await
    })
    .await
}

async fn holds_one_of(app: &Application, table: &'static str, left: usize) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(app, "Eve").await;
    let versions = async |of: i64| {
        let versions = db::table("content_revisions").filter(col("entry_id").eq(of));

        versions.count().await
    };
    let mut posts = Vec::new();
    for title in ["Held", "Other"] {
        let post = plant(Kind::Post, &eve, title, Status::Draft, moment(NOW)).await?.id;
        let old = vec![values! { entry_id: post, title: "Old", body: "", excerpt: "", written_mark: 0 }; 30];
        db::table("content_revisions").insert(old).await?;
        posts.push(post);
    }
    let (let_go, waits) = oneshot::channel::<()>();
    let holds = laravel::task::spawn(async move {
        db::transaction(async move |_| {
            // The oldest version of the first of the two.
            let row = db::table(table).filter(col("id").eq(1));
            let held = row.lock_for_update().pluck::<i64>("id").await?;
            let _ = waits.await;
            Ok(held)
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let saves = async |post: i64, time: u32| {
        let begun = Instant::now();
        let title = format!("Saved {time}");
        save(app, &eves, "posts", post, &[("title", &title), ("status", "draft")])
            .await
            .assert_redirect();
        assert!(begun.elapsed() < Duration::from_secs(3), "the save waited for it");
    };
    let goes_down = async |post: i64| -> laravel::Result<bool> {
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if versions(post).await? == 25 {
                return Ok(true);
            }
        }

        Ok(false)
    };
    saves(posts[0], 0).await;
    let mut time = 1;
    saves(posts[1], time).await;
    while !goes_down(posts[1]).await? && time < 20 {
        time += 1;
        saves(posts[1], time).await;
    }
    let (of_held, of_other) = (versions(posts[0]).await?, versions(posts[1]).await?);
    let _ = let_go.send(());
    assert_eq!(holds.await??, [1]);
    assert_eq!((of_held, of_other), (left as u64, 25), "{table}, after {time} saves");
    saves(posts[0], 1).await;
    assert!(goes_down(posts[0]).await?, "{table}");

    Ok(())
}

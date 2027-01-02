//! What the search finds is written in the change that the entry is, whatever made the change, and by nobody else.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::searching::{asked_of_the_table, content, having_word, rows, searching};
use common::server::{until_somebody_waits, with_any_host};
use common::types::{doc, having, nested_docs, under};
use common::*;
use laravel::db::{self, col};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use otwdesign_admin::Admin;
use otwdesign_content::{Change, ContentChanged, ContentType, Entry, Kind, Search, Status};
use serde_json::json;
use tokio::sync::watch;
use tokio::time::timeout;

const NOW: &str = "2026-12-22T10:00:00Z";
const LATER: &str = "2099-01-01T00:00";

/// The key of the entry with this title.
async fn key(title: &str) -> laravel::Result<i64> {
    Ok(titled(title).await?.id)
}

/// The statements that run from now on.
#[derive(Clone, Copy, Debug, Default)]
struct Ran {
    all: usize,
    /// Those that look for what an entry has of earlier versions beyond the setting. A save with new words has one run behind its
    /// answer, and nothing after it.
    looks: usize,
}

fn ran() -> watch::Receiver<Ran> {
    let (says, hears) = watch::channel(Ran::default());
    db::listen(move |query| {
        let sql = query.sql.replace(['`', '"'], "").to_lowercase();
        says.send_modify(|ran| {
            ran.all += 1;
            ran.looks += usize::from(sql.starts_with("select id from content_revisions where entry_id"));
        });
    });

    hears
}

#[laravel::test]
async fn a_site_without_a_search_has_no_table_and_asks_nothing_more() -> laravel::Result<()> {
    // How many statements all of these changes run, and how many of each name the table.
    let doors = async |app: &Application| {
        app.travel_to(moment(NOW));
        account_as("Eve", "editor").await?;
        let eve = enter(app, "Eve").await;
        let mut ran = ran();
        let asked = asked_of_the_table();
        let (mut of_each, mut looks) = (Vec::new(), 0);
        let pairs = [("title", "Hello"), ("status", "publish")];
        add(app, &eve, "posts", &pairs).await.assert_added("posts");
        of_each.push(asked().len());
        let id = key("Hello").await?;
        for (status, has_new_words) in [("publish", true), ("draft", true), ("draft", false), ("publish", true)] {
            save(app, &eve, "posts", id, &[("title", status), ("status", status)])
                .await
                .assert_redirect();
            // Two saves that come before it share a look, and one that comes late is counted by nobody.
            looks += usize::from(has_new_words);
            timeout(Duration::from_secs(30), ran.wait_for(|ran| ran.looks == looks))
                .await
                .expect("the look behind the answer")?;
            of_each.push(asked().len());
        }
        assert_eq!(db::table("content_revisions").count().await?, looks as u64);
        for action in ["trash", "restore", "trash", "delete"] {
            bulk(app, &eve, "posts", action, &[id]).await.assert_redirect();
            of_each.push(asked().len());
        }

        let Ran { all, looks: looked } = *ran.borrow();
        assert_eq!(looked, looks, "no other change has one run");

        Ok::<_, laravel::Error>((all, of_each))
    };
    let app = having([]).create();
    let (without, of_each) = app
        .scope(async || {
            let names = laravel::db::connection(&driver())?.schema().tables().await?;
            assert!(!names.iter().any(|table| table.name.contains("search")), "{names:?}");

            doors(&app).await
        })
        .await?;
    assert_eq!(of_each, [0; 9]);

    let app = searching([]).create();
    let (with, of_each) = app.scope(async || doors(&app).await).await?;
    // The words of an entry that is public are written: on SQLite into a table of their own beside its row. One that was public has
    // its row taken out, which MySQL and MariaDB are asked for first. A draft costs nothing, and what is deleted has no row.
    let (written, out) = match &*driver() {
        "sqlite" => (2, 1),
        "postgres" => (1, 1),
        _ => (1, 2),
    };
    assert_eq!(of_each, [written, written, out, 0, written, out, 0, 0, 0]);
    // And an entry that is public, or was until then, is read once more.
    assert_eq!(with, without + of_each.iter().sum::<usize>() + 4);

    Ok(())
}

#[laravel::test]
async fn the_screens_write_the_words_with_the_entry() -> laravel::Result<()> {
    let app = searching([nested_docs()]).create();
    app.scope(async || {
        app.travel_to(moment(NOW));
        account_as("Eve", "administrator").await?;
        let eve = enter(&app, "Eve").await;
        for screen in ["posts", "pages", "docs"] {
            let pairs = [("title", "Garden"), ("body", "<p>A rose</p>"), ("status", "draft")];
            add(&app, &eve, screen, &pairs).await.assert_added(screen);
            let id = titled("Garden").await?.id;
            assert_eq!(rows().await?, Vec::<i64>::new(), "a draft is nobody's to find");

            let change = async |body: &str, status: &str, at: &str| {
                let pairs = [
                    ("title", "Garden"),
                    ("body", body),
                    ("status", status),
                    ("published_at", at),
                ];
                save(&app, &eve, screen, id, &pairs).await.assert_redirect();
            };
            let at = NOW.trim_end_matches(":00Z");
            change("<p>A rose</p>", "publish", at).await;
            assert_eq!(
                (having_word("rose").await?, having_word("+garden").await?),
                (vec![id], vec![id])
            );
            change("<p>A tulip</p>", "publish", at).await;
            assert_eq!(
                (having_word("rose").await?, having_word("tulip").await?),
                (vec![], vec![id])
            );
            // Planned: its day comes without anybody saving it.
            change("<p>An iris</p>", "publish", LATER).await;
            assert_eq!(having_word("iris").await?, [id]);
            for taken_back in ["draft", "pending"] {
                change("<p>A rose</p>", taken_back, at).await;
                assert_eq!(rows().await?, Vec::<i64>::new(), "{taken_back}");
                change("<p>A rose</p>", "publish", at).await;
                assert_eq!(rows().await?, [id]);
            }

            bulk(&app, &eve, screen, "trash", &[id]).await.assert_redirect();
            assert_eq!(rows().await?, Vec::<i64>::new());
            bulk(&app, &eve, screen, "restore", &[id]).await.assert_redirect();
            assert_eq!(rows().await?, Vec::<i64>::new(), "it came back as a draft");
            change("<p>A rose</p>", "publish", at).await;
            bulk(&app, &eve, screen, "trash", &[id]).await.assert_redirect();
            bulk(&app, &eve, screen, "delete", &[id]).await.assert_redirect();
            assert_eq!(rows().await?, Vec::<i64>::new());
        }

        Ok(())
    })
    .await
}

/// The words of an earlier version that is put back are those of the entry again.
#[laravel::test]
async fn an_earlier_version_brings_its_words_back() -> laravel::Result<()> {
    let app = searching([]).create();
    app.scope(async || {
        account_as("Eve", "editor").await?;
        let eve = enter(&app, "Eve").await;
        let first = [("title", "Garden"), ("body", "<p>A rose</p>"), ("status", "publish")];
        add(&app, &eve, "posts", &first).await.assert_added("posts");
        let id = key("Garden").await?;
        let second = [("title", "Garden"), ("body", "<p>A tulip</p>"), ("status", "publish")];
        save(&app, &eve, "posts", id, &second).await.assert_redirect();
        assert_eq!(having_word("rose").await?, Vec::<i64>::new());

        let version: Vec<i64> = db::table("content_revisions")
            .order_by(col("id").asc())
            .limit(1)
            .pluck("id")
            .await?;
        let version = version[0].to_string();
        let shown = page(&app, &eve, &format!("/admin/posts/{id}/revisions")).await;
        let mark = words(&app, &eve, "posts", id, &version).await.json()["mark"].clone();
        app.post(format!("/admin/posts/{id}/revisions/{version}/restore"))
            .json(json!({ "seen": shown["options"]["seen"], "mark": mark }))
            .with_cookies_from(&eve)
            .await
            .assert_redirect();
        assert_eq!(
            (having_word("rose").await?, having_word("tulip").await?),
            (vec![id], vec![])
        );

        Ok(())
    })
    .await
}

/// What is typed is kept a few times a minute, and each save keeps what was there before it. Neither is what visitors read.
#[laravel::test]
async fn what_is_typed_and_what_was_there_before_is_not_looked_in() -> laravel::Result<()> {
    let app = searching([]).create();
    app.scope(async || {
        account_as("Eve", "editor").await?;
        let eve = enter(&app, "Eve").await;
        let saved = [("title", "Garden"), ("body", "<p>A rose</p>"), ("status", "publish")];
        add(&app, &eve, "posts", &saved).await.assert_added("posts");
        let id = key("Garden").await?;
        let asked = asked_of_the_table();
        for (number, body) in ["<p>A tulip</p>", "<p>A tulip, an iris</p>"].into_iter().enumerate() {
            typed(&app, &eve, "posts", id, ["Garden and pond", body, ""])
                .await
                .assert_ok();
            assert_eq!(asked(), Vec::<String>::new(), "autosave {number}");
        }
        assert_eq!(db::table("content_autosaves").count().await?, 1);
        assert_eq!(
            (
                having_word("rose").await?,
                having_word("tulip").await?,
                having_word("pond").await?
            ),
            (vec![id], vec![], vec![])
        );

        let saved = [("title", "Garden"), ("body", "<p>A daisy</p>"), ("status", "publish")];
        save(&app, &eve, "posts", id, &saved).await.assert_redirect();
        assert_eq!(db::table("content_revisions").count().await?, 1);
        assert_eq!((having_word("rose").await?, rows().await?), (vec![], vec![id]));

        Ok(())
    })
    .await
}

#[laravel::test]
async fn what_a_program_writes_is_written_with_it() -> laravel::Result<()> {
    let app = searching([nested_docs(), ContentType::new("parts", "Parts").searchable(false)]).create();
    app.scope(async || {
        let eve = account_as("Eve", "editor").await?;
        let guides = under(doc(), &eve, "Guides", None).await?;
        let mut install = under(doc(), &eve, "Install", Some(guides.id)).await?;
        under(Kind::own("parts"), &eve, "Footer", None).await?;
        assert_eq!(rows().await?, [guides.id, install.id]);

        update!(install {
            body: "<p>Unpack it</p>",
            slug: "set-up"
        })
        .await?;
        assert_eq!(having_word("unpack").await?, [install.id]);
        update!(install { status: Status::Draft }).await?;
        assert_eq!(rows().await?, [guides.id]);
        update!(install {
            status: Status::Publish
        })
        .await?;
        // Of another type, which is searched as well.
        update!(install { kind: Kind::Page }).await?;
        assert_eq!(having_word("unpack").await?, [install.id]);
        // What it stood under is gone, and it stands where that stood.
        let team = under(doc(), &eve, "Team", Some(guides.id)).await?;
        guides.delete().await?;
        assert_eq!(rows().await?, [install.id, team.id]);

        // A change that is undone.
        let undone: laravel::Result<()> = db::transaction(async |_| {
            update!(install { title: "Undone" }).await?;
            under(doc(), &eve, "Undone too", None).await?;
            assert_eq!(having_word("undone").await?.len(), 2);

            Err(laravel::Error::msg("the import ends here"))
        })
        .await;
        assert!(undone.is_err());
        assert_eq!(having_word("undone").await?, Vec::<i64>::new());
        assert_eq!(having_word("+install").await?, [install.id]);

        // Past the model nothing is heard until the program says it.
        db::table("content_entries")
            .filter(col("id").is_in([install.id, team.id]))
            .update(db::values! { body: "<p>Written past it</p>" })
            .await?;
        assert_eq!(having_word("past").await?, Vec::<i64>::new());
        ContentChanged::entries(doc(), Change::Saved, [install.id, team.id, 987_654])
            .dispatch()
            .await?;
        // Each by what it is now, and not by the type that was named.
        assert_eq!(having_word("past").await?, [install.id, team.id]);

        Ok(())
    })
    .await
}

/// Twenty are more than are read at a time, and the longest text there can be fits into a row.
#[laravel::test]
async fn many_entries_and_long_ones_are_written_whole() -> laravel::Result<()> {
    let app = searching([nested_docs()]).create();
    app.scope(async || {
        let eve = account_as("Eve", "editor").await?;
        let mut ids = Vec::new();
        for number in 0..20 {
            ids.push(under(doc(), &eve, &format!("Part {number}"), None).await?.id);
        }
        db::table("content_entries")
            .filter(col("id").is_in(ids.clone()))
            .update(db::values! { body: "<p>All of them</p>" })
            .await?;
        ContentChanged::entries(doc(), Change::Saved, ids.clone())
            .dispatch()
            .await?;
        assert_eq!(having_word("them").await?, ids);

        // Hundreds of thousands of words that are there once, each of two letters that take four bytes.
        let letters: Vec<char> = ('\u{20000}'..='\u{2A6DF}').collect();
        let words = (1..12).flat_map(|step| (0..letters.len()).map(move |at| at * step));
        let long: String = words
            .map(|at| letters[at % letters.len()])
            .take(499_000)
            .chain(" behind".chars())
            .collect();
        let entry = create!(Entry {
            kind: Kind::Post,
            title: "Long",
            slug: "long",
            body: format!("<p>before {long}</p>"),
            excerpt: "",
            status: Status::Publish,
            author_id: eve.id,
            published_at: moment(NOW),
            month: 0,
        })
        .await?;
        assert_eq!(having_word("before").await?, [entry.id]);
        // There is no end of room, and what stands in front has it.
        assert_eq!(having_word("behind").await?, Vec::<i64>::new());

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_change_that_leaves_every_word_writes_nothing() -> laravel::Result<()> {
    let app = searching([]).create();
    app.scope(async || {
        let people = people().await?;
        let eve = enter(&app, "Eve").await;
        let post = plant(Kind::Post, &people.author, "Garden", Status::Publish, moment(NOW)).await?;
        // What only this test would put there is still there where nothing was written.
        match driver().as_str() {
            "sqlite" => {
                db::query!("insert or replace into content_search_words (rowid, words) values ({post.id}, 'sentinel')")
                    .insert()
                    .await?;
            }
            _ => {
                let sentinel = if driver() == "postgres" {
                    "sentinel"
                } else {
                    "zzsentinel"
                };
                db::table("content_search")
                    .filter(col("entry_id").eq(post.id))
                    .update(db::values! { words: sentinel })
                    .await?;
            }
        }
        let body = ("body", "<h2></h2><p class=\"wide\">Garden.</p>");
        let pairs = [("title", "GARDEN"), body, ("status", "publish"), ("slug", "the-garden")];
        save(&app, &eve, "posts", post.id, &pairs).await.assert_redirect();
        assert_eq!(having_word("sentinel").await?, [post.id]);

        // And a change of who wrote them, or of what they are filed under, doesn't even look at the texts.
        let asked = asked_of_the_table();
        let ada = enter(&app, "Ada").await;
        let to = people.editor.id;
        app.post(format!("/admin/users/delete?ids={}", people.author.id))
            .with_cookies_from(&ada)
            .header("accept", "application/json")
            .json(json!({ "action": "delete", "values": { "to": to.to_string() } }))
            .await
            .assert_ok();
        assert_eq!(stored(post.id).await?.map(|post| post.author_id), Some(to));
        assert_eq!(asked(), Vec::<String>::new());

        let pairs = [("title", "Garden"), ("body", "<p>A rose</p>"), ("status", "publish")];
        save(&app, &eve, "posts", post.id, &pairs).await.assert_redirect();
        assert_eq!(
            (having_word("sentinel").await?, having_word("rose").await?),
            (vec![], vec![post.id])
        );

        Ok(())
    })
    .await
}

/// A file that was moved has its address written anew in every text, and what a text says there can be a word.
#[laravel::test]
async fn a_text_that_is_rewritten_is_read_again() -> laravel::Result<()> {
    let app = searching([]).create();
    app.scope(async || {
        let eve = account_as("Eve", "editor").await?;
        let mut post = plant(Kind::Post, &eve, "Links", Status::Publish, moment(NOW)).await?;
        update!(post {
            body: "<p>At http://old.example.com/a</p>"
        })
        .await?;
        assert_eq!(having_word("old").await?, [post.id]);

        let mut texts = laravel::resolve::<Admin>()
            .await?
            .texts_holding("http://old.example.com/");
        while let Some(found) = texts.next().await? {
            for text in found {
                text.rewrite(&text.text().replace("old", "new")).await?;
            }
        }
        assert_eq!(
            (having_word("old").await?, having_word("new").await?),
            (vec![], vec![post.id])
        );

        Ok(())
    })
    .await
}

/// A search that leaves pages out keeps nothing of them, and neither does a table that lost its rows get in anybody's way.
#[laravel::test]
async fn what_is_left_out_is_not_kept() -> laravel::Result<()> {
    with_any_host(
        "content_search_left_out",
        content(Search::new().without(Kind::Page), []),
        |app| app,
        async |_| {
            let eve = account_as("Eve", "editor").await?;
            under(Kind::Page, &eve, "About", None).await?;
            let mut post = under(Kind::Post, &eve, "Hello", None).await?;
            assert_eq!(rows().await?, [post.id]);

            db::table("content_search").delete().await?;
            assert_eq!(having_word("hello").await?, Vec::<i64>::new());
            update!(post { title: "Hello again" }).await?;
            assert_eq!(having_word("again").await?, [post.id]);
            db::table("content_entries")
                .filter(col("id").eq(post.id))
                .delete()
                .await?;
            assert_eq!(rows().await?, Vec::<i64>::new(), "an entry takes its row with it");
            assert_eq!(having_word("again").await?, Vec::<i64>::new());

            Ok(())
        },
    )
    .await
}

/// A program tells of what it wrote past the model while somebody saves the same entry: what it writes is what the entry says in
/// the end, and not what it said when the program looked.
#[laravel::test]
async fn whoever_reads_an_entry_waits_for_whoever_writes_it() -> laravel::Result<()> {
    with_any_host(
        "content_search_waits",
        content(Search::new(), []),
        |app| app,
        async |_| {
            let eve = account_as("Eve", "editor").await?;
            let mut post = under(Kind::Post, &eve, "First", None).await?;
            let tells = async || {
                ContentChanged::entries(Kind::Post, Change::Saved, [post.id])
                    .dispatch()
                    .await
            };
            db::table("content_search").delete().await?;

            // What it read and what it writes of it are one change, also where the program has none of its own.
            let apart = Arc::new(AtomicBool::new(false));
            let seen = Arc::clone(&apart);
            db::listen(move |query| {
                if query.sql.contains("content_search") && !db::in_transaction().unwrap_or_default() {
                    seen.store(true, Ordering::Relaxed);
                }
            });
            tells().await?;
            assert!(!apart.load(Ordering::Relaxed));
            assert_eq!(having_word("+first").await?, [post.id]);
            db::table("content_search").delete().await?;

            let mut save = db::begin().await?;
            let mut mine = post.clone();
            save.scope(async |_| update!(mine { title: "Second" }).await).await?;
            let (told, kept) = tokio::join!(tells(), async {
                until_somebody_waits().await?;

                save.commit().await
            });
            told?;
            kept?;
            assert_eq!(
                (having_word("+first").await?, having_word("+second").await?),
                (vec![], vec![post.id])
            );

            // The other way round: the save waits until the program is through with what it read.
            let mut reads = db::begin().await?;
            reads.scope(async |_| tells().await).await?;
            let (saved, kept) = tokio::join!(async { update!(post { title: "Third" }).await }, async {
                until_somebody_waits().await?;

                reads.commit().await
            });
            saved?;
            kept?;
            assert_eq!(
                (having_word("+second").await?, having_word("+third").await?),
                (vec![], vec![post.id])
            );

            Ok(())
        },
    )
    .await
}

/// Two programs that bring entries at the same time, drafts among them, tell of them one after the other and wait for nobody.
#[laravel::test]
async fn two_imports_at_once_are_both_kept() -> laravel::Result<()> {
    if driver() == "sqlite" {
        // It has one writer at a time.
        return Ok(());
    }
    with_any_host(
        "content_search_two_imports",
        content(Search::new(), []),
        |app| app,
        async |_| {
            let eve = account_as("Eve", "editor").await?;
            // None of them has had a row, as it is where something new is brought.
            let mut ids = Vec::new();
            for number in 0..4 {
                let title = format!("Part {number}");
                ids.push(plant(Kind::Post, &eve, &title, Status::Draft, moment(NOW)).await?.id);
            }
            db::table("content_entries")
                .filter(col("id").is_in(ids[2..].to_vec()))
                .update(db::values! { status: "publish" })
                .await?;

            let both_are_here = tokio::sync::Barrier::new(2);
            let import = async |draft: i64, published: i64| {
                db::transaction(async |_| {
                    for id in [draft, published] {
                        both_are_here.wait().await;
                        ContentChanged::entries(Kind::Post, Change::Saved, [id])
                            .dispatch()
                            .await?;
                    }

                    Ok(())
                })
                .await
            };
            let (one, other) = tokio::join!(import(ids[0], ids[2]), import(ids[1], ids[3]));
            one?;
            other?;
            assert_eq!(rows().await?, ids[2..]);

            Ok(())
        },
    )
    .await
}

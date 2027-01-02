//! Whatever changes content is told of by one event, inside the change and once more after it: what the screens of the admin
//! do, a program that writes through the model, and something else in the application that makes a tag.

mod common;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::types::{doc, having, nested_docs, under};
use common::*;
use laravel::db::{self, col};
use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;
use laravel::model::{Created, create, row, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_admin::Admin;
use otwdesign_content::{About, Change, ContentChanged, Entry, Kind, Status, TermKind, find_published};
use serde_json::{Value, json};
use spatie_tags::{Tag, Taggable, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";
const LATER: &str = "2099-01-01T00:00:00Z";

/// What was heard, in order: inside each change, and after those that were kept.
#[derive(Clone, Default)]
struct Heard {
    inside: Arc<Mutex<Vec<ContentChanged>>>,
    after: Arc<Mutex<Vec<ContentChanged>>>,
}

fn all_of(heard: &Mutex<Vec<ContentChanged>>) -> Vec<String> {
    let heard = std::mem::take(&mut *heard.lock().unwrap_or_else(PoisonError::into_inner));

    heard.iter().map(in_words).collect()
}

/// "saved posts 3,4, public".
fn in_words(event: &ContentChanged) -> String {
    let what = match event.about {
        About::Entries(kind) => kind.name(),
        About::Terms(TermKind::Category) => "category",
        About::Terms(_) => "tag",
        _ => "something else",
    };
    let change = format!("{:?}", event.change).to_lowercase();
    let public = if event.public { ", public" } else { "" };

    format!("{change} {what} {}{public}", listed(&event.ids))
}

fn listed(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

impl Heard {
    fn listening(&self, app: ApplicationBuilder) -> Application {
        let heard = self.clone();

        app.with_events(move |events, _| {
            let (inside, after) = (heard.inside, heard.after);
            events.listen_at_dispatch(move |event: Event<ContentChanged>| {
                keep(&inside, &event);
                async {}
            });
            events.listen(move |event: Event<ContentChanged>| {
                keep(&after, &event);
                async {}
            });
        })
        .create()
    }

    /// What was heard since this was last asked: the same inside the changes and after them.
    #[track_caller]
    fn all(&self) -> Vec<String> {
        let (inside, after) = (all_of(&self.inside), all_of(&self.after));
        assert_eq!(inside, after);

        after
    }

    /// What was heard inside changes that weren't kept.
    #[track_caller]
    fn undone(&self) -> Vec<String> {
        assert_eq!(all_of(&self.after), Vec::<String>::new());

        all_of(&self.inside)
    }
}

fn keep(heard: &Mutex<Vec<ContentChanged>>, event: &ContentChanged) {
    heard.lock().unwrap_or_else(PoisonError::into_inner).push(event.clone());
}

/// The key that the answer to an add leads to.
fn added(answered: &TestResponse, screen: &str) -> i64 {
    answered.assert_added(screen);
    let to = answered.header("location").unwrap_or_default().to_owned();

    to.split('/')
        .rev()
        .nth(1)
        .and_then(|id| id.parse().ok())
        .expect("a key")
}

#[laravel::test]
async fn every_change_of_an_entry_on_the_screens_is_told_of_once() -> laravel::Result<()> {
    let heard = Heard::default();
    let app = heard.listening(having([nested_docs()]));
    app.scope(async || {
        app.travel_to(moment(NOW));
        account_as("Eve", "administrator").await?;
        let eve = enter(&app, "Eve").await;
        for (screen, kind) in [("posts", "post"), ("pages", "page"), ("docs", "docs")] {
            heard.all();
            let id = added(
                &add(&app, &eve, screen, &[("title", "First"), ("status", "draft")]).await,
                screen,
            );
            let mut expected = vec![format!("added {kind} {id}")];
            if screen == "posts" {
                // The category every post is in was made on the way.
                expected.insert(
                    0,
                    format!(
                        "added category {}, public",
                        term("content_category", "Uncategorized").await?
                    ),
                );
            }
            assert_eq!(heard.all(), expected);

            for (status, at, public) in [
                ("draft", NOW, ""),
                ("pending", NOW, ""),
                ("publish", NOW, ", public"),
                ("publish", NOW, ", public"),
                ("publish", LATER, ", public"),
                // Taken back: visitors saw it until now.
                ("draft", NOW, ", public"),
                ("draft", NOW, ""),
            ] {
                let at = at.trim_end_matches(":00Z");
                let pairs = [("title", "First"), ("status", status), ("published_at", at)];
                save(&app, &eve, screen, id, &pairs).await.assert_redirect();
                assert_eq!(heard.all(), [format!("saved {kind} {id}{public}")], "{status} {at}");
            }
            // Refused, and kept while somebody types: no change.
            save(&app, &eve, screen, id, &[("title", " "), ("status", "publish")]).await;
            typed(&app, &eve, screen, id, ["First", "<p>more</p>", ""])
                .await
                .assert_ok();
            assert_eq!(heard.all(), Vec::<String>::new());

            let second = added(
                &add(&app, &eve, screen, &[("title", "Second"), ("status", "publish")]).await,
                screen,
            );
            assert_eq!(heard.all(), [format!("added {kind} {second}, public")]);
            let both = format!("{id},{second}");
            for (action, ids, expected) in [
                // One of the two was public.
                (
                    "trash",
                    vec![second, id],
                    Some(format!("trashed {kind} {both}, public")),
                ),
                ("trash", vec![id], None),
                (
                    "restore",
                    vec![id, second, 987_654],
                    Some(format!("restored {kind} {both}")),
                ),
                ("trash", vec![id, second], Some(format!("trashed {kind} {both}"))),
                ("delete", vec![second, id], Some(format!("deleted {kind} {both}"))),
                ("delete", vec![second, id], None),
            ] {
                bulk(&app, &eve, screen, action, &ids).await.assert_redirect();
                assert_eq!(heard.all(), Vec::from_iter(expected), "{action}");
            }
        }

        Ok(())
    })
    .await
}

/// A thousand entries are one change, and what stood under a deleted one is somewhere else.
#[laravel::test]
async fn many_at_once_are_one_change() -> laravel::Result<()> {
    let heard = Heard::default();
    let app = heard.listening(having([]));
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(&app, "Eve").await;
        let mut ids = Vec::new();
        for number in 0..100 {
            let status = if number == 70 { Status::Publish } else { Status::Draft };
            ids.push(
                plant(Kind::Post, &eve, &format!("Post {number}"), status, moment(NOW))
                    .await?
                    .id,
            );
        }
        let about = plant(Kind::Page, &eve, "About", Status::Draft, moment(NOW)).await?;
        under(Kind::Page, &eve, "Team", Some(about.id)).await?;
        heard.all();

        bulk(&app, &eves, "posts", "trash", &ids).await.assert_redirect();
        assert_eq!(heard.all(), [format!("trashed post {}, public", listed(&ids))]);
        bulk(&app, &eves, "pages", "trash", &[about.id]).await.assert_redirect();
        bulk(&app, &eves, "pages", "delete", &[about.id])
            .await
            .assert_redirect();
        assert_eq!(
            heard.all(),
            [
                format!("trashed page {}", about.id),
                // Nobody saw it, and the public page under it goes to where it stood.
                format!("deleted page {}, public", about.id)
            ]
        );

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_change_of_categories_and_tags_is_told_of() -> laravel::Result<()> {
    let heard = Heard::default();
    let app = heard.listening(having([]));
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        let eves = enter(&app, "Eve").await;
        let news = add_category(&app, &eves, "News", None).await?;
        let default = term("content_category", "Uncategorized").await?;
        // The first change of the tree makes the default one too.
        assert_eq!(
            heard.all(),
            [format!("added category {}, public", listed(&[default, news]))]
        );
        let local = add_category(&app, &eves, "Local", Some(news)).await?;
        assert_eq!(heard.all(), [format!("added category {local}, public")]);
        save(&app, &eves, "categories", local, &[("name", "Nearby")])
            .await
            .assert_redirect();
        assert_eq!(heard.all(), [format!("saved category {local}, public")]);

        // A tag that is typed on a post is made with it, and is there for everybody, whatever the post is.
        let pairs = [("title", "Hello"), ("status", "draft"), ("tags", "Rust, Go")];
        let post = added(&add(&app, &eves, "posts", &pairs).await, "posts");
        let mut tags = [term("content_tag", "Rust").await?, term("content_tag", "Go").await?];
        tags.sort_unstable();
        assert_eq!(
            heard.all(),
            [
                format!("added tag {}, public", listed(&tags)),
                format!("added post {post}")
            ]
        );
        bulk(&app, &eves, "tags", "delete", &[tags[1], tags[0], 987_654])
            .await
            .assert_redirect();
        assert_eq!(heard.all(), [format!("deleted tag {}, public", listed(&tags))]);
        // Refused: there is one of that name.
        add(&app, &eves, "categories", &[("name", "News")]).await;
        assert_eq!(heard.undone(), Vec::<String>::new());

        // A category of more posts than the deletion files itself: those are told of as they are put under the default one.
        let mut posts = BTreeSet::new();
        for number in 0..70 {
            let post = plant(
                Kind::Post,
                &eve,
                &format!("Post {number}"),
                Status::Publish,
                moment(NOW),
            )
            .await?;
            Taggable::<Tag>::for_model("content_entry", post.id)
                .attach(&[news])
                .await?;
            posts.insert(post.id);
        }
        heard.all();
        bulk(&app, &eves, "categories", "delete", &[news])
            .await
            .assert_redirect();
        let mut filed = BTreeSet::new();
        for _ in 0..200 {
            filed.extend(posts_of(&heard.after));
            if filed == posts {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(filed, posts);

        Ok(())
    })
    .await
}

/// The posts that were said to be saved, as visitors see it.
fn posts_of(heard: &Mutex<Vec<ContentChanged>>) -> BTreeSet<i64> {
    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);

    heard
        .iter()
        .filter(|event| event.about == About::Entries(Kind::Post) && event.change == Change::Saved && event.public)
        .flat_map(|event| event.ids.clone())
        .collect()
}

#[laravel::test]
async fn what_a_program_writes_through_the_model_is_told_of_and_what_it_writes_past_it_it_tells() -> laravel::Result<()>
{
    let heard = Heard::default();
    let app = heard.listening(having([nested_docs()]));
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        let mut entry = plant(doc(), &eve, "Install", Status::Draft, moment(NOW)).await?;
        let id = entry.id;
        assert_eq!(heard.all(), [format!("added docs {id}")]);
        for (status, expected) in [
            (Status::Pending, "saved docs"),
            (Status::Publish, "saved docs*"),
            (Status::Trash, "trashed docs*"),
            (Status::Publish, "restored docs*"),
            (Status::Draft, "saved docs*"),
            (Status::Trash, "trashed docs"),
            (Status::Draft, "restored docs"),
        ] {
            update!(entry { status: status }).await?;
            let expected = match expected.strip_suffix('*') {
                Some(public) => format!("{public} {id}, public"),
                None => format!("{expected} {id}"),
            };
            assert_eq!(heard.all(), [expected], "{status:?}");
        }
        // Nothing of it changes: nothing is written.
        update!(entry { title: "Install" }).await?;
        assert_eq!(heard.all(), Vec::<String>::new());
        // Of another type now: gone for whoever keeps the one, and new for the other.
        update!(entry {
            kind: Kind::Page,
            status: Status::Publish
        })
        .await?;
        assert_eq!(
            heard.all(),
            [format!("deleted docs {id}, public"), format!("added page {id}, public")]
        );
        entry.delete().await?;
        assert_eq!(heard.all(), [format!("deleted page {id}, public")]);

        // An import: each in a transaction that is undone, and then all in one that is kept.
        let undone: laravel::Result<()> = db::transaction(async |_| {
            under(doc(), &eve, "Guides", None).await?;
            Err(laravel::Error::msg("the import ends here"))
        })
        .await;
        assert!(undone.is_err());
        assert_eq!(heard.undone().len(), 1);

        let rows = (0..3).map(|number| {
            row!(Entry {
                kind: doc(),
                title: format!("Imported {number}"),
                slug: format!("imported-{number}"),
                public_slug: format!("imported-{number}"),
                body: "",
                excerpt: "",
                status: Status::Publish,
                author_id: eve.id,
                published_at: moment(NOW),
                month: 202_612,
            })
        });
        Entry::insert(rows.collect::<Vec<_>>()).await?;
        assert_eq!(heard.all(), Vec::<String>::new(), "nothing is heard of a query");
        let mut ids: Vec<i64> = Entry::query()
            .filter(Entry::title.like("Imported %"))
            .pluck(Entry::id)
            .await?;
        ids.reverse();
        ContentChanged::entries(doc(), Change::Added, ids.clone())
            .dispatch()
            .await?;
        ids.sort_unstable();
        assert_eq!(heard.all(), [format!("added docs {}, public", listed(&ids))]);

        Ok(())
    })
    .await
}

/// The application makes a tag through Spatie's package, and renames and deletes it: this package gives it its address once that
/// is kept, which is one more change.
#[laravel::test]
async fn a_tag_that_the_application_makes_is_told_of() -> laravel::Result<()> {
    let heard = Heard::default();
    let app = heard.listening(having([]));
    app.scope(async || {
        let spatie = Tags::new("en")?;
        let mut tag = spatie.create(json!({ "en": "Alpha" }), Some("content_tag")).await?;
        let id = tag.id;
        assert_eq!(
            heard.all(),
            [format!("added tag {id}, public"), format!("saved tag {id}, public")]
        );
        spatie.rename(&mut tag, "Beta").await?;
        assert_eq!(
            heard.all(),
            [format!("saved tag {id}, public"), format!("saved tag {id}, public")]
        );
        update!(tag {
            r#type: Some("content_category".to_owned())
        })
        .await?;
        assert_eq!(
            heard.all(),
            [
                format!("deleted tag {id}, public"),
                format!("added category {id}, public"),
                format!("saved category {id}, public")
            ]
        );
        update!(tag {
            r#type: Some("products".to_owned())
        })
        .await?;
        assert_eq!(heard.all(), [format!("deleted category {id}, public")]);
        tag.delete().await?;
        spatie.create(json!({ "en": "Shoes" }), Some("products")).await?;
        assert_eq!(heard.all(), Vec::<String>::new(), "those are none of this package's");

        Ok(())
    })
    .await
}

/// Somebody is deleted and what they wrote is given to another, and a text is changed by something that knows nothing of this
/// package.
#[laravel::test]
async fn what_changes_behind_the_screens_is_told_of() -> laravel::Result<()> {
    let heard = Heard::default();
    let app = heard.listening(having([nested_docs()]));
    app.scope(async || {
        app.travel_to(moment(NOW));
        let people = people().await?;
        let ada = enter(&app, "Ada").await;
        let art = &people.author;
        let draft = plant(Kind::Post, art, "Draft", Status::Draft, moment(NOW)).await?;
        let post = plant(Kind::Post, art, "Post", Status::Publish, moment(NOW)).await?;
        let hidden = plant(Kind::Page, art, "Page", Status::Trash, moment(NOW)).await?;
        let install = plant(doc(), art, "Install", Status::Draft, moment(NOW)).await?;
        let lost = plant(Kind::Post, art, "Lost", Status::Publish, moment(NOW)).await?;
        common::types::set(lost.id, db::values! { "type": "recipes" }).await?;
        let category = add_category(&app, &ada, "News", None).await?;
        db::table("content_terms")
            .filter(col("tag_id").eq(category))
            .update(db::values! { description: "All the OLD news" })
            .await?;
        heard.all();

        let sent = app
            .post(format!("/admin/users/delete?ids={}", art.id))
            .with_cookies_from(&ada)
            .header("accept", "application/json")
            .json(json!({ "action": "delete", "values": { "to": people.editor.id.to_string() } }))
            .await;
        sent.assert_ok();
        assert_eq!(
            heard.all(),
            [
                format!("saved post {},{}, public", draft.id, post.id),
                format!("saved page {}", hidden.id),
                format!("saved docs {}", install.id),
            ]
        );

        save(
            &app,
            &ada,
            "posts",
            post.id,
            &[("title", "An OLD post"), ("status", "publish")],
        )
        .await
        .assert_redirect();
        save(
            &app,
            &ada,
            "posts",
            post.id,
            &[("title", "An OLD one"), ("status", "publish")],
        )
        .await
        .assert_redirect();
        heard.all();
        let mut texts = laravel::resolve::<Admin>().await?.texts_holding("OLD");
        let mut changed = Vec::new();
        while let Some(found) = texts.next().await? {
            for text in found {
                assert!(text.rewrite(&text.text().replace("OLD", "new")).await?);
                changed.push(text.title().to_owned());
            }
        }
        assert_eq!(
            changed.len(),
            3,
            "the title, an earlier one and the description: {changed:?}"
        );
        assert_eq!(
            heard.all(),
            [
                format!("saved post {}, public", post.id),
                format!("saved category {category}, public")
            ]
        );

        Ok(())
    })
    .await
}

/// Of each post that was added: its title, its tags, how many terms it has in all, and whether its address finds it. Read by a
/// listener inside the change.
async fn read_inside(event: Event<ContentChanged>, read: Arc<Mutex<Vec<Value>>>) -> laravel::Result<()> {
    if event.about != About::Entries(Kind::Post) || event.change == Change::Deleted {
        return Ok(());
    }
    for id in &event.ids {
        let mut post = stored(*id).await?.expect("the post is there");
        let (names, carries) = (names_on(*id).await?, carried(*id).await?.len());
        let found = find_published(Kind::Post, &post.slug).await?.is_some();
        // What it writes is part of the change.
        update!(post {
            excerpt: format!("{} is filed", post.title)
        })
        .await?;
        read.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(json!([post.title, names, carries, found]));
        if post.title == "Refused" {
            return Err(laravel::Error::msg("the index is full"));
        }
    }

    Ok(())
}

/// An application with a listener inside the change that does as [`read_inside`] says.
fn reading(heard: &Heard, read: &Arc<Mutex<Vec<Value>>>) -> Application {
    let inside = Arc::clone(read);
    let writes = Arc::<tokio::sync::Mutex<()>>::default();

    heard.listening(having([]).with_events(move |events, _| {
        events.listen_at_dispatch(move |event: Event<ContentChanged>| {
            // Its own write is heard of too, and it writes once.
            let (read, writes) = (Arc::clone(&inside), Arc::clone(&writes));
            async move {
                match writes.try_lock() {
                    Ok(_writes) => read_inside(event, read).await,
                    Err(_) => Ok(()),
                }
            }
        });
    }))
}

/// A listener inside finds the entry as it will be, its terms included. What it writes is kept with it, and where it fails
/// nothing is kept and nobody hears of it afterwards.
#[laravel::test]
async fn a_listener_inside_the_change_is_part_of_it() -> laravel::Result<()> {
    let (heard, read) = (Heard::default(), Arc::<Mutex<Vec<Value>>>::default());
    let app = reading(&heard, &read);
    app.scope(async || {
        app.travel_to(moment(NOW));
        account_as("Eve", "editor").await?;
        let eves = enter(&app, "Eve").await;
        let pairs = |title: &'static str| [("title", title), ("status", "publish"), ("tags", "Rust")];
        add(&app, &eves, "posts", &pairs("Hello")).await.assert_added("posts");
        let read = || std::mem::take(&mut *read.lock().unwrap_or_else(PoisonError::into_inner));
        assert_eq!(read(), [json!(["Hello", ["Rust"], 2, true])]);
        assert_eq!(titled("Hello").await?.excerpt, "Hello is filed");
        heard.all();

        let refused = add(&app, &eves, "posts", &pairs("Refused")).await;
        assert_eq!(refused.status(), 500, "{}", refused.text());
        assert_eq!(read(), [json!(["Refused", ["Rust"], 2, true])]);
        assert!(!Entry::query().filter(Entry::title.eq("Refused")).exists().await?);
        assert_eq!(
            heard.undone().len(),
            1,
            "the listener behind the one that failed wasn't asked"
        );

        Ok(())
    })
    .await
}

/// A program's change is undone where a listener inside it fails, within a transaction of the program's own. Outside of one the entry
/// is written by then and stays so. The program is told in both.
#[laravel::test]
async fn a_program_has_its_change_undone_within_a_transaction_alone() -> laravel::Result<()> {
    let (heard, read) = (Heard::default(), Arc::<Mutex<Vec<Value>>>::default());
    let app = reading(&heard, &read);
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        let id = plant(Kind::Post, &eve, "Hello", Status::Publish, moment(NOW)).await?.id;
        let is_called = async || Ok::<_, laravel::Error>(stored(id).await?.expect("it is there").title);
        let refused = async || {
            let mut post = stored(id).await?.expect("it is there");
            update!(post { title: "Refused" }).await
        };

        let within = db::transaction(async |_| refused().await).await;
        assert!(within.unwrap_err().to_string().contains("the index is full"));
        assert_eq!(is_called().await?, "Hello");

        assert!(refused().await.unwrap_err().to_string().contains("the index is full"));
        assert_eq!(is_called().await?, "Refused");

        Ok(())
    })
    .await
}

/// A listener of the model's own event that adds another entry meanwhile: both are told of, and neither twice.
#[laravel::test]
async fn what_a_listener_adds_meanwhile_is_told_of_too() -> laravel::Result<()> {
    let heard = Heard::default();
    let app = heard.listening(having([]).with_events(|events, _| {
        events.listen_at_dispatch(async |event: Event<Created<Entry>>| {
            let entry = &event.model;
            if entry.kind == Kind::Page {
                return Ok(());
            }
            let title = format!("About {}", entry.title);
            create!(Entry {
                kind: Kind::Page,
                title: title,
                slug: "",
                body: "",
                excerpt: "",
                status: Status::Draft,
                author_id: entry.author_id,
                published_at: entry.published_at,
                month: entry.month,
            })
            .await
            .map(drop)
        });
    }));
    app.scope(async || {
        app.travel_to(moment(NOW));
        account_as("Eve", "editor").await?;
        let eves = enter(&app, "Eve").await;
        add_category(&app, &eves, "News", None).await?;
        heard.all();
        let post = added(
            &add(&app, &eves, "posts", &[("title", "Rust"), ("status", "publish")]).await,
            "posts",
        );
        let page = titled("About Rust").await?.id;
        assert_eq!(
            heard.all(),
            [format!("added page {page}"), format!("added post {post}, public")]
        );

        Ok(())
    })
    .await
}

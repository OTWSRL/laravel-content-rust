//! What a change leaves in the log, and that a client who hangs up can't have the change
//! without its line.

mod common;

use std::cell::Cell;
use std::fmt::{Debug, Write as _};
use std::future::{IntoFuture, poll_fn};
use std::pin::pin;
use std::sync::{Mutex, Once};
use std::task::Poll;

use common::*;
use laravel::testing::TestRequest;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use spatie_tags::{Tag, Taggable};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Every line this package logged, as `field=value` pairs.
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Keeps the package's log lines, for the whole test binary: a change is recorded by a task of
/// its own, on whichever thread runs it.
struct Kept;

struct Line<'a>(&'a mut String);

impl Visit for Line<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

impl Subscriber for Kept {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event() && metadata.target().starts_with("otwdesign_content")
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Line(&mut line));
        LINES.lock().unwrap().push(line);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

fn keep_the_log() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| tracing::subscriber::set_global_default(Kept).expect("no other log is installed"));
}

/// The lines logged since the last call.
fn logged() -> Vec<String> {
    std::mem::take(&mut *LINES.lock().unwrap())
}

/// Sends a request and leaves after it has been waited on `waits` times, as a client that hangs
/// up does: the framework stops the handler where it stands. `None` when it was cut.
async fn cut_after<F: Future>(waits: usize, request: F) -> Option<F::Output> {
    let mut request = pin!(request);
    let mut left = waits;

    poll_fn(|context| {
        if let Poll::Ready(answer) = request.as_mut().poll(context) {
            return Poll::Ready(Some(answer));
        }
        if left == 0 {
            return Poll::Ready(None);
        }
        left -= 1;

        Poll::Pending
    })
    .await
}

/// Sends the request `send` makes, cut after no wait, after one, and so on until one is let
/// through. Wherever it was cut, the change was made and logged, or not made at all: `changed`
/// says whether it was made.
async fn cut_at_every_wait(
    what: &str,
    send: impl AsyncFn(usize) -> laravel::Result<TestRequest>,
    changed: impl AsyncFn(usize) -> laravel::Result<bool>,
) -> laravel::Result<()> {
    let (mut made, mut cut) = (0, 0);
    for waits in 0..400 {
        let answered = cut_after(waits, send(waits).await?.into_future()).await.is_some();
        // The change, if it is on its way, is given the time to end.
        let mut lines = 0;
        for _ in 0..60 {
            laravel::task::sleep(5.milliseconds()).await;
            lines += logged().len();
            if lines > 0 {
                break;
            }
        }
        let changed = changed(waits).await?;
        assert_eq!(
            usize::from(changed),
            lines,
            "{what} cut after {waits} waits: changed {changed}, logged {lines} times"
        );
        made += usize::from(changed);
        cut += usize::from(!answered);
        if answered {
            assert!(changed, "{what} that was answered was made");
            break;
        }
    }
    assert!(cut > 0, "{what} was cut at some wait");
    assert!(made > 0, "{what} was made at some wait");

    Ok(())
}

/// One test for the whole file: the log is the process's, and lines are told apart by when they
/// were written.
#[laravel::test(app = create)]
async fn every_change_leaves_its_line_and_a_client_that_leaves_cannot_take_it_away(
    app: Application,
) -> laravel::Result<()> {
    keep_the_log();
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    logged();

    // Each kind of change says who made it, to which entry, and what it is now: ids, and
    // nothing that was typed.
    add(
        &app,
        &eves,
        "posts",
        &[
            ("title", "Secret \"title\" of a draft"),
            ("body", "<p>Body text</p>"),
            ("status", "draft"),
        ],
    )
    .await
    .assert_redirect_to("/admin/posts");
    let entry = Entry::query().first().await?.expect("added");
    let mut said = logged();
    // The site's first post makes the category it is under, and that is said too, by itself.
    assert_eq!(said.len(), 2, "{said:?}");
    let made = said.remove(0);
    let default = term("content_category", "Uncategorized").await?;
    for part in [
        "a category or a tag was added".to_owned(),
        format!("actor={} ", eve.id),
        format!("term={default} "),
        "kind=\"content_category\"".to_owned(),
        "slug=uncategorized".to_owned(),
    ] {
        assert!(made.contains(&part), "{part} in {made}");
    }
    for part in [
        format!("put=\"{default}\""),
        "an entry was added".to_owned(),
        format!("actor={} ", eve.id),
        format!("entry={} ", entry.id),
        "kind=\"post\"".to_owned(),
        "status=\"draft\"".to_owned(),
    ] {
        assert!(said[0].contains(&part), "{part} in {}", said[0]);
    }
    assert!(
        !said[0].contains("Secret") && !said[0].contains("Body text"),
        "{}",
        said[0]
    );

    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[("title", "Renamed"), ("status", "publish")],
    )
    .await
    .assert_redirect();
    let said = logged();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("an entry was changed") && said[0].contains("status=\"publish\""),
        "{}",
        said[0]
    );
    assert!(said[0].contains(&format!("entry={} ", entry.id)), "{}", said[0]);

    let other = plant(
        Kind::Post,
        &eve,
        "Another",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    for (action, word) in [
        ("trash", "Trash"),
        ("restore", "Restore"),
        ("trash", "Trash"),
        ("delete", "Delete"),
    ] {
        bulk(&app, &eves, "posts", action, &[entry.id, other.id])
            .await
            .assert_redirect();
        let said = logged();
        assert_eq!(said.len(), 2, "{action}: {said:?}");
        for id in [entry.id, other.id] {
            let line = said
                .iter()
                .find(|line| line.contains(&format!("entry={id} ")))
                .unwrap_or_else(|| panic!("{action}: no line for entry {id} in {said:?}"));
            assert!(line.contains(&format!("action={word}")), "{line}");
            assert!(line.contains(&format!("actor={} ", eve.id)), "{line}");
        }
    }

    // Deleted pages give their child pages to their own parent, and a line says so: which deleted
    // pages they were under, where they went and how many they were. They are counted and not
    // named by their keys, because a page may have any number of them.
    let at = moment("2026-12-01T00:00:00Z");
    let mut pages = Vec::new();
    for title in ["Parent", "First child", "Second child", "No children"] {
        pages.push(plant(Kind::Page, &eve, title, Status::Draft, at).await?);
    }
    let parent = pages[0].id;
    for child in &mut pages[1..3] {
        laravel::model::update!(child { parent_id: parent }).await?;
    }
    bulk(&app, &eves, "pages", "trash", &[pages[0].id, pages[3].id]).await;
    let said = logged();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said.iter().all(|line| !line.contains("child")), "{said:?}");
    bulk(&app, &eves, "pages", "delete", &[pages[0].id, pages[3].id])
        .await
        .assert_redirect();
    let said = logged();
    assert_eq!(said.len(), 3, "{said:?}");
    for page in [&pages[0], &pages[3]] {
        let line = said
            .iter()
            .find(|line| line.contains(&format!("entry={} ", page.id)))
            .unwrap_or_else(|| panic!("no line for {} in {said:?}", page.title));
        assert!(line.contains("action=Delete"), "{line}");
        assert!(line.contains("kind=\"page\""), "{line}");
    }
    let moved: Vec<&String> = said
        .iter()
        .filter(|line| line.contains("child pages of deleted pages were given those pages' parent"))
        .collect();
    assert_eq!(moved.len(), 1, "{said:?}");
    for part in [
        format!("actor={} ", eve.id),
        "kind=\"page\" ".to_owned(),
        // The page that had children, and not the one that had none.
        format!("from={} ", pages[0].id),
        "parent=none ".to_owned(),
        "children=2 ".to_owned(),
    ] {
        assert!(format!("{} ", moved[0]).contains(&part), "{part} in {}", moved[0]);
    }
    // And the line says what was done: both children are top pages now.
    for child in &pages[1..3] {
        assert_eq!(stored(child.id).await?.unwrap().parent_id, None);
    }

    // A child that is deleted with its parent is not handed on, and not counted as one that
    // was: the line counts the pages that were given a new parent.
    let mut family = Vec::new();
    for title in ["Deleted parent", "Deleted with it", "Handed on"] {
        family.push(plant(Kind::Page, &eve, title, Status::Draft, at).await?);
    }
    let above = family[0].id;
    for child in &mut family[1..3] {
        laravel::model::update!(child { parent_id: above }).await?;
    }
    bulk(&app, &eves, "pages", "trash", &[family[0].id, family[1].id]).await;
    logged();
    bulk(&app, &eves, "pages", "delete", &[family[0].id, family[1].id])
        .await
        .assert_redirect();
    let said = logged();
    let moved: Vec<&String> = said
        .iter()
        .filter(|line| line.contains("child pages of deleted pages were given those pages' parent"))
        .collect();
    assert_eq!(moved.len(), 1, "{said:?}");
    assert!(format!("{} ", moved[0]).contains("children=1 "), "{}", moved[0]);
    assert_eq!(stored(family[2].id).await?.unwrap().parent_id, None);
    assert!(stored(family[1].id).await?.is_none());

    // What a post is filed under is said on the post's own line, by its keys; and what was made
    // for it on a line of its own.
    let tagged = plant(Kind::Post, &eve, "Tagged", Status::Draft, at).await?;
    let sent = [("title", "Tagged"), ("status", "draft"), ("tags", "Secret tag, <b>")];
    save(&app, &eves, "posts", tagged.id, &sent).await;
    let said = logged();
    let tags = [
        term("content_tag", "<b>").await?,
        term("content_tag", "Secret tag").await?,
    ];
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(said[0].contains("slug=b "), "{}", said[0]);
    assert!(said[1].contains("slug=secret-tag "), "{}", said[1]);
    let put = format!("put=\"{default},{},{}\"", tags[0], tags[1]);
    assert!(said[2].contains(&put) && !said[2].contains("taken="), "{}", said[2]);
    save(&app, &eves, "posts", tagged.id, &sent[..2]).await;
    let said = logged();
    assert_eq!(said.len(), 1, "{said:?}");
    let taken = format!("taken=\"{},{}\"", tags[0], tags[1]);
    assert!(said[0].contains(&taken) && !said[0].contains("put="), "{}", said[0]);

    // The two screens: who added, changed and deleted which.
    let news = add_category(&app, &eves, "News", None).await?;
    let local = add_category(&app, &eves, "Local", Some(news)).await?;
    save(
        &app,
        &eves,
        "categories",
        news,
        &[("name", "Secret name"), ("slug", "news")],
    )
    .await;
    Taggable::<Tag>::for_model("content_entry", tagged.id)
        .sync(&[news])
        .await?;
    let mut said = logged();
    bulk(&app, &eves, "categories", "delete", &[news]).await;
    bulk(&app, &eves, "tags", "delete", &[tags[1]]).await;
    said.extend(logged());
    for (line, (what, term)) in said.iter().zip([
        (
            "a category or a tag was added",
            format!("term={news} kind=\"content_category\" slug=news"),
        ),
        (
            "a category or a tag was added",
            format!("term={local} kind=\"content_category\" slug=local"),
        ),
        (
            "a category or a tag was changed",
            format!("term={news} kind=\"content_category\""),
        ),
        (
            "a category or a tag was deleted",
            format!("term={news} kind=\"content_category\""),
        ),
        (
            "what was under deleted categories was given another",
            "children=1 posts=1 ".to_owned(),
        ),
        (
            "a category or a tag was deleted",
            format!("term={} kind=\"content_tag\"", tags[1]),
        ),
    ]) {
        assert!(line.contains(what) && line.contains(&term), "{what}, {term}: {line}");
        assert!(line.contains(&format!("actor={} ", eve.id)), "{line}");
        assert!(!line.contains("Secret"), "{line}");
    }
    assert_eq!(said.len(), 6, "{said:?}");

    // What is refused, or changes nothing, leaves no line.
    bulk(&app, &eves, "categories", "delete", &[default]).await;
    add(&app, &eves, "tags", &[("name", "a, b")]).await;
    let third = plant(Kind::Post, &eve, "Third", Status::Draft, moment("2026-12-01T00:00:00Z")).await?;
    account_as("Cy", "contributor").await?;
    let cys = enter(&app, "Cy").await;
    save(
        &app,
        &cys,
        "posts",
        third.id,
        &[("title", "Cy's now"), ("status", "draft")],
    )
    .await;
    bulk(&app, &cys, "posts", "trash", &[third.id]).await;
    bulk(&app, &eves, "posts", "restore", &[third.id]).await;
    add(&app, &eves, "posts", &[("title", ""), ("status", "draft")]).await;
    add(&app, &cys, "posts", &[("title", "Mine"), ("status", "publish")]).await;
    let said = logged();
    assert!(said.is_empty(), "{said:?}");

    // A client that leaves: the save is cut at every wait it has.
    //
    // On SQLite only. On a server a test's requests share one connection, inside the test's own
    // transaction, and a request cut while it reads an answer leaves that connection half
    // read: the next query fails on what is left in it. There a real client hangs up on a real
    // server, in `tests/concurrency.py`.
    if driver() != "sqlite" {
        return Ok(());
    }
    let saved = async |waits: usize| {
        let title = format!("Cut after {waits}");
        Ok(app
            .put(format!("/admin/posts/{}/edit", third.id))
            .with_cookies_from(&eves)
            .form(form(&[("title", &title), ("status", "draft")])))
    };
    let was_saved = async |waits: usize| Ok(stored(third.id).await?.unwrap().title == format!("Cut after {waits}"));
    cut_at_every_wait("a save", saved, was_saved).await?;

    // An add is cut the same way: the entry is there with its line, or not there.
    let added = async |waits: usize| {
        let title = format!("Added after {waits}");
        Ok(app
            .post("/admin/posts")
            .with_cookies_from(&eves)
            .form(form(&[("title", &title), ("status", "draft")])))
    };
    let was_added = async |waits: usize| {
        let title = format!("Added after {waits}");
        Ok(Entry::query().filter(Entry::title.eq(title)).count().await? == 1)
    };
    cut_at_every_wait("an add", added, was_added).await?;

    // So is a category, with the two rows it is in.
    let named = async |waits: usize| {
        let name = format!("Category after {waits}");
        Ok(app
            .post("/admin/categories")
            .with_cookies_from(&eves)
            .form(form(&[("name", &name)])))
    };
    let was_named = async |waits: usize| {
        let there = terms_called("content_category", &format!("Category after {waits}"))
            .await?
            .len();
        let kept = laravel::db::table("content_terms")
            .filter(laravel::db::col("slug").eq(format!("category-after-{waits}")))
            .count()
            .await?;
        assert_eq!(there as u64, kept);
        Ok(kept == 1)
    };
    cut_at_every_wait("an added category", named, was_named).await?;

    // And a bulk action: each cut request moves the entry to the Trash, or back out of it.
    let before = Cell::new(Status::Draft);
    let moved = async |_: usize| {
        before.set(stored(third.id).await?.unwrap().status);
        let action = if before.get() == Status::Trash {
            "restore"
        } else {
            "trash"
        };
        Ok(app.post("/admin/posts/bulk").with_cookies_from(&eves).form([
            ("action".to_owned(), action.to_owned()),
            ("ids[]".to_owned(), third.id.to_string()),
        ]))
    };
    let was_moved = async |_: usize| Ok(stored(third.id).await?.unwrap().status != before.get());
    cut_at_every_wait("a bulk action", moved, was_moved).await?;

    Ok(())
}

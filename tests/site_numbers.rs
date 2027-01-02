//! How many entries a list of the site has: counted once for all its pages, and right on each of them.

use laravel::db::{self, values};
use laravel::http::{Next, middleware};
use laravel::model::create;
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use otwdesign_content::{ContentServiceProvider, Entry, Kind, Status, redraw_pages};
use spatie_tags::HasTags;

mod common;

use common::server::{another_host, with_any_host};
use common::site::{Statements, as_visitors_see_it, html, line, probe, shown};
use common::types::{doc, docs, nested_docs, under};
use common::{Account, add, add_category, driver, enter, moment, people, plant, save, term, typed};

const THEN: &str = "2026-12-01T10:00:00Z";

/// Posts, and a type of its own whose entries stand beside each other as posts do.
fn content() -> ContentServiceProvider<Account> {
    otwdesign_content::service_provider()
        .theme(probe())
        .content_type(docs())
}

fn create() -> Application {
    shown(content()).create()
}

/// Has two entries on a page of each list.
async fn two_on_a_page() -> laravel::Result<()> {
    db::table("content_settings")
        .insert(values! { id: 1, posts_per_page: 2 })
        .await?;

    redraw_pages().await
}

/// Adds `number` public entries of `kind`, each called `title` and its number, and says their keys.
async fn several(kind: Kind, author: &Account, title: &str, number: usize) -> laravel::Result<Vec<i64>> {
    let mut keys = Vec::new();
    for number in 1..=number {
        let title = format!("{title} {number}");
        let entry = plant(kind, author, &title, Status::Publish, moment(THEN)).await?;
        keys.push(entry.id);
    }

    Ok(keys)
}

/// Files the entries `ids` under the category or the tag `term`.
async fn file(ids: &[i64], term: i64) -> laravel::Result<()> {
    for id in ids {
        let entry = Entry::find(*id).await?.expect("it is there");
        entry.taggable().attach(&[term]).await?;
    }

    redraw_pages().await
}

/// What the page at `path` says of its list: `2 of 2, 3 in all`.
async fn number(app: &Application, path: &str) -> String {
    let page = html(app, path).await;

    line(&page, "pagination")
        .split(" | ")
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Those of `asked` that count the entries of a list.
fn counts(asked: &[String]) -> Vec<&String> {
    asked
        .iter()
        .filter(|statement| statement.starts_with("select count(") && statement.contains("content_entries"))
        .collect()
}

/// Whoever comes first after a change has a list counted, and nobody after them does until the next one: not for another of its
/// pages, not for somebody who may edit what is on it, and not for a page that it hasn't got.
#[laravel::test(app = create)]
async fn a_list_is_counted_once_for_all_its_pages(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    two_on_a_page().await?;
    let posts = several(Kind::Post, &people.author, "Post", 3).await?;
    several(doc(), &people.author, "Doc", 3).await?;
    plant(Kind::Page, &people.author, "About", Status::Publish, moment(THEN)).await?;
    file(&posts, add_category(&app, &session, "News", None).await?).await?;
    add(&app, &session, "tags", &[("name", "Ink")]).await.assert_redirect();
    file(&posts, term("content_tag", "Ink").await?).await?;

    let statements = Statements::listen();
    for list in ["/", "/docs", "/category/news", "/tag/ink"] {
        let second = format!("{list}?page=2");
        // What the page asks for by itself, with all that is of the whole site known.
        redraw_pages().await?;
        html(&app, "/about").await;
        statements.take();
        assert_eq!(number(&app, &second).await, "2 of 2, 3 in all", "{list}");
        let first = statements.take();
        assert!(!counts(&first).is_empty(), "{list}: {first:#?}");

        redraw_pages().await?;
        html(&app, "/about").await;
        assert_eq!(number(&app, list).await, "1 of 2, 3 in all");
        statements.take();
        assert_eq!(number(&app, &second).await, "2 of 2, 3 in all", "{list}");
        let after = statements.take();
        assert_eq!(counts(&after), Vec::<&String>::new(), "{list}");
        // SQLite is asked first whether a category or a tag has few entries, and then to count them.
        let under_a_term = list.matches('/').count() == 2;
        let to_count = if driver() == "sqlite" && under_a_term { 2 } else { 1 };
        assert_eq!(after.len() + to_count, first.len(), "{list}: {after:#?}");

        app.get(format!("{list}?page=3")).await.assert_not_found();
        assert_eq!(
            counts(&statements.take()),
            Vec::<&String>::new(),
            "{list}, which has two pages"
        );
        let hers = app.get(&*second).with_cookies_from(&session).await;
        assert!(hers.text().contains("edit "), "it is drawn for her: {}", hers.text());
        let for_her = statements.take();
        assert_eq!(counts(&for_her), Vec::<&String>::new(), "{list}, for an editor");
        assert_eq!(
            for_her.len(),
            after.len() + 2,
            "who she is and what she may do: {for_her:#?}"
        );
    }

    Ok(())
}

fn create_with_nested_docs() -> Application {
    let content = otwdesign_content::service_provider()
        .theme(probe())
        .content_type(nested_docs());

    shown(content).create()
}

/// `list` has four entries, two on a page. Those of its second page, `first` and `second`, are deleted one after the other by a
/// query, of which nobody is told.
async fn goes_without_a_word(
    app: &Application,
    session: &TestResponse,
    list: &str,
    [first, second]: [i64; 2],
) -> laravel::Result<()> {
    let delete = async |id: i64| {
        db::table("content_entries")
            .filter(Entry::id.eq(id))
            .delete()
            .await
            .map(drop)
    };
    let second_page = format!("{list}?page=2");
    redraw_pages().await?;
    assert_eq!(number(app, list).await, "1 of 2, 4 in all");
    delete(first).await?;
    assert_eq!(
        number(app, &second_page).await,
        "2 of 2, 3 in all",
        "{list}: one is on it"
    );

    redraw_pages().await?;
    assert_eq!(number(app, list).await, "1 of 2, 3 in all");
    delete(second).await?;
    let statements = Statements::listen();
    let mut not_there = Vec::new();
    for path in [&second_page, &second_page, &format!("{list}?page=9")] {
        app.get(&**path).await.assert_not_found();
        not_there.push(statements.take());
    }
    assert!(
        not_there[0].len() > not_there[1].len(),
        "{list}: it is looked at again, and once: {not_there:#?}"
    );
    assert_eq!(not_there[1].len(), not_there[2].len(), "{list}: {not_there:#?}");

    // The first page is as it was for as long as it is kept, and right wherever it is drawn.
    assert_eq!(number(app, list).await, "1 of 2, 3 in all");
    let hers = app.get(list).with_cookies_from(session).await.text();
    assert!(
        line(&hers, "pagination").starts_with("1 of 1, 2 in all"),
        "{list}: {hers}"
    );
    app.travel(10.minutes());
    assert_eq!(number(app, list).await, "1 of 1, 2 in all");

    Ok(())
}

/// What is known of a list is held against what is on its page: one that has lost its entries is no page of nothing.
#[laravel::test(app = create)]
async fn a_page_is_gone_with_its_entries_whoever_deleted_them(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    two_on_a_page().await?;
    let news = add_category(&app, &session, "News", None).await?;
    add(&app, &session, "tags", &[("name", "Ink")]).await.assert_redirect();
    let ink = term("content_tag", "Ink").await?;
    for (list, kind) in [
        ("/", Kind::Post),
        ("/docs", doc()),
        ("/category/news", Kind::Post),
        ("/tag/ink", Kind::Post),
    ] {
        db::table("content_entries").delete().await?;
        let keys = several(kind, &people.author, "Entry", 4).await?;
        if kind == Kind::Post {
            file(&keys, news).await?;
            file(&keys, ink).await?;
        }
        // The newest are on the first page.
        goes_without_a_word(&app, &session, list, [keys[0], keys[1]]).await?;
    }

    Ok(())
}

/// The same where the entries stand under each other, and the whole tree of them is known.
#[laravel::test(app = create_with_nested_docs)]
async fn a_page_of_a_tree_is_gone_with_its_entries_whoever_deleted_them(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-20T09:00:00Z"));
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    two_on_a_page().await?;
    let a = under(doc(), &people.author, "A", None).await?;
    let b = under(doc(), &people.author, "B", Some(a.id)).await?;
    let c = under(doc(), &people.author, "C", Some(b.id)).await?;
    let d = under(doc(), &people.author, "D", None).await?;

    goes_without_a_word(&app, &session, "/docs", [c.id, d.id]).await
}

/// Lists are told apart by what is in them, and not by their slugs or their places: whichever is asked for first, and whichever
/// page of it.
#[laravel::test(app = create)]
async fn no_two_lists_have_one_number(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    two_on_a_page().await?;
    let posts = several(Kind::Post, &people.author, "Post", 9).await?;
    several(doc(), &people.author, "Doc", 3).await?;
    // A category and a tag with one slug, and another category below that one, whose posts are in both.
    let news = add_category(&app, &session, "News", None).await?;
    let local = add_category(&app, &session, "Local", Some(news)).await?;
    add(&app, &session, "tags", &[("name", "News")]).await.assert_redirect();
    file(&posts[..4], news).await?;
    file(&posts[4..7], local).await?;
    file(&posts[3..8], term("content_tag", "News").await?).await?;

    let lists = [
        ("/", "9 in all"),
        ("/docs", "3 in all"),
        ("/category/news", "7 in all"),
        ("/category/local", "3 in all"),
        ("/tag/news", "5 in all"),
    ];
    for turn in 0..lists.len() {
        redraw_pages().await?;
        for page in [1, 2] {
            for (list, expected) in lists.iter().cycle().skip(turn).take(lists.len()) {
                let said = number(&app, &format!("{list}?page={page}")).await;
                assert!(
                    said.ends_with(&format!(", {expected}")),
                    "page {page} of {list}: {said}"
                );
            }
        }
    }

    // A category has what is below it as long as that is there.
    let values = [("name", "Local"), ("slug", "local"), ("parent", "")];
    save(&app, &session, "categories", local, &values)
        .await
        .assert_redirect();
    assert_eq!(number(&app, "/category/news?page=2").await, "2 of 2, 4 in all");
    assert_eq!(number(&app, "/category/local?page=2").await, "2 of 2, 3 in all");

    Ok(())
}

/// Somebody who writes in both copies of a site: see [`with_any_host`], which has nobody yet.
async fn writer() -> laravel::Result<Account> {
    create!(Account {
        name: "Art",
        email: "art@example.test",
        password: "x",
        staff: false
    })
    .await
}

/// What `app` says of the number of its posts: `1 of 2, 3 in all`.
async fn said_by(app: &Application) -> laravel::Result<String> {
    app.scope(async || Ok(number(app, "/").await)).await
}

/// Whether `app` has a second page of its posts.
async fn goes_on(app: &Application) -> laravel::Result<bool> {
    app.scope(async || Ok(app.get("/?page=2").await.status() == 200)).await
}

/// The page that is asked for at the minute is another one than that which was counted for: what was counted isn't right any more,
/// and not only what was drawn.
#[laravel::test]
async fn a_planned_post_is_counted_from_its_minute_on_in_every_copy() -> laravel::Result<()> {
    with_any_host("content_site_planned", content(), as_visitors_see_it, async |one| {
        let two = another_host(one, content(), as_visitors_see_it);
        let at = |time: &str| -> Timestamp { moment(&format!("2026-12-20T{time}Z")) };
        for app in [one, &two] {
            app.travel_to(at("09:00:00"));
        }
        let author = writer().await?;
        two_on_a_page().await?;
        several(Kind::Post, &author, "Post", 2).await?;
        plant(Kind::Post, &author, "Soon", Status::Publish, at("09:05:00")).await?;
        for app in [one, &two] {
            assert_eq!(said_by(app).await?, "1 of 1, 2 in all");
            app.travel_to(at("09:04:59"));
            assert!(!goes_on(app).await?);
            app.travel_to(at("09:05:00"));
            assert!(goes_on(app).await?, "it is public now");
            assert_eq!(said_by(app).await?, "1 of 2, 3 in all");
        }

        Ok(())
    })
    .await
}

#[laravel::test]
async fn what_one_copy_of_the_site_adds_is_counted_by_the_other_at_once() -> laravel::Result<()> {
    with_any_host("content_site_added", content(), as_visitors_see_it, async |one| {
        let two = another_host(one, content(), as_visitors_see_it);
        let author = writer().await?;
        two_on_a_page().await?;
        several(Kind::Post, &author, "Post", 2).await?;
        for app in [one, &two] {
            assert_eq!(said_by(app).await?, "1 of 1, 2 in all");
            assert!(!goes_on(app).await?);
        }
        let third = plant(Kind::Post, &author, "Another", Status::Publish, moment(THEN)).await?;
        for app in [&two, one] {
            assert!(goes_on(app).await?, "there is a third one");
            assert_eq!(said_by(app).await?, "1 of 2, 3 in all");
        }
        third.delete().await?;
        for app in [&two, one] {
            assert!(!goes_on(app).await?, "it is gone");
            assert_eq!(said_by(app).await?, "1 of 1, 2 in all");
        }

        Ok(())
    })
    .await
}

/// The site in German for an address that ends with `in=de`, as an application may have it.
#[middleware]
async fn in_its_language(request: Request, next: Next) -> Response {
    if request.uri().query().is_some_and(|query| query.ends_with("in=de")) {
        laravel::lang::set_locale("de");
    }

    next.run(request).await
}

fn in_two_languages() -> Application {
    shown(content())
        .with_middleware(|middleware, _| {
            middleware.append(in_its_language);
        })
        .create()
}

/// What was counted for a page in one language is right for those in another, and no longer than it was for the first: a row that
/// was written by hand, of which nobody tells, is on every page after ten minutes.
#[laravel::test(app = in_two_languages)]
async fn a_list_is_counted_once_for_all_languages(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let at = |time: &str| moment(&format!("2026-12-20T{time}Z"));
    app.travel_to(at("09:00:00"));
    two_on_a_page().await?;
    several(Kind::Post, &people.author, "Post", 3).await?;
    let statements = Statements::listen();
    assert_eq!(number(&app, "/").await, "1 of 2, 3 in all");
    assert_eq!(counts(&statements.take()).len(), 1);
    app.travel_to(at("09:05:00"));
    let german = html(&app, "/?page=2&in=de").await;
    assert!(german.contains("Ältere Beiträge"), "{german}");
    assert!(line(&german, "pagination").starts_with("2 of 2, 3 in all"), "{german}");
    assert_eq!(counts(&statements.take()), Vec::<&String>::new());

    let by_hand = values! {
        "type": "post", title: "By hand", slug: "by-hand", public_slug: "by-hand", body: "", excerpt: "", status: "publish",
        author_id: people.author.id, menu_order: 0, month: 202_612, published_at: moment(THEN), created_at: moment(THEN),
        updated_at: moment(THEN),
    };
    db::table("content_entries").insert(by_hand).await?;
    app.travel_to(at("09:09:59"));
    assert_eq!(number(&app, "/?page=2&in=de").await, "2 of 2, 3 in all");
    app.travel_to(at("09:10:00"));
    for path in ["/?page=2&in=de", "/?page=2"] {
        assert_eq!(number(&app, path).await, "2 of 2, 4 in all", "{path}");
    }

    Ok(())
}

/// What is counted for a preview is counted for that one alone. The site has seen no change yet here, as after a backup was put back:
/// that is what a preview goes by, which is kept for nobody.
#[laravel::test(app = create)]
async fn what_somebody_is_writing_is_in_no_number(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let session = enter(&app, "Ada").await;
    let welcome = plant(Kind::Page, &people.author, "Welcome", Status::Publish, moment(THEN)).await?;
    let news = plant(Kind::Page, &people.author, "News", Status::Publish, moment(THEN)).await?;
    db::table("content_settings")
        .insert(values! { id: 1, posts_per_page: 2, front_page_id: welcome.id, posts_page_id: news.id })
        .await?;
    let posts = several(Kind::Post, &people.author, "Post", 3).await?;
    let draft = plant(Kind::Post, &people.author, "Draft", Status::Draft, moment(THEN)).await?;
    db::table("content_changes").delete().await?;

    // The page that has the posts, while somebody types its title, and the preview of a draft.
    for (screen, id) in [("pages", news.id), ("posts", draft.id)] {
        let kept = typed(&app, &session, screen, id, ["Typed", "<p>x</p>", ""]).await;
        kept.assert_ok();
        let mark = kept.json()["mark"].as_str().expect("a mark").to_owned();
        let preview = app
            .get(format!("/admin/{screen}/{id}/preview/{mark}"))
            .with_cookies_from(&session)
            .await;
        preview.assert_ok();
        let preview = preview.text();
        assert!(line(&preview, "here").contains("| Typed |"), "{preview}");
        if id == news.id {
            assert!(
                line(&preview, "pagination").starts_with("1 of 2, 3 in all"),
                "what is public, and no draft: {preview}"
            );
        }
    }
    db::table("content_entries")
        .filter(Entry::id.eq(posts[0]))
        .update(values! { status: "draft" })
        .await?;
    assert_eq!(
        number(&app, "/news").await,
        "1 of 1, 2 in all",
        "nobody has counted them but the preview"
    );

    Ok(())
}

/// A list that couldn't be counted is no list of nothing.
#[laravel::test]
async fn a_list_that_could_not_be_counted_is_counted_again() -> laravel::Result<()> {
    with_any_host("content_site_uncounted", content(), as_visitors_see_it, async |app| {
        let author = writer().await?;
        two_on_a_page().await?;
        several(Kind::Post, &author, "Post", 3).await?;
        plant(Kind::Page, &author, "About", Status::Publish, moment(THEN)).await?;
        // What is of the whole site is known after this, and the front page begins with its number.
        html(app, "/about").await;
        let run = async |sql: &'static str| db::default_connection()?.query(sql).unprepared().await.map(drop);
        run("alter table content_entries rename to content_entries_away").await?;
        for path in ["/", "/?page=2"] {
            app.get(path).await.assert_server_error();
        }
        run("alter table content_entries_away rename to content_entries").await?;
        assert_eq!(number(app, "/").await, "1 of 2, 3 in all");
        assert_eq!(number(app, "/?page=2").await, "2 of 2, 3 in all");

        Ok(())
    })
    .await
}

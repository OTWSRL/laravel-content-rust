//! Categories and tags where there is a great deal of them, or of the posts under one.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TermKind, filed, post_counts, published};
use serde_json::{Value, json};
use spatie_tags::{HasTags, Tag, Taggable, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";

/// The statements that ran, without the marks each database puts around a name.
fn heard() -> impl Fn() -> Vec<String> {
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        seen.lock().unwrap_or_else(PoisonError::into_inner).push(sql);
    });

    move || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The box of tags takes forty-nine names nobody has used. Whatever else the site has, each is looked
/// for by an index of this package's own: Spatie's table has none on the names, and a save that read it
/// would keep its rows and its connection for as long as that takes.
#[laravel::test(app = create)]
async fn names_are_looked_for_by_an_index(app: Application) -> laravel::Result<()> {
    account_as("Cy", "contributor").await?;
    let cys = enter(&app, "Cy").await;
    // The site's first post makes the default category too.
    add(&app, &cys, "posts", &[("title", "First"), ("status", "draft")])
        .await
        .assert_redirect();
    let ran = heard();
    let names: Vec<String> = (1..=49).map(|number| format!("Tag {number}")).collect();
    add(
        &app,
        &cys,
        "posts",
        &[("title", "Many"), ("status", "draft"), ("tags", &names.join(", "))],
    )
    .await
    .assert_redirect();
    assert_eq!(carried(titled("Many").await?.id).await?.len(), 50);
    let ran = ran();

    // What asks for a tag by its key, or finds the last place in Spatie's order, is all that reads the table.
    let read: Vec<&String> = ran.iter().filter(|sql| sql.contains("from tags")).collect();
    let by_name: Vec<&&String> = read
        .iter()
        .filter(|sql| sql.contains("json") || sql.contains("->"))
        .collect();
    assert_eq!(by_name, Vec::<&&String>::new());
    // The categories are read whole, as a tree. Everything else asks for what it names.
    let own: Vec<&String> = ran
        .iter()
        .filter(|sql| sql.contains("from content_terms") && !sql.contains("parent_id"))
        .collect();
    let asks = [
        "name_key in (",
        "slug in (",
        "tag_id in (",
        "tags.id in (",
        "default_of = ",
    ];
    let all: Vec<&&String> = own
        .iter()
        .filter(|sql| !asks.iter().any(|one| sql.contains(one)))
        .collect();
    assert_eq!(all, Vec::<&&String>::new());
    assert_eq!(own.iter().filter(|sql| sql.contains("name_key in (")).count(), 1);
    let database = db::default_connection()?;
    assert!(
        database
            .schema()
            .has_index("content_terms", ["kind", "name_key"])
            .await?
    );
    let last_place = read.iter().filter(|sql| sql.contains("max(")).count();
    assert_eq!(last_place, 1, "once for all of them: {read:#?}");

    Ok(())
}

/// What the screens rename, and what the application renames or makes through Spatie's package, is found by
/// the name it has now.
#[laravel::test(app = create)]
async fn a_name_that_something_else_gave_is_found(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let (tags, tag) = (Tags::new("en")?, Some(TermKind::Tag.name()));
    let filed_as = async |title: &str, name: &str| -> laravel::Result<Vec<i64>> {
        let pairs = [("title", title), ("status", "draft"), ("tags", name)];
        add(&app, &eves, "posts", &pairs).await.assert_redirect();
        let default = term(TermKind::Category.name(), "Uncategorized").await?;
        let on_it = carried(titled(title).await?.id).await?;
        Ok(on_it.into_iter().filter(|id| *id != default).collect())
    };
    let mut rust = tags.create(json!({ "en": "Rust" }), tag).await?;
    assert_eq!(filed_as("One", "RUST").await?, [rust.id]);
    tags.rename(&mut rust, "Ferris").await?;
    assert_eq!(filed_as("Two", "ferris").await?, [rust.id]);
    // The name its slug was made of leads to it too, as long as no other tag is called that.
    assert_eq!(filed_as("Three", "Rust").await?, [rust.id]);
    let edit = [("name", "Crab"), ("slug", "rust")];
    save(&app, &eves, "tags", rust.id, &edit).await.assert_redirect();
    assert_eq!(filed_as("Four", "crab").await?, [rust.id]);
    assert_ne!(filed_as("Five", "Ferris").await?, [rust.id]);

    // Made by something else, it is one of this package's from then on: with a slug of its own, on its
    // screen, and to put another under, for a category.
    let twin = tags.create(json!({ "en": "Crab" }), tag).await?;
    let slugs: Vec<String> = db::table("content_terms")
        .filter(col("tag_id").eq(twin.id))
        .pluck("slug")
        .await?;
    assert_eq!(slugs, ["crab"]);
    let shop = tags
        .create(json!({ "en": "Shop" }), Some(TermKind::Category.name()))
        .await?;
    add_category(&app, &eves, "Shoes", Some(shop.id)).await?;
    // Another type is none of this package's.
    let red = tags.create(json!({ "en": "Red" }), Some("colour")).await?;
    let loose = tags.create(json!({ "en": "Loose" }), None).await?;
    let rows = db::table("content_terms").filter(col("tag_id").is_in([red.id, loose.id]));
    assert_eq!(rows.count().await?, 0);

    Ok(())
}

/// The steps SQLite takes for `sql`, whatever its values are.
async fn steps(sql: &str) -> laravel::Result<Vec<String>> {
    #[derive(db::FromRow)]
    struct Step {
        detail: String,
    }

    let sql = format!("explain query plan {}", sql.replace('?', "null"));
    let steps: Vec<Step> = db::default_connection()?
        .query(db::AssertSqlSafe(sql))
        .select_as()
        .await?;

    Ok(steps.into_iter().map(|step| step.detail).collect())
}

/// A tag "Rust" and a category "News", each on one post more than a list reads by their keys.
async fn many_under_both(app: &Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(app, "Eve").await;
    let news = add_category(app, &eves, "News", None).await?;
    let post = [("title", "One"), ("status", "publish"), ("tags", "Rust")];
    add(app, &eves, "posts", &post).await.assert_redirect();
    let rust = term(TermKind::Tag.name(), "Rust").await?;
    let first = titled("One").await?.id;
    for tag in [news, rust] {
        let links: Vec<_> = (first + 1..=first + 101)
            .map(|post| values! { tag_id: tag, taggable_id: post, taggable_type: "content_entry" })
            .collect();
        db::table("taggables").insert(links).await?;
    }

    Ok(())
}

/// The page of a tag or a category shows the newest of its entries. With statistics on 50,000 of them and 739,000 links
/// SQLite read every entry of a wide one first and put them in order, for 75 to 87 ms. The `+` keeps it from beginning
/// with those: it goes through the entries from the newest on, for 4.5 to 18 ms, and 21 at most where a tag is on few.
/// So few rows as a test has don't show it, and this holds the statement to it.
#[laravel::test(app = create)]
async fn the_newest_entries_of_a_tag_are_read_first(app: Application) -> laravel::Result<()> {
    many_under_both(&app).await?;
    let ran = heard();
    for of_it in [
        published(Kind::Post).tagged("rust"),
        published(Kind::Post).in_category("news"),
    ] {
        of_it.limit(10).get().await?;
        let sql = ran().pop().expect("a list is a statement");
        assert_eq!(sql.contains("+content_entries.id in ("), driver() == "sqlite", "{sql}");
    }

    Ok(())
}

/// Whether a published post has a tag is asked of the tag's own links, and the first that says so is enough. Where it was
/// an `exists`, SQLite went through 20,000 posts for each tag, and MySQL and MariaDB put the links of all of them together:
/// fifty tags took 290, 94 and 64 ms, for half of one since.
#[laravel::test(app = create)]
async fn whether_a_tag_has_a_post_is_read_from_its_own_links(app: Application) -> laravel::Result<()> {
    many_under_both(&app).await?;
    let ran = heard();
    assert!(otwdesign_content::find_term(TermKind::Tag, "rust").await?.is_some());
    let sql = ran().pop().expect("a tag is looked for by a statement");
    assert!(sql.contains("limit 1) is not null"), "{sql}");
    if driver() == "sqlite" {
        let steps = steps(&sql).await?;
        let post = steps.iter().find(|step| step.contains("content_entries"));
        assert!(post.is_some_and(|step| step.contains("PRIMARY KEY")), "{steps:#?}");
    }

    Ok(())
}

/// SQLite compiles a statement anew each time it runs where a bound value might have it choose another index. The kinds
/// and the statuses of entries are this package's own words, and stand in the statement there. On PostgreSQL they do in
/// some, which `tests/statements.rs` holds, and on MySQL and MariaDB in none.
#[laravel::test(app = create)]
async fn no_statement_of_the_sites_reading_is_compiled_anew(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let pairs = [("title", "One"), ("status", "publish"), ("tags", "Rust")];
    add(&app, &eves, "posts", &pairs).await.assert_redirect();
    let ran = heard();
    let posts = published(Kind::Post).limit(10).get().await?;
    published(Kind::Post).tagged("rust").get().await?;
    published(Kind::Post).in_category("uncategorized").count().await?;
    otwdesign_content::find_published(Kind::Post, "one").await?;
    otwdesign_content::categories().await?;
    filed(&posts).await?;
    visit(&app, &eves, "/admin/posts").await.assert_ok();
    let on_sqlite = driver() == "sqlite";
    for sql in ran().iter().filter(|sql| sql.contains("from content_entries")) {
        for bound in ["glob ?", " type = ?", "content_entries.type = ?", "status = ?"] {
            assert!(!on_sqlite || !sql.contains(bound), "{bound}: {sql}");
        }
        let may_stand_there = on_sqlite || driver() == "postgres";
        assert!(may_stand_there || !sql.contains("= 'publish'"), "{sql}");
    }

    Ok(())
}

/// A site may have a hundred thousand tags and as many posts. Which tags the most posts have, which the box asks for
/// as it opens and a page of the site's may, and how many posts each of a list has: both go from each link to its
/// post, once. SQLite went through every tag for each post, and PostgreSQL through every post for each tag, from
/// the sixth time a connection had run the statement.
#[laravel::test(app = create)]
async fn no_link_is_looked_for_more_than_once(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let ran = heard();
    visit(&app, &eves, "/admin/tags/names").await.assert_ok();
    otwdesign_content::tags(45).await?;
    let most_used = ran();
    let both: Vec<&String> = most_used.iter().filter(|sql| sql.contains("count(*)")).collect();
    assert_eq!(both.len(), 2, "{most_used:#?}");
    let mut counts = Vec::new();
    for ids in [vec![1], (1..=20).collect(), (1..=1_000).collect::<Vec<i64>>()] {
        post_counts(&ids).await?;
        counts.extend(ran());
    }
    match driver().as_str() {
        "sqlite" => {
            let by_both = |step: &&String| step.contains("taggables") && step.contains("(tag_id=? AND taggable_id=?");
            for sql in both {
                let steps = steps(sql).await?;
                assert_eq!(steps.iter().filter(by_both).count(), 0, "{sql}: {steps:#?}");
            }
            for sql in &counts {
                let steps = steps(sql).await?;
                assert!(
                    steps[0].contains("taggables") && steps[0].contains("(tag_id=?)"),
                    "each tag's links first: {steps:#?}"
                );
                assert_eq!(steps.iter().filter(by_both).count(), 0, "{steps:#?}");
            }
        }
        "postgres" => {
            assert_eq!(counts[0], counts[1], "one statement, however many are asked about");
            assert_eq!(counts[0], counts[2]);
        }
        _ => {}
    }

    Ok(())
}

/// The posts of one tag, or of one category, are found by the tag, where it is on few and where it is on many. SQLite has no
/// statistics until somebody has it make them, and then began with every link of every entry.
#[laravel::test(app = create)]
async fn the_posts_of_one_tag_are_found_by_the_tag(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        return Ok(());
    }
    many_under_both(&app).await?;
    let heard = heard();
    let mut ran = Vec::new();
    for (tag, category) in [("rust", "news"), ("on-nothing", "nothing-in-it")] {
        published(Kind::Post).tagged(tag).limit(10).get().await?;
        published(Kind::Post).in_category(category).limit(10).get().await?;
        ran.extend(heard());
    }
    assert_eq!(ran.len(), 8, "how many it is on, and its posts: {ran:#?}");
    // A count judges the rest of an entry only where it is on the tag, and may begin with those that are.
    published(Kind::Post).tagged("rust").count().await?;
    published(Kind::Post).in_category("news").count().await?;
    let mut counts = heard();
    counts.retain(|sql| sql.contains("content_entries"));
    assert_eq!(counts.len(), 2, "{counts:#?}");
    for sql in &counts {
        let first = "select count(*) as aggregate from content_entries where content_entries.id in (select taggables.";
        assert!(sql.starts_with(first), "{sql}");
    }
    for sql in ran.iter().chain(&counts) {
        let steps = steps(sql).await?;
        let of_links: Vec<&String> = steps.iter().filter(|step| step.contains("taggables")).collect();
        assert_eq!(of_links.len(), 1, "{sql}: {steps:#?}");
        assert!(of_links[0].contains("(tag_id=?"), "{sql}: {steps:#?}");
    }

    Ok(())
}

/// A number of tags that no database counts to is as many as there are.
#[laravel::test(app = create)]
async fn a_page_may_ask_for_every_tag(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = [("title", "One"), ("status", "publish"), ("tags", "Rust, Go")];
    add(&app, &eves, "posts", &post).await.assert_redirect();
    for most in [u64::MAX, i64::MAX as u64 + 1] {
        let names: Vec<String> = otwdesign_content::tags(most)
            .await?
            .into_iter()
            .map(|tag| tag.name)
            .collect();
        assert_eq!(names, ["Go", "Rust"]);
    }

    Ok(())
}

/// A page may ask about more posts and tags than a statement takes values: 32,766 on SQLite, and 65,535 on
/// the servers.
#[laravel::test(app = create)]
async fn a_page_may_ask_about_any_number(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let post = plant(
        Kind::Post,
        &eve,
        "Filed",
        Status::Publish,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    post.taggable().attach(&[news]).await?;
    let default = term(TermKind::Category.name(), "Uncategorized").await?;
    let unasked = plant(
        Kind::Post,
        &eve,
        "Unasked",
        Status::Publish,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    unasked.taggable().attach(&[default]).await?;

    let ran = heard();
    let ids: Vec<i64> = (1..=70_000).filter(|id| *id != default).collect();
    let counts = post_counts(&ids).await?;
    assert_eq!(counts.into_iter().collect::<Vec<_>>(), [(news, 1)]);
    assert_eq!(ran().len(), 1);
    let listed: Vec<Entry> = (1..=70_000)
        .filter(|id| *id != unasked.id)
        .map(|id| Entry { id, ..post.clone() })
        .collect();
    let under = filed(&listed).await?;
    assert_eq!(ran().len(), 1);
    assert_eq!(under.keys().copied().collect::<Vec<_>>(), [post.id]);
    assert_eq!(under[&post.id].categories[0].name, "News");

    Ok(())
}

/// `count` posts under the category `under` and nothing else.
async fn posts_under(author: &Account, count: i64, under: i64) -> laravel::Result<Vec<i64>> {
    let mut ids = Vec::new();
    for number in 0..count {
        let post = plant(
            Kind::Post,
            author,
            &format!("Post {under} {number}"),
            Status::Publish,
            moment(NOW),
        )
        .await?;
        post.taggable().attach(&[under]).await?;
        ids.push(post.id);
    }

    Ok(ids)
}

/// Whether a statement asks which of some posts are under a category.
fn asks_which_have_one(sql: &str) -> bool {
    sql.contains("from taggables") && sql.contains("tags.type =")
}

async fn deletes(app: &Application, session: &TestResponse, category: i64) -> Value {
    let deleted = bulk(app, session, "categories", "delete", &[category]).await;

    notice(app, &deleted, "/admin/categories").await
}

/// How many posts have no category.
async fn unfiled() -> laravel::Result<usize> {
    let mut without = 0;
    for id in db::table("content_entries")
        .filter(col("type").eq("post"))
        .pluck::<i64>("id")
        .await?
    {
        without += usize::from(carried(id).await?.is_empty());
    }

    Ok(without)
}

/// A category may be the only one of any number of posts. A few are put under the default one in the
/// deletion's own change; more are afterwards, a few at a time, while the category is gone already, so that
/// nobody's save waits for all of them.
#[laravel::test(app = create)]
async fn posts_of_a_deleted_category_are_filed_a_few_at_a_time(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let few = add_category(&app, &eves, "Few", None).await?;
    let default = term(TermKind::Category.name(), "Uncategorized").await?;
    let posts = posts_under(&eve, 50, few).await?;
    let gone = |message: &str| json!({ "kind": "success", "message": message });
    assert_eq!(deletes(&app, &eves, few).await, gone("1 category deleted."));
    for post in posts {
        assert_eq!(carried(post).await?, [default]);
    }

    let many = add_category(&app, &eves, "Many", None).await?;
    let other = add_category(&app, &eves, "Other", None).await?;
    let posts = posts_under(&eve, 120, many).await?;
    Taggable::<Tag>::for_model("content_entry", posts[3])
        .attach(&[other])
        .await?;
    let page = plant(Kind::Page, &eve, "A page", Status::Publish, moment(NOW)).await?;
    let ran = heard();
    let deleted = bulk(&app, &eves, "categories", "delete", &[many]).await;
    let sent = ran();
    let ended = sent
        .iter()
        .position(|sql| sql.starts_with("delete from tags"))
        .expect("it is deleted");
    let attached = sent[..ended]
        .iter()
        .filter(|sql| sql.contains("into taggables"))
        .count();
    assert_eq!(attached, 0, "none in the change that holds the categories");
    // That they are left is written down with it, for whoever has to go on with them.
    let written = |sql: &&String| sql.starts_with("update content_state set unfiled_at");
    assert_eq!(sent[..ended].iter().filter(written).count(), 1, "{sent:#?}");
    // Which of them have another is not asked there either: a server may read every link for each post.
    assert_eq!(
        sent[..ended].iter().filter(|sql| asks_which_have_one(sql)).count(),
        0,
        "{sent:#?}"
    );
    assert_eq!(
        notice(&app, &deleted, "/admin/categories").await,
        gone("1 category deleted. Its posts that had no other are being put under the default one.")
    );
    for _ in 0..200 {
        if unfiled().await? == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    for (at, post) in posts.iter().enumerate() {
        assert_eq!(
            carried(*post).await?,
            [if at == 3 { other } else { default }],
            "post {at}"
        );
    }
    assert_eq!(carried(page.id).await?, Vec::<i64>::new());

    Ok(())
}

/// Where the application is stopped before they all are, the rest is filed by a command, or when each is
/// saved.
#[laravel::test(app = create)]
async fn a_command_files_what_has_no_category(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    for number in 0..130 {
        plant(Kind::Post, &eve, &format!("Old {number}"), Status::Draft, moment(NOW)).await?;
    }
    plant(Kind::Page, &eve, "A page", Status::Publish, moment(NOW)).await?;
    let ran = heard();
    let filed = app.command("content:file-posts").await;
    let ran = ran();
    // Each round holds the posts it files, asks again which have a category, and files the others.
    let looks = ran.iter().filter(|sql| asks_which_have_one(sql)).count();
    assert_eq!(
        looks, 4,
        "of all of them once, and in each round of fifty: whoever saves one of them waits for no more"
    );
    let names_them = |sql: &&String| !asks_which_have_one(sql) || sql.contains("taggables.taggable_id in (");
    assert!(
        ran.iter().all(|sql| names_them(&sql)),
        "of the posts it holds, by their keys: {ran:#?}"
    );
    let for_each = |sql: &&String| sql.contains("exists") && sql.contains("taggables");
    assert_eq!(ran.iter().filter(for_each).count(), 0, "{ran:#?}");
    filed.assert_exit_code(0);
    filed.assert_error_output_contains("130 posts had no category");
    assert_eq!(unfiled().await?, 0);
    let default = term(TermKind::Category.name(), "Uncategorized").await?;
    assert_eq!(carried(titled("Old 77").await?.id).await?, [default]);
    let again = app.command("content:file-posts").await;
    again.assert_exit_code(0);
    again.assert_error_output_contains("Every post has a category.");

    Ok(())
}

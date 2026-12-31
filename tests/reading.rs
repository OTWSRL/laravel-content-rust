//! What the application's own pages read of categories and tags.

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, col, values};
use laravel::model::update;
use laravel::testing::prelude::*;
use otwdesign_content::{
    Entry, Filed, Kind, Status, Term, TermKind, TermLink, categories, filed, find_term, post_counts, published, tags,
};
use serde_json::json;
use spatie_tags::{HasTags, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";

/// News, with Local under it and Village under that, and Art; the tags Rust and web dev; and posts
/// under them, public and not.
struct Site {
    news: i64,
    local: i64,
    village: i64,
    art: i64,
    rust: i64,
    web: i64,
}

async fn site(app: &Application) -> laravel::Result<Site> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(app, "Eve").await;
    let news = add_category(app, &eves, "News", None).await?;
    let local = add_category(app, &eves, "Local <b>", Some(news)).await?;
    let village = add_category(app, &eves, "Village", Some(local)).await?;
    let art = add_category(app, &eves, "Art", None).await?;
    for (name, slug) in [("web dev", ""), ("Rust", "rust")] {
        let pairs = [("name", name), ("slug", slug), ("description", "About <it>.")];
        add(app, &eves, "tags", &pairs).await.assert_redirect();
    }
    let (rust, web) = (
        term("content_tag", "Rust").await?,
        term("content_tag", "web dev").await?,
    );
    for (day, title, status, under) in [
        (1, "In the news", Status::Publish, vec![news, rust]),
        (2, "Close by", Status::Publish, vec![local, rust, web]),
        (3, "In the village", Status::Publish, vec![village]),
        (4, "Village and art", Status::Publish, vec![village, art]),
        (5, "On a wall", Status::Publish, vec![art, web]),
        (6, "Unfinished", Status::Draft, vec![news, rust]),
        (28, "Next week", Status::Publish, vec![news, local, rust]),
    ] {
        let at = moment(&format!("2026-12-{day:02}T08:00:00Z"));
        let post = plant(Kind::Post, &eve, title, status, at).await?;
        post.taggable().attach(&under).await?;
    }

    Ok(Site {
        news,
        local,
        village,
        art,
        rust,
        web,
    })
}

async fn titles_of(entries: otwdesign_content::Published) -> laravel::Result<Vec<String>> {
    Ok(entries.get().await?.into_iter().map(|entry| entry.title).collect())
}

#[laravel::test(app = create)]
async fn posts_are_read_by_category_and_by_tag(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    let posts = || published(Kind::Post);

    // Under a category, and under what is under it, newest first; nothing that isn't public.
    for (slug, found) in [
        (
            "news",
            vec!["Village and art", "In the village", "Close by", "In the news"],
        ),
        ("local-b", vec!["Village and art", "In the village", "Close by"]),
        ("village", vec!["Village and art", "In the village"]),
        ("art", vec!["On a wall", "Village and art"]),
        ("uncategorized", vec![]),
    ] {
        assert_eq!(titles_of(posts().in_category(slug)).await?, found, "{slug}");
        assert_eq!(posts().in_category(slug).count().await?, found.len() as u64, "{slug}");
    }
    assert_eq!(titles_of(posts().tagged("rust")).await?, ["Close by", "In the news"]);
    assert_eq!(
        titles_of(posts().tagged("web-dev").in_category("news")).await?,
        ["Close by"]
    );
    assert_eq!(
        titles_of(posts().in_category("news").limit(2).offset(1)).await?,
        ["In the village", "Close by"]
    );
    // A category's slug is no tag's, and a page is under neither.
    assert_eq!(titles_of(posts().tagged("news")).await?, Vec::<String>::new());
    assert_eq!(titles_of(posts().in_category("rust")).await?, Vec::<String>::new());
    assert_eq!(
        titles_of(published(Kind::Page).in_category("news")).await?,
        Vec::<String>::new()
    );
    // Another spelling, a pattern, and what no slug can hold find nothing, and are no error.
    let long = "n".repeat(201);
    for other in [
        "News",
        "NEWS",
        "néws",
        "news ",
        "ne%",
        "ne_s",
        "",
        "news\0",
        "\0",
        "ニュース",
        "'--",
        &long,
    ] {
        assert_eq!(posts().in_category(other).count().await?, 0, "{other:?}");
        assert_eq!(posts().tagged(other).count().await?, 0, "{other:?}");
        assert_eq!(find_term(TermKind::Category, other).await?, None, "{other:?}");
    }

    // A loop that something else left has an end.
    db::table("content_terms")
        .filter(col("tag_id").eq(site.news))
        .update(values! { parent_id: site.village })
        .await?;
    assert_eq!(posts().in_category("news").count().await?, 4);
    assert_eq!(posts().in_category("village").count().await?, 4);

    Ok(())
}

/// A list that has nothing in it, asked for again and again. MySQL 8.0.19 ends at the second time where a union was planned in
/// a part of the statement that turned out empty (Bug #30438038, mended in 8.0.20).
#[laravel::test(app = create)]
async fn a_list_with_nothing_in_it_can_be_asked_for_again(app: Application) -> laravel::Result<()> {
    site(&app).await?;
    let posts = |category| published(Kind::Post).in_category(category);
    for turn in 1..=10 {
        for (which, list) in [
            ("none of them", posts("news").limit(0)),
            ("a post that isn't there", posts("news").filter(Entry::id.eq(0))),
            ("a tag that isn't there", posts("news").tagged("nowhere")),
            (
                "a tag that isn't there, ten at most",
                posts("news").tagged("nowhere").limit(10),
            ),
            ("a category that isn't there", posts("nowhere").tagged("rust")),
            ("neither", posts("nowhere").tagged("nowhere")),
            ("no category that is there", posts("news").in_category("nowhere")),
        ] {
            assert_eq!(titles_of(list).await?, Vec::<String>::new(), "{which}, turn {turn}");
        }
        assert_eq!(posts("news").tagged("nowhere").count().await?, 0, "turn {turn}");
        // Of another length each time, so that it stands where the last one's plan was.
        let other = "x".repeat(turn * 3_000);
        db::table("content_entries")
            .filter(col("slug").eq(other))
            .count()
            .await?;
        let both = titles_of(posts("news").tagged("web-dev")).await?;
        assert_eq!(both, ["Close by"], "turn {turn}");
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn the_categories_come_as_a_tree_and_the_tags_by_name(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    // No published post has it: it is in no answer.
    let other = Tags::new("en")?
        .create(json!({ "en": "No address" }), Some("content_tag"))
        .await?;

    let tree: Vec<(String, usize, Option<i64>)> = categories()
        .await?
        .into_iter()
        .map(|(term, depth)| (term.name, depth, term.parent_id))
        .collect();
    assert_eq!(
        tree,
        [
            ("Art".to_owned(), 0, None),
            ("News".to_owned(), 0, None),
            ("Local <b>".to_owned(), 1, Some(site.news)),
            ("Village".to_owned(), 2, Some(site.local)),
            ("Uncategorized".to_owned(), 0, None),
        ]
    );
    let rust = Term {
        id: site.rust,
        kind: TermKind::Tag,
        name: "Rust".to_owned(),
        slug: "rust".to_owned(),
        // As it was typed: a page escapes it.
        description: "About <it>.".to_owned(),
        parent_id: None,
    };
    let named: Vec<String> = tags(45).await?.into_iter().map(|tag| tag.name).collect();
    assert_eq!(named, ["Rust", "web dev"]);
    assert_eq!(tags(45).await?[0], rust);
    // The most used come first where not all are asked for, and are by name all the same.
    let used: Vec<String> = tags(1).await?.into_iter().map(|tag| tag.name).collect();
    assert_eq!(used, ["web dev"]);
    assert_eq!(find_term(TermKind::Tag, "rust").await?, Some(rust));
    assert_eq!(find_term(TermKind::Category, "rust").await?, None);
    assert_eq!(
        find_term(TermKind::Category, "village")
            .await?
            .map(|term| term.parent_id),
        Some(Some(site.local))
    );

    // Published posts alone, each category for itself.
    let ids = [
        site.news,
        site.local,
        site.village,
        site.art,
        site.rust,
        site.web,
        other.id,
        999,
    ];
    assert_eq!(
        post_counts(&ids).await?,
        BTreeMap::from([
            (site.news, 1),
            (site.local, 1),
            (site.village, 2),
            (site.art, 2),
            (site.rust, 2),
            (site.web, 2)
        ])
    );
    assert_eq!(post_counts(&[]).await?, BTreeMap::new());

    Ok(())
}

#[laravel::test(app = create)]
async fn what_a_list_of_posts_is_filed_under_is_one_statement(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(query.sql.clone());
    });
    let ran = |what: &str| {
        let ran = std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner));
        assert_eq!(ran.len(), 1, "{what} ran:\n  {}", ran.join("\n  "));
    };

    let posts: Vec<Entry> = published(Kind::Post).in_category("news").get().await?;
    ran("a category's posts");
    published(Kind::Post).tagged("rust").get().await?;
    ran("a tag's posts");
    let filed_under = filed(&posts).await?;
    ran("what they are filed under");
    let link = |id: i64, name: &str, slug: &str| TermLink {
        id,
        name: name.to_owned(),
        slug: slug.to_owned(),
    };
    let close_by = posts.iter().find(|post| post.title == "Close by").unwrap();
    assert_eq!(
        filed_under[&close_by.id],
        Filed {
            categories: vec![link(site.local, "Local <b>", "local-b")],
            tags: vec![link(site.rust, "Rust", "rust"), link(site.web, "web dev", "web-dev")],
        }
    );
    assert_eq!(filed_under.len(), 4);
    categories().await?;
    ran("the tree");
    tags(45).await?;
    ran("the tags");
    find_term(TermKind::Tag, "rust").await?;
    ran("one tag");
    post_counts(&[site.news, site.rust]).await?;
    ran("the counts");
    // Nothing is asked for nothing.
    assert_eq!(filed(&[]).await?, BTreeMap::new());
    published(Kind::Post).get().await?;
    ran("the posts alone");

    Ok(())
}

/// A tag is made as soon as somebody types it, before anyone has approved the post it is on. What is
/// public of it is so when a post that has it is: until then it has no page and is in no list.
#[laravel::test(app = create)]
async fn a_tag_is_public_when_a_post_with_it_is(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    let typed = [
        ("title", "For review"),
        ("status", "pending"),
        ("tags", "Buy pills, Rust"),
    ];
    account_as("Cy", "contributor").await?;
    add(&app, &enter(&app, "Cy").await, "posts", &typed)
        .await
        .assert_redirect();
    let public = async || -> laravel::Result<(Vec<String>, bool)> {
        let named = tags(45).await?.into_iter().map(|tag| tag.name).collect();
        Ok((named, find_term(TermKind::Tag, "buy-pills").await?.is_some()))
    };
    assert_eq!(public().await?, (vec!["Rust".into(), "web dev".into()], false));

    let stands = async |status: &str, day: &str| -> laravel::Result<()> {
        let at = moment(&format!("2026-12-{day}T08:00:00Z"));
        let status = [Status::Publish, Status::Draft, Status::Trash]
            .into_iter()
            .find(|known| known.name() == status)
            .expect("a status");
        let mut post = titled("For review").await?;
        update!(post {
            status: status,
            published_at: at
        })
        .await
    };
    for (status, day, shown) in [
        ("publish", "28", false),
        ("draft", "01", false),
        ("trash", "01", false),
        ("publish", "01", true),
    ] {
        stands(status, day).await?;
        let (named, found) = public().await?;
        assert_eq!(
            (named.contains(&"Buy pills".to_owned()), found),
            (shown, shown),
            "{status} {day}"
        );
    }
    // A category is made by who manages them, and has its page from then on.
    add_category(&app, &enter(&app, "Eve").await, "Empty", None).await?;
    assert!(find_term(TermKind::Category, "empty").await?.is_some());
    assert_eq!(
        find_term(TermKind::Tag, "rust").await?.map(|tag| tag.id),
        Some(site.rust)
    );

    Ok(())
}

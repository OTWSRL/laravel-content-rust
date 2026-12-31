//! What the application's own pages read of categories and tags.

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, col, values};
use laravel::model::update;
use laravel::testing::prelude::*;
use otwdesign_content::{
    Brief, Entry, Filed, Kind, Published, Status, Term, TermKind, TermLink, categories, filed, filed_by_key, find_term,
    post_counts, published, tags,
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

async fn titles_of(entries: Published) -> laravel::Result<Vec<String>> {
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
    let later = Entry::query()
        .filter(Entry::title.eq("Next week"))
        .first()
        .await?
        .unwrap();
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
        // One that isn't public yet has no neighbour in its own second.
        let beside = posts("news").next_to(&later).await?;
        assert_eq!(
            beside.older.map(|older| older.title).as_deref(),
            Some("Village and art")
        );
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
    let ran_by = |what: &str, statements: usize| {
        let ran = std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner));
        assert_eq!(ran.len(), statements, "{what} ran:\n  {}", ran.join("\n  "));
    };
    let ran = |what: &str| ran_by(what, 1);

    // SQLite is asked first how many there are.
    let of_a_page = if driver() == "sqlite" { 2 } else { 1 };
    let posts: Vec<Entry> = published(Kind::Post).in_category("news").limit(10).get().await?;
    ran_by("a category's posts", of_a_page);
    published(Kind::Post).tagged("rust").limit(10).get().await?;
    ran_by("a tag's posts", of_a_page);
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

/// A list, a menu and a sitemap take the entries in brief: the same ones, by as many statements, none of which asks for a body.
#[laravel::test(app = create)]
async fn a_list_in_brief_is_the_same_list_without_the_bodies(app: Application) -> laravel::Result<()> {
    site(&app).await?;
    let mut close_by = titled("Close by").await?;
    update!(close_by {
        excerpt: "Around the <corner>",
        featured_media: 12
    })
    .await?;
    let above = plant(
        Kind::Page,
        &named("Eve").await?,
        "Above",
        Status::Publish,
        moment("2026-12-01T08:00:00Z"),
    )
    .await?;
    let mut under = plant(
        Kind::Page,
        &named("Eve").await?,
        "Under",
        Status::Publish,
        moment("2026-12-02T08:00:00Z"),
    )
    .await?;
    update!(under {
        parent_id: above.id,
        menu_order: 3
    })
    .await?;
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(query.sql.clone());
    });

    let posts = || published(Kind::Post);
    let lists: [(&str, Published, usize); 8] = [
        ("the posts", posts(), 5),
        ("the pages", published(Kind::Page), 2),
        ("the second page of them", posts().offset(2).limit(2), 2),
        ("a category's", posts().in_category("news"), 4),
        ("a tag's", posts().tagged("web-dev").in_category("news"), 1),
        (
            "an author's",
            posts().filter(Entry::author_id.eq(close_by.author_id)),
            5,
        ),
        ("nobody's", posts().filter(Entry::author_id.eq(987_654)), 0),
        ("a category's that isn't there", posts().in_category("News"), 0),
    ];
    let ran = || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner));
    for (which, list, many) in lists {
        ran();
        let whole = list.clone().get().await?;
        let statements = ran().len();
        let brief = list.in_brief().await?;
        let ran = ran();
        assert_eq!(ran.len(), statements, "{which} ran:\n  {}", ran.join("\n  "));
        let asked_for: Vec<&str> = ran.iter().filter_map(|sql| Some(sql.split_once(" from ")?.0)).collect();
        assert!(
            asked_for.last().is_some_and(|asked| asked.contains("excerpt")),
            "{asked_for:?}"
        );
        for asked in asked_for {
            assert!(!asked.contains("body"), "{which} read the bodies: {asked}");
        }
        assert_eq!(whole.len(), many, "{which}");
        assert_eq!(brief.len(), many, "{which}");
        for (brief, entry) in brief.into_iter().zip(whole) {
            // Each of its fields by name: a new one is held against the entry's own too, and none is a body.
            let Brief {
                id,
                kind,
                title,
                public_slug,
                excerpt,
                author_id,
                parent_id,
                menu_order,
                featured_media,
                published_at,
                updated_at,
            } = brief;
            assert_eq!((id, kind, title), (entry.id, entry.kind, entry.title), "{which}");
            assert_eq!(
                (Some(public_slug), excerpt),
                (entry.public_slug, entry.excerpt),
                "{which}"
            );
            assert_eq!(
                (author_id, parent_id, menu_order, featured_media),
                (entry.author_id, entry.parent_id, entry.menu_order, entry.featured_media),
                "{which}"
            );
            assert_eq!(
                (published_at, updated_at),
                (entry.published_at, entry.updated_at),
                "{which}"
            );
        }
    }

    // As a template or a feed is handed it.
    let list = posts().in_category("local-b").in_brief().await?;
    let sent = serde_json::to_value(&list).expect("text and numbers");
    assert_eq!(sent[2]["title"], "Close by");
    assert_eq!(sent[2]["kind"], "post");
    assert_eq!(sent[2]["public_slug"], "close-by");
    assert_eq!(sent[2]["featured_media"], 12);
    assert_eq!(sent[2].get("body"), None);
    // What the list is filed under, by its keys.
    let ids: Vec<i64> = list.iter().map(|post| post.id).collect();
    let whole = posts().in_category("local-b").get().await?;
    assert_eq!(filed_by_key(&ids).await?, filed(&whole).await?);
    assert_eq!(filed_by_key(&ids).await?.len(), 3);
    assert_eq!(filed_by_key(&[987_654, 987_654]).await?, BTreeMap::new());
    assert_eq!(filed_by_key(&[]).await?, BTreeMap::new());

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

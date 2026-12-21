//! Slugs: made from the title, held to lowercase letters, digits and hyphens, and never shared
//! by two entries of one kind.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};

async fn added(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    title: &str,
    slug: &str,
) -> laravel::Result<Entry> {
    let before: Vec<i64> = Entry::query().pluck(Entry::id).await?;
    add(
        app,
        session,
        screen,
        &[("title", title), ("slug", slug), ("status", "draft")],
    )
    .await
    .assert_redirect_to(format!("/admin/{screen}"));

    Ok(Entry::query()
        .filter(Entry::id.is_not_in(before))
        .first()
        .await?
        .expect("an entry was added"))
}

fn is_a_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 200
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[laravel::test(app = create)]
async fn a_slug_is_made_from_the_title_and_is_plain(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;

    for (title, slug) in [
        ("Hello World", "hello-world"),
        ("  Hello,   World! / ?#&=  ", "hello-world-2"),
        ("HELLO WORLD", "hello-world-3"),
        ("Crème brûlée à la carte", "creme-brulee-a-la-carte"),
        ("Straße & Größe", "strasse-grosse"),
        ("Привет, мир", "privet-mir"),
        ("2026: a year", "2026-a-year"),
        // Punctuation is dropped, as Laravel's own slugs drop it: no dot and no slash is left.
        ("../../etc/passwd", "etcpasswd"),
        ("<b>Bold</b> & \"quoted\"", "bboldb-quoted"),
        // Nothing a slug can be made of: the kind's own name stands in.
        // A picture is written out as its name.
        ("🚀🚀", "rocket-rocket"),
        ("!!!", "post"),
        ("***", "post-2"),
        ("— – —", "post-3"),
    ] {
        let entry = added(&app, &eves, "posts", title, "").await?;
        assert_eq!(entry.slug, slug, "{title:?}");
        assert!(is_a_slug(&entry.slug), "{title:?} gave {:?}", entry.slug);
    }
    // A title in a script with no Latin letters still gets a slug of its own, in plain letters.
    for title in [
        "你好，世界",
        "مرحبا بالعالم",
        "こんにちは",
        "Γειά σου Κόσμε",
        "שלום עולם",
    ] {
        let entry = added(&app, &eves, "posts", title, "").await?;
        assert!(is_a_slug(&entry.slug), "{title:?} gave {:?}", entry.slug);
        assert_eq!(entry.title, title);
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_typed_slug_is_held_to_the_same_rule_and_stays_through_a_new_title(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;

    let entry = added(&app, &eves, "posts", "About us", "  Our Team & Friends!  ").await?;
    assert_eq!(entry.slug, "our-team-friends");
    for (typed, slug) in [
        ("UPPER", "upper"),
        ("a/b/../c", "abc"),
        ("with space", "with-space"),
        ("café", "cafe"),
        ("%2e%2e%2f", "2e2e2f"),
        ("under_score", "under-score"),
    ] {
        let entry = added(&app, &eves, "posts", "Typed", typed).await?;
        assert_eq!(entry.slug, slug, "{typed:?}");
    }

    // A new title leaves the slug as it is: the address people have doesn't move.
    let edit = format!("/admin/posts/{}/edit", entry.id);
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[("title", "Renamed"), ("slug", "our-team-friends"), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    let now = stored(entry.id).await?.unwrap();
    assert_eq!((now.title.as_str(), now.slug.as_str()), ("Renamed", "our-team-friends"));
    // Emptied, it is made again from the title as it is now.
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[("title", "Renamed"), ("slug", ""), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(stored(entry.id).await?.unwrap().slug, "renamed");
    // Saved again under its own slug, it keeps it and gets no number.
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[("title", "Renamed"), ("slug", "renamed"), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[("title", "Renamed"), ("slug", "Renamed"), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(stored(entry.id).await?.unwrap().slug, "renamed");
    // Changed to one that another entry has, it gets the next free number.
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[("title", "Renamed"), ("slug", "upper"), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(stored(entry.id).await?.unwrap().slug, "upper-2");

    Ok(())
}

#[laravel::test(app = create)]
async fn two_entries_of_one_kind_never_share_a_slug(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;

    let slugs = async |screen: &str, count: usize| -> laravel::Result<Vec<String>> {
        let mut slugs = Vec::new();
        for _ in 0..count {
            slugs.push(added(&app, &eves, screen, "Same title", "").await?.slug);
        }
        Ok(slugs)
    };
    assert_eq!(
        slugs("posts", 4).await?,
        ["same-title", "same-title-2", "same-title-3", "same-title-4"]
    );
    // A page and a post may share one: each kind has its own addresses.
    assert_eq!(slugs("pages", 2).await?, ["same-title", "same-title-2"]);

    // A gap is filled, and a slug that only starts the same is no obstacle.
    let second = Entry::query()
        .filter(Entry::slug.eq("same-title-2") & Entry::kind.eq(Kind::Post))
        .first()
        .await?
        .unwrap();
    bulk(&app, &eves, "posts", "trash", &[second.id]).await;
    // In the Trash an entry keeps its slug, so that restoring it never has to change it.
    assert_eq!(
        added(&app, &eves, "posts", "Same title", "").await?.slug,
        "same-title-5"
    );
    bulk(&app, &eves, "posts", "delete", &[second.id]).await;
    assert_eq!(
        added(&app, &eves, "posts", "Same title", "").await?.slug,
        "same-title-2"
    );
    assert_eq!(
        added(&app, &eves, "posts", "Same title again", "").await?.slug,
        "same-title-again"
    );

    // Two long titles that differ only past where a slug is cut still get slugs of their own.
    let long = "word ".repeat(50);
    let (one, two) = (
        added(&app, &eves, "posts", long.trim(), "").await?,
        added(&app, &eves, "posts", &format!("{long}x"), "").await?,
    );
    assert!(is_a_slug(&one.slug) && is_a_slug(&two.slug));
    assert_ne!(one.slug, two.slug);
    assert_eq!(two.slug, format!("{}-2", one.slug));

    // The table itself refuses a second row with a slug that is taken, whoever writes it.
    let duplicate = db::table(TABLE)
        .insert(values! {
            "type": "post",
            title: "Planted",
            slug: "same-title",
            body: "",
            excerpt: "",
            status: "draft",
            author_id: eve.id,
            menu_order: 0,
            published_at: moment("2026-12-01T00:00:00Z"),
            month: 202_612,
        })
        .await;
    assert!(duplicate.is_err_and(|error| db::is_unique_violation(&error)));

    Ok(())
}

/// However many entries share a title, the next one costs the same queries: the taken slugs
/// are asked for once, and past the numbers tried the slug ends in something no other save has.
#[laravel::test(app = create)]
async fn a_slug_costs_the_same_however_many_share_the_title(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(query.sql.clone());
    });
    let cost = async || -> laravel::Result<(usize, String)> {
        ran.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let entry = added(&app, &eves, "posts", "Popular", "").await?;
        let queries = ran.lock().unwrap_or_else(PoisonError::into_inner).len();
        Ok((queries, entry.slug))
    };

    let (first, slug) = cost().await?;
    assert_eq!(slug, "popular");
    let mut slugs = vec![slug];
    for number in 2..=30 {
        // The clock moves on between saves, as it does between two people's.
        app.travel(1.second());
        let (queries, slug) = cost().await?;
        assert_eq!(
            queries, first,
            "entry {number} ran {queries} queries where the first ran {first}"
        );
        assert!(is_a_slug(&slug) && slug.starts_with("popular"), "{slug}");
        slugs.push(slug);
    }
    assert_eq!(slugs[20], "popular-21");
    assert!(slugs[21].len() > "popular-21".len(), "{}", slugs[21]);
    let distinct: std::collections::BTreeSet<&String> = slugs.iter().collect();
    assert_eq!(distinct.len(), 30);
    assert_eq!(Entry::query().filter(Entry::title.eq("Popular")).count().await?, 30);

    Ok(())
}

/// An entry that something else stored under a slug this package wouldn't make still opens, and
/// saves under that slug while the form leaves it alone.
#[laravel::test(app = create)]
async fn a_slug_stored_otherwise_is_left_as_it_is_until_it_is_changed(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let entry = plant(
        Kind::Post,
        &eve,
        "Imported",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    db::table(TABLE)
        .filter(db::col("id").eq(entry.id))
        .update(values! { slug: "Old_Style.Slug" })
        .await?;
    let edit = format!("/admin/posts/{}/edit", entry.id);

    assert_eq!(page(&app, &eves, &edit).await["values"]["slug"], "Old_Style.Slug");
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[
            ("title", "Imported, mended"),
            ("slug", "Old_Style.Slug"),
            ("status", "draft"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    let now = stored(entry.id).await?.unwrap();
    assert_eq!(
        (now.title.as_str(), now.slug.as_str()),
        ("Imported, mended", "Old_Style.Slug")
    );
    // Changed, it is held to the rule.
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[
            ("title", "Imported, mended"),
            ("slug", "Old_Style.Slugs"),
            ("status", "draft"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(stored(entry.id).await?.unwrap().slug, "old-styleslugs");

    Ok(())
}

/// A slug-maker of the application's own, which hands back text no address should carry.
#[derive(Debug)]
struct Careless;

impl spatie_sluggable::SlugGenerator for Careless {
    fn generate(
        &self,
        input: spatie_sluggable::Generation,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<String>> + Send + '_>> {
        Box::pin(async move { Ok(format!("../{}/<b>UPPER case</b>?x=1#top%2e", input.source)) })
    }
}

fn with_a_careless_generator() -> Application {
    bare()
        .with_config(|config, _| {
            config.set(spatie_sluggable::Config {
                generator: std::sync::Arc::new(Careless),
                ..spatie_sluggable::Config::default()
            });
        })
        .create()
}

/// Spatie's sluggable package lets an application replace what makes a slug. Whatever it puts
/// there, what this package stores is lowercase letters, digits and hyphens.
#[laravel::test(app = with_a_careless_generator)]
async fn a_slug_is_plain_whatever_makes_it(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;

    let entry = added(&app, &eves, "posts", "Any Title", "").await?;
    assert_eq!(entry.slug, "any-title-b-upper-case-b-x-1-top-2e");
    assert!(is_a_slug(&entry.slug));
    let typed = added(&app, &eves, "posts", "Any Title", "Typed/Slug").await?;
    assert_eq!(typed.slug, "typed-slug-b-upper-case-b-x-1-top-2e");
    // And two entries still never share one.
    let again = added(&app, &eves, "posts", "Any Title", "").await?;
    assert_eq!(again.slug, "any-title-b-upper-case-b-x-1-top-2e-2");

    Ok(())
}

//! Slugs: made from the title, held to lowercase letters, digits and hyphens, and never shared
//! by two published entries of one kind. What isn't public takes no slug from anyone.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};

/// Adds an entry as a draft and returns it.
async fn added(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    title: &str,
    slug: &str,
) -> laravel::Result<Entry> {
    added_as(app, session, screen, title, slug, "draft").await
}

/// Adds a published entry and returns it.
async fn published(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    title: &str,
    slug: &str,
) -> laravel::Result<Entry> {
    added_as(app, session, screen, title, slug, "publish").await
}

async fn added_as(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    title: &str,
    slug: &str,
    status: &str,
) -> laravel::Result<Entry> {
    let before: Vec<i64> = Entry::query().pluck(Entry::id).await?;
    add(
        app,
        session,
        screen,
        &[("title", title), ("slug", slug), ("status", status)],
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
        let entry = published(&app, &eves, "posts", title, "").await?;
        assert_eq!(entry.slug, slug, "{title:?}");
        assert_eq!(entry.public_slug.as_deref(), Some(slug), "{title:?}");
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
        let entry = published(&app, &eves, "posts", title, "").await?;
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
    // Changed to one that another draft has, it takes it: a draft has no address yet.
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[("title", "Renamed"), ("slug", "upper"), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    let now = stored(entry.id).await?.unwrap();
    assert_eq!((now.slug.as_str(), now.public_slug), ("upper", None));

    Ok(())
}

/// A slug that a person typed is taken whole or refused: it is never cut without a word.
#[laravel::test(app = create)]
async fn a_typed_slug_longer_than_the_column_is_refused_not_cut(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let direct = async |slug: &str, status: &str| {
        app.post("/admin/direct/posts")
            .with_cookies_from(&eves)
            .form(common::form(&[("title", "Long"), ("slug", slug), ("status", status)]))
            .await
            .text()
    };

    // Two hundred characters are a slug, and are stored as typed.
    let longest = "a".repeat(200);
    assert_eq!(added(&app, &eves, "posts", "Long", &longest).await?.slug, longest);
    // One more is refused by the admin's form and by the resource itself, and nothing is added.
    let too_long = "a".repeat(201);
    let refused = add(
        &app,
        &eves,
        "posts",
        &[("title", "Long"), ("slug", &too_long), ("status", "draft")],
    )
    .await;
    refused.assert_redirect_to("/admin/posts/new");
    assert!(errors(&app, &refused, "/admin/posts/new").await["slug"].is_string());
    let answer = direct(&too_long, "draft").await;
    assert!(
        answer.starts_with("refused") && answer.contains("at most 200 characters"),
        "{answer}"
    );
    // Text that makes a slug longer than itself is judged by the slug it makes.
    let answer = direct(&"щ".repeat(60), "draft").await;
    assert!(
        answer.starts_with("refused") && answer.contains("at most 200 characters"),
        "{answer}"
    );
    assert_eq!(Entry::query().filter(Entry::title.eq("Long")).count().await?, 1);

    // Published, the longest slug is its address. A second entry under it can't be given a
    // number that fits, and is told so; a shorter slug gets its number.
    assert!(direct(&longest, "publish").await.starts_with("added"));
    let answer = direct(&longest, "publish").await;
    assert!(
        answer.starts_with("refused") && answer.contains("too long to be given a number"),
        "{answer}"
    );
    let shorter = "b".repeat(198);
    assert!(direct(&shorter, "publish").await.starts_with("added"));
    assert!(direct(&shorter, "publish").await.starts_with("added"));
    let slugs: Vec<String> = Entry::query()
        .filter(Entry::status.eq(Status::Publish))
        .order_by(Entry::id.asc())
        .pluck(Entry::slug)
        .await?;
    assert_eq!(slugs, [longest, shorter.clone(), format!("{shorter}-2")]);
    // A title of any length makes a slug with room for its number.
    let made = published(&app, &eves, "posts", &"c".repeat(250), "").await?;
    assert_eq!(made.slug.len(), 186);

    Ok(())
}

/// What the reviewer showed: a contributor's drafts took a slug and its numbers, and the
/// editor's published post came out under a slug nobody could read. And a draft asked for under
/// a hidden entry's slug got a number that said how many there are.
#[laravel::test(app = create)]
async fn what_is_not_public_takes_no_slug_from_anyone_and_tells_nothing(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let people = people().await?;
    let (eves, cys) = (enter(&app, "Eve").await, enter(&app, "Cy").await);

    // A contributor's drafts, entries handed in for review, and entries in the Trash.
    let mut theirs = Vec::new();
    for _ in 0..25 {
        theirs.push(added(&app, &cys, "posts", "Spring Sale", "").await?);
    }
    assert!(
        theirs
            .iter()
            .all(|entry| entry.slug == "spring-sale" && entry.public_slug.is_none())
    );
    add(&app, &cys, "posts", &[("title", "Spring Sale"), ("status", "pending")])
        .await
        .assert_redirect();
    bulk(&app, &cys, "posts", "trash", &[theirs[0].id, theirs[1].id]).await;
    // The editor's post is published under the slug all the same.
    let sale = published(&app, &eves, "posts", "Spring Sale", "").await?;
    assert_eq!(sale.slug, "spring-sale");
    assert_eq!(sale.public_slug.as_deref(), Some("spring-sale"));

    // Entries the contributor isn't shown: the editor's drafts, and one scheduled for later.
    for _ in 0..3 {
        added(&app, &eves, "posts", "Secret plan", "").await?;
    }
    plant(
        Kind::Post,
        &people.editor,
        "Launch",
        Status::Publish,
        moment("2027-03-01T00:00:00Z"),
    )
    .await?;
    // A draft asked for under their slugs gets the slug as asked: nothing says they exist.
    for (title, slug) in [("Secret plan", "secret-plan"), ("Launch", "launch")] {
        let asked = added(&app, &cys, "posts", title, "").await?;
        assert_eq!(asked.slug, slug);
        let typed = added(&app, &cys, "posts", "Mine", slug).await?;
        assert_eq!(typed.slug, slug);
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn two_published_entries_of_one_kind_never_share_a_slug(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;

    let slugs = async |screen: &str, count: usize| -> laravel::Result<Vec<String>> {
        let mut slugs = Vec::new();
        for _ in 0..count {
            slugs.push(published(&app, &eves, screen, "Same title", "").await?.slug);
        }
        Ok(slugs)
    };
    assert_eq!(
        slugs("posts", 4).await?,
        ["same-title", "same-title-2", "same-title-3", "same-title-4"]
    );
    // A page and a post may share one: each kind has its own addresses.
    assert_eq!(slugs("pages", 2).await?, ["same-title", "same-title-2"]);
    // A scheduled entry is as good as published: it has its address already.
    add(
        &app,
        &eves,
        "posts",
        &[
            ("title", "Same title"),
            ("status", "publish"),
            ("published_at", "2027-01-01T09:00"),
        ],
    )
    .await
    .assert_redirect();
    let scheduled = Entry::query()
        .filter(Entry::published_at.gt(moment("2026-12-31T00:00:00Z")))
        .first()
        .await?
        .unwrap();
    assert_eq!(scheduled.public_slug.as_deref(), Some("same-title-5"));

    let second = Entry::query()
        .filter(Entry::public_slug.eq("same-title-2") & Entry::kind.eq(Kind::Post))
        .first()
        .await?
        .unwrap();
    let edit = format!("/admin/posts/{}/edit", second.id);
    // Saved again as it is, a published entry keeps its slug and gets no number.
    save(
        &app,
        &eves,
        "posts",
        second.id,
        &[("title", "Same title"), ("slug", "same-title-2"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(stored(second.id).await?.unwrap().slug, "same-title-2");
    // Its slug changed to one another published entry has, it gets the next that is free.
    save(
        &app,
        &eves,
        "posts",
        second.id,
        &[("title", "Same title"), ("slug", "same-title-3"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(&edit);
    let now = stored(second.id).await?.unwrap();
    assert_eq!(
        (now.slug.as_str(), now.public_slug.as_deref()),
        ("same-title-3-2", Some("same-title-3-2"))
    );
    // Taken back to a draft, it keeps the slug it asked for and gives up its address.
    save(
        &app,
        &eves,
        "posts",
        second.id,
        &[("title", "Same title"), ("slug", "same-title-2"), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    let now = stored(second.id).await?.unwrap();
    assert_eq!((now.slug.as_str(), now.public_slug), ("same-title-2", None));
    assert_eq!(
        published(&app, &eves, "posts", "Same title", "").await?.slug,
        "same-title-2",
        "a gap is filled"
    );
    // Published again, the draft finds its slug taken, and is given the next.
    save(
        &app,
        &eves,
        "posts",
        second.id,
        &[("title", "Same title"), ("slug", "same-title-2"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(&edit);
    let now = stored(second.id).await?.unwrap();
    assert_eq!(
        (now.slug.as_str(), now.public_slug.as_deref()),
        ("same-title-2-2", Some("same-title-2-2"))
    );

    // Moved to the Trash, a published entry frees its slug at once, as in WordPress.
    let first = Entry::query()
        .filter(Entry::public_slug.eq("same-title") & Entry::kind.eq(Kind::Post))
        .first()
        .await?
        .unwrap();
    bulk(&app, &eves, "posts", "trash", &[first.id]).await;
    let binned = stored(first.id).await?.unwrap();
    assert_eq!((binned.slug.as_str(), binned.public_slug), ("same-title", None));
    assert_eq!(
        published(&app, &eves, "posts", "Same title", "").await?.slug,
        "same-title"
    );
    // Restored, it is a draft, and takes nothing back.
    bulk(&app, &eves, "posts", "restore", &[first.id]).await;
    let restored = stored(first.id).await?.unwrap();
    assert_eq!(
        (restored.status, restored.slug.as_str(), restored.public_slug),
        (Status::Draft, "same-title", None)
    );
    assert_eq!(
        published(&app, &eves, "posts", "Same title again", "").await?.slug,
        "same-title-again",
        "a slug that only starts the same is no obstacle"
    );

    // Two long titles that differ only past where a slug is cut still get slugs of their own.
    let long = "word ".repeat(50);
    let (one, two) = (
        published(&app, &eves, "posts", long.trim(), "").await?,
        published(&app, &eves, "posts", &format!("{long}x"), "").await?,
    );
    assert!(is_a_slug(&one.slug) && is_a_slug(&two.slug));
    assert_ne!(one.slug, two.slug);
    assert_eq!(two.slug, format!("{}-2", one.slug));

    Ok(())
}

/// The table itself refuses a second published row under a slug, whoever writes it and on every
/// database, and holds any number of rows that have no public slug.
#[laravel::test(app = create)]
async fn the_table_refuses_a_second_public_slug_and_any_number_of_private_ones(
    app: Application,
) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let at = moment("2026-12-01T00:00:00Z");
    let row = async |kind: &str, slug: &str, public: Option<&str>| {
        db::table(TABLE)
            .insert(values! {
                "type": kind,
                title: "Planted",
                slug: slug,
                public_slug: public,
                body: "",
                excerpt: "",
                status: if public.is_some() { "publish" } else { "draft" },
                author_id: eve.id,
                menu_order: 0,
                published_at: at,
                month: 202_612,
            })
            .await
    };

    row("post", "taken", Some("taken")).await?;
    let second = row("post", "taken", Some("taken")).await;
    assert!(second.is_err_and(|error| db::is_unique_violation(&error)));
    row("page", "taken", Some("taken")).await?;
    for _ in 0..3 {
        row("post", "taken", None).await?;
    }
    assert_eq!(Entry::query().filter(Entry::slug.eq("taken")).count().await?, 5);
    // A row written through the model gets its public slug with its status, and is refused
    // the same way.
    plant(Kind::Post, &eve, "By the model", Status::Publish, at).await?;
    let again = plant(Kind::Post, &eve, "By the model", Status::Publish, at).await;
    assert!(again.is_err_and(|error| db::is_unique_violation(&error)));
    let draft = plant(Kind::Post, &eve, "By the model", Status::Draft, at).await?;
    assert_eq!(draft.public_slug, None);
    assert!(app.get("/").await.status().as_u16() < 500);

    Ok(())
}

/// Which slugs are taken is the database's to say, comparing them its own way, which is how its
/// unique index will hold them apart. MySQL and MariaDB hold `Hello` and `héllo` against
/// `hello`, so a slug that something else stored with a capital or an accent is taken there, and
/// free on PostgreSQL and SQLite, which tell the spellings apart.
///
/// What the second review showed on MySQL and MariaDB: a stored `pub-accént-x` passed here for
/// free against `pub-accent-x`, the index refused the save, and the person was told to save
/// again, every time. The first save is now given the number.
#[laravel::test(app = create)]
async fn a_slug_another_spelling_holds_is_taken_where_the_database_says_so(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let folds = ["mysql", "mariadb"].contains(&driver().as_str());
    let at = moment("2026-12-01T00:00:00Z");
    for (number, (stored_as, typed)) in [
        ("Hello", "hello"),
        ("pub-accént-x", "pub-accent-x"),
        ("ÜBER-uns", "uber-uns"),
        ("straße", "strasse"),
    ]
    .into_iter()
    .enumerate()
    {
        let imported = plant(Kind::Post, &eve, &format!("Imported {number}"), Status::Publish, at).await?;
        db::table(TABLE)
            .filter(db::col("id").eq(imported.id))
            .update(values! { slug: stored_as, public_slug: stored_as })
            .await?;
        // Whether this database holds the two for one slug: asked of it, in a comparison of the
        // column with the typed slug, and nowhere decided here.
        let one_slug = db::table(TABLE)
            .filter(db::col("type").eq("post") & db::col("public_slug").eq(typed))
            .count()
            .await?
            == 1;
        if stored_as != "straße" {
            assert_eq!(one_slug, folds, "{stored_as:?} against {typed:?}");
        }
        let wanted = if one_slug {
            format!("{typed}-2")
        } else {
            typed.to_owned()
        };

        // Published at once: saved the first time, under the next slug that is free.
        let entry = published(&app, &eves, "posts", &format!("New {number}"), typed).await?;
        assert_eq!(entry.public_slug.as_deref(), Some(wanted.as_str()), "{stored_as:?}");
        // And from a draft's form, which keeps the slug its author asked for until then.
        let draft = added(&app, &eves, "posts", &format!("Draft {number}"), typed).await?;
        assert_eq!((draft.slug.as_str(), draft.public_slug.as_deref()), (typed, None));
        let edit = format!("/admin/posts/{}/edit", draft.id);
        let saved = save(
            &app,
            &eves,
            "posts",
            draft.id,
            &[("title", &draft.title), ("slug", typed), ("status", "publish")],
        )
        .await;
        saved.assert_redirect_to(&edit);
        assert_eq!(notice(&app, &saved, &edit).await["kind"], "success", "{stored_as:?}");
        let next = if one_slug {
            format!("{typed}-3")
        } else {
            format!("{typed}-2")
        };
        assert_eq!(
            stored(draft.id).await?.unwrap().public_slug.as_deref(),
            Some(next.as_str()),
            "{stored_as:?}"
        );
    }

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
        let entry = published(&app, &eves, "posts", "Popular", "").await?;
        let queries = ran.lock().unwrap_or_else(PoisonError::into_inner).len();
        Ok((queries, entry.slug))
    };

    // A site's first post makes the category it is under.
    published(&app, &eves, "posts", "First of all", "").await?;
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
    // A draft asks nothing about slugs: one query fewer than an entry that is published.
    ran.lock().unwrap_or_else(PoisonError::into_inner).clear();
    assert_eq!(added(&app, &eves, "posts", "Popular", "").await?.slug, "popular");
    assert_eq!(ran.lock().unwrap_or_else(PoisonError::into_inner).len(), first - 1);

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
    // Left alone and published, the stored slug becomes the entry's address as it is.
    db::table(TABLE)
        .filter(db::col("id").eq(entry.id))
        .update(values! { slug: "Old_Style.Slug" })
        .await?;
    save(
        &app,
        &eves,
        "posts",
        entry.id,
        &[
            ("title", "Imported, mended"),
            ("slug", "Old_Style.Slug"),
            ("status", "publish"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    let now = stored(entry.id).await?.unwrap();
    assert_eq!(now.public_slug.as_deref(), Some("Old_Style.Slug"));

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

    let entry = published(&app, &eves, "posts", "Any Title", "").await?;
    assert_eq!(entry.slug, "any-title-b-upper-case-b-x-1-top-2e");
    assert!(is_a_slug(&entry.slug));
    let typed = added(&app, &eves, "posts", "Any Title", "Typed/Slug").await?;
    assert_eq!(typed.slug, "typed-slug-b-upper-case-b-x-1-top-2e");
    // And two published entries still never share one.
    let again = published(&app, &eves, "posts", "Any Title", "").await?;
    assert_eq!(again.slug, "any-title-b-upper-case-b-x-1-top-2e-2");

    Ok(())
}

/// The slug field's help, as the edit form of `id` shows it.
async fn slug_help(app: &Application, session: &TestResponse, id: i64) -> String {
    let props = page(app, session, &format!("/admin/posts/{id}/edit")).await;
    props["fields"]
        .as_array()
        .expect("a form has fields")
        .iter()
        .find(|field| field["key"] == "slug")
        .and_then(|field| field["help"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// A published entry's address is its public slug, and a save that leaves the slug field as it
/// is shown never moves it. An import may store a public slug that is not the entry's slug:
/// mending a typo in such an entry's title left the old address answering nothing. The form
/// says where the entry is, and the address moves when the person changes the slug, and only
/// then.
#[laravel::test(app = create)]
async fn a_published_entry_keeps_its_address_until_its_slug_is_changed(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let address = async |id: i64| -> laravel::Result<(String, Option<String>)> {
        let now = stored(id).await?.unwrap();
        Ok((now.slug, now.public_slug))
    };

    // An imported row: published at one name, with another in its slug.
    let imported = plant(Kind::Post, &eve, "Imprted", Status::Publish, at).await?;
    db::table(TABLE)
        .filter(db::col("id").eq(imported.id))
        .update(values! { slug: "asked-for", public_slug: "given-address" })
        .await?;
    let edit = format!("/admin/posts/{}/edit", imported.id);
    // The form shows the slug, and says where the entry is published.
    let help = slug_help(&app, &eves, imported.id).await;
    assert!(help.contains("published under the slug given-address"), "{help}");
    // A typo mended in the title, everything else as the form showed it.
    for status in ["publish", "publish"] {
        save(
            &app,
            &eves,
            "posts",
            imported.id,
            &[("title", "Imported"), ("slug", "asked-for"), ("status", status)],
        )
        .await
        .assert_redirect_to(&edit);
        assert_eq!(
            address(imported.id).await?,
            ("asked-for".to_owned(), Some("given-address".to_owned()))
        );
        assert_eq!(
            otwdesign_content::find_published(Kind::Post, "given-address")
                .await?
                .map(|entry| entry.title)
                .as_deref(),
            Some("Imported")
        );
    }
    // The slug changed: the entry moves to it, and the form has nothing more to say.
    save(
        &app,
        &eves,
        "posts",
        imported.id,
        &[("title", "Imported"), ("slug", "moved-here"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(
        address(imported.id).await?,
        ("moved-here".to_owned(), Some("moved-here".to_owned()))
    );
    assert!(!slug_help(&app, &eves, imported.id).await.contains("given-address"));

    // An address something else stored in a spelling of its own stays as it is, too.
    db::table(TABLE)
        .filter(db::col("id").eq(imported.id))
        .update(values! { slug: "asked-for", public_slug: "Given <b>Address</b>" })
        .await?;
    save(
        &app,
        &eves,
        "posts",
        imported.id,
        &[
            ("title", "Imported again"),
            ("slug", "asked-for"),
            ("status", "publish"),
        ],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(
        address(imported.id).await?,
        ("asked-for".to_owned(), Some("Given <b>Address</b>".to_owned()))
    );
    // Taken back to a draft it has no address, and published again it gets one from its slug.
    for (status, public) in [("draft", None), ("publish", Some("asked-for"))] {
        save(
            &app,
            &eves,
            "posts",
            imported.id,
            &[("title", "Imported again"), ("slug", "asked-for"), ("status", status)],
        )
        .await
        .assert_redirect_to(&edit);
        assert_eq!(
            address(imported.id).await?,
            ("asked-for".to_owned(), public.map(str::to_owned))
        );
    }

    // An entry the package numbered keeps its number when the first of the name has gone to
    // the Trash and its own title is mended.
    let first = published(&app, &eves, "posts", "Sale", "").await?;
    let second = published(&app, &eves, "posts", "Sale", "").await?;
    assert_eq!(second.public_slug.as_deref(), Some("sale-2"));
    bulk(&app, &eves, "posts", "trash", &[first.id]).await;
    assert_eq!(stored(first.id).await?.unwrap().public_slug, None);
    save(
        &app,
        &eves,
        "posts",
        second.id,
        &[("title", "Sale, mended"), ("slug", "sale-2"), ("status", "publish")],
    )
    .await
    .assert_redirect_to(format!("/admin/posts/{}/edit", second.id));
    assert_eq!(
        address(second.id).await?,
        ("sale-2".to_owned(), Some("sale-2".to_owned()))
    );
    // Its slug is its address, so its form says nothing of another.
    let help = slug_help(&app, &eves, second.id).await;
    assert!(!help.is_empty() && !help.contains("published under"), "{help}");

    Ok(())
}

/// A stored slug that is empty, which an import can leave, is made from the title when the
/// entry is saved, as a slug left empty is everywhere. Kept as it was, it published a draft at
/// no address at all: the public slug was empty too, and the example's home page linked to
/// nothing (the fourth review).
#[laravel::test(app = create)]
async fn a_stored_slug_that_is_empty_is_made_from_the_title(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let address = async |id: i64| -> laravel::Result<(String, Option<String>)> {
        let now = stored(id).await?.unwrap();
        Ok((now.slug, now.public_slug))
    };
    let left_with = async |id: i64, public: Option<&str>| {
        db::table(TABLE)
            .filter(db::col("id").eq(id))
            .update(values! { slug: "", public_slug: public })
            .await
    };
    let saved_as_shown = async |id: i64, title: &str, status: &str| {
        save(
            &app,
            &eves,
            "posts",
            id,
            &[("title", title), ("slug", ""), ("status", status)],
        )
        .await
        .assert_redirect_to(format!("/admin/posts/{id}/edit"));
    };

    // An import's draft with no slug, published with its form as it is shown.
    let first = plant(Kind::Post, &eve, "An imported draft", Status::Draft, at).await?;
    left_with(first.id, None).await?;
    saved_as_shown(first.id, "An imported draft", "publish").await;
    let made = "an-imported-draft".to_owned();
    assert_eq!(address(first.id).await?, (made.clone(), Some(made.clone())));
    assert!(otwdesign_content::find_published(Kind::Post, &made).await?.is_some());
    assert!(otwdesign_content::find_published(Kind::Post, "").await?.is_none());
    // The second such entry of the same title gets the next address, and not the empty one's
    // number.
    let second = plant(Kind::Post, &eve, "An imported draft", Status::Draft, at).await?;
    left_with(second.id, None).await?;
    saved_as_shown(second.id, "An imported draft", "publish").await;
    assert_eq!(
        address(second.id).await?,
        (format!("{made}-2"), Some(format!("{made}-2")))
    );
    // Saved as a draft it gets its slug too, and no address.
    let third = plant(Kind::Post, &eve, "Still a draft", Status::Draft, at).await?;
    left_with(third.id, None).await?;
    saved_as_shown(third.id, "Still a draft", "draft").await;
    assert_eq!(address(third.id).await?, ("still-a-draft".to_owned(), None));
    // An entry that was published at no address, as 0.1.0 left one, is given one by its save.
    let nowhere = plant(Kind::Post, &eve, "Published nowhere", Status::Publish, at).await?;
    left_with(nowhere.id, Some("")).await?;
    saved_as_shown(nowhere.id, "Published nowhere", "publish").await;
    assert_eq!(
        address(nowhere.id).await?,
        ("published-nowhere".to_owned(), Some("published-nowhere".to_owned()))
    );
    // The one empty slug that is kept: a published row whose address is not its slug, which an
    // import can store, stays at its address when its form is saved as shown.
    let elsewhere = plant(Kind::Post, &eve, "Published elsewhere", Status::Publish, at).await?;
    left_with(elsewhere.id, Some("given-address")).await?;
    saved_as_shown(elsewhere.id, "Published elsewhere", "publish").await;
    assert_eq!(
        address(elsewhere.id).await?,
        (String::new(), Some("given-address".to_owned()))
    );

    Ok(())
}

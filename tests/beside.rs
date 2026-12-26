//! What else in the application does with categories and tags, through Spatie's package or by a query, beside
//! what is done here: none of it is refused or held up, and none of it leaves something here that is no
//! longer so.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, col, values};
use laravel::event::Event;
use laravel::model::{Created, Deleted};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TermKind, categories, find_term, published, tags};
use serde_json::{Value, json};
use spatie_tags::{HasTags, Tag, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";
const TAG: &str = "content_tag";
const CATEGORY: &str = "content_category";

/// The kind and the slug this package keeps for the tag `id`, when it keeps anything.
async fn row_of(id: i64) -> laravel::Result<Option<(String, String)>> {
    let row = || db::table("content_terms").filter(col("tag_id").eq(id));
    let (kind, slug) = (
        row().value::<String>("kind").await?,
        row().value::<String>("slug").await?,
    );

    Ok(kind.zip(slug))
}

fn kept(kind: &str, slug: &str) -> Option<(String, String)> {
    Some((kind.to_owned(), slug.to_owned()))
}

/// The names the Tags box is offered for `typed`.
async fn offered(app: &Application, session: &TestResponse, typed: &str) -> Vec<String> {
    let answered = app
        .get(format!("/admin/tags/names?lookup=tags&s={typed}"))
        .with_cookies_from(session)
        .await;
    answered.assert_ok();

    let names: Value = answered.json();

    names
        .as_array()
        .expect("names")
        .iter()
        .filter_map(|one| Some(one[0].as_str()?.to_owned()))
        .collect()
}

/// A row written inside the application's own change would wait for others, and have others wait, in an
/// order nobody here knows: it is written when that change is kept.
#[laravel::test(app = create)]
async fn what_the_application_makes_is_given_its_row_after_its_own_change(app: Application) -> laravel::Result<()> {
    let _app = app;
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        if sql.contains("content_terms") || sql.starts_with("select name, type from tags") {
            seen.lock().unwrap_or_else(PoisonError::into_inner).push(sql);
        }
    });
    let ran = move || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner));
    let mut inside = Vec::new();
    let (made, other) = db::transaction(async |_| {
        let spatie = Tags::new("en")?;
        let mut made = spatie.create(json!({ "en": "Rust" }), Some(TAG)).await?;
        spatie.rename(&mut made, "Rust 2026").await?;
        let other = spatie.create(json!({ "en": "News" }), Some(CATEGORY)).await?;
        inside = ran();

        Ok((made.id, other.id))
    })
    .await?;
    assert_eq!(inside, Vec::<String>::new());
    // The tag is held while its row is written. It could get another name in between otherwise, and the row that
    // change writes would be written over with the older one. SQLite has one that writes at a time.
    let after = ran();
    let read = |sql: &&String| sql.starts_with("select name, type from tags");
    let held = |sql: &String| sql.contains("for share") || sql.contains("lock in share mode");
    assert_eq!(after.iter().filter(read).count(), 3, "{after:#?}");
    assert!(
        driver() == "sqlite" || after.iter().filter(read).all(held),
        "{after:#?}"
    );
    assert_eq!(row_of(made).await?, kept(TAG, "rust-2026"));
    assert_eq!(row_of(other).await?, kept(CATEGORY, "news"));

    Ok(())
}

/// A type is what makes a tag one of this package's, and may be taken from it or given to it.
#[laravel::test(app = create)]
async fn a_tag_of_another_type_is_none_of_this_packages_any_more(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = plant(
        Kind::Post,
        &eve,
        "Public",
        Status::Publish,
        moment("2026-12-01T10:00:00Z"),
    )
    .await?;
    let news = add_category(&app, &eves, "News", None).await?;
    add(&app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term(TAG, "Rust").await?;
    post.taggable().attach(&[news, rust]).await?;
    assert_eq!(tags(45).await?.len(), 1);

    let becomes = async |id: i64, kind: &str| -> laravel::Result<()> {
        let mut tag = Tag::find(id).await?.expect("the tag");
        tag.update().r#type(Some(kind.to_owned())).await?;

        Ok(())
    };
    becomes(rust, "colour").await?;
    becomes(news, "animal").await?;
    // What was kept of each stays, for it may be on its way back, and nothing goes by it.
    assert_eq!(
        (row_of(rust).await?, row_of(news).await?),
        (kept(TAG, "rust"), kept(CATEGORY, "news"))
    );
    assert_eq!(tags(45).await?, []);
    assert!(find_term(TermKind::Tag, "rust").await?.is_none());
    let left: Vec<String> = categories().await?.into_iter().map(|(term, _)| term.name).collect();
    assert_eq!(left, ["Uncategorized"]);
    // The name is free again, on a post and on the screen, and its address isn't.
    let typed = add(
        &app,
        &eves,
        "posts",
        &[("title", "Two"), ("status", "draft"), ("tags", "Rust")],
    )
    .await;
    assert_eq!(errors(&app, &typed, "/admin/posts/new").await, json!({}));
    assert_eq!(names_on(titled("Two").await?.id).await?, ["Rust"]);
    let again = term(TAG, "Rust").await?;
    assert_eq!(row_of(again).await?, kept(TAG, "rust-2"));

    // And back, with the address it had.
    becomes(rust, TAG).await?;
    assert_eq!(row_of(rust).await?, kept(TAG, "rust"));
    // From one kind to the other, whose address is another matter: it is free there, and then it isn't.
    becomes(rust, CATEGORY).await?;
    assert_eq!(row_of(rust).await?, kept(CATEGORY, "rust"));
    add(&app, &eves, "categories", &[("name", "Second"), ("slug", "rust-2")])
        .await
        .assert_redirect();
    becomes(again, CATEGORY).await?;
    assert_eq!(row_of(again).await?, kept(CATEGORY, "rust-3"));

    Ok(())
}

/// The same, where a query took the type from it and nobody was told: the row of this package's says still what it was,
/// and nothing goes by that.
#[laravel::test(app = create)]
async fn a_type_that_a_query_changed_counts_at_once(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let local = add_category(&app, &eves, "Local", Some(news)).await?;
    add(&app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term(TAG, "Rust").await?;
    for (title, under) in [("One", [news, rust]), ("Two", [local, rust])] {
        let post = plant(Kind::Post, &eve, title, Status::Publish, moment(NOW)).await?;
        post.taggable().attach(&under).await?;
    }
    let all = || published(Kind::Post);
    let read = async || -> laravel::Result<[u64; 3]> {
        Ok([
            all().tagged("rust").count().await?,
            all().in_category("news").count().await?,
            all().in_category("local").count().await?,
        ])
    };
    assert_eq!(read().await?, [2, 2, 1]);
    let becomes = async |id: i64, kind: &'static str| {
        db::table("tags")
            .filter(col("id").eq(id))
            .update(values! { type: kind })
            .await
    };
    // In other capitals it is another type, though MySQL and MariaDB hold it for the same.
    for kind in ["colour", "Content_Tag"] {
        becomes(rust, kind).await?;
        assert_eq!(read().await?, [0, 2, 1], "{kind}");
    }
    for kind in ["colour", "Content_Category"] {
        becomes(local, kind).await?;
        assert_eq!(read().await?, [0, 1, 0], "{kind}");
    }
    becomes(local, CATEGORY).await?;
    becomes(news, "colour").await?;
    assert_eq!(read().await?, [0, 0, 1]);

    // The default one, too: a post without a category isn't put under what is none any more.
    let default = term(CATEGORY, "Uncategorized").await?;
    becomes(default, "colour").await?;
    add(&app, &eves, "posts", &[("title", "Three"), ("status", "draft")])
        .await
        .assert_redirect_to("/admin/posts");
    let new = term(CATEGORY, "Uncategorized").await?;
    assert_ne!(new, default);
    assert_eq!(carried(titled("Three").await?.id).await?, [new]);
    let default_ones = db::table("content_terms").filter(col("default_of").is_not_null());
    assert_eq!(default_ones.pluck::<i64>("tag_id").await?, [new]);

    Ok(())
}

/// MySQL and MariaDB hold `Content_Tag` for `content_tag`. This package doesn't.
#[laravel::test(app = create)]
async fn a_type_in_other_capitals_is_the_applications_own(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = plant(Kind::Post, &eve, "Public", Status::Publish, moment(NOW)).await?;
    for (name, kind, screen) in [
        ("Odd one", "Content_Tag", "tags"),
        ("Odd two", "CONTENT_CATEGORY", "categories"),
    ] {
        let theirs = Tags::new("en")?.create(json!({ "en": name }), Some(kind)).await?.id;
        post.taggable().attach(&[theirs]).await?;
        let shown = column(&page(&app, &eves, &format!("/admin/{screen}")).await, "name");
        assert!(!shown.iter().any(|one| one.contains("Odd")), "{shown:?}");
        app.get(format!("/admin/{screen}/{theirs}/edit"))
            .with_cookies_from(&eves)
            .await
            .assert_not_found();
        save(&app, &eves, screen, theirs, &[("name", "Mine")])
            .await
            .assert_not_found();
        bulk(&app, &eves, screen, "delete", &[theirs]).await;
        assert_eq!(
            Tag::find(theirs).await?.expect("it is there").name.0,
            json!({ "en": name })
        );
        assert_eq!(row_of(theirs).await?, None);
        // A row that a version before gave it doesn't make it one of ours either.
        db::table("content_terms")
            .insert(values! {
                tag_id: theirs,
                kind: kind.to_lowercase(),
                slug: "odd",
                name_key: "0",
                description: "",
            })
            .await?;
    }
    assert_eq!(offered(&app, &eves, "odd").await, Vec::<String>::new());
    assert_eq!(tags(45).await?, []);
    assert!(find_term(TermKind::Category, "odd").await?.is_none());
    let filed = otwdesign_content::filed(&[post]).await?;
    assert!(
        filed
            .values()
            .all(|filed| filed.tags.is_empty() && filed.categories.is_empty()),
        "{filed:?}"
    );

    Ok(())
}

/// PostgreSQL stores a name that holds the character U+0000 and then can't read it. That name is found by nobody, and
/// every other as before.
#[laravel::test(app = create)]
async fn a_name_the_database_cannot_read_closes_no_screen(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    add(&app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let odd = Tags::new("en")?
        .create(json!({ "en": "ru\u{0}n", "it": "rust" }), Some(TAG))
        .await?
        .id;
    plant(Kind::Post, &eve, "Public", Status::Publish, moment(NOW))
        .await?
        .taggable()
        .attach(&[odd])
        .await?;
    assert_eq!(offered(&app, &eves, "rust").await, ["Rust"]);
    offered(&app, &eves, "").await;
    let listed = page(&app, &eves, "/admin/tags").await;
    assert_eq!(listed["rows"].as_array().expect("rows").len(), 2);
    let found = page(&app, &eves, "/admin/tags?s=rust").await;
    assert_eq!(found["rows"].as_array().expect("rows").len(), 1);
    // The same six signs typed by a person are a name like any other.
    for typed in [r"rust \u0000", r"rust \\u0000"] {
        add(&app, &eves, "tags", &[("name", typed)]).await.assert_redirect();
        assert!(
            offered(&app, &eves, "rust").await.contains(&typed.to_owned()),
            "{typed}"
        );
    }
    // And it can be deleted, or given another name.
    page(&app, &eves, &format!("/admin/tags/{odd}/edit")).await;
    bulk(&app, &eves, "tags", "delete", &[odd]).await;
    assert!(Tag::find(odd).await?.is_none());

    Ok(())
}

/// Spatie's package makes a slug beside a name and looks for a name in its own way. Whatever wrote a tag
/// without telling anybody, a query, has made one that is on the Tags screen and nobody's name until it is
/// saved there.
#[laravel::test(app = create)]
async fn a_tag_that_a_query_wrote_is_not_offered_and_then_made_again(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let now = laravel::now().timestamp();
    db::table("tags")
        .insert(values! {
            name: json!({ "en": "Summer Sale" }),
            slug: json!({ "en": "summer-sale" }),
            type: TAG,
            order_column: 1,
            created_at: now,
            updated_at: now,
        })
        .await?;
    let sale = term(TAG, "Summer Sale").await?;
    assert_eq!(offered(&app, &eves, "summer").await, Vec::<String>::new());
    assert_eq!(column(&page(&app, &eves, "/admin/tags").await, "name"), ["Summer Sale"]);
    save(&app, &eves, "tags", sale, &[("name", "Summer Sale")])
        .await
        .assert_redirect();
    assert_eq!(offered(&app, &eves, "summer").await, ["Summer Sale"]);
    add(
        &app,
        &eves,
        "posts",
        &[("title", "One"), ("status", "draft"), ("tags", "Summer Sale")],
    )
    .await
    .assert_redirect();
    assert_eq!(term(TAG, "Summer Sale").await?, sale, "one tag of the name");

    // The same for one whose name a query changed: saved as it is shown, it is found by it.
    db::table("tags")
        .filter(col("id").eq(sale))
        .update(values! { name: json!({ "en": "Winter Sale" }) })
        .await?;
    save(
        &app,
        &eves,
        "tags",
        sale,
        &[("name", "Winter Sale"), ("slug", "summer-sale")],
    )
    .await
    .assert_redirect();
    add(
        &app,
        &eves,
        "posts",
        &[("title", "Two"), ("status", "draft"), ("tags", "Winter Sale")],
    )
    .await
    .assert_redirect();
    assert_eq!(term(TAG, "Winter Sale").await?, sale, "one tag of the name");

    Ok(())
}

/// Makes `syn Rust` when `Rust` is made, inside the same change.
fn with_synonyms() -> Application {
    bare()
        .with_events(|events, _| {
            events.listen_at_dispatch(|event: Event<Created<Tag>>| async move {
                let name = event.model.name.0["en"].as_str().unwrap_or_default().to_owned();
                if event.model.r#type.as_deref() == Some(TAG) && !name.starts_with("syn ") {
                    Tags::new("en")?
                        .find_or_create(&format!("syn {name}"), Some(TAG))
                        .await?;
                }

                Ok(())
            });
        })
        .create()
}

/// The application may make a tag of its own while this package makes one, and hears of both.
#[laravel::test(app = with_synonyms)]
async fn a_tag_made_while_another_is_made_here_is_known_too(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    add(&app, &eves, "tags", &[("name", "Go")]).await.assert_redirect();
    add(
        &app,
        &eves,
        "posts",
        &[("title", "One"), ("status", "draft"), ("tags", "Rust")],
    )
    .await
    .assert_redirect();
    for (name, slug) in [
        ("Go", "go"),
        ("syn Go", "syn-go"),
        ("Rust", "rust"),
        ("syn Rust", "syn-rust"),
    ] {
        assert_eq!(row_of(term(TAG, name).await?).await?, kept(TAG, slug), "{name}");
    }

    Ok(())
}

/// A tag the application has put on one of its pages, where no screen here shows it, is on a record of its own as well.
#[laravel::test(app = create)]
async fn a_tag_on_a_page_is_left(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    add(&app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term(TAG, "Rust").await?;
    let shown = plant(Kind::Page, &eve, "A page", Status::Publish, moment(NOW)).await?;
    shown.taggable().attach(&[rust]).await?;
    let deleted = bulk(&app, &eves, "tags", "delete", &[rust]).await;
    let said = notice(&app, &deleted, "/admin/tags").await["message"].to_string();
    assert!(
        said.contains("No tags were deleted") && said.contains("“Rust” was left"),
        "{said}"
    );
    assert_eq!(names_on(shown.id).await?, ["Rust"]);

    Ok(())
}

/// Two words of another script may make one slug, and are two words: neither is left out, none becomes the
/// other. In ASCII a name is found by its slug too, as in WordPress.
#[laravel::test(app = create)]
async fn a_name_in_any_script_is_its_own_tag(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let on = async |title: &str, tags: &str| -> laravel::Result<Vec<String>> {
        add(
            &app,
            &eves,
            "posts",
            &[("title", title), ("status", "draft"), ("tags", tags)],
        )
        .await
        .assert_redirect();

        names_on(titled(title).await?.id).await
    };
    for (title, words) in [
        ("One", ["北京", "背景"]),
        ("Two", ["权利", "权力"]),
        ("Three", ["كتب", "كتاب"]),
        ("Four", ["Rast", "Раст"]),
        ("Five", ["Obama", "Обама"]),
    ] {
        let mut words: Vec<String> = words.map(str::to_owned).to_vec();
        words.sort();
        assert_eq!(on(title, &words.join(", ")).await?, words);
        // Typed again, the other way round, they are the same two.
        words.reverse();
        let again = on(&format!("{title} again"), &words.join(", ")).await?;
        words.reverse();
        assert_eq!(again, words);
        for word in words {
            term(TAG, &word).await?;
        }
    }
    let slug = row_of(term(TAG, "背景").await?).await?;
    assert_eq!(slug, kept(TAG, "bei-jing-2"));
    // A word in ASCII beside one that has its slug in another script.
    assert_eq!(on("Six", "Путин").await?, ["Путин"]);
    assert_eq!(on("Seven", "Putin").await?, ["Putin"]);
    // All that are there, and typed, are taken.
    assert_eq!(on("Eight", "C, C++, C#").await?, ["C"], "as in WordPress");
    for name in ["C++", "C#"] {
        add(&app, &eves, "tags", &[("name", name)]).await.assert_redirect();
    }
    assert_eq!(on("Nine", "C, C++, C#").await?, ["C", "C#", "C++"]);

    Ok(())
}

/// This package's table without its foreign keys, as a program sees it that doesn't look after them.
async fn without_foreign_keys() -> laravel::Result<()> {
    let made: Vec<String> = db::table("sqlite_master")
        .filter(col("tbl_name").eq("content_terms") & col("sql").is_not_null())
        .order_by(col("type").desc())
        .pluck("sql")
        .await?;
    db::query!("drop table content_terms").update().await?;
    for sql in made {
        let columns: Vec<&str> = sql.split(", ").filter(|part| !part.contains(" foreign key ")).collect();
        let mut sql = columns.join(", ");
        if sql.matches('(').count() > sql.matches(')').count() {
            sql.push(')');
        }
        db::default_connection()?
            .query(db::AssertSqlSafe(sql))
            .statement()
            .await?;
    }

    Ok(())
}

/// A row of this package's beside the tag `id`, which isn't there.
async fn left(id: i64, kind: &str, slug: &str, default: Option<&str>) -> laravel::Result<()> {
    db::table("content_terms")
        .insert(values! {
            tag_id: id,
            kind: kind,
            slug: slug,
            name_key: "0",
            description: "",
            default_of: default,
        })
        .await?;

    Ok(())
}

/// A program that doesn't look after foreign keys deletes a tag and leaves its row here. What it was called is free, as
/// long as its number isn't given again. The place of the default category isn't: see `left_behind`.
#[laravel::test(app = create)]
async fn a_row_that_is_left_of_a_deleted_tag_is_in_nobodys_way(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        return Ok(());
    }
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    without_foreign_keys().await?;
    left(50, CATEGORY, "uncategorized", None).await?;
    left(51, TAG, "rust", None).await?;
    add(
        &app,
        &eves,
        "posts",
        &[("title", "One"), ("status", "draft"), ("tags", "Rust")],
    )
    .await
    .assert_redirect();
    let post = titled("One").await?.id;
    let default = term(CATEGORY, "Uncategorized").await?;
    assert_eq!(
        (carried(post).await?.len(), names_on(post).await?),
        (2, vec!["Rust".to_owned()])
    );
    assert!(carried(post).await?.contains(&default));
    // The next one would be made under the number of one of them, which a backup may be about to bring back.
    left(3, CATEGORY, "gone", None).await?;
    let sent = add(&app, &eves, "categories", &[("name", "News")]).await;
    assert_eq!(errors(&app, &sent, "/admin/categories").await["_form"], LEFT_BEHIND);
    assert_eq!(terms_called(CATEGORY, "News").await?, [0_i64; 0]);
    app.command("content:mend-tags --forget --most")
        .await
        .assert_exit_code(0);
    add(&app, &eves, "categories", &[("name", "News")])
        .await
        .assert_redirect();
    assert_eq!(term(CATEGORY, "News").await?, 3);
    let filed = app.command("content:file-posts").await;
    filed.assert_exit_code(0);

    Ok(())
}

/// A backup that is being put back while the site runs has this package's rows before the tags they are beside. A screen
/// that is opened then writes nothing, and the command takes none of those rows away until it is told to.
#[laravel::test(app = create)]
async fn a_backup_that_is_being_put_back_loses_nothing(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        return Ok(());
    }
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    without_foreign_keys().await?;
    left(70, TAG, "harbour", None).await?;
    left(80, TAG, "paint", None).await?;
    for (id, name, kind) in [(80, "Paint", "colour"), (81, "Boats", TAG)] {
        let row = values! { id: id, name: format!(r#"{{"en":"{name}"}}"#), slug: "{}", type: kind, order_column: 1 };
        db::table("tags").insert(row).await?;
    }
    assert_eq!(visit(&app, &eves, "/admin/tags").await.status().as_u16(), 200);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let there = async || -> laravel::Result<[u64; 3]> {
        let row_of = |id: i64| db::table("content_terms").filter(col("tag_id").eq(id));

        Ok([
            row_of(70).count().await?,
            row_of(80).count().await?,
            row_of(81).count().await?,
        ])
    };
    assert_eq!(there().await?, [1, 1, 0]);
    let mended = app.command("content:mend-tags").await;
    mended.assert_exit_code(0);
    mended.assert_error_output_contains("Nothing of it was taken away.");
    assert_eq!(there().await?, [1, 1, 1]);
    // Two of three: that may be half a backup.
    let forgets = app.command("content:mend-tags --forget").await;
    forgets.assert_exit_code(1);
    forgets.assert_error_output_contains("That is most of what there is");
    assert_eq!(there().await?, [1, 1, 1]);
    app.command("content:mend-tags --most").await.assert_exit_code(2);
    let forgets = app.command("content:mend-tags --forget --most").await;
    forgets.assert_exit_code(0);
    assert_eq!(there().await?, [0, 0, 1]);

    Ok(())
}

/// The entries come back after what they carry. The command says what it sees and takes none of it, and doesn't either where
/// it is told to take away what is left of a few: with the entries' table empty, or half full, that is most of it.
#[laravel::test(app = create)]
async fn entries_that_are_on_their_way_back_keep_what_they_carry(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let spatie = Tags::new("en")?;
    let rust = spatie.create(json!({ "en": "Rust" }), Some(TAG)).await?.id;
    let zig = spatie.create(json!({ "en": "Zig" }), Some(TAG)).await?.id;
    let mut posts = Vec::new();
    for title in ["One", "Two", "Three"] {
        let post = plant(Kind::Post, &eve, title, Status::Draft, moment(NOW)).await?;
        post.taggable().attach(&[rust, zig]).await?;
        posts.push(post.id);
    }
    let carried_by_all = async || db::table("taggables").count().await;
    let before = carried_by_all().await?;
    let away = async |ids: &[i64]| -> laravel::Result<()> {
        db::table("content_entries")
            .filter(col("id").is_in(ids.to_vec()))
            .delete()
            .await?;

        Ok(())
    };
    away(&posts[..2]).await?;
    for (told, code) in [("", 0), (" --forget", 1)] {
        let mended = app.command(&format!("content:mend-tags{told}")).await;
        mended.assert_exit_code(code);
        mended
            .assert_error_output_contains("the links of 2 entries to categories and tags where one of the two is gone");
        assert_eq!(carried_by_all().await?, before, "{told}");
    }
    away(&posts[2..]).await?;
    app.command("content:mend-tags --forget").await.assert_exit_code(1);
    assert_eq!(carried_by_all().await?, before, "the table is empty");
    app.command("content:mend-tags --forget --most")
        .await
        .assert_exit_code(0);
    assert_eq!(carried_by_all().await?, 0);

    Ok(())
}

/// The filing of a deletion's posts comes a moment after it. A form that was opened in between shows no category, and
/// nobody has chosen one since: it is saved. One whose post was given a category by somebody is refused as before.
#[laravel::test(app = create)]
async fn a_form_opened_before_the_filing_is_saved_after_it(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let default = term(CATEGORY, "Uncategorized").await?;
    for (given, saves) in [(None, true), (Some(default), true), (Some(news), false)] {
        let post = plant(
            Kind::Post,
            &eve,
            &format!("Under {given:?}"),
            Status::Draft,
            moment(NOW),
        )
        .await?;
        let path = format!("/admin/posts/{}/edit", post.id);
        let opened = page(&app, &eves, &path).await;
        // Under the one it is given when it is saved, or by the filing.
        assert_eq!(opened["values"]["categories"], default.to_string());
        if let Some(given) = given {
            post.taggable().attach(&[given]).await?;
        }
        let seen = opened["seen"].as_str().expect("what it showed").to_owned();
        let mut sent = form(&[("title", "Changed"), ("status", "draft"), ("tags", "Rust")]);
        sent.push(("seen".to_owned(), seen));
        let sent = app.put(&path).with_cookies_from(&eves).form(sent).await;
        let said = (notice(&app, &sent, &path).await, errors(&app, &sent, &path).await);
        let now = stored(post.id).await?.expect("the post");
        assert_eq!(now.title == "Changed", saves, "{given:?}: {said:?}");
        assert!(carried(post.id).await?.contains(&given.unwrap_or(default)));
    }

    Ok(())
}

/// Never ends what it does about a post or a tag named so, as a call to a service without a limit of its own.
fn with_one_that_waits_for_ever() -> Application {
    bare()
        .with_events(|events, _| {
            events.listen_at_dispatch(|event: Event<Created<Entry>>| async move {
                if event.model.title == FOR_EVER {
                    std::future::pending::<()>().await;
                }

                Ok(())
            });
            events.listen_at_dispatch(|event: Event<Deleted<Tag>>| async move {
                if event.model.name.0["en"] == FOR_EVER {
                    std::future::pending::<()>().await;
                }

                Ok(())
            });
        })
        .create()
}

const FOR_EVER: &str = "For ever";

/// What the application does inside a change holds what the change holds: on SQLite the only writer there is, on
/// a server the rows. It is given up after a while, nothing of the change is kept, and others go on.
#[laravel::test(app = with_one_that_waits_for_ever)]
async fn a_change_the_application_never_ends_is_given_up(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let too_long = "This took too long and was given up. Nothing was changed: send it again.";
    let answered = laravel::task::timeout(
        std::time::Duration::from_secs(30),
        add(
            &app,
            &eves,
            "posts",
            &[("title", FOR_EVER), ("status", "draft"), ("tags", "Rust")],
        ),
    )
    .await
    .expect("an answer");
    answered.assert_redirect_to("/admin/posts/new");
    assert_eq!(errors(&app, &answered, "/admin/posts/new").await["_form"], too_long);
    assert_eq!(Entry::query().filter(Entry::title.eq(FOR_EVER)).count().await?, 0);
    add(
        &app,
        &eves,
        "posts",
        &[("title", "Another"), ("status", "draft"), ("tags", "Rust")],
    )
    .await
    .assert_redirect_to("/admin/posts");
    titled("Another").await?;

    add(&app, &eves, "tags", &[("name", FOR_EVER)]).await.assert_redirect();
    let tag = term(TAG, FOR_EVER).await?;
    let answered = laravel::task::timeout(
        std::time::Duration::from_secs(30),
        bulk(&app, &eves, "tags", "delete", &[tag]),
    )
    .await
    .expect("an answer");
    assert_eq!(notice(&app, &answered, "/admin/tags").await["message"], too_long);
    assert_eq!(row_of(tag).await?, kept(TAG, "for-ever"), "the tag is there still");

    Ok(())
}

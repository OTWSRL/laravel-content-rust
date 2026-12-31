//! The Categories and Tags screens: what they show, what they take, and what they refuse.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};
use serde_json::{Value, json};
use spatie_tags::{Tag, Taggable, Tags};

/// What the screen `screen` says of a form that was refused.
async fn refusal(app: &Application, session: &TestResponse, screen: &str, pairs: &[(&str, &str)]) -> Value {
    let refused = add(app, session, screen, pairs).await;

    errors(app, &refused, &format!("/admin/{screen}")).await
}

/// The choices of the field `key` on the form at `path`, as they are shown.
async fn choices(app: &Application, session: &TestResponse, path: &str, key: &str) -> Vec<String> {
    let props = page(app, session, path).await;
    // The form that adds one stands beside the list.
    let form = props.get("adding").unwrap_or(&props);
    let fields = form["fields"].as_array().expect("a form has fields").clone();
    let field = fields
        .iter()
        .find(|field| field["key"] == key)
        .expect("the field is there");

    field["options"]
        .as_array()
        .expect("the field has choices")
        .iter()
        .map(|choice| choice[1].as_str().unwrap_or_default().replace('\u{a0}', "."))
        .collect()
}

/// This package's row for the category or tag `id`: its slug, parent and description.
async fn kept(id: i64) -> laravel::Result<Option<(String, Option<i64>, String)>> {
    db::table("content_terms")
        .filter(col("tag_id").eq(id))
        .select(("slug", "parent_id", "description"))
        .first()
        .await
}

#[laravel::test(app = create)]
async fn a_category_is_added_under_another_and_shown_below_it(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let empty = page(&app, &eves, "/admin/categories").await;
    assert_eq!(column(&empty, "name"), Vec::<String>::new());

    let added = add(
        &app,
        &eves,
        "categories",
        &[
            ("name", "World News"),
            ("description", "What <b>happens</b>\nelsewhere."),
        ],
    )
    .await;
    let world = term("content_category", "World News").await?;
    added.assert_redirect_to("/admin/categories");
    assert_eq!(
        notice(&app, &added, "/admin/categories").await["message"],
        "Category added."
    );
    let europe = add_category(&app, &eves, "Europe", Some(world)).await?;
    add_category(&app, &eves, "Italy", Some(europe)).await?;
    add_category(&app, &eves, "Asia", Some(world)).await?;
    add_category(&app, &eves, "art", None).await?;

    let listed = page(&app, &eves, "/admin/categories").await;
    // The default category came with the first change of the tree.
    assert_eq!(
        column(&listed, "name"),
        ["art", "Uncategorized", "World News", "Asia", "Europe", "Italy"]
    );
    assert_eq!(levels(&listed), [0, 0, 0, 1, 1, 2]);
    assert_eq!(
        column(&listed, "slug"),
        ["art", "uncategorized", "world-news", "asia", "europe", "italy"]
    );
    assert_eq!(column(&listed, "count"), ["0"; 6]);
    // A description is a plain text, kept as it was typed.
    assert_eq!(column(&listed, "description")[2], "What <b>happens</b>\nelsewhere.");
    assert_eq!(listed["shown"]["total"], 6);

    // A search and an order by a column show them in a line, as WordPress does.
    let found = page(&app, &eves, "/admin/categories?s=IA").await;
    assert_eq!(column(&found, "name"), ["Asia"]);
    assert_eq!(levels(&found), [0]);
    let found = page(&app, &eves, "/admin/categories?s=world-n").await;
    assert_eq!(column(&found, "name"), ["World News"]);
    let sorted = page(&app, &eves, "/admin/categories?orderby=name&order=desc").await;
    assert_eq!(
        column(&sorted, "name"),
        ["World News", "Uncategorized", "Italy", "Europe", "Asia", "art"]
    );
    assert_eq!(levels(&sorted), [0; 6]);
    let sorted = page(&app, &eves, "/admin/categories?orderby=slug&order=asc").await;
    assert_eq!(
        column(&sorted, "slug"),
        ["art", "asia", "europe", "italy", "uncategorized", "world-news"]
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_long_list_is_shown_a_page_at_a_time(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for number in 10..33 {
        add_category(&app, &eves, &format!("Category {number}"), None).await?;
        add(&app, &eves, "tags", &[("name", &format!("Tag {number}"))]).await;
    }
    for (screen, total, last) in [("categories", 24, "Uncategorized"), ("tags", 23, "Tag 32")] {
        let first = page(&app, &eves, &format!("/admin/{screen}")).await;
        let second = page(&app, &eves, &format!("/admin/{screen}?paged=2")).await;
        assert_eq!(first["shown"]["total"], total);
        assert_eq!(column(&first, "name").len(), 20);
        let names = column(&second, "name");
        assert_eq!(names.len(), total - 20);
        assert_eq!(names.last().map(String::as_str), Some(last));
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_name_is_taken_once_among_tags_and_once_under_a_parent(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let local = add_category(&app, &eves, "Local", Some(news)).await?;

    assert_eq!(
        refusal(&app, &eves, "categories", &[("name", "NEWS")]).await,
        json!({ "name": "There is a category with that name already." })
    );
    let news_key = news.to_string();
    assert_eq!(
        refusal(&app, &eves, "categories", &[("name", "local"), ("parent", &news_key)]).await,
        json!({ "name": "There is a category with that name under that parent already." })
    );
    // Under another parent the name is free, and its slug is given a number.
    let other = add_category(&app, &eves, "Local", None).await?;
    assert_eq!(kept(other).await?.unwrap().0, "local-2");
    // Moved to where the name is taken, it is refused as well.
    let moved = save(
        &app,
        &eves,
        "categories",
        other,
        &[("name", "Local"), ("slug", "local-2"), ("parent", &news_key)],
    )
    .await;
    assert_eq!(
        errors(&app, &moved, &format!("/admin/categories/{other}/edit")).await,
        json!({ "name": "There is a category with that name under that parent already." })
    );
    assert_eq!(kept(other).await?.unwrap().1, None);

    // A tag is one of its name everywhere, whatever else is a category of that name.
    add(&app, &eves, "tags", &[("name", "News")]).await.assert_redirect();
    term("content_tag", "News").await?;
    assert_eq!(
        refusal(&app, &eves, "tags", &[("name", "nEWS")]).await,
        json!({ "name": "There is a tag with that name already." })
    );
    add(&app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term("content_tag", "Rust").await?;
    let renamed = save(&app, &eves, "tags", rust, &[("name", "News"), ("slug", "rust")]).await;
    assert_eq!(
        errors(&app, &renamed, &format!("/admin/tags/{rust}/edit")).await,
        json!({ "name": "There is a tag with that name already." })
    );
    // Its own name, in other letters, is no other's.
    save(&app, &eves, "tags", rust, &[("name", "RUST"), ("slug", "rust")])
        .await
        .assert_redirect();
    term("content_tag", "RUST").await?;
    assert_ne!(local, other);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_slug_is_made_of_the_name_and_stays_when_the_name_changes(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for (name, slug) in [
        ("Climate & Energy", "climate-energy"),
        ("Città", "citta"),
        ("Привет", "privet"),
        // One slug for three names, and names that leave nothing in Latin letters.
        ("C", "c"),
        ("C++", "c-2"),
        ("C#", "c-3"),
        ("!!!", "tag-21-21-21"),
        ("???", "tag-3f-3f-3f"),
        ("😀", "grinning"),
    ] {
        add(&app, &eves, "tags", &[("name", name)]).await.assert_redirect();
        let id = term("content_tag", name).await?;
        assert_eq!(kept(id).await?.unwrap().0, slug, "{name}");
    }
    let climate = term("content_tag", "Climate & Energy").await?;
    let edit = format!("/admin/tags/{climate}/edit");

    // The form shows the slug, and sends it back with the new name.
    assert_eq!(page(&app, &eves, &edit).await["values"]["slug"], "climate-energy");
    save(
        &app,
        &eves,
        "tags",
        climate,
        &[("name", "Climate"), ("slug", "climate-energy")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(kept(climate).await?.unwrap().0, "climate-energy");
    term("content_tag", "Climate").await?;
    // Emptied, it is made of the name again; typed, it is brought to a slug's characters.
    save(&app, &eves, "tags", climate, &[("name", "Climate"), ("slug", "")]).await;
    assert_eq!(kept(climate).await?.unwrap().0, "climate");
    save(
        &app,
        &eves,
        "tags",
        climate,
        &[("name", "Climate"), ("slug", "The Climate!")],
    )
    .await;
    assert_eq!(kept(climate).await?.unwrap().0, "the-climate");

    // A typed one that another tag has is refused by name. A category may have it.
    assert_eq!(
        refusal(&app, &eves, "tags", &[("name", "Warm"), ("slug", "The climate")]).await,
        json!({ "slug": "Another tag has the slug “the-climate”. Type another." })
    );
    add(&app, &eves, "categories", &[("name", "Warm"), ("slug", "the-climate")]).await;
    assert_eq!(
        kept(term("content_category", "Warm").await?).await?.unwrap().0,
        "the-climate"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn what_a_category_or_a_tag_cannot_be_is_said_at_its_field(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let long = "x".repeat(201);
    let described = "x".repeat(5_001);
    for (pairs, said) in [
        (vec![("name", "")], json!({ "name": "Name is required." })),
        (
            vec![("name", "\u{200b}")],
            json!({ "name": "A name needs at least one letter, digit, punctuation mark or symbol." }),
        ),
        (
            vec![("name", &*long)],
            json!({ "name": "Name can be at most 200 characters." }),
        ),
        (
            vec![("name", "News"), ("slug", &*long)],
            json!({ "slug": "Slug can be at most 200 characters." }),
        ),
        (
            vec![("name", "News"), ("description", &*described)],
            json!({ "description": "Description can be at most 5000 characters." }),
        ),
        (
            vec![("name", "News"), ("parent", "999")],
            json!({ "parent": "Choose one of the options for Parent Category." }),
        ),
    ] {
        assert_eq!(refusal(&app, &eves, "categories", &pairs).await, said);
    }
    // A category may have a comma in its name. A tag may not: a post's tags are typed with
    // commas between them.
    add_category(&app, &eves, "Food, Drink", None).await?;
    assert_eq!(
        refusal(&app, &eves, "tags", &[("name", "Food, Drink")]).await,
        json!({ "name": "A tag's name has no comma in it: commas separate tags where they are typed on a post." })
    );
    // As long as may be is kept whole, in any script.
    let whole = "Ж".repeat(200);
    add(
        &app,
        &eves,
        "tags",
        &[("name", &whole), ("description", &"Ж".repeat(5_000))],
    )
    .await
    .assert_redirect();
    let (slug, _, described) = kept(term("content_tag", &whole).await?).await?.unwrap();
    assert!(slug.len() <= 200 && slug.starts_with("zh"), "{slug}");
    assert_eq!(described.chars().count(), 5_000);

    // A refusal leaves nothing behind: only what was added is there, and the default category.
    assert_eq!(terms_called("content_category", "News").await?, Vec::<i64>::new());
    assert_eq!(db::table("tags").count().await?, 3);
    assert_eq!(db::table("content_terms").count().await?, 3);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_category_is_never_under_itself_and_never_too_deep(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    // A line of ten, one under another, and a pair of its own.
    let mut line = vec![add_category(&app, &eves, "Level 1", None).await?];
    for level in 2..=10 {
        line.push(add_category(&app, &eves, &format!("Level {level}"), line.last().copied()).await?);
    }
    let pair = add_category(&app, &eves, "Pair", None).await?;
    add_category(&app, &eves, "Its other", Some(pair)).await?;
    let tag = Tags::new("en")?
        .create(json!({ "en": "A tag" }), Some("content_tag"))
        .await?;

    // The admin's own look at the choices is the first answer; past it, the change gives its own.
    let direct = async |id: Option<i64>, parent: i64| {
        let form = form(&[("name", "Moved"), ("parent", &parent.to_string())]);
        let sent = match id {
            Some(id) => app.put(format!("/admin/direct/categories/{id}")),
            None => app.post("/admin/direct/categories"),
        };
        let answered = sent.with_cookies_from(&eves).form(form).await;
        // A refusal found inside the change ends it as an error, which the framework answers.
        format!(
            "{}{}",
            answered.text(),
            errors(&app, &answered, "/admin/categories").await
        )
    };
    let deep = "Categories go 10 levels deep at most. Choose a parent nearer the top.";
    let loops = "A category can't be under itself, or under one that is under it.";
    for (id, parent, said) in [
        (None, line[9], deep),
        (Some(pair), line[8], deep),
        (Some(line[0]), line[0], loops),
        (Some(line[0]), line[4], loops),
        (Some(line[3]), line[4], loops),
        (None, 999_999, "Choose one of the options for Parent Category."),
        (None, tag.id, "Choose one of the options for Parent Category."),
    ] {
        let answered = direct(id, parent).await;
        assert!(answered.contains(said), "{id:?} under {parent}: {answered}");
    }
    assert_eq!(kept(line[0]).await?.unwrap().1, None);
    // As deep as may be is taken.
    let answered = direct(Some(pair), line[7]).await;
    assert_eq!(answered, "saved{}");
    assert_eq!(kept(pair).await?.unwrap().1, Some(line[7]));

    // What the form offers: none of its own, and none it would be too deep under.
    let offered = choices(&app, &eves, &format!("/admin/categories/{}/edit", line[2]), "parent").await;
    assert_eq!(offered, ["Level 1", "...Level 2", "Uncategorized"]);
    let offered = choices(&app, &eves, "/admin/categories", "parent").await;
    assert_eq!(
        offered.len(),
        11,
        "all thirteen but the two at the tenth level: {offered:?}"
    );
    assert!(
        !offered
            .iter()
            .any(|name| name.ends_with("Level 10") || name.ends_with("Its other"))
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_deleted_category_leaves_its_children_to_its_parent_and_its_posts_to_the_default(
    app: Application,
) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let top = add_category(&app, &eves, "Top", None).await?;
    let mid = add_category(&app, &eves, "Middle", Some(top)).await?;
    let low = add_category(&app, &eves, "Low", Some(mid)).await?;
    let leaf = add_category(&app, &eves, "Leaf", Some(low)).await?;
    let default = term("content_category", "Uncategorized").await?;
    let put = async |title: &str, under: &[i64]| -> laravel::Result<i64> {
        let post = plant(Kind::Post, &eve, title, Status::Publish, at).await?;
        Taggable::<Tag>::for_model("content_entry", post.id)
            .attach(under)
            .await?;
        Ok(post.id)
    };
    let only_mid = put("Only in the middle", &[mid]).await?;
    let both = put("In the middle and low", &[mid, low]).await?;
    let and_top = put("In the middle and at the top", &[top, mid]).await?;
    let and_default = put("In the middle and the default", &[mid, default]).await?;
    // Something else in the application may use the same tables for things of its own.
    Taggable::<Tag>::for_model("video", only_mid).attach(&[top]).await?;

    // Two of a line at once: what is under the lower goes to the first that stays.
    let deleted = bulk(&app, &eves, "categories", "delete", &[mid, low]).await;
    assert_eq!(
        notice(&app, &deleted, "/admin/categories").await,
        json!({ "kind": "success", "message": "2 categories deleted." })
    );
    assert_eq!(kept(mid).await?, None);
    assert_eq!(kept(low).await?, None);
    assert_eq!(kept(leaf).await?.unwrap().1, Some(top));
    assert_eq!(carried(only_mid).await?, [default]);
    assert_eq!(carried(both).await?, [default]);
    assert_eq!(carried(and_top).await?, [top]);
    assert_eq!(carried(and_default).await?, [default]);
    let video = Taggable::<Tag>::for_model("video", only_mid).tags().get().await?;
    assert_eq!(video.len(), 1, "another kind of record is given nothing: {video:?}");
    Taggable::<Tag>::for_model("video", only_mid).detach_all().await?;

    // The default category stays, whatever is ticked with it, and the person is told.
    let left = " The default category can't be deleted and was left: a post with no other is put under it.";
    let deleted = bulk(&app, &eves, "categories", "delete", &[default]).await;
    assert_eq!(
        notice(&app, &deleted, "/admin/categories").await,
        json!({ "kind": "error", "message": format!("No categories were deleted.{left}") })
    );
    let deleted = bulk(&app, &eves, "categories", "delete", &[default, leaf]).await;
    assert_eq!(
        notice(&app, &deleted, "/admin/categories").await,
        json!({ "kind": "success", "message": format!("1 category deleted.{left}") })
    );
    // Renamed, it is still the default one.
    save(
        &app,
        &eves,
        "categories",
        default,
        &[("name", "General"), ("slug", "general")],
    )
    .await;
    bulk(&app, &eves, "categories", "delete", &[default, top]).await;
    assert_eq!(kept(default).await?.unwrap().0, "general");
    assert_eq!(carried(and_top).await?, [default]);
    // What is gone, or was never there, is no error.
    let deleted = bulk(&app, &eves, "categories", "delete", &[top, 999_999]).await;
    assert_eq!(
        notice(&app, &deleted, "/admin/categories").await["message"],
        "No categories were deleted."
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn each_screen_acts_on_its_own_kind_alone(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    add(&app, &eves, "tags", &[("name", "Rust")]).await;
    let rust = term("content_tag", "Rust").await?;
    let other = Tags::new("en")?.create(json!({ "en": "Red" }), Some("colour")).await?;

    for (screen, id) in [
        ("tags", news),
        ("categories", rust),
        ("tags", other.id),
        ("categories", other.id),
    ] {
        let path = format!("/admin/{screen}/{id}/edit");
        visit(&app, &eves, &path).await.assert_not_found();
        save(&app, &eves, screen, id, &[("name", "Taken over")])
            .await
            .assert_not_found();
        bulk(&app, &eves, screen, "delete", &[id]).await;
    }
    term("content_category", "News").await?;
    term("content_tag", "Rust").await?;
    term("colour", "Red").await?;
    assert_eq!(column(&page(&app, &eves, "/admin/tags").await, "name"), ["Rust"]);
    let named = column(&page(&app, &eves, "/admin/categories").await, "name");
    assert_eq!(named, ["News", "Uncategorized"]);
    // An action the screen doesn't have is nobody's.
    let answered = app
        .post("/admin/direct/tags/bulk")
        .with_cookies_from(&eves)
        .form([("action", "trash"), ("ids[]", &rust.to_string())])
        .await;
    answered.assert_forbidden();

    Ok(())
}

#[laravel::test(app = create)]
async fn only_who_manages_categories_comes_to_the_two_screens(app: Application) -> laravel::Result<()> {
    people().await?;
    role_with("tagger", &["access_admin", "manage_categories"]).await?;
    account_as("Tag", "tagger").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    add(&app, &eves, "tags", &[("name", "Rust")]).await;
    let rust = term("content_tag", "Rust").await?;

    for name in ["Art", "Cy"] {
        let theirs = enter(&app, name).await;
        for (screen, id) in [("categories", news), ("tags", rust)] {
            visit(&app, &theirs, &format!("/admin/{screen}"))
                .await
                .assert_forbidden();
            visit(&app, &theirs, &format!("/admin/{screen}/new"))
                .await
                .assert_forbidden();
            visit(&app, &theirs, &format!("/admin/{screen}/{id}/edit"))
                .await
                .assert_forbidden();
            add(&app, &theirs, screen, &[("name", "Theirs")])
                .await
                .assert_forbidden();
            save(&app, &theirs, screen, id, &[("name", "Theirs")])
                .await
                .assert_forbidden();
            bulk(&app, &theirs, screen, "delete", &[id]).await.assert_forbidden();
            // Past the admin's door the change asks for itself, behind what it holds.
            let named = form(&[("name", "Theirs")]);
            let past = app.post(format!("/admin/direct/{screen}")).with_cookies_from(&theirs);
            past.form(named.clone()).await.assert_forbidden();
            let past = app
                .put(format!("/admin/direct/{screen}/{id}"))
                .with_cookies_from(&theirs);
            past.form(named).await.assert_forbidden();
            let past = app
                .post(format!("/admin/direct/{screen}/bulk"))
                .with_cookies_from(&theirs);
            past.form([("action", "delete"), ("ids[]", &id.to_string())])
                .await
                .assert_forbidden();
        }
        let menu = page(&app, &theirs, "/admin/posts").await["admin"]["menu"].to_string();
        assert!(!menu.contains("Categories") && !menu.contains("\"Tags\""), "{menu}");
    }
    assert_eq!(terms_called("content_category", "Theirs").await?, Vec::<i64>::new());
    assert_eq!(terms_called("content_tag", "Theirs").await?, Vec::<i64>::new());
    assert!(kept(news).await?.is_some() && kept(rust).await?.is_some());

    // The capability alone is enough, with no right to write a post; and Eve's menu has both.
    let tags = enter(&app, "Tag").await;
    add(&app, &tags, "tags", &[("name", "Ferris")]).await.assert_redirect();
    term("content_tag", "Ferris").await?;
    let menu = page(&app, &eves, "/admin/posts").await["admin"]["menu"].clone();
    let under: Vec<&str> = menu
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["under"] == "posts")
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(under, ["All Posts", "Add Post", "Categories", "Tags"]);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_form_opened_before_someone_elses_change_saves_nothing(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    account_as("Uma", "editor").await?;
    let (eves, umas) = (enter(&app, "Eve").await, enter(&app, "Uma").await);
    let news = add_category(&app, &eves, "News", None).await?;
    let edit = format!("/admin/categories/{news}/edit");
    let seen = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    let saved = async |session: &TestResponse, name: &str, seen: &str| {
        let mut sent = form(&[("name", name), ("slug", "news")]);
        sent.push(("seen".to_owned(), seen.to_owned()));
        app.put(&edit).with_cookies_from(session).form(sent).await
    };
    saved(&umas, "Headlines", &seen).await.assert_redirect_to(&edit);
    let late = saved(&eves, "Stories", &seen).await;
    let said = notice(&app, &late, &edit).await;
    assert_eq!(said["kind"], "error", "{said}");
    term("content_category", "Headlines").await?;
    let seen = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    saved(&eves, "Stories", &seen).await.assert_redirect_to(&edit);
    term("content_category", "Stories").await?;

    Ok(())
}

/// What the application made through Spatie's package, with no row of this package's, is on the
/// screens all the same, and is given its row when it is saved there, or by whoever saw it there.
#[laravel::test(app = create)]
async fn what_something_else_made_is_shown_and_taken_in_when_it_is_saved(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let tags = Tags::new("en")?;
    let shop = tags
        .create(json!({ "en": "Shop", "it": "Negozio" }), Some("content_category"))
        .await?;
    let sale = tags.create(json!({ "en": "On Sale" }), Some("content_tag")).await?;
    let italian = tags.create(json!({ "it": "Saldi" }), Some("content_tag")).await?;
    // A row that is written past Spatie's package, by a query, comes with none of this package's.
    db::table("content_terms").delete().await?;

    let listed = page(&app, &eves, "/admin/categories").await;
    assert_eq!(
        (column(&listed, "name"), column(&listed, "slug")),
        (vec!["Shop".into()], vec!["None yet: open it and save".into()])
    );
    // Another can be put under it once this package has its row, and no page that is opened writes one.
    let nothing: [&str; 0] = [];
    assert_eq!(choices(&app, &eves, "/admin/categories", "parent").await, nothing);
    // A tag with no name in the application's language goes by the first it has.
    let mut listed = column(&page(&app, &eves, "/admin/tags").await, "name");
    listed.sort();
    assert_eq!(listed, ["On Sale", "Saldi"]);

    let edit = format!("/admin/categories/{}/edit", shop.id);
    let shown = page(&app, &eves, &edit).await;
    assert_eq!(
        shown["values"],
        json!({ "name": "Shop", "slug": "shop", "parent": "", "description": "" })
    );
    save(
        &app,
        &eves,
        "categories",
        shop.id,
        &[("name", "Store"), ("slug", "shop")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(kept(shop.id).await?, Some(("shop".into(), None, String::new())));
    assert_eq!(
        choices(&app, &eves, "/admin/categories", "parent").await,
        ["Store", "Uncategorized"]
    );
    // The names in other languages are Spatie's, and stay.
    let again = Tag::find(shop.id).await?.unwrap();
    assert_eq!(again.name.0, json!({ "en": "Store", "it": "Negozio" }));

    for tag in [sale.id, italian.id] {
        bulk(&app, &eves, "tags", "delete", &[tag]).await;
        assert!(Tag::find(tag).await?.is_none());
    }

    Ok(())
}

/// A page of the list that begins inside a branch shows the category above it once more, with nothing to be done to it there.
#[laravel::test(app = create)]
async fn a_branch_of_categories_goes_over_the_end_of_a_page(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let above = add_category(&app, &eves, "Above", None).await?;
    for number in 0..21 {
        add_category(&app, &eves, &format!("Below {number:02}"), Some(above)).await?;
    }
    let first = page(&app, &eves, "/admin/categories").await;
    assert_eq!(
        (column(&first, "name").len(), &first["shown"]["total"]),
        (20, &23.into())
    );
    assert!(unticked(&first).is_empty());
    let second = page(&app, &eves, "/admin/categories?paged=2").await;
    assert_eq!(
        column(&second, "name"),
        ["Above", "Below 19", "Below 20", "Uncategorized"]
    );
    assert_eq!(levels(&second), [0, 1, 1, 0]);
    let again: Vec<bool> = second["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["again"] == true)
        .collect();
    assert_eq!(again, [true, false, false, false]);

    Ok(())
}

/// Two categories under one another, which only something else can have stored, are shown, and
/// each can be saved and deleted.
#[laravel::test(app = create)]
async fn a_loop_that_something_else_left_is_shown_and_can_be_mended(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let one = add_category(&app, &eves, "One", None).await?;
    let two = add_category(&app, &eves, "Two", Some(one)).await?;
    db::table("content_terms")
        .filter(col("tag_id").eq(one))
        .update(values! { parent_id: two })
        .await?;

    let listed = page(&app, &eves, "/admin/categories").await;
    assert_eq!(column(&listed, "name"), ["Uncategorized", "One", "Two"]);
    assert_eq!(levels(&listed), [0, 0, 1]);
    let edit = format!("/admin/categories/{one}/edit");
    assert_eq!(page(&app, &eves, &edit).await["values"]["parent"], "");
    save(&app, &eves, "categories", one, &[("name", "One"), ("slug", "one")])
        .await
        .assert_redirect_to(&edit);
    assert_eq!(kept(one).await?.unwrap().1, None);
    assert_eq!(kept(two).await?.unwrap().1, Some(one));

    Ok(())
}

/// What a change holds of categories and tags it names by their keys and holds in the order of
/// those, whoever makes it: a change of theirs for itself, and a post with the others who file
/// posts. MySQL and MariaDB hold every row a statement passes, and choose the way themselves; on a
/// small table they would go by the key anyway, so the way is read from the statement
/// (`tests/concurrency.py` sees what it does on a larger one).
#[laravel::test(app = create)]
async fn what_a_change_holds_is_named_by_its_key_and_held_in_order(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let local = add_category(&app, &eves, "Local", Some(news)).await?;
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        seen.lock().unwrap_or_else(PoisonError::into_inner).push(sql);
    });
    let sent = || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner));
    let by_the_index = ["mysql", "mariadb"].contains(&driver().as_str());
    // On SQLite the statement is the same, without the words that hold.
    let on_a_server = driver() != "sqlite";
    let held = |sent: &[String]| -> Vec<String> {
        sent.iter()
            .filter(|sql| sql.starts_with("select id, type from tags"))
            .cloned()
            .collect()
    };
    let for_itself = |sql: &str| sql.contains("for update");
    let with_others = |sql: &str| sql.contains("for share") || sql.contains("lock in share mode");
    let (news, local) = (news.to_string(), local.to_string());

    sent();
    let title = [
        ("title", "Filed"),
        ("status", "draft"),
        ("categories", &*local),
        ("tags", "Rust"),
    ];
    add(&app, &eves, "posts", &title).await.assert_redirect();
    let filed = sent();
    let edit = format!("/admin/categories/{local}/edit");
    app.put(&edit)
        .with_cookies_from(&eves)
        .form(form(&[("name", "Local"), ("slug", "local")]))
        .await;
    let moved = sent();
    app.put(&edit)
        .with_cookies_from(&eves)
        .form(form(&[("name", "Local"), ("slug", "local"), ("parent", &news)]))
        .await;
    sent();
    app.post("/admin/categories/bulk")
        .with_cookies_from(&eves)
        .form([("action", "delete"), ("ids[]", &news)])
        .await
        .assert_redirect();
    let deleted = sent();
    app.post("/admin/tags/bulk")
        .with_cookies_from(&eves)
        .form([
            ("action", "delete".to_owned()),
            ("ids[]", term("content_tag", "Rust").await?.to_string()),
        ])
        .await
        .assert_redirect();
    let untagged = sent();

    for (what, sent, alone) in [
        ("a post", &filed, false),
        ("a move", &moved, true),
        ("a deletion", &deleted, true),
        ("a tag's deletion", &untagged, true),
    ] {
        let held = held(sent);
        assert_eq!(held.len(), 1, "{what} holds what it names in one statement: {sent:#?}");
        let sql = &held[0];
        assert!(
            sql.contains("where id in (") && sql.contains("order by id asc"),
            "{what}: {sql}"
        );
        assert_eq!(
            sql.contains("tags force index (primary)"),
            by_the_index,
            "{what}: {sql}"
        );
        assert_eq!(for_itself(sql), on_a_server && alone, "{what}: {sql}");
        assert_eq!(with_others(sql), on_a_server && !alone, "{what}: {sql}");
        // Nothing of these tables is written, or read again to decide by, before it is held.
        let at = sent.iter().position(|one| one == sql).unwrap();
        let begins = ["insert", "update", "delete"];
        let early: Vec<&String> = sent[..at]
            .iter()
            .filter(|one| begins.iter().any(|verb| one.starts_with(verb)))
            .filter(|one| !one.contains("content_entries") && !one.contains("sessions"))
            .collect();
        assert_eq!(early, Vec::<&String>::new(), "{what}");
    }
    let given: Vec<&String> = deleted.iter().filter(|sql| sql.contains("set parent_id")).collect();
    assert_eq!(given.len(), 1, "{deleted:#?}");
    assert_eq!(
        given[0].contains("content_terms force index (content_terms_parent_id_index)"),
        by_the_index,
        "{}",
        given[0]
    );

    Ok(())
}

/// Adds a category as the box on a post's form does.
async fn add_from_a_post(app: &Application, session: &TestResponse, pairs: &[(&str, &str)]) -> TestResponse {
    app.post("/admin/categories")
        .header("accept", "application/json")
        .header("x-requested-with", "XMLHttpRequest")
        .with_cookies_from(session)
        .form(form(pairs))
        .await
}

/// Whether the Categories box of the form at `path` is told how to add one.
async fn adds_one(app: &Application, session: &TestResponse, path: &str) -> Option<Value> {
    let props = page(app, session, path).await;
    let fields = props["fields"].as_array().expect("a form has fields").clone();

    fields
        .into_iter()
        .find(|field| field["key"] == "categories")
        .expect("the box is there")
        .get("adds")
        .cloned()
}

/// What a script is told of a category that wasn't added: the answer's status, and the sentence at
/// each field.
fn told(answer: &TestResponse) -> (u16, Value) {
    (answer.status().as_u16(), answer.json()["errors"].clone())
}

#[laravel::test(app = create)]
async fn a_category_is_added_from_a_posts_form_by_whoever_manages_categories(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts, cys) = (
        enter(&app, "Eve").await,
        enter(&app, "Art").await,
        enter(&app, "Cy").await,
    );
    let at = moment("2026-12-01T00:00:00Z");
    let news = add_category(&app, &eves, "News", None).await?;

    let offered = json!({ "to": "categories", "name": "name", "parent": "parent", "levels": 10, "noun": "Category" });
    assert_eq!(adds_one(&app, &eves, "/admin/posts/new").await, Some(offered.clone()));
    // Neither an author nor a contributor manages categories. Their form has no word of it, on a
    // new post and on their own, and what they send to the address is refused.
    for (session, account) in [(&arts, &people.author), (&cys, &people.contributor)] {
        let own = plant(Kind::Post, account, "Their own", Status::Draft, at).await?;
        for path in ["/admin/posts/new".to_owned(), format!("/admin/posts/{}/edit", own.id)] {
            assert_eq!(adds_one(&app, session, &path).await, None, "{path}");
        }
        add_from_a_post(&app, session, &[("name", "Theirs")])
            .await
            .assert_forbidden();
        assert_eq!(terms_called("content_category", "Theirs").await?, Vec::<i64>::new());
        // Eve edits the same post, and is offered it there.
        let path = format!("/admin/posts/{}/edit", own.id);
        assert_eq!(adds_one(&app, &eves, &path).await, Some(offered.clone()));
    }

    let added = add_from_a_post(&app, &eves, &[("name", "Local"), ("parent", &news.to_string())]).await;
    let local = term("content_category", "Local").await?;
    let default = term("content_category", "Uncategorized").await?;
    assert_eq!(
        (added.status().as_u16(), added.json()),
        (201, json!({ "id": local.to_string() }))
    );
    // It is the category the screen's own form would have made: a slug of its name, no description.
    assert_eq!(
        kept(local).await?,
        Some(("local".to_owned(), Some(news), String::new()))
    );
    // The next page is told nothing, and offers it, under its parent.
    let next = page(&app, &eves, "/admin/posts/new").await;
    assert_eq!(next["admin"]["notice"], Value::Null);
    let offers = next["fields"].as_array().unwrap().iter();
    let offers = offers.filter(|field| field["key"] == "categories");
    let offers: Vec<_> = offers.map(|field| field["options"].clone()).collect();
    assert_eq!(
        offers,
        [json!([
            [news.to_string(), "News", 0],
            [local.to_string(), "Local", 1],
            [default.to_string(), "Uncategorized", 0]
        ])]
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_category_from_a_posts_form_is_held_to_the_rules_of_its_own_screen(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?.to_string();
    add_category(&app, &eves, "Local", Some(news.parse()?)).await?;
    let gone = add_category(&app, &eves, "Gone", None).await?;
    bulk(&app, &eves, "categories", "delete", &[gone]).await;
    let gone = gone.to_string();
    let before = db::table("tags").count().await?;

    let one_too_long = "é".repeat(201);
    for (pairs, field, said) in [
        (vec![("name", "")], "name", "Name is required."),
        (vec![("name", " \t ")], "name", "Name is required."),
        (
            vec![("name", "NEWS")],
            "name",
            "There is a category with that name already.",
        ),
        (
            vec![("name", "local"), ("parent", &*news)],
            "name",
            "There is a category with that name under that parent already.",
        ),
        (
            vec![("name", &*one_too_long)],
            "name",
            "Name can be at most 200 characters.",
        ),
        // The parent was there when the form was opened.
        (
            vec![("name", "Orphan"), ("parent", &*gone)],
            "parent",
            "Choose one of the options for Parent Category.",
        ),
    ] {
        let refused = add_from_a_post(&app, &eves, &pairs).await;
        assert_eq!(told(&refused), (422, json!({ field: [said] })), "{pairs:?}");
    }
    assert_eq!(db::table("tags").count().await?, before);

    // Its longest name is taken whole, and one with a comma is one name.
    let longest = "é".repeat(200);
    for name in [&*longest, "Food, drink"] {
        let added = add_from_a_post(&app, &eves, &[("name", name)]).await;
        assert_eq!(added.status(), 201, "{}", added.text());
        term("content_category", name).await?;
    }

    // Ten levels deep and no deeper: a category at the tenth is a parent on neither form.
    let mut parent = news;
    for depth in 2..=11 {
        let name = format!("Level {depth}");
        let added = add_from_a_post(&app, &eves, &[("name", &name), ("parent", &parent)]).await;
        if depth <= 10 {
            assert_eq!(added.status(), 201, "{name}: {}", added.text());
            parent = added.json()["id"].as_str().expect("an id").to_owned();
        } else {
            let said = "Choose one of the options for Parent Category.";
            assert_eq!(told(&added), (422, json!({ "parent": [said] })));
        }
    }

    // A session that ended adds nothing, and the answer is one a script can tell.
    let ended = app.post("/admin/logout").with_cookies_from(&eves).await;
    let refused = add_from_a_post(&app, &ended, &[("name", "Later")]).await;
    assert_eq!(refused.status(), 401);
    assert_eq!(terms_called("content_category", "Later").await?, Vec::<i64>::new());

    Ok(())
}

/// The keys of the actions a row or a screen offers.
fn keys(actions: &Value) -> Vec<&str> {
    let actions = actions.as_array().expect("a list of actions");

    actions.iter().filter_map(|action| action["key"].as_str()).collect()
}

#[laravel::test(app = create)]
async fn the_default_category_is_offered_no_delete_on_its_row_nor_on_its_screen(
    app: Application,
) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    add_category(&app, &eves, "News", None).await?;
    let news = term("content_category", "News").await?;
    add(&app, &eves, "posts", &[("title", "Filed nowhere")]).await;
    let default = term("content_category", "Uncategorized").await?;
    add(&app, &eves, "tags", &[("name", "Rust")]).await;
    let rust = term("content_tag", "Rust").await?;

    let without = async |path: &str| {
        let props = page(&app, &eves, path).await;
        let rows = props["rows"].as_array().expect("a list has rows").clone();
        let marked = rows.into_iter().filter(|row| row.get("without").is_some());

        marked.map(|row| (row["id"].clone(), row["without"].clone())).collect()
    };
    let marked: Vec<(Value, Value)> = without("/admin/categories").await;
    assert_eq!(marked, [(json!(default.to_string()), json!(["delete"]))]);
    // It is the one row, however the list is asked for.
    for path in ["/admin/categories?s=uncat", "/admin/categories?orderby=name&order=desc"] {
        assert_eq!(without(path).await, marked, "{path}");
    }
    assert_eq!(without("/admin/tags").await, Vec::<(Value, Value)>::new());

    for (path, offered) in [
        (format!("/admin/categories/{default}/edit"), vec![]),
        (format!("/admin/categories/{news}/edit"), vec!["delete"]),
        (format!("/admin/tags/{rust}/edit"), vec!["delete"]),
    ] {
        let props = page(&app, &eves, &path).await;
        assert_eq!(keys(&props["actions"]), offered, "{path}");
    }
    // Sent all the same, as a page opened before it was the default one can, it is refused.
    let left = "No categories were deleted. The default category can't be deleted and was left: a post with no other \
                is put under it.";
    let sent = bulk(&app, &eves, "categories", "delete", &[default]).await;
    assert_eq!(
        notice(&app, &sent, "/admin/categories").await,
        json!({ "kind": "error", "message": left })
    );
    assert!(kept(default).await?.is_some());

    Ok(())
}

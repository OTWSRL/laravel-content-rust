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
    let world = term("category", "World News").await?;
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
        [
            "art",
            "Uncategorized",
            "World News",
            "\u{2014} Asia",
            "\u{2014} Europe",
            "\u{2014} \u{2014} Italy"
        ]
    );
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
    let found = page(&app, &eves, "/admin/categories?s=world-n").await;
    assert_eq!(column(&found, "name"), ["World News"]);
    let sorted = page(&app, &eves, "/admin/categories?orderby=name&order=desc").await;
    assert_eq!(
        column(&sorted, "name"),
        ["World News", "Uncategorized", "Italy", "Europe", "Asia", "art"]
    );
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
    term("post_tag", "News").await?;
    assert_eq!(
        refusal(&app, &eves, "tags", &[("name", "nEWS")]).await,
        json!({ "name": "There is a tag with that name already." })
    );
    add(&app, &eves, "tags", &[("name", "Rust")]).await.assert_redirect();
    let rust = term("post_tag", "Rust").await?;
    let renamed = save(&app, &eves, "tags", rust, &[("name", "News"), ("slug", "rust")]).await;
    assert_eq!(
        errors(&app, &renamed, &format!("/admin/tags/{rust}/edit")).await,
        json!({ "name": "There is a tag with that name already." })
    );
    // Its own name, in other letters, is no other's.
    save(&app, &eves, "tags", rust, &[("name", "RUST"), ("slug", "rust")])
        .await
        .assert_redirect();
    term("post_tag", "RUST").await?;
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
        let id = term("post_tag", name).await?;
        assert_eq!(kept(id).await?.unwrap().0, slug, "{name}");
    }
    let climate = term("post_tag", "Climate & Energy").await?;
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
    term("post_tag", "Climate").await?;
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
    assert_eq!(kept(term("category", "Warm").await?).await?.unwrap().0, "the-climate");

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
    let (slug, _, described) = kept(term("post_tag", &whole).await?).await?.unwrap();
    assert!(slug.len() <= 200 && slug.starts_with("zh"), "{slug}");
    assert_eq!(described.chars().count(), 5_000);

    // A refusal leaves nothing behind: only what was added is there, and the default category.
    assert_eq!(terms_called("category", "News").await?, Vec::<i64>::new());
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
        .create(json!({ "en": "A tag" }), Some("post_tag"))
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
    let default = term("category", "Uncategorized").await?;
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
    Taggable::<Tag>::for_model("video", only_mid).attach(&[mid]).await?;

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
    assert!(video.is_empty(), "another kind of record is given nothing: {video:?}");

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
    let rust = term("post_tag", "Rust").await?;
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
    term("category", "News").await?;
    term("post_tag", "Rust").await?;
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
    let rust = term("post_tag", "Rust").await?;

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
    assert_eq!(terms_called("category", "Theirs").await?, Vec::<i64>::new());
    assert_eq!(terms_called("post_tag", "Theirs").await?, Vec::<i64>::new());
    assert!(kept(news).await?.is_some() && kept(rust).await?.is_some());

    // The capability alone is enough, with no right to write a post; and Eve's menu has both.
    let tags = enter(&app, "Tag").await;
    add(&app, &tags, "tags", &[("name", "Ferris")]).await.assert_redirect();
    term("post_tag", "Ferris").await?;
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
    term("category", "Headlines").await?;
    let seen = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    saved(&eves, "Stories", &seen).await.assert_redirect_to(&edit);
    term("category", "Stories").await?;

    Ok(())
}

/// What the application made through Spatie's package, with no row of this package's, is on the
/// screens all the same, and is given its row when it is saved there.
#[laravel::test(app = create)]
async fn what_something_else_made_is_shown_and_taken_in_when_it_is_saved(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let tags = Tags::new("en")?;
    let shop = tags
        .create(json!({ "en": "Shop", "it": "Negozio" }), Some("category"))
        .await?;
    let sale = tags.create(json!({ "en": "On Sale" }), Some("post_tag")).await?;
    let italian = tags.create(json!({ "it": "Saldi" }), Some("post_tag")).await?;

    let listed = page(&app, &eves, "/admin/categories").await;
    assert_eq!(
        (column(&listed, "name"), column(&listed, "slug")),
        (vec!["Shop".into()], vec!["shop".into()])
    );
    // Until then no other is put under it: this package keeps what is under what.
    assert_eq!(
        choices(&app, &eves, "/admin/categories", "parent").await,
        Vec::<String>::new()
    );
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

    let listed = column(&page(&app, &eves, "/admin/categories").await, "name");
    assert_eq!(listed, ["Uncategorized", "One", "\u{2014} Two"]);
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
            ("ids[]", term("post_tag", "Rust").await?.to_string()),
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

//! What a post is filed under: the two boxes on its form, the list's columns and its filter, and
//! the names the Tags box suggests.

mod common;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::{Value, json};
use spatie_tags::{HasTags, Tag, Taggable, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";

/// Adds a draft titled `title` with `filed`, and returns it.
async fn draft(
    app: &Application,
    session: &TestResponse,
    title: &str,
    filed: &[(&str, &str)],
) -> laravel::Result<Entry> {
    let added = add(
        app,
        session,
        "posts",
        &[&[("title", title), ("status", "draft")], filed].concat(),
    )
    .await;
    assert_eq!(errors(app, &added, "/admin/posts/new").await, json!({}), "{title}");

    titled(title).await
}

/// What the edit form of the post `id` shows in its two boxes.
async fn boxes(app: &Application, session: &TestResponse, id: i64) -> (String, String) {
    let values = page(app, session, &format!("/admin/posts/{id}/edit")).await["values"].clone();
    let shown = |key: &str| values[key].as_str().expect("the box has a value").to_owned();

    (shown("categories"), shown("tags"))
}

/// What a save of the post `id` with `filed` is refused with; an empty object when it is made.
async fn saved(app: &Application, session: &TestResponse, id: i64, filed: &[(&str, &str)]) -> Value {
    let pairs = [&[("title", "Saved"), ("status", "draft")], filed].concat();
    let answered = save(app, session, "posts", id, &pairs).await;

    errors(app, &answered, &format!("/admin/posts/{id}/edit")).await
}

fn keys(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();

    ids.join(",")
}

#[laravel::test(app = create)]
async fn a_post_is_filed_from_its_form_and_shows_it_in_the_list(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    account_as("Art", "author").await?;
    let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);

    // None chosen: the default category, made for the first post that needs it, and once.
    let first = draft(&app, &arts, "First", &[]).await?;
    let second = draft(&app, &arts, "Second", &[]).await?;
    let default = term("content_category", "Uncategorized").await?;
    assert_eq!(
        (carried(first.id).await?, carried(second.id).await?),
        (vec![default], vec![default])
    );

    // Chosen and typed: an author makes a tag by typing it, and finds one whatever the capitals.
    let news = add_category(&app, &eves, "News", None).await?;
    let local = add_category(&app, &eves, "Local", Some(news)).await?;
    let filed = [("categories", &*keys(&[local, news])), ("tags", "Rust , web dev,Rust,")];
    let third = draft(&app, &arts, "Third", &filed).await?;
    let (rust, web) = (
        term("content_tag", "Rust").await?,
        term("content_tag", "web dev").await?,
    );
    let on_third: BTreeSet<i64> = [local, news, rust, web].into();
    assert_eq!(carried(third.id).await?, on_third.into_iter().collect::<Vec<_>>());
    let fourth = draft(&app, &arts, "Fourth", &[("tags", "RUST, Web Dev, web-dev")]).await?;
    assert_eq!(carried(fourth.id).await?, {
        let mut on_fourth = [default, rust, web];
        on_fourth.sort_unstable();
        on_fourth
    });

    // The form shows both by name, and the list too; a page's list has neither.
    assert_eq!(
        boxes(&app, &arts, third.id).await,
        (keys(&[local, news]), "Rust, web dev".to_owned())
    );
    let listed = page(&app, &arts, "/admin/posts?orderby=title&order=asc").await;
    let labels: Vec<&str> = listed["resource"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|column| column["label"].as_str())
        .collect();
    assert_eq!(labels, ["Title", "Author", "Categories", "Tags", "Date"]);
    assert_eq!(column(&listed, "title"), ["First", "Fourth", "Second", "Third"]);
    assert_eq!(
        column(&listed, "categories"),
        ["Uncategorized", "Uncategorized", "Uncategorized", "Local, News"]
    );
    assert_eq!(column(&listed, "tags"), ["—", "Rust, web dev", "—", "Rust, web dev"]);
    let choices = page(&app, &arts, "/admin/posts/new").await["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == "categories")
        .expect("the Categories box")["options"]
        .clone();
    assert_eq!(
        choices,
        json!([
            [news.to_string(), "News", 0],
            [local.to_string(), "Local", 1],
            [default.to_string(), "Uncategorized", 0]
        ])
    );

    // Fewer than it had: what is gone from the form is taken off, and the tags stay in the site.
    assert_eq!(
        saved(
            &app,
            &arts,
            third.id,
            &[("categories", &news.to_string()), ("tags", "web dev")]
        )
        .await,
        json!({})
    );
    let mut left = [news, web];
    left.sort_unstable();
    assert_eq!(carried(third.id).await?, left);
    // Emptied, it is under the default category again.
    assert_eq!(saved(&app, &arts, third.id, &[]).await, json!({}));
    assert_eq!(carried(third.id).await?, [default]);
    term("content_tag", "Rust").await?;

    Ok(())
}

/// A page is filed under nothing, whatever its form is sent.
#[laravel::test(app = create)]
async fn a_page_has_no_categories_and_no_tags(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let sent = [
        ("title", "About"),
        ("status", "publish"),
        ("categories", &*news.to_string()),
        ("tags", "Rust"),
    ];
    add(&app, &eves, "pages", &sent).await;
    let about = titled("About").await?;
    let past = app
        .put(format!("/admin/direct/pages/{}", about.id))
        .with_cookies_from(&eves);
    assert_eq!(past.form(form(&sent)).await.text(), "saved");
    assert_eq!(carried(about.id).await?, Vec::<i64>::new());
    assert_eq!(terms_called("content_tag", "Rust").await?, Vec::<i64>::new());
    let listed = page(&app, &eves, "/admin/pages").await;
    assert_eq!(listed["resource"]["filters"].as_array().unwrap().len(), 1);
    assert_eq!(listed["rows"][0]["cells"].get("categories"), None);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_save_writes_what_it_changes_and_nothing_else(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?.to_string();
    let filed = [("categories", &*news), ("tags", "Rust, web")];
    let post = draft(&app, &eves, "Filed", &filed).await?;

    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        let writes = ["insert", "update", "delete"].iter().any(|verb| sql.starts_with(verb));
        if writes
            && ["taggables", "tags", "content_terms"]
                .iter()
                .any(|table| sql.contains(&format!(" {table} ")))
        {
            seen.lock().unwrap_or_else(PoisonError::into_inner).push(sql);
        }
    });
    let wrote = || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner));

    // As it was, in any order: nothing.
    for tags in ["Rust, web", "web, Rust"] {
        assert_eq!(
            saved(&app, &eves, post.id, &[("categories", &news), ("tags", tags)]).await,
            json!({})
        );
        assert_eq!(wrote(), Vec::<String>::new(), "{tags}");
    }
    // One taken off, and one given: one statement of each, about those alone.
    assert_eq!(
        saved(&app, &eves, post.id, &[("categories", &news), ("tags", "Rust")]).await,
        json!({})
    );
    let ran = wrote();
    assert!(ran.len() == 1 && ran[0].starts_with("delete from taggables"), "{ran:?}");
    assert_eq!(
        saved(&app, &eves, post.id, &[("categories", &news), ("tags", "Rust, WEB")]).await,
        json!({})
    );
    let ran = wrote();
    assert!(ran.len() == 1 && ran[0].starts_with("insert"), "{ran:?}");

    Ok(())
}

#[laravel::test(app = create)]
async fn what_a_post_cannot_be_filed_under_is_said_at_its_box(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let post = draft(&app, &eves, "Post", &[("tags", "Rust")]).await?;
    let rust = term("content_tag", "Rust").await?;
    let before = (carried(post.id).await?, db::table("tags").count().await?);

    let no_choice = json!({ "categories": "Choose from the options for Categories." });
    for categories in ["999", &rust.to_string(), "x", &format!("{news},999")] {
        assert_eq!(
            saved(&app, &eves, post.id, &[("categories", categories)]).await,
            no_choice
        );
        // Past the admin's look at the choices, the change says so itself.
        let sent = form(&[("title", "Saved"), ("status", "draft"), ("categories", categories)]);
        let past = app
            .put(format!("/admin/direct/posts/{}", post.id))
            .with_cookies_from(&eves);
        let answered = past.form(sent.clone()).await.text();
        assert!(
            answered.contains("Choose from the options for Categories."),
            "{answered}"
        );
        let past = app
            .post("/admin/direct/posts")
            .with_cookies_from(&eves)
            .form(sent)
            .await;
        let answered = format!("{}{}", past.text(), errors(&app, &past, "/admin/posts/new").await);
        assert!(
            answered.contains("Choose from the options for Categories."),
            "{answered}"
        );
    }
    let names: Vec<String> = (0..50).map(|number| format!("Tag {number}")).collect();
    for (tags, said) in [
        (
            names.join(","),
            "A post takes 50 categories and tags at most, and this would be 51.",
        ),
        (
            format!("{},One more", names.join(",")),
            "Tags: at most 50 can be added.",
        ),
        (
            "Fine, \u{200b}".to_owned(),
            "A tag needs at least one letter, digit, punctuation mark or symbol.",
        ),
        (
            "x".repeat(201),
            "Tags: a name can be at most 200 characters, and “xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx…” is longer.",
        ),
    ] {
        assert_eq!(
            saved(&app, &eves, post.id, &[("tags", &tags)]).await,
            json!({ "tags": said })
        );
    }
    // Nothing was filed, and none of the names was made a tag.
    assert_eq!((carried(post.id).await?, db::table("tags").count().await?), before);
    assert_eq!(db::table("content_terms").count().await?, before.1);

    // As many as may be are taken: a category and forty-nine tags.
    assert_eq!(
        saved(&app, &eves, post.id, &[("tags", &names[..49].join(","))]).await,
        json!({})
    );
    assert_eq!(carried(post.id).await?.len(), 50);
    // More, which something else gave it, may be saved as they are, and lose one.
    for number in 0..5 {
        let more = Tags::new("en")?
            .create(json!({ "en": format!("More {number}") }), Some("content_tag"))
            .await?;
        Taggable::<Tag>::for_model("content_entry", post.id)
            .attach(&[more.id])
            .await?;
    }
    let (categories, tags) = boxes(&app, &eves, post.id).await;
    assert_eq!(
        saved(&app, &eves, post.id, &[("categories", &categories), ("tags", &tags)]).await,
        json!({})
    );
    assert_eq!(carried(post.id).await?.len(), 55);
    let (fewer, _) = tags.rsplit_once(", ").unwrap();
    assert_eq!(
        saved(&app, &eves, post.id, &[("categories", &categories), ("tags", fewer)]).await,
        json!({})
    );
    assert_eq!(carried(post.id).await?.len(), 54);
    let swapped = format!("{fewer}, Another, And another");
    assert_eq!(
        saved(&app, &eves, post.id, &[("categories", &categories), ("tags", &swapped)]).await,
        json!({ "tags": "Tags: at most 50 can be added." })
    );

    Ok(())
}

/// A post that is refused leaves no tag behind, and neither does one that isn't the person's.
#[laravel::test(app = create)]
async fn a_refused_post_makes_no_tag(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts, cys) = (
        enter(&app, "Eve").await,
        enter(&app, "Art").await,
        enter(&app, "Cy").await,
    );
    let eve_s = plant(Kind::Post, &people.editor, "Eve's", Status::Publish, moment(NOW)).await?;
    let taken = [("slug", "eve-s"), ("tags", "Made by accident"), ("status", "publish")];
    let long = format!("/{}", "x".repeat(300));
    for sent in [
        &[("title", ""), ("tags", "Made by accident"), ("status", "draft")][..],
        &[("title", "T"), ("tags", "Made by accident"), ("status", "nope")],
        &[
            ("title", "T"),
            ("tags", "Made by accident"),
            ("categories", "999"),
            ("status", "draft"),
        ],
        &[
            ("title", "T"),
            ("tags", "Made by accident"),
            ("slug", &long),
            ("status", "draft"),
        ],
        &[
            ("title", "T"),
            ("tags", "Made by accident"),
            ("published_at", "never"),
            ("status", "draft"),
        ],
    ] {
        let refused = add(&app, &eves, "posts", sent).await;
        assert_ne!(errors(&app, &refused, "/admin/posts/new").await, json!({}), "{sent:?}");
    }
    // Somebody else's post is not Art's to file, and publishing is not Cy's to do.
    save(
        &app,
        &arts,
        "posts",
        eve_s.id,
        &[&[("title", "Art's now")], &taken[..]].concat(),
    )
    .await;
    add(&app, &cys, "posts", &[&[("title", "Cy's")], &taken[..]].concat()).await;
    assert_eq!(
        terms_called("content_tag", "Made by accident").await?,
        Vec::<i64>::new()
    );
    assert_eq!(carried(eve_s.id).await?, Vec::<i64>::new());
    // Cy files what is Cy's.
    let own = draft(&app, &cys, "Cy's own", &[("tags", "Made on purpose")]).await?;
    assert_eq!(carried(own.id).await?.len(), 2);

    Ok(())
}

/// A name stands for the tag that goes by it, or for the one whose slug was made of it.
#[laravel::test(app = create)]
async fn a_typed_name_finds_its_tag(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = draft(&app, &eves, "Post", &[("tags", "C, C++, Città, !!!")]).await?;
    let own = carried(post.id).await?;
    // "C" and "C++" make one slug: they were typed together and are one tag, the first of them.
    assert_eq!(own.len(), 4);
    let (c, city) = (term("content_tag", "C").await?, term("content_tag", "Città").await?);
    add(&app, &eves, "tags", &[("name", "C++")]).await.assert_redirect();
    let plus = term("content_tag", "C++").await?;

    let on = async |title: &str, tags: &str| -> laravel::Result<Vec<i64>> {
        let filed = draft(&app, &eves, title, &[("tags", tags)]).await?;
        let default = term("content_category", "Uncategorized").await?;
        Ok(carried(filed.id)
            .await?
            .into_iter()
            .filter(|id| *id != default)
            .collect())
    };
    // Now that each has its tag, each name finds its own, though they share a slug's beginning.
    assert_eq!(on("One", "c++").await?, [plus]);
    assert_eq!(on("Two", "c").await?, [c]);
    assert_eq!(on("Three", "CITTÀ").await?, [city]);
    // Renamed, a tag is still found by the name its slug was made of, and by its new one.
    save(&app, &eves, "tags", city, &[("name", "Town"), ("slug", "citta")]).await;
    assert_eq!(on("Four", "Città").await?, [city]);
    assert_eq!(on("Five", "town").await?, [city]);
    // A tag that something else made is found by its name, and is given its row then.
    let sale = Tags::new("en")?
        .create(json!({ "en": "Summer Sale" }), Some("content_tag"))
        .await?;
    assert_eq!(on("Six", "summer sale").await?, [sale.id]);
    assert_eq!(on("Seven", "Summer Sale").await?, [sale.id]);
    let rows = db::table("content_terms")
        .filter(col("tag_id").eq(sale.id))
        .count()
        .await?;
    assert_eq!(rows, 1);
    // A tag of another type, or a category, of the same name is another thing.
    Tags::new("en")?.create(json!({ "en": "Red" }), Some("colour")).await?;
    add_category(&app, &eves, "Green", None).await?;
    let made = on("Eight", "Red, Green").await?;
    assert_eq!(made.len(), 2);
    assert_eq!(
        BTreeSet::from_iter(made),
        [term("content_tag", "Red").await?, term("content_tag", "Green").await?].into()
    );

    Ok(())
}

/// Something else in the application may have given a post tags this package would not make. A
/// save of the post's form does nothing to them that its person didn't ask for.
#[laravel::test(app = create)]
async fn a_save_leaves_what_the_boxes_cannot_show(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = draft(&app, &eves, "Post", &[("tags", "Rust")]).await?;
    let tags = Tags::new("en")?;
    let mut others = Vec::new();
    for (name, kind) in [
        ("Food, Drink", Some("content_tag")),
        ("Twin", Some("content_tag")),
        ("Twin", Some("content_tag")),
        ("Red", Some("colour")),
        ("Loose", None),
        ("Shop", Some("content_category")),
    ] {
        others.push(tags.create(json!({ "en": name }), kind).await?.id);
    }
    post.taggable().attach(&others).await?;
    let before = carried(post.id).await?;
    let (categories, names) = boxes(&app, &eves, post.id).await;
    assert_eq!(names, "Rust, Twin, Twin");
    assert_eq!(
        categories.split(',').count(),
        2,
        "a category with no row of ours is shown"
    );

    // As the box shows them, and with a name taken off: the comma's tag stays, and both twins.
    let filed = |tags: &'static str| [("categories", categories.clone()), ("tags", tags.to_owned())];
    for (tags, gone) in [
        ("Rust, Twin, Twin", None),
        ("Twin", Some(term("content_tag", "Rust").await?)),
    ] {
        let filed = filed(tags);
        let filed: Vec<(&str, &str)> = filed.iter().map(|(key, value)| (*key, value.as_str())).collect();
        assert_eq!(saved(&app, &eves, post.id, &filed).await, json!({}));
        let left: Vec<i64> = before.iter().copied().filter(|id| Some(*id) != gone).collect();
        assert_eq!(carried(post.id).await?, left);
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_post_that_is_deleted_for_good_takes_its_links_with_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let mut posts = Vec::new();
    for number in 0..3 {
        posts.push(
            draft(&app, &eves, &format!("Post {number}"), &[("tags", "Rust, web")])
                .await?
                .id,
        );
    }
    // Another kind of record, with the key one of the posts has.
    let rust = term("content_tag", "Rust").await?;
    Taggable::<Tag>::for_model("video", posts[0]).attach(&[rust]).await?;
    let links = async || db::table("taggables").count().await;
    assert_eq!(links().await?, 10);

    // In the Trash a post keeps what it is filed under, and has it when it is restored.
    bulk(&app, &eves, "posts", "trash", &posts).await;
    assert_eq!(links().await?, 10);
    bulk(&app, &eves, "posts", "restore", &posts[2..]).await;
    bulk(&app, &eves, "posts", "delete", &posts).await;
    assert_eq!(links().await?, 4, "the restored post's three, and the video's");
    assert_eq!(carried(posts[2]).await?.len(), 3);
    term("content_tag", "Rust").await?;

    // Deleted by the application through the model, it takes them too.
    let entry = Entry::find(posts[2]).await?.expect("restored");
    entry.delete().await?;
    assert_eq!(links().await?, 1);
    assert_eq!(people.editor.name, "Eve");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_list_is_narrowed_to_a_category_and_what_is_under_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Eve", "editor").await?;
    account_as("Cy", "contributor").await?;
    let (eves, cys) = (enter(&app, "Eve").await, enter(&app, "Cy").await);
    let news = add_category(&app, &eves, "News", None).await?;
    let local = add_category(&app, &eves, "Local", Some(news)).await?;
    let empty = add_category(&app, &eves, "Empty", None).await?;
    for (title, categories) in [
        ("In the news", keys(&[news])),
        ("In both", keys(&[news, local])),
        ("Close by", keys(&[local])),
        ("Elsewhere", String::new()),
    ] {
        draft(&app, &eves, title, &[("categories", &categories), ("tags", "Rust")]).await?;
    }
    draft(&app, &cys, "Cy's news", &[("categories", &keys(&[news]))]).await?;

    let listed = page(&app, &eves, "/admin/posts").await;
    let default = term("content_category", "Uncategorized").await?;
    let indented = format!("{}Local", "\u{a0}".repeat(3));
    assert_eq!(
        listed["resource"]["filters"][1],
        json!({ "key": "category", "label": "All Categories", "options": [
            [empty.to_string(), "Empty"],
            [news.to_string(), "News"],
            [local.to_string(), indented],
            [default.to_string(), "Uncategorized"]
        ] })
    );
    let narrowed = async |session: &TestResponse, query: String| {
        let shown = page(&app, session, &format!("/admin/posts?orderby=title&order=asc&{query}")).await;
        let titles = titles(&shown);
        assert_eq!(shown["shown"]["total"], titles.len(), "{query}");
        titles
    };
    let under = |id: i64| format!("filter[category]={id}");
    assert_eq!(
        narrowed(&eves, under(news)).await,
        ["Close by", "Cy's news", "In both", "In the news"]
    );
    assert_eq!(narrowed(&eves, under(local)).await, ["Close by", "In both"]);
    assert_eq!(narrowed(&eves, under(empty)).await, Vec::<String>::new());
    assert_eq!(
        narrowed(&eves, format!("{}&s=in", under(news))).await,
        ["In both", "In the news"]
    );
    assert_eq!(
        narrowed(&eves, format!("{}&filter[month]=2026-12&view=draft", under(local))).await,
        ["Close by", "In both"]
    );
    assert_eq!(
        narrowed(&eves, format!("{}&view=publish", under(news))).await,
        Vec::<String>::new()
    );
    // A category that isn't there, or a tag's key, is no filter, as an unknown month is none.
    let rust = term("content_tag", "Rust").await?;
    assert_eq!(narrowed(&eves, under(999)).await.len(), 5);
    assert_eq!(narrowed(&eves, under(rust)).await.len(), 5);
    // A contributor is shown no more of a category than of the list.
    assert_eq!(narrowed(&cys, under(news)).await, ["Cy's news"]);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_tags_box_suggests_names_to_who_writes_posts(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let people = people().await?;
    role_with("reader", &["access_admin"]).await?;
    account_as("Rea", "reader").await?;
    let (eves, cys) = (enter(&app, "Eve").await, enter(&app, "Cy").await);
    let names = async |session: &TestResponse, query: &str| -> Value {
        let answered = app
            .get(format!("/admin/tags/names{query}"))
            .with_cookies_from(session)
            .await;
        answered.assert_ok();
        answered.json()
    };
    assert_eq!(names(&cys, "").await, json!([]));

    let published = async |title: &str, status: Status, at: &str, tags: &str| -> laravel::Result<()> {
        let post = plant(Kind::Post, &people.editor, title, status, moment(at)).await?;
        let shown = [
            ("title", title),
            ("status", status.name()),
            ("tags", tags),
            ("published_at", &at[..16]),
        ];
        save(&app, &eves, "posts", post.id, &shown).await;
        assert_eq!(Entry::find(post.id).await?.unwrap().status, status);
        Ok(())
    };
    published("One", Status::Publish, "2026-12-01T08:00:00Z", "Rust, Trust, 100% wool").await?;
    published("Two", Status::Publish, "2026-12-02T08:00:00Z", "Rust").await?;
    published("Later", Status::Publish, "2027-02-02T08:00:00Z", "Rust, Trust, Éclair").await?;
    published("Unfinished", Status::Draft, "2026-12-03T08:00:00Z", "Rust, 1000 words").await?;

    // What was typed, in the middle of a name too, whatever the capitals; from two letters on.
    assert_eq!(
        names(&cys, "?lookup=tags&s=RUST").await,
        json!([["Rust", 0], ["Trust", 0]])
    );
    assert_eq!(names(&cys, "?lookup=tags&s=r").await, json!([]));
    // (SQLite knows the capitals of the Latin alphabet alone.)
    let typed = if driver() == "sqlite" { "%C3%89c" } else { "%C3%A9c" };
    let found = names(&cys, &format!("?lookup=tags&s={typed}")).await;
    assert_eq!(found, json!([["Éclair", 0]]));
    // `%` and `_` are what was typed, and nothing more.
    assert_eq!(names(&cys, "?lookup=tags&s=0%25").await, json!([["100% wool", 0]]));
    assert_eq!(names(&cys, "?lookup=tags&s=__").await, json!([]));
    // Nothing typed, or a question for another field: the most used, by published posts alone.
    let used = json!([["Rust", 2], ["100% wool", 1], ["Trust", 1]]);
    assert_eq!(names(&cys, "").await, used);
    assert_eq!(names(&cys, "?lookup=author&s=Rust").await, used);

    // Bounded, by name; and a name that has a comma can't be typed into the box.
    for number in 10..40 {
        add(&app, &eves, "tags", &[("name", &format!("Many {number}"))]).await;
    }
    Tags::new("en")?
        .create(json!({ "en": "Food, drink" }), Some("content_tag"))
        .await?;
    Tags::new("en")?.create(json!({ "en": "Foot" }), Some("colour")).await?;
    let many = names(&cys, "?lookup=tags&s=many").await;
    assert_eq!(many.as_array().unwrap().len(), 20);
    assert_eq!(many[0][0], "Many 10");
    assert_eq!(names(&cys, "?lookup=tags&s=foo").await, json!([]));

    // Nobody else is told them: not one who may only come in, and not a visitor.
    let reader = enter(&app, "Rea").await;
    for query in ["", "?lookup=tags&s=rust"] {
        let path = format!("/admin/tags/names{query}");
        app.get(&path).with_cookies_from(&reader).await.assert_forbidden();
        app.get(&path).await.assert_redirect_to("/admin/login");
    }

    Ok(())
}

/// A form says what it showed of a post's categories and tags too.
#[laravel::test(app = create)]
async fn a_form_opened_before_the_post_was_filed_anew_saves_nothing(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = draft(&app, &eves, "Post", &[("tags", "Rust")]).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);
    let seen = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    // Filed in another window, and by nothing else changed.
    let categories = boxes(&app, &eves, post.id).await.0;
    save(
        &app,
        &eves,
        "posts",
        post.id,
        &[
            ("title", "Post"),
            ("slug", &post.slug),
            ("status", "draft"),
            ("categories", &categories),
            ("tags", "Rust, web"),
        ],
    )
    .await;
    let mut sent = form(&[
        ("title", "Late"),
        ("status", "draft"),
        ("categories", &categories),
        ("tags", "Rust"),
    ]);
    sent.push(("seen".to_owned(), seen));
    let late = app.put(&edit).with_cookies_from(&eves).form(sent).await;
    let said = notice(&app, &late, &edit).await;
    assert_eq!(said["kind"], "error", "{said}");
    assert_eq!(boxes(&app, &eves, post.id).await.1, "Rust, web");
    assert_eq!(Entry::find(post.id).await?.unwrap().title, "Post");

    Ok(())
}

fn in_italian() -> Application {
    bare().with_env("CONTENT_LOCALE", "it").create()
}

/// The language is a part of what is stored, and of the statements that look for names.
#[laravel::test(app = in_italian)]
async fn names_are_stored_and_found_under_the_sites_language(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let post = draft(&app, &eves, "Filed", &[("tags", "Caffè, ragù, Tè")]).await?;
    let italian = Tags::<Tag>::new("it")?;
    let kept = italian.find("Caffè", Some("content_tag")).await?.expect("the tag");
    assert_eq!(json!(kept.name), json!({ "it": "Caffè" }));
    assert_eq!(boxes(&app, &eves, post.id).await.1, "Caffè, ragù, Tè");

    // A name from when the site had another language is shown, and is no part of a search until its
    // tag is saved again, whatever is changed there.
    let old = italian.find("Tè", Some("content_tag")).await?.expect("the tag").id;
    let kept = db::table("tags").filter(col("id").eq(old));
    kept.update(values! { name: json!({ "en": "Tea" }) }).await?;
    let found = async || -> laravel::Result<usize> {
        let listed = page(&app, &eves, "/admin/tags?s=tea").await;
        Ok(listed["rows"].as_array().expect("a list has rows").len())
    };
    assert_eq!(column(&page(&app, &eves, "/admin/tags").await, "name").len(), 3);
    assert!(column(&page(&app, &eves, "/admin/tags").await, "name").contains(&"Tea".to_owned()));
    assert_eq!(found().await?, 0);
    save(&app, &eves, "tags", old, &[("name", "Tea"), ("slug", "te")])
        .await
        .assert_redirect();
    assert_eq!(found().await?, 1);
    let names = Tag::find(old).await?.expect("the tag").name.0;
    assert_eq!(names, json!({ "en": "Tea", "it": "Tea" }));

    Ok(())
}

/// The language goes into statements as part of a path. Any other word stops the application when
/// it starts, and says what to set.
#[tokio::test]
async fn a_language_that_is_no_languages_name_stops_the_start() {
    for (language, starts) in [
        ("en", true),
        ("pt-BR", true),
        ("zh_Hant", true),
        ("e n", false),
        ("en'", false),
        ("en\"') or 1=1 --", false),
        ("è", false),
    ] {
        let booted = bare().with_env("CONTENT_LOCALE", language).create().boot().await;
        match (booted, starts) {
            (Ok(_), true) => {}
            (Err(error), false) => assert!(error.to_string().contains("CONTENT_LOCALE is"), "{language:?}: {error}"),
            (Ok(_), false) => panic!("{language:?} was taken"),
            (Err(error), true) => panic!("{language:?}: {error}"),
        }
    }
}

#[laravel::test(app = create)]
async fn a_category_added_from_a_full_posts_form_is_made_and_the_post_says_it_holds_no_more(
    app: Application,
) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let news = add_category(&app, &eves, "News", None).await?;
    let names: Vec<String> = (0..49).map(|number| format!("Tag {number}")).collect();
    let tags = names.join(",");
    let news = news.to_string();
    let post = draft(&app, &eves, "Full", &[("categories", &news), ("tags", &tags)]).await?;
    let before = carried(post.id).await?;
    assert_eq!(before.len(), 50);

    // Adding one files nothing: it stands ticked on a form that isn't saved yet.
    let added = app
        .post("/admin/categories")
        .header("accept", "application/json")
        .with_cookies_from(&eves)
        .form(form(&[("name", "One more")]))
        .await;
    assert_eq!(added.status(), 201, "{}", added.text());
    assert_eq!(carried(post.id).await?, before);
    let both = format!("{news},{}", term("content_category", "One more").await?);
    assert_eq!(
        saved(&app, &eves, post.id, &[("categories", &both), ("tags", &tags)]).await,
        json!({ "categories": "A post takes 50 categories and tags at most, and this would be 51." })
    );
    assert_eq!(carried(post.id).await?, before);
    // With one taken off, the new one is in.
    let only = term("content_category", "One more").await?.to_string();
    assert_eq!(
        saved(&app, &eves, post.id, &[("categories", &only), ("tags", &tags)]).await,
        json!({})
    );
    assert_eq!(carried(post.id).await?.len(), 50);

    Ok(())
}

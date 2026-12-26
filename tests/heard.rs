//! Categories and tags that the application makes and renames, through a listener, through a model of its own, or
//! behind a listener that fails: each is found by the name it has, and nobody makes a second one by typing it.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::*;
use laravel::db::{self, Builder, Json, col, values};
use laravel::event::Event;
use laravel::model::{Changes, Column, Created, Deleted, Draft, Hooks, Updated, model};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TermKind, find_term, post_counts};
use serde_json::{Value, json};
use spatie_tags::spatie_translatable::{self, HasTranslations};
use spatie_tags::{HasTags, Tag, TagModel, Tags};

const NOW: &str = "2026-12-22T10:00:00Z";
const TAG: &str = "content_tag";
const CATEGORY: &str = "content_category";

/// The slug this package keeps for the tag `id`, when it keeps a row.
async fn slug_of(id: i64) -> laravel::Result<Option<String>> {
    db::table("content_terms")
        .filter(col("tag_id").eq(id))
        .value::<String>("slug")
        .await
}

/// Types `name` in the Tags box of a new post called `title`, and returns the tags that post carries then, no two of which,
/// of all there are, go by one name.
async fn typed(app: &Application, session: &TestResponse, title: &str, name: &str) -> laravel::Result<Vec<i64>> {
    let sent = add(
        app,
        session,
        "posts",
        &[("title", title), ("status", "draft"), ("tags", name)],
    )
    .await;
    assert_eq!(
        errors(app, &sent, "/admin/posts/new").await,
        json!({}),
        "{title}: {name}"
    );
    let post = titled(title).await?.id;
    let mut tags = Vec::new();
    for name in names_on(post).await? {
        let named = terms_called(TAG, &name).await?;
        assert_eq!(named.len(), 1, "{title}: there are {} called {name}", named.len());
        tags.extend(named);
    }

    Ok(tags)
}

/// Whether what the application tells of a change is away: a search index, or a queue.
static AWAY: AtomicBool = AtomicBool::new(false);

async fn tells() -> laravel::Result<()> {
    if AWAY.load(Ordering::SeqCst) {
        return Err(laravel::Error::msg("the search index is away"));
    }

    Ok(())
}

fn with_a_search_index() -> Application {
    bare()
        .with_events(|events, _| {
            events.listen(|_: Event<Created<Tag>>| tells());
            events.listen(|_: Event<Updated<Tag>>| tells());
            events.listen(|_: Event<Deleted<Entry>>| tells());
        })
        .create()
}

/// What waits for a change to be kept is done in a row, and ends at the first that fails: a listener of the
/// application's for its first tag keeps this package from the others. Whoever types the name of one has it, and the
/// command gives the rest their rows. A screen that shows them says that they have no address, and writes nothing.
#[laravel::test(app = with_a_search_index)]
async fn a_failing_listener_leaves_no_tag_unknown_for_good(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let made = async |kind: &'static str, names: [&'static str; 3]| -> laravel::Result<Vec<i64>> {
        AWAY.store(true, Ordering::SeqCst);
        let ended = db::transaction(async |_| {
            let spatie = Tags::new("en")?;
            for name in names {
                spatie.create(json!({ "en": name }), Some(kind)).await?;
            }
            Ok(())
        })
        .await;
        AWAY.store(false, Ordering::SeqCst);
        assert!(ended.is_err(), "the listener's error");
        let mut ids = Vec::new();
        for name in names {
            ids.push(term(kind, name).await?);
        }
        Ok(ids)
    };

    let tags = made(TAG, ["Alpha", "Beta", "Gamma"]).await?;
    assert_eq!(slug_of(tags[2]).await?, None, "nobody was told of the third");
    let listed = page(&app, &eves, "/admin/tags").await;
    let none = "None yet: open it and save";
    assert_eq!(column(&listed, "slug"), ["alpha", none, none]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(slug_of(tags[2]).await?, None, "nothing begins by itself");
    assert_eq!(typed(&app, &eves, "One", "gamma").await?, [tags[2]]);
    assert_eq!(slug_of(tags[2]).await?, Some("gamma".into()));
    assert_eq!(slug_of(tags[1]).await?, None, "nobody asked for it");

    let categories = made(CATEGORY, ["North", "South", "West"]).await?;
    app.command("content:mend-tags").await.assert_exit_code(0);
    for (id, slug) in categories.iter().zip(["north", "south", "west"]) {
        assert_eq!(slug_of(*id).await?, Some(slug.into()));
    }
    for (id, slug) in tags.iter().zip(["alpha", "beta", "gamma"]) {
        assert_eq!(slug_of(*id).await?, Some(slug.into()));
    }

    // Posts that the application deletes, each through its model, carry nothing afterwards, the later ones included.
    let mut posts = Vec::new();
    for title in ["Two", "Three"] {
        let post = plant(Kind::Post, &eve, title, Status::Draft, moment(NOW)).await?;
        post.taggable().attach(&tags).await?;
        posts.push(post);
    }
    let ids: Vec<i64> = posts.iter().map(|post| post.id).collect();
    AWAY.store(true, Ordering::SeqCst);
    let ended = db::transaction(async move |_| {
        for post in posts.clone() {
            post.delete().await?;
        }
        Ok(())
    })
    .await;
    AWAY.store(false, Ordering::SeqCst);
    assert!(ended.is_err(), "the listener's error");
    let left = db::table("taggables")
        .filter(col("taggable_id").is_in(ids))
        .count()
        .await?;
    assert_eq!(left, 0);

    Ok(())
}

/// What a query wrote, or changed, is put right by the command: the row of a tag that has none, and the name of one that
/// has another now. What is left of one that is none of this package's any more, and what a deleted post carried, it
/// counts, and takes away when it is told to.
#[laravel::test(app = create)]
async fn the_command_puts_right_what_queries_did(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for name in ["Rust", "Go", "Zig"] {
        add(&app, &eves, "tags", &[("name", name)]).await.assert_redirect();
    }
    let (rust, go, zig) = (
        term(TAG, "Rust").await?,
        term(TAG, "Go").await?,
        term(TAG, "Zig").await?,
    );
    let post = plant(Kind::Post, &eve, "Gone", Status::Publish, moment(NOW)).await?;
    post.taggable().attach(&[rust, go]).await?;
    let entry = post.id;
    assert_eq!(post_counts(&[rust, go]).await?.values().sum::<u64>(), 2);
    db::table("content_entries")
        .filter(col("id").eq(entry))
        .delete()
        .await?;
    db::table("content_terms")
        .filter(col("tag_id").eq(rust))
        .delete()
        .await?;
    db::table("tags")
        .filter(col("id").eq(go))
        .update(values! { name: json!({ "en": "Golang" }).to_string() })
        .await?;
    db::table("tags")
        .filter(col("id").eq(zig))
        .update(values! { type: "colour" })
        .await?;

    app.command("content:mend-tags").await.assert_exit_code(0);
    assert_eq!(slug_of(rust).await?, Some("rust".into()));
    assert_eq!(slug_of(go).await?, Some("go".into()), "an address stays");
    assert_eq!(slug_of(zig).await?, Some("zig".into()));
    assert_eq!(typed(&app, &eves, "One", "golang").await?, [go]);
    assert_eq!(typed(&app, &eves, "Two", "rust").await?, [rust]);
    let left = || db::table("taggables").filter(col("taggable_id").eq(entry)).count();
    assert_eq!(left().await?, 2);
    // They are of nobody's post, and are counted as none.
    assert_eq!(post_counts(&[rust, go]).await?.values().sum::<u64>(), 0);
    app.command("content:mend-tags --forget").await.assert_exit_code(0);
    assert_eq!((left().await?, slug_of(zig).await?), (0, None));
    // And nothing is written where nothing changed.
    let rows = db::table("content_terms")
        .order_by(col("tag_id").asc())
        .pluck::<String>("name_key");
    let before = rows.await?;
    app.command("content:mend-tags").await.assert_exit_code(0);
    let rows = db::table("content_terms")
        .order_by(col("tag_id").asc())
        .pluck::<String>("name_key");
    assert_eq!(rows.await?, before);

    Ok(())
}

fn that_files_every_post_under_news() -> Application {
    bare()
        .with_events(|events, _| {
            events.listen_at_dispatch(|event: Event<Created<Entry>>| async move {
                let spatie = Tags::new("en")?;
                event
                    .model
                    .taggable()
                    .attach_names(&spatie, &["News"], Some(TAG))
                    .await?;
                Ok(())
            });
        })
        .create()
}

/// A listener of the application's that tags every new post, in the change that makes it, and the same name typed in the
/// box: one tag, which the post carries.
#[laravel::test(app = that_files_every_post_under_news)]
async fn a_tag_that_a_listener_makes_is_the_one_that_was_typed(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    // Until there is one of that name, this one stands for it by its slug.
    add(&app, &eves, "tags", &[("name", "News!")]).await.assert_redirect();
    for title in ["One", "Two", "Three"] {
        let news = typed(&app, &eves, title, "News").await?;
        assert_eq!(news.len(), 1, "{title}");
        assert_eq!(names_on(titled(title).await?.id).await?, ["News"], "{title}");
        assert_eq!(slug_of(news[0]).await?, Some("news-2".into()));
    }

    Ok(())
}

/// The house style: C++ is written Cpp.
async fn tidy(id: i64) -> laravel::Result<()> {
    if let Some(mut tag) = Tag::find(id).await? {
        let name = tag.name.0["en"].as_str().unwrap_or_default().to_owned();
        let tidy = name.replace("++", "pp");
        if tidy != name {
            Tags::new("en")?.rename(&mut tag, &tidy).await?;
        }
    }

    Ok(())
}

fn with_a_house_style() -> Application {
    bare()
        .with_events(|events, _| {
            events.listen_at_dispatch(|event: Event<Created<Tag>>| async move { tidy(event.model.id).await });
            events.listen_at_dispatch(|event: Event<Updated<Tag>>| async move { tidy(event.model.id).await });
        })
        .create()
}

/// A listener that gives the tag that is being made or renamed another name: it is found by the one it has.
#[laravel::test(app = with_a_house_style)]
async fn a_tag_that_a_listener_renames_is_found_by_the_name_it_has(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    add(&app, &eves, "tags", &[("name", "D++")]).await.assert_redirect();
    let d = term(TAG, "Dpp").await?;
    assert_eq!(typed(&app, &eves, "One", "Dpp").await?, [d]);

    add(&app, &eves, "tags", &[("name", "Old")]).await.assert_redirect();
    let old = term(TAG, "Old").await?;
    let path = format!("/admin/tags/{old}/edit");
    save(&app, &eves, "tags", old, &[("name", "C++"), ("slug", "old")])
        .await
        .assert_redirect_to(&path);
    assert_eq!(typed(&app, &eves, "Two", "Cpp").await?, [old]);
    let refused = add(&app, &eves, "tags", &[("name", "Cpp")]).await;
    assert_eq!(
        errors(&app, &refused, "/admin/tags").await["name"],
        "There is a tag with that name already."
    );

    // Two in one box that the style makes one: the post carries that one.
    typed(&app, &eves, "Three", "E++, Epp").await?;
    assert_eq!(names_on(titled("Three").await?.id).await?, ["Epp"]);

    Ok(())
}

/// A model of the application's own over Spatie's table, as that package's README has one made.
#[model(table = "tags", hooks)]
struct Label {
    pub id: i64,
    pub name: Json<Value>,
    pub slug: Json<Value>,
    pub r#type: Option<String>,
    pub order_column: Option<i32>,
}

impl TagModel for Label {
    const NAME: Column<Self, Json<Value>> = Self::name;
    const SLUG: Column<Self, Json<Value>> = Self::slug;
    const TYPE: Column<Self, Option<String>> = Self::r#type;
    const ORDER: Column<Self, Option<i32>> = Self::order_column;

    fn query() -> Builder<Self> {
        Self::query()
    }
}

impl Hooks for Label {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        spatie_tags::model::creating(draft).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        spatie_tags::model::updating(self, changes).await
    }
}

impl HasTranslations for Label {
    const TRANSLATABLE: &'static [&'static str] = &["name", "slug"];

    fn translation_attribute(&self, column: &str) -> Option<&Value> {
        match column {
            "name" => Some(&self.name.0),
            "slug" => Some(&self.slug.0),
            _ => None,
        }
    }

    fn translation_attribute_mut(&mut self, column: &str) -> spatie_translatable::Result<&mut Value> {
        match column {
            "name" => Ok(&mut self.name.0),
            "slug" => Ok(&mut self.slug.0),
            _ => Err(spatie_translatable::Error::UnknownColumn(column.into())),
        }
    }
}

fn with_labels() -> Application {
    bare()
        .with_events(|events, _| otwdesign_content::listen::<Label>(events))
        .create()
}

#[laravel::test(app = with_labels)]
async fn a_model_of_the_applications_own_is_heard_like_spaties(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let labels = Tags::<Tag>::for_model::<Label>("en")?;
    let rust = labels.create(json!({ "en": "Rust" }), Some(TAG)).await?.id;
    assert_eq!(slug_of(rust).await?, Some("rust".into()));
    assert_eq!(typed(&app, &eves, "One", "rust").await?, [rust]);

    let mut label = Label::find(rust).await?.expect("the label");
    labels.rename(&mut label, "Ferris").await?;
    assert_eq!(typed(&app, &eves, "Two", "Ferris").await?, [rust]);

    // Another type than this package's, and back.
    labels.create(json!({ "en": "Red" }), Some("colour")).await?;
    let mut label = Label::find(rust).await?.expect("the label");
    label.update().r#type(Some("colour".to_owned())).await?;
    assert!(find_term(TermKind::Tag, "rust").await?.is_none());
    label.update().r#type(Some(TAG.to_owned())).await?;
    assert_eq!(slug_of(rust).await?, Some("rust".into()));
    assert_eq!(typed(&app, &eves, "Three", "Ferris").await?, [rust]);

    Ok(())
}

/// One that nobody told this package about: its tags are taken in by whoever types their name.
#[laravel::test(app = create)]
async fn a_model_nobody_told_of_is_taken_in_by_its_name(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let labels = Tags::<Tag>::for_model::<Label>("en")?;
    let rust = labels.create(json!({ "en": "Rust" }), Some(TAG)).await?.id;
    assert_eq!(slug_of(rust).await?, None);
    assert_eq!(typed(&app, &eves, "One", "rust").await?, [rust]);
    assert_eq!(slug_of(rust).await?, Some("rust".into()));
    // Where the slug says nothing of a name, it is found by the name all the same.
    let kyiv = labels
        .create(json!({ "en": "\u{41a}\u{438}\u{457}\u{432}" }), Some(TAG))
        .await?
        .id;
    let found = typed(&app, &eves, "Two", "\u{43a}\u{438}\u{457}\u{432}").await?;
    assert_eq!(found, [kyiv]);

    Ok(())
}

/// A query made any number of tags of one name: whoever types it gets one of them, and waits for that one alone.
#[laravel::test(app = create)]
async fn one_of_many_tags_of_one_name_is_taken_in(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let labels = Tags::<Tag>::for_model::<Label>("en")?;
    let mut rusts = Vec::new();
    for name in ["RUST", "rust", "Rust", "Rust", "Rust"] {
        rusts.push(labels.create(json!({ "en": name }), Some(TAG)).await?.id);
    }
    // The first of those with the very name.
    let types = async |title: &str, name: &str| {
        let post = [("title", title), ("status", "publish"), ("tags", name)];
        add(&app, &eves, "posts", &post).await.assert_redirect();
        let mut on_it = carried(titled(title).await?.id).await?;
        on_it.retain(|id| rusts.contains(id));

        Ok::<_, laravel::Error>(on_it)
    };
    assert_eq!(types("One", "Rust").await?, [rusts[2]]);
    assert_eq!(db::table("content_terms").filter(col("kind").eq(TAG)).count().await?, 1);
    assert_eq!(types("Two", "rust").await?, [rusts[2]]);
    app.command("content:mend-tags").await.assert_exit_code(0);
    assert_eq!(db::table("content_terms").filter(col("kind").eq(TAG)).count().await?, 5);

    Ok(())
}

/// The database refuses the row of one: the command says that, and not that all is well.
#[laravel::test(app = create)]
async fn the_command_says_that_one_was_refused(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        return Ok(());
    }
    let labels = Tags::<Tag>::for_model::<Label>("en")?;
    labels.create(json!({ "en": "Rust" }), Some(TAG)).await?;
    db::query!(
        "create trigger no_rust before insert on content_terms when new.slug = 'rust' begin select raise(abort, 'no'); end"
    )
    .statement()
    .await?;
    let said = app.command("content:mend-tags").await;
    said.assert_exit_code(1);
    let said = format!("{}{}", said.output(), said.error_output());
    assert!(said.contains("The database refused 1 of them"), "{said}");
    assert!(!said.contains("is found by its name"), "{said}");

    Ok(())
}

/// Two names that nobody can tell apart on any screen are one tag, for whoever types them and on the Tags screen.
#[laravel::test(app = create)]
async fn a_name_that_looks_like_another_is_that_one(app: Application) -> laravel::Result<()> {
    account_as("Cy", "contributor").await?;
    account_as("Eve", "editor").await?;
    let (cys, eves) = (enter(&app, "Cy").await, enter(&app, "Eve").await);
    for (number, (first, second)) in [
        ("Rust", "Ru\u{200b}st"),
        ("Zig", "\u{feff}Zig"),
        ("Go", "Go\u{ad}"),
        ("Caf\u{e9}", "Cafe\u{301}"),
        ("New York", "New\u{a0}York"),
        ("Los Angeles", "Los\u{2009}  Angeles\u{fe0f}"),
    ]
    .into_iter()
    .enumerate()
    {
        let there = typed(&app, &cys, &format!("First {number}"), first).await?;
        assert_eq!(there.len(), 1, "{first:?}");
        let found = typed(&app, &cys, &format!("Second {number}"), second).await?;
        assert_eq!(found, there, "{second:?}");
        let refused = add(&app, &eves, "tags", &[("name", second)]).await;
        assert_eq!(
            errors(&app, &refused, "/admin/tags").await["name"],
            "There is a tag with that name already.",
            "{second:?}"
        );
    }

    Ok(())
}

/// A slug is cut where it is too long, and two names that begin alike make the same one then: they are two tags.
#[laravel::test(app = create)]
async fn two_long_names_are_two_tags(app: Application) -> laravel::Result<()> {
    account_as("Cy", "contributor").await?;
    let cys = enter(&app, "Cy").await;
    let long = |last: &str| format!("{}{last}", "a".repeat(190));
    let first = typed(&app, &cys, "One", &long("x")).await?;
    let second = typed(&app, &cys, "Two", &long("y")).await?;
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_ne!(first, second);
    // Both on one post, and each again by its own name.
    typed(&app, &cys, "Three", &format!("{}, {}", long("x"), long("z"))).await?;
    let on_the_third = names_on(titled("Three").await?.id).await?;
    assert!(on_the_third.contains(&long("x")) && on_the_third.contains(&long("z")));
    assert_eq!(db::table("tags").filter(col("type").eq(TAG)).count().await?, 3);

    Ok(())
}

/// The row of this package's that a tag left whose type a query changed: its slug is nobody's name, and whoever types
/// that name makes a tag with an address of its own.
#[laravel::test(app = create)]
async fn a_name_whose_tag_was_given_another_type_is_free(app: Application) -> laravel::Result<()> {
    account_as("Cy", "contributor").await?;
    account_as("Eve", "editor").await?;
    let (cys, eves) = (enter(&app, "Cy").await, enter(&app, "Eve").await);
    add(&app, &eves, "tags", &[("name", "Go")]).await.assert_redirect();
    let was = term(TAG, "Go").await?;
    db::table("tags")
        .filter(col("id").eq(was))
        .update(values! { type: "language" })
        .await?;
    let now = typed(&app, &cys, "One", "Go").await?;
    assert_eq!(now.len(), 1);
    assert_eq!(slug_of(now[0]).await?, Some("go-2".into()));
    assert_eq!(typed(&app, &cys, "Two", "go").await?, now);
    // What was kept of the other is there still, for the day it is a tag again.
    assert_eq!(slug_of(was).await?, Some("go".into()));

    Ok(())
}

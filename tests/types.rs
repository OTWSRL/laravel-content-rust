//! Types of content that the application or a package adds beside posts and pages.

mod common;

use std::collections::BTreeMap;

use common::server::{another, with_any_site};
use common::types::{doc, docs, having, nested_docs, set, under};
use common::*;
use laravel::container::Registrar;
use laravel::db::{self, col, values};
use laravel::foundation::{ApplicationBuilder, ServiceProvider};
use laravel::prelude::Request;
use laravel::testing::prelude::*;
use otwdesign_admin::{Extension, Field, Invalid, Person, RegistersAdmin, Values};
use otwdesign_content::{
    Brief, ContentType, Entry, Kind, RegistersContent, Status, TABLE, find_by_path, find_published, links_to, path_of,
    published, service_provider, tree_of,
};
use serde_json::{Value, json};

const PAST: &str = "2026-12-20T08:00:00Z";

/// Another package, which adds a type of its own.
struct Package(ContentType);

impl ServiceProvider for Package {
    fn register(&self, app: &mut Registrar) {
        app.content().content_type(self.0.clone());
    }
}

/// An application whose providers are `first`, the admin's, this package's and `last`, if they are there.
fn with(first: Option<Package>, last: Option<Package>) -> Application {
    let (connection, url) = database();

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", &connection)
        .with_env("DATABASE_URL", &url)
        .with_providers(move |providers| {
            if let Some(first) = first {
                providers.add(first);
            }
            providers.add(otwdesign_admin::service_provider::<Account>());
            providers.add(service_provider::<Account>());
            if let Some(last) = last {
                providers.add(last);
            }
        })
        .create()
}

/// A type is there whoever adds it and whenever: a fault in it stops the start each time.
#[laravel::test]
async fn a_type_is_added_by_a_package_in_any_order_by_the_application_and_on_the_provider() {
    let wrong = || ContentType::new("Docs", "Docs");
    let said = "the type of content `Docs` has the key `Docs`, and a key is a small letter, then small letters, digits \
                and `_`, 20 characters at most";
    for (whose, app) in [
        ("a package before this one", with(Some(Package(wrong())), None)),
        ("a package behind this one", with(None, Some(Package(wrong())))),
        (
            "the application",
            bare()
                .with_services(move |app| {
                    app.content().content_type(wrong());
                })
                .create(),
        ),
        (
            "the provider",
            seen_at("", "", service_provider().content_type(wrong())).create(),
        ),
    ] {
        let failed = app.boot().await.expect_err(whose);
        assert!(failed.to_string().ends_with(said), "{whose}: {failed}");
    }
    let twice = with(
        Some(Package(ContentType::new("docs", "Docs"))),
        Some(Package(ContentType::new("docs", "Handbook"))),
    );
    let failed = twice.boot().await.expect_err("two with one key");
    assert!(
        failed
            .to_string()
            .ends_with("two types of content have the key `docs`: `Docs` and `Handbook`"),
        "{failed}"
    );
}

async fn report() -> &'static str {
    "the report"
}

/// A type has an address in the admin. Whatever else is there stops the start, by the words of whoever finds it.
#[laravel::test]
async fn a_type_has_its_address_in_the_admin_to_itself() {
    let named = |key: &'static str| ContentType::new(key, "Reports");
    for (key, said) in [
        (
            "profile",
            "the admin resource `profile` is named after one of the admin's own pages",
        ),
        ("users", "the admin capability `edit_users` is registered twice"),
        ("tags", "two admin resources are named `tags`"),
    ] {
        let app = having([named(key)]).create();
        let failed = app.boot().await.expect_err(key);
        assert!(failed.to_string().contains(said), "{failed}");
    }
    // A key that says another's capabilities.
    for key in ["others_docs", "published_docs"] {
        let app = having([docs(), named(key)]).create();
        let failed = app.boot().await.expect_err(key);
        assert!(failed.to_string().ends_with("is registered twice"), "{failed}");
    }
    let beside = |label: &'static str, path: &'static str| {
        let app = having([named("reports")]).with_services(move |app| {
            app.admin().menu(label, path);
            app.admin().routes(move |route| {
                route.get(&format!("/{path}"), report);
            });
        });

        app.create()
    };
    let failed = beside("Sales", "reports").boot().await.expect_err("two at one address");
    assert!(
        failed.to_string().ends_with(
            "the type of content `Reports` has its list at `reports` in the admin, where the menu item `Sales` leads \
             too: give the type another key, or that page another path"
        ),
        "{failed}"
    );
    beside("Sales", "sales").boot().await.expect("each has its own");
}

async fn shown(kind: Kind) -> laravel::Result<Vec<String>> {
    let brief: Vec<Brief> = published(kind).in_brief().await?;
    let whole: Vec<Entry> = published(kind).get().await?;
    assert!(
        brief
            .iter()
            .map(|one| one.kind)
            .chain(whole.iter().map(|one| one.kind))
            .all(|its| its == kind)
    );
    assert_eq!(published(kind).count().await?, brief.len() as u64);

    Ok(whole.into_iter().map(|entry| entry.title).collect())
}

/// The entries of each type are its own: no list, no count and no address of another has them.
#[laravel::test(app = create)]
async fn the_entries_of_a_type_are_found_by_its_kind_and_by_no_other(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let (docs, events) = (Kind::own("docs"), Kind::own("events"));
    for (kind, title) in [
        (docs, "Opening hours"),
        (events, "Opening hours"),
        (Kind::Post, "Opening hours"),
        (Kind::Page, "Opening hours"),
        (docs, "Parking"),
        (Kind::Post, "News"),
    ] {
        plant(kind, &eve, title, Status::Publish, moment(PAST)).await?;
    }
    plant(docs, &eve, "A draft", Status::Draft, moment(PAST)).await?;

    assert_eq!(shown(docs).await?, ["Parking", "Opening hours"]);
    assert_eq!(shown(events).await?, ["Opening hours"]);
    assert_eq!(shown(Kind::Post).await?, ["News", "Opening hours"]);
    assert_eq!(shown(Kind::Page).await?, ["Opening hours"]);
    for kind in [docs, events, Kind::Post, Kind::Page] {
        let found = find_published(kind, "opening-hours").await?.expect("one of each");
        assert_eq!((found.kind, &*found.title), (kind, "Opening hours"));
    }
    assert!(find_published(events, "parking").await?.is_none());
    assert!(find_published(docs, "a-draft").await?.is_none());
    let parking = find_published(docs, "parking").await?.expect("it is there");
    let beside = published(docs).next_to(&parking).await?;
    assert_eq!(beside.older.map(|one| one.title).as_deref(), Some("Opening hours"));
    assert_eq!(beside.newer, None);
    assert_eq!(serde_json::to_value(&parking)?["kind"], "docs");

    // The admin's screens of posts and of pages have their own alone.
    assert_eq!(titles(&page(&app, &eves, "/admin/posts").await).len(), 2);
    assert_eq!(counts(&page(&app, &eves, "/admin/pages").await)["publish"], 1);

    Ok(())
}

/// A row of a type that nothing in this program knows is nobody's: it is in no list, and only who reads it by hand is told.
#[laravel::test(app = create)]
async fn a_row_of_a_type_that_nobody_knows_is_in_no_list(_app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let known = plant(Kind::Post, &eve, "Known", Status::Publish, moment(PAST)).await?;
    let left = plant(Kind::Post, &eve, "Left behind", Status::Publish, moment(PAST)).await?;
    for key in ["of_a_package_gone", "Post", "post'"] {
        db::table(TABLE)
            .filter(col("id").eq(left.id))
            .update(values! { "type": key })
            .await?;
        assert_eq!(shown(Kind::Post).await?, ["Known"], "{key}");
        assert!(find_published(Kind::Post, "left-behind").await?.is_none(), "{key}");
        let read = Entry::query().get().await;
        let error = read
            .expect_err("a row of no kind can't be read as an entry")
            .to_string();
        assert!(
            error.contains(&format!("is of the type {key:?}, which no type")),
            "{error}"
        );
    }
    assert_eq!(stored(known.id).await?.map(|entry| entry.kind), Some(Kind::Post));
    let stands: Value = serde_json::to_value(known)?;
    assert_eq!(stands["kind"], "post");

    Ok(())
}

/// The statement that the README gives for a type that isn't nested any more.
const FLAT_FROM_NOW_ON: &str = "update content_entries set parent_id = null, \
     public_slug = case when public_slug is null then null else slug end where type = 'docs'";

/// A type is what the application says of it today. While nobody says it, its entries wait in the table. Nested from then on, it
/// has them as they are, and flat again it takes one statement.
#[laravel::test]
async fn a_type_that_is_said_again_has_its_entries_again() -> laravel::Result<()> {
    let said = |app: &Application, content_type: ContentType| {
        another(app, move |app| {
            app.with_services(move |app| {
                app.content().content_type(content_type.clone());
            })
        })
    };
    let at = async |path: &'static str| -> laravel::Result<Option<String>> {
        let found = find_by_path(&[doc()], path).await?;

        Ok(found.filter(|found| !found.moved).map(|found| found.entry.title))
    };
    with_any_site(
        "content_said_again",
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let flat = said(app, docs());
            let guides = flat
                .scope(async || {
                    flat.command("admin:install").await.assert_exit_code(0);

                    under(doc(), &eve, "Guides", None).await
                })
                .await?;
            // Nobody says it: its screen is one that isn't there, and a page that asks for its kind has its entries.
            let eves = enter(app, "Eve").await;
            let mut answers = Vec::new();
            for path in ["docs", "nothing"] {
                let answered = app.get(format!("/admin/{path}")).with_cookies_from(&eves).await;
                answers.push((answered.status(), answered.text().replace(path, "")));
            }
            assert_eq!(answers[0], answers[1]);
            assert!(!answers[0].1.contains("Guides"), "{}", answers[0].1);
            assert_eq!(at("guides").await?.as_deref(), Some("Guides"));

            let nested = said(app, nested_docs());
            nested
                .scope(async || {
                    let eves = enter(&nested, "Eve").await;
                    let parent = guides.id.to_string();
                    let typed = [("title", "Install"), ("parent", &*parent), ("status", "publish")];
                    add(&nested, &eves, "docs", &typed).await.assert_added("docs");
                    let typed = [("title", "A draft"), ("parent", &*parent), ("status", "draft")];
                    add(&nested, &eves, "docs", &typed).await.assert_added("docs");
                    let list = page(&nested, &eves, "/admin/docs").await;
                    assert_eq!((titles(&list)[0].as_str(), levels(&list)), ("Guides", vec![0, 1, 1]));
                    assert_eq!(at("guides/install").await?.as_deref(), Some("Install"));

                    Ok::<_, laravel::Error>(())
                })
                .await?;

            flat.scope(async || {
                assert_eq!(at("install").await?, None);
                db::default_connection()?.query(FLAT_FROM_NOW_ON).update().await?;
                for (title, slug) in [
                    ("Guides", Some("guides")),
                    ("Install", Some("install")),
                    ("A draft", None),
                ] {
                    let entry = titled(title).await?;
                    assert_eq!((entry.parent_id, entry.public_slug.as_deref()), (None, slug), "{title}");
                }
                assert_eq!(at("install").await?.as_deref(), Some("Install"));

                Ok(())
            })
            .await
        },
    )
    .await
}

/// MySQL and MariaDB find `Docs` and `docs ` for `docs`. A row that is written so is of no type: nobody is shown it, and nobody
/// finds it.
#[laravel::test(app = create_with_nested_docs)]
async fn a_row_whose_type_is_spelled_otherwise_is_of_no_type(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let other = under(doc(), &eve, "Other", None).await?.id;
    let below = under(doc(), &eve, "Below", Some(other)).await?;
    for spelled in ["Docs", "DOCS", "docs ", "d\u{f6}cs"] {
        set(other, values! { "type": spelled }).await?;
        for path in ["other", "other/below"] {
            assert!(find_by_path(&[doc()], path).await?.is_none(), "{spelled}: {path}");
        }
        assert_eq!(shown(doc()).await?, ["Guides"], "{spelled}");
        let tree: Vec<i64> = tree_of(doc()).await?.iter().map(|one| one.id).collect();
        assert_eq!(tree, [guides.id], "{spelled}");
        let links: Vec<i64> = links_to(&[guides.id, other, below.id]).await?.into_keys().collect();
        assert_eq!(links, [guides.id], "{spelled}");
        assert_eq!(path_of(&below).await?, None, "{spelled}");
        let list = page(&app, &eves, "/admin/docs").await;
        assert_eq!(titles(&list), ["Below", "Guides"], "{spelled}");
        app.get(format!("/admin/docs/{other}/edit"))
            .with_cookies_from(&eves)
            .await
            .assert_not_found();
        bulk(&app, &eves, "docs", "trash", &[other]).await.assert_redirect();
        let stands: Option<String> = db::table(TABLE).filter(col("id").eq(other)).value("status").await?;
        assert_eq!(stands.as_deref(), Some("publish"), "{spelled}");
    }
    set(other, values! { "type": "docs" }).await?;
    assert_eq!(path_of(&below).await?.as_deref(), Some("other/below"));

    Ok(())
}

fn create_with_nested_docs() -> Application {
    having([nested_docs()]).create()
}

fn create_with_docs() -> Application {
    having([docs()]).create()
}

/// The items of the menu as it is drawn, each as its path, its label and its icon, with those under it behind it.
fn menu(props: &Value) -> Vec<String> {
    let text = |item: &Value, key: &str| item[key].as_str().unwrap_or_default().to_owned();
    let mut items = props["admin"]["menu"].as_array().expect("a menu").clone();
    items.sort_by_key(|item| item["order"].as_i64());
    let (tops, under): (Vec<_>, Vec<_>) = items.into_iter().partition(|item| item["under"].is_null());

    tops.iter()
        .flat_map(|top| {
            let its = under.iter().filter(|item| item["under"] == top["path"]);

            std::iter::once(format!(
                "{}: {} ({})",
                text(top, "path"),
                text(top, "label"),
                text(top, "icon")
            ))
            .chain(its.map(|item| format!("{}: > {}", text(item, "path"), text(item, "label"))))
            .collect::<Vec<_>>()
        })
        .collect()
}

/// A type that was added has what posts have: its place in the menu, a list, a form, what is said after a change, and a
/// slug of its own.
#[laravel::test(app = create_with_docs)]
async fn a_type_has_a_menu_a_list_and_a_form_of_its_own(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let list = page(&app, &eves, "/admin/docs").await;
    assert_eq!(
        menu(&list),
        [
            ": Dashboard (dashboard)",
            "posts: Posts (post)",
            "posts: > All Posts",
            "posts/new: > Add Post",
            "categories: > Categories",
            "tags: > Tags",
            "pages: Pages (page)",
            "docs: Docs (book)",
            "docs: > All Docs",
            "docs/new: > Add Doc",
        ]
    );
    assert_eq!(list["resource"]["label"], "Docs");
    assert_eq!(list["resource"]["noun"], json!(["doc", "docs"]));
    let columns: Vec<&str> = list["resource"]["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .filter_map(|column| column["key"].as_str())
        .collect();
    assert_eq!(columns, ["title", "author", "date"]);

    let fields = |props: &Value| -> Vec<String> {
        let fields = props["fields"].as_array().expect("fields");

        fields
            .iter()
            .map(|field| field["key"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let new = page(&app, &eves, "/admin/docs/new").await;
    assert_eq!(
        fields(&new),
        [
            "title",
            "slug",
            "body",
            "excerpt",
            "status",
            "published_at",
            "author_id"
        ]
    );

    // A post has the same words in its address, and neither stands in the other's way.
    let sent = [
        ("title", "Getting started"),
        ("body", "<p>First.</p>"),
        ("status", "publish"),
    ];
    add(&app, &eves, "posts", &sent).await.assert_added("posts");
    let mut ids = Vec::new();
    for (slug, said) in [
        ("getting-started", "Doc published."),
        ("getting-started-2", "Doc published."),
    ] {
        let added = add(&app, &eves, "docs", &sent).await;
        added.assert_added("docs");
        assert_eq!(notice(&app, &added, "/admin/docs").await["message"], said);
        let found = find_published(doc(), slug).await?.expect(slug);
        assert_eq!((found.kind, &*found.title), (doc(), "Getting started"));
        ids.push(found.id);
    }
    assert_eq!(
        find_published(Kind::Post, "getting-started").await?.map(|one| one.kind),
        Some(Kind::Post)
    );
    assert!(find_published(Kind::Post, "getting-started-2").await?.is_none());
    for (status, said) in [
        ("publish", "Doc updated."),
        ("draft", "Doc draft updated."),
        ("pending", "Doc submitted."),
    ] {
        let sent = [
            ("title", "Getting started"),
            ("body", "<p>Second.</p>"),
            ("status", status),
        ];
        let saved = save(&app, &eves, "docs", ids[1], &sent).await;
        assert_eq!(notice(&app, &saved, "/admin/docs").await["message"], said);
    }

    let list = page(&app, &eves, "/admin/docs").await;
    assert_eq!(titles(&list), ["Getting started", "Getting started"]);
    assert_eq!(column(&list, "author"), ["Eve", "Eve"]);
    let counted = counts(&list);
    assert_eq!((counted["publish"], counted["pending"], counted["draft"]), (1, 1, 0));
    assert_eq!(titles(&page(&app, &eves, "/admin/posts").await).len(), 1);

    // No screen opens an entry of another.
    let post = find_published(Kind::Post, "getting-started")
        .await?
        .expect("the post")
        .id;
    for (screen, id) in [("docs", post), ("posts", ids[0]), ("pages", ids[0])] {
        visit(&app, &eves, &format!("/admin/{screen}/{id}/edit"))
            .await
            .assert_not_found();
        save(&app, &eves, screen, id, &[("title", "Taken over"), ("status", "draft")])
            .await
            .assert_not_found();
        words(&app, &eves, screen, id, "autosave").await.assert_not_found();
        typed(&app, &eves, screen, id, ["Taken over", "", ""])
            .await
            .assert_not_found();
        bulk(&app, &eves, screen, "trash", &[id]).await;
    }
    for id in [post, ids[0]] {
        let there = stored(id).await?.expect("it is there");
        assert_eq!((&*there.title, there.status), ("Getting started", Status::Publish));
    }

    Ok(())
}

/// What is typed is kept, what was there stands beside it, and both come back: as for a post.
#[laravel::test(app = create_with_docs)]
async fn an_entry_of_a_type_has_earlier_versions_and_an_autosave(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    add(
        &app,
        &eves,
        "docs",
        &[("title", "Install"), ("body", "<p>One</p>"), ("status", "publish")],
    )
    .await
    .assert_added("docs");
    let id = titled("Install").await?.id;
    save(
        &app,
        &eves,
        "docs",
        id,
        &[("title", "Install it"), ("body", "<p>Two</p>"), ("status", "publish")],
    )
    .await
    .assert_redirect();

    let compared = page(&app, &eves, &format!("/admin/docs/{id}/revisions")).await["options"].clone();
    let versions = compared["versions"].as_array().expect("versions").clone();
    let earlier = versions[0]["id"].as_str().expect("a key").to_owned();
    let was = words(&app, &eves, "docs", id, &earlier).await.json();
    assert_eq!(was["values"]["title"], "Install");
    let restored = app
        .post(format!("/admin/docs/{id}/revisions/{earlier}/restore"))
        .json(json!({ "seen": compared["seen"], "mark": was["mark"] }))
        .with_cookies_from(&eves)
        .await;
    restored.assert_redirect();
    let now = stored(id).await?.expect("it is there");
    assert_eq!((&*now.title, &*now.body), ("Install", "<p>One</p>"));
    // Another screen has no version of it.
    for screen in ["posts", "pages"] {
        words(&app, &eves, screen, id, &earlier).await.assert_not_found();
    }

    typed(&app, &eves, "docs", id, ["Typed", "<p>Three</p>", ""])
        .await
        .assert_ok();
    let kept = words(&app, &eves, "docs", id, "autosave").await.json();
    assert_eq!(kept["values"]["title"], "Typed");
    assert_eq!(stored(id).await?.expect("it is there").title, "Install");

    // What is typed into the form that adds one becomes a draft of this type.
    let anew = app
        .post("/admin/docs/autosave")
        .json(json!({
            "form": "0123456789abcdef0123456789abcdef",
            "values": { "title": "Begun", "body": "", "excerpt": "" },
        }))
        .header("accept", "application/json")
        .with_cookies_from(&eves)
        .await;
    anew.assert_ok();
    let begun = titled("Begun").await?;
    assert_eq!((begun.kind, begun.status), (doc(), Status::Draft));

    Ok(())
}

/// Into the Trash, out of it and away, with the words of the type. Entries of other types that are named there stay.
#[laravel::test(app = create_with_docs)]
async fn the_bulk_actions_of_a_type_change_its_own_entries_alone(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let mut ids = Vec::new();
    for (kind, title) in [
        (doc(), "One"),
        (doc(), "Two"),
        (Kind::Post, "A post"),
        (Kind::Page, "A page"),
    ] {
        ids.push(plant(kind, &eve, title, Status::Publish, moment(PAST)).await?.id);
    }
    for (action, ticked, said) in [
        ("trash", &ids[..], "2 docs moved to the Trash."),
        ("restore", &ids[..1], "1 doc restored from the Trash."),
        ("trash", &ids[..2], "1 doc moved to the Trash. 1 already in the Trash."),
        ("delete", &ids[..1], "1 doc permanently deleted."),
        ("restore", &ids[2..], "No docs were restored."),
    ] {
        let ran = bulk(&app, &eves, "docs", action, ticked).await;
        assert_eq!(
            notice(&app, &ran, "/admin/docs").await["message"],
            said,
            "{action} {ticked:?}"
        );
    }
    assert!(stored(ids[0]).await?.is_none());
    assert_eq!(stored(ids[1]).await?.map(|one| one.status), Some(Status::Trash));
    for other in &ids[2..] {
        assert_eq!(stored(*other).await?.map(|one| one.status), Some(Status::Publish));
    }
    assert_eq!(
        titles(&page(&app, &eves, "/admin/docs?view=trash").await),
        ["Two"],
        "the Trash of the type"
    );
    assert!(titles(&page(&app, &eves, "/admin/posts?view=trash").await).is_empty());

    Ok(())
}

/// What a page of the site drew, by who drew it.
fn drawn_by(whose: &'static str) -> impl Fn(Entry) -> std::future::Ready<laravel::Result<laravel::view::Html>> {
    move |entry| {
        std::future::ready(Ok(laravel::view::Html::raw(format!(
            "<h1>{whose}: {}</h1>",
            entry.title
        ))))
    }
}

fn with_three_types() -> Application {
    let content = service_provider()
        .content_type(docs().previews(drawn_by("the type")))
        .content_type(
            ContentType::new("events", "Events")
                .singular("Event")
                .at("/events/{slug}")
                .previews(drawn_by("the type")),
        )
        .content_type(ContentType::new("notes", "Notes").singular("Note"))
        .previews(Kind::own("events"), drawn_by("the provider"));

    seen_at("", "", content).create()
}

/// An entry is linked to at the address of its type, and drawn by the type's own page. What is handed to the provider for
/// a type comes before that, and a type with neither has neither.
#[laravel::test(app = with_three_types)]
async fn an_entry_is_viewed_at_the_address_of_its_type_and_previewed_by_its_page(
    app: Application,
) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for (screen, pattern, at, drawn) in [
        ("docs", Some("/docs/{slug}"), Some("/docs/out"), Some("the type")),
        (
            "events",
            Some("/events/{slug}"),
            Some("/events/out"),
            Some("the provider"),
        ),
        ("notes", None, None, None),
    ] {
        let kind = Kind::named(screen).expect("it is a type");
        let out = plant(kind, &eve, "Out", Status::Publish, moment(PAST)).await?.id;
        let draft = plant(kind, &eve, "Draft", Status::Draft, moment(PAST)).await?.id;
        let list = page(&app, &eves, &format!("/admin/{screen}")).await;
        assert_eq!(list["resource"]["site"].as_str(), pattern, "{screen}");
        for row in list["rows"].as_array().expect("rows") {
            let is_out = row["cells"]["title"] == "Out";
            assert_eq!(row["at"].as_str(), at.filter(|_| is_out).map(|_| "out"), "{screen}");
            assert_eq!(row["preview"] == true, drawn.is_some() && !is_out, "{screen}");
        }
        for (id, at) in [(out, at), (draft, None)] {
            let form = page(&app, &eves, &format!("/admin/{screen}/{id}/edit")).await;
            assert_eq!(form["site"]["at"].as_str(), at, "{screen}");
            let preview = app
                .get(format!("/admin/{screen}/{id}/preview"))
                .with_cookies_from(&eves)
                .await;
            match drawn {
                Some(whose) => {
                    preview.assert_ok();
                    assert!(
                        preview.text().contains(&format!("<h1>{whose}: ")),
                        "{screen}: {}",
                        preview.text()
                    );
                }
                None => {
                    preview.assert_not_found();
                }
            }
        }
    }

    Ok(())
}

const ROLES: [(&str, bool); 5] = [
    ("administrator", true),
    ("editor", true),
    ("author", false),
    ("contributor", false),
    ("subscriber", false),
];

/// The seven capabilities of a type, as `admin:install` gives them out, and every door of its screen for who holds none.
#[laravel::test(app = create_with_docs)]
async fn a_type_has_capabilities_of_its_own_for_administrators_and_editors(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let id = plant(doc(), &people.editor, "Opening hours", Status::Publish, moment(PAST))
        .await?
        .id;
    let all = [
        "delete_docs",
        "delete_others_docs",
        "delete_published_docs",
        "edit_docs",
        "edit_others_docs",
        "edit_published_docs",
        "publish_docs",
    ];
    for (role, holds) in ROLES {
        let mut held = held_by_role(role).await?;
        held.retain(|name| name.ends_with("_docs"));
        held.sort();
        assert_eq!(held, if holds { &all[..] } else { &[] }, "{role}");
    }
    // Everything there is for posts and pages, and nothing of this type: no door opens.
    role_with(
        "writer",
        &[
            "access_admin",
            "edit_posts",
            "edit_others_posts",
            "publish_posts",
            "edit_published_posts",
            "delete_posts",
            "delete_others_posts",
            "delete_published_posts",
            "edit_pages",
            "edit_others_pages",
            "publish_pages",
            "edit_published_pages",
            "delete_pages",
            "delete_others_pages",
            "delete_published_pages",
            "unfiltered_html",
        ],
    )
    .await?;
    account_as("Will", "writer").await?;
    for (name, opens) in [
        ("Ada", true),
        ("Eve", true),
        ("Art", false),
        ("Cy", false),
        ("Will", false),
    ] {
        let session = enter(&app, name).await;
        let sent = [("title", "Opening hours"), ("status", "publish")];
        let asked = [
            visit(&app, &session, "/admin/docs").await,
            visit(&app, &session, "/admin/docs/new").await,
            visit(&app, &session, &format!("/admin/docs/{id}/edit")).await,
            app.get(format!("/admin/docs/{id}/preview"))
                .with_cookies_from(&session)
                .await,
            visit(&app, &session, &format!("/admin/docs/{id}/revisions")).await,
            app.get(format!("/admin/docs/{id}/edit?lookup=author_id&s=a"))
                .with_cookies_from(&session)
                .await,
        ];
        for (number, answer) in asked.iter().enumerate() {
            if opens {
                answer.assert_ok();
            } else {
                answer.assert_forbidden();
                assert!(!answer.text().contains("Opening hours"), "{name}: {number}");
            }
        }
        if opens {
            continue;
        }
        let before = Entry::query().count().await?;
        add(&app, &session, "docs", &sent).await.assert_forbidden();
        save(&app, &session, "docs", id, &sent).await.assert_forbidden();
        typed(&app, &session, "docs", id, ["Typed", "", ""])
            .await
            .assert_forbidden();
        for action in ["trash", "restore", "delete"] {
            bulk(&app, &session, "docs", action, &[id]).await.assert_forbidden();
        }
        let list = page(&app, &session, "/admin").await;
        assert!(menu(&list).iter().all(|item| !item.contains("Doc")), "{name}");
        assert_eq!(Entry::query().count().await?, before, "{name}");
        assert_eq!(stored(id).await?.map(|one| one.status), Some(Status::Publish), "{name}");
    }

    Ok(())
}

/// Each of the seven by itself, as with posts: who may write drafts hands them in, and who may publish doesn't touch what
/// others wrote.
#[laravel::test(app = create_with_docs)]
async fn each_capability_of_a_type_opens_what_it_says(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    role_with("drafter", &["access_admin", "edit_docs"]).await?;
    role_with(
        "publisher",
        &["access_admin", "edit_docs", "publish_docs", "edit_published_docs"],
    )
    .await?;
    let (dora, paul) = (
        account_as("Dora", "drafter").await?,
        account_as("Paul", "publisher").await?,
    );
    let hers = plant(doc(), &eve, "Hers", Status::Publish, moment(PAST)).await?.id;
    let hidden = plant(doc(), &eve, "Hidden", Status::Draft, moment(PAST)).await?.id;
    for (account, may_publish) in [(&dora, false), (&paul, true)] {
        let session = enter(&app, &account.name).await;
        let mine = plant(
            doc(),
            account,
            &format!("By {}", account.name),
            Status::Draft,
            moment(PAST),
        )
        .await?
        .id;
        let sent = |status| [("title", "Changed"), ("status", status)];
        save(&app, &session, "docs", mine, &sent("pending"))
            .await
            .assert_redirect();
        assert_eq!(stored(mine).await?.map(|one| one.status), Some(Status::Pending));
        save(&app, &session, "docs", mine, &sent("publish"))
            .await
            .assert_redirect();
        assert_eq!(
            stored(mine).await?.map(|one| one.status == Status::Publish),
            Some(may_publish),
            "{}",
            account.name
        );
        visit(&app, &session, &format!("/admin/docs/{hers}/edit"))
            .await
            .assert_forbidden();
        visit(&app, &session, &format!("/admin/docs/{hidden}/edit"))
            .await
            .assert_not_found();
        bulk(&app, &session, "docs", "trash", &[mine]).await.assert_forbidden();
        assert!(!titles(&page(&app, &session, "/admin/docs").await).contains(&"Hidden".to_owned()));
    }

    Ok(())
}

/// A role from before the type was there: nobody is locked out of what they had, nobody gets the type by themselves, and
/// `admin:install` gives it to the two that have the others.
#[laravel::test(app = create_with_docs)]
async fn a_role_from_before_the_type_gets_it_with_the_next_install(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let registrar = laravel::resolve::<spatie_permission::PermissionRegistrar>().await?;
    // As the tables were before the type was added: nobody knew its names.
    let names = || db::table("permissions").filter(col("name").ends_with("_docs"));
    assert_eq!(names().count().await?, 7);
    names().delete().await?;
    registrar.forget_cached_permissions().await?;
    let before = held_by_role("editor").await?;
    for name in ["Ada", "Eve"] {
        let session = enter(&app, name).await;
        visit(&app, &session, "/admin/docs").await.assert_forbidden();
        visit(&app, &session, "/admin/posts").await.assert_ok();
        let shown = menu(&page(&app, &session, "/admin").await);
        assert!(shown.iter().all(|item| !item.contains("Doc")), "{name}: {shown:?}");
    }
    app.command("admin:install").await.assert_exit_code(0);
    for name in ["Ada", "Eve"] {
        let session = enter(&app, name).await;
        visit(&app, &session, "/admin/docs").await.assert_ok();
    }
    let after = held_by_role("editor").await?;
    assert_eq!(after.len(), before.len() + 7);
    assert!(before.iter().all(|name| after.contains(name)));
    assert!(
        held_by_role("author")
            .await?
            .iter()
            .all(|name| !name.ends_with("_docs"))
    );
    drop(people);

    Ok(())
}

/// A box and a column of another package, which asks for the type by its key.
struct Shelf;

impl Extension for Shelf {
    fn id(&self) -> &str {
        "shelf"
    }

    fn title(&self) -> Option<&str> {
        Some("Shelf")
    }

    fn columns(&self) -> Vec<otwdesign_admin::Column> {
        vec![otwdesign_admin::Column::new("shelf", "Shelf")]
    }

    async fn cells(&self, _: &Request, ids: &[String]) -> laravel::Result<BTreeMap<String, Values>> {
        Ok(ids
            .iter()
            .map(|id| (id.clone(), Values::from([("shelf".to_owned(), format!("{id} on top"))])))
            .collect())
    }

    async fn fields(&self, _: &Request, _: Option<&str>) -> laravel::Result<Vec<Field>> {
        Ok(vec![Field::text("shelf", "Shelf").max(30)])
    }

    async fn load(&self, _: &str) -> laravel::Result<Values> {
        Ok(Values::from([("shelf".to_owned(), "top".to_owned())]))
    }

    async fn save(&self, _: &str, _: &Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        Ok(Ok(()))
    }

    async fn gone(&self, _: &[String]) -> laravel::Result<()> {
        Ok(())
    }
}

fn with_a_shelf() -> Application {
    having([docs()])
        .with_services(|app| {
            app.admin().extend("docs", Shelf);
        })
        .create()
}

/// Another package's column is in the list of the type, and its box on the form. What it keeps with an entry, and what
/// becomes of that, `tests/boxes.rs` has for posts, pages and a type alike.
#[laravel::test(app = with_a_shelf)]
async fn another_package_has_a_box_and_a_column_on_the_screen_of_a_type(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let id = plant(doc(), &eve, "Opening hours", Status::Publish, moment(PAST))
        .await?
        .id;
    let list = page(&app, &eves, "/admin/docs").await;
    assert!(list.to_string().contains(&format!("{id} on top")), "{list}");
    let form = page(&app, &eves, &format!("/admin/docs/{id}/edit")).await;
    assert!(form["fields"].to_string().contains("box-shelf"), "{}", form["fields"]);
    let posts = page(&app, &eves, "/admin/posts").await;
    assert!(!posts.to_string().contains("shelf"));

    Ok(())
}

/// The boxes of the Dashboard, the page that deletes a user and the texts others go through name an entry of a type as the
/// type does, and one of a type that isn't there any more as something else's.
#[laravel::test(app = create_with_docs)]
async fn the_other_places_that_name_entries_know_a_type(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let ada = enter(&app, "Ada").await;
    let art = &people.author;
    let mut ids = Vec::new();
    for (kind, title, status) in [
        (doc(), "One", Status::Publish),
        (doc(), "Two", Status::Publish),
        (doc(), "Three", Status::Draft),
        (doc(), "Binned", Status::Trash),
        (Kind::Post, "A post", Status::Publish),
        (doc(), "Left behind", Status::Publish),
    ] {
        ids.push(plant(kind, art, title, status, moment(PAST)).await?.id);
    }
    db::table(TABLE)
        .filter(col("id").eq(ids[5]))
        .update(values! { "type": "gone" })
        .await?;

    let boxes = app.get("/admin/dashboard.boxes").with_cookies_from(&ada).await.text();
    let glance: Value = boxes
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|one| one["id"] == "at-a-glance")
        .expect("the box is there");
    let items: Vec<(&str, &str, &str)> = glance["card"]["parts"][0]["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            let text = |key: &str| item[key].as_str().unwrap_or_default();

            (text("label"), text("icon"), text("href"))
        })
        .collect();
    assert_eq!(
        items,
        [
            ("1 Published post", "post", "/admin/posts?view=publish"),
            ("2 Published docs", "book", "/admin/docs?view=publish"),
        ]
    );

    let asked = page(&app, &ada, &format!("/admin/users/delete?ids={}", art.id))
        .await
        .to_string();
    assert!(
        asked.contains("1 post, 3 docs, 1 doc in the Trash, 1 other entry"),
        "{asked}"
    );

    let mut texts = laravel::resolve::<otwdesign_admin::Admin>().await?.texts_holding("<p>");
    let mut named = Vec::new();
    while let Some(found) = texts.next().await? {
        named.extend(found.iter().map(|text| text.title().to_owned()));
    }
    assert!(
        named.contains(&format!("The text of doc {} (One)", ids[0])),
        "{named:?}"
    );
    assert!(
        named.contains(&format!("The text of post {} (A post)", ids[4])),
        "{named:?}"
    );
    assert!(
        named.contains(&format!("The text of entry {} (Left behind)", ids[5])),
        "{named:?}"
    );

    let given = app
        .post(format!("/admin/users/delete?ids={}", art.id))
        .with_cookies_from(&ada)
        .header("accept", "application/json")
        .json(json!({ "action": "delete", "values": { "to": people.editor.id.to_string() } }))
        .await;
    given.assert_ok();
    for id in ids {
        let whose: Option<i64> = db::table(TABLE).filter(col("id").eq(id)).value("author_id").await?;
        assert_eq!(whose, Some(people.editor.id));
    }

    Ok(())
}

/// What an application without a type of its own registers is what it registered before there were any.
#[laravel::test(app = create)]
async fn without_a_type_of_its_own_nothing_is_added(app: Application) -> laravel::Result<()> {
    account_as("Ada", "administrator").await?;
    let ada = enter(&app, "Ada").await;
    assert_eq!(
        menu(&page(&app, &ada, "/admin").await),
        [
            ": Dashboard (dashboard)",
            "posts: Posts (post)",
            "posts: > All Posts",
            "posts/new: > Add Post",
            "categories: > Categories",
            "tags: > Tags",
            "pages: Pages (page)",
            "packages: Packages (plugins)",
            "users: Users (users)",
            "roles: Roles (groups)",
            "settings/reading: Settings (settings)",
            "settings/reading: > Reading",
        ]
    );
    let admin = laravel::resolve::<otwdesign_admin::Admin>().await?;
    let ours = admin
        .capabilities()
        .iter()
        .filter(|one| one.name.ends_with("_posts") || one.name.ends_with("_pages"))
        .count();
    assert_eq!(ours, 14);

    Ok(())
}

/// A type's own word for its entries can hold anything a text can: nothing of it is read as markup or as a pattern.
fn with_odd_words() -> ApplicationBuilder {
    having([ContentType::new("odd", "<b>Tips & {tricks}</b>")
        .singular("<i>Tip</i>")
        .icon("no such icon\"><script>")])
}

fn create_with_odd_words() -> Application {
    with_odd_words().create()
}

#[laravel::test(app = create_with_odd_words)]
async fn a_types_words_are_text(app: Application) -> laravel::Result<()> {
    account_as("Ada", "administrator").await?;
    let ada = enter(&app, "Ada").await;
    let added = add(&app, &ada, "odd", &[("title", "One"), ("status", "publish")]).await;
    added.assert_added("odd");
    let html = app.get("/admin/odd").with_cookies_from(&added).await;
    html.assert_ok();
    let html = html.text();
    assert!(
        !html.contains("<b>Tips") && !html.contains("<i>Tip") && !html.contains("\"><script>"),
        "{html}"
    );

    Ok(())
}

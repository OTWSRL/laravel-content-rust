//! Types of content that the application or a package adds beside posts and pages.

mod common;

use common::*;
use laravel::container::Registrar;
use laravel::db::{self, col, values};
use laravel::foundation::ServiceProvider;
use laravel::testing::prelude::*;
use otwdesign_content::{
    Brief, ContentType, Entry, Kind, RegistersContent, Status, TABLE, find_published, published, service_provider,
};
use serde_json::Value;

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

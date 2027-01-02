//! The address an entry had while it was public leads on to where it is now: to who had it last, and to nothing that isn't on
//! the site.

mod common;

/// The migration itself, as the crate ships it: the test runs its function.
#[path = "../database/migrations/2027_01_02_000000_create_content_old_addresses.rs"]
mod old_addresses;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::server::{with_a_database, with_any_site};
use common::types::{doc, having, nested_docs, set, under};
use common::*;
use laravel::db::{self, AssertSqlSafe, col, values};
use laravel::model::update;
use laravel::testing::prelude::*;
use otwdesign_admin::begin_again;
use otwdesign_content::{ContentType, Entry, Found, Kind, Status, find_by_path, find_page, find_published};

const TABLE: &str = "content_old_addresses";
const MIGRATION: &str = "2027_01_02_000000_create_content_old_addresses";
const NOW: &str = "2026-12-22T10:00:00Z";
const LATER: &str = "2026-12-24T10:00:00Z";

fn recipe() -> Kind {
    Kind::own("recipes")
}

/// Pages, a nested type and a flat one at one address, and posts at theirs.
fn site() -> Application {
    having([
        nested_docs().at("/{path}"),
        ContentType::new("recipes", "Recipes").singular("Recipe").at("/{slug}"),
    ])
    .with_env("CONTENT_PAGE_ADDRESS", "/{path}")
    .create()
}

/// What is found at `path` among `kinds`: the title of an entry that is there, `→` and the address of one that was, or nothing.
async fn at(kinds: &[Kind], path: &str) -> laravel::Result<String> {
    Ok(match find_by_path(kinds, path).await? {
        Some(Found {
            entry, moved: false, ..
        }) => entry.title,
        Some(Found { path, .. }) => format!("→ {path}"),
        None => String::new(),
    })
}

/// Everything that is kept, as `type place/slug → entry`.
async fn kept() -> laravel::Result<Vec<String>> {
    let rows = db::table(TABLE)
        .order_by(col("id").asc())
        .select(["type", "place", "slug", "entry_id"])
        .get::<(String, i64, String, i64)>()
        .await?;

    Ok(rows
        .into_iter()
        .map(|(kind, place, slug, entry)| format!("{kind} {place}/{slug} → {entry}"))
        .collect())
}

/// Saves the form of an entry with its name, its parent and its status as given, and everything else as it is.
async fn saves(app: &Application, by: &laravel::testing::TestResponse, screen: &str, id: i64, pairs: &[(&str, &str)]) {
    let entry = stored(id).await.unwrap().expect("it is there");
    let parent = entry.parent_id.map(|parent| parent.to_string()).unwrap_or_default();
    let given = |key: &str| pairs.iter().find(|(given, _)| *given == key).map(|(_, value)| *value);
    let all = [
        ("title", given("title").unwrap_or(&entry.title)),
        ("slug", given("slug").unwrap_or(&entry.slug)),
        ("body", &*entry.body),
        ("parent", given("parent").unwrap_or(&parent)),
        ("status", given("status").unwrap_or("publish")),
    ];
    let all: Vec<_> = all
        .into_iter()
        .filter(|(key, _)| *key != "parent" || ["pages", "docs"].contains(&screen))
        .chain(given("published_at").map(|date| ("published_at", date)))
        .collect();
    let sent = save(app, by, screen, id, &all).await;
    let edit = format!("/admin/{screen}/{id}/edit");
    sent.assert_redirect_to(&edit);
    assert_eq!(errors(app, &sent, &edit).await, serde_json::json!({}));
}

#[laravel::test(app = site)]
async fn a_renamed_entry_is_found_at_every_address_it_had(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    for (kind, screen) in [
        (Kind::Post, "posts"),
        (Kind::Page, "pages"),
        (recipe(), "recipes"),
        (doc(), "docs"),
    ] {
        let id = under(kind, &ada, "First", None).await?.id;
        let of = [kind];
        assert_eq!(at(&of, "/first").await?, "First");
        saves(&app, &adas, screen, id, &[("slug", "second")]).await;
        assert_eq!(
            (at(&of, "/first").await?, at(&of, "/second").await?),
            ("→ second".to_owned(), "First".to_owned())
        );
        saves(&app, &adas, screen, id, &[("slug", "third")]).await;
        assert_eq!(
            (at(&of, "/first").await?, at(&of, "/second").await?),
            ("→ third".to_owned(), "→ third".to_owned())
        );
        // Back at the first: it is its own again, and nothing leads in a circle.
        saves(&app, &adas, screen, id, &[("slug", "first")]).await;
        assert_eq!(at(&of, "/first").await?, "First");
        for old in ["/second", "/third"] {
            assert_eq!(at(&of, old).await?, "→ first");
        }
        // What asks for an entry by the slug it has finds it there alone.
        assert!(find_published(kind, "second").await?.is_none());
        // The address is its own type's.
        for other in [Kind::Post, Kind::Page, recipe(), doc()]
            .into_iter()
            .filter(|other| *other != kind)
        {
            assert_eq!(at(&[other], "/second").await?, "", "{kind:?} {other:?}");
        }
        Entry::query().filter(Entry::id.eq(id)).delete().await?;
    }
    assert_eq!(kept().await?, [""; 0], "they go with the entry");

    Ok(())
}

#[laravel::test(app = site)]
async fn an_address_of_a_nested_type_leads_on_from_any_level(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let guides = under(doc(), &ada, "Guides", None).await?.id;
    let reference = under(doc(), &ada, "Reference", None).await?.id;
    let server = under(doc(), &ada, "Server", Some(guides)).await?.id;
    let install = under(doc(), &ada, "Install", Some(server)).await?.id;
    let docs = [doc()];
    let leads = async |to: &str, from: &[&str]| -> laravel::Result<()> {
        assert_eq!(at(&docs, &format!("/{to}")).await?, "Install");
        for old in from {
            assert_eq!(at(&docs, &format!("/{old}")).await?, format!("→ {to}"), "{old}");
        }

        Ok(())
    };
    leads("guides/server/install", &[]).await?;
    saves(&app, &adas, "docs", install, &[("slug", "setup")]).await;
    leads("guides/server/setup", &["guides/server/install"]).await?;
    saves(&app, &adas, "docs", guides, &[("slug", "handbook")]).await;
    leads(
        "handbook/server/setup",
        &[
            "guides/server/install",
            "guides/server/setup",
            "handbook/server/install",
        ],
    )
    .await?;
    let reference = reference.to_string();
    saves(&app, &adas, "docs", server, &[("parent", &reference)]).await;
    leads(
        "reference/server/setup",
        &[
            "guides/server/install",
            "guides/server/setup",
            "handbook/server/install",
            "handbook/server/setup",
            "reference/server/install",
        ],
    )
    .await?;
    saves(&app, &adas, "docs", install, &[("parent", "")]).await;
    leads(
        "setup",
        &[
            "guides/server/install",
            "handbook/server/setup",
            "reference/server/setup",
        ],
    )
    .await?;
    // Never that one's: a slug alone, and under another one that it never stood under.
    for never in [
        "install",
        "server/install",
        "reference/install",
        "guides/install",
        "guides/server/setup/more",
    ] {
        assert_eq!(at(&docs, &format!("/{never}")).await?, "", "{never}");
    }

    // A name that somebody else has by now, in a place whose own address is an old one: the new one's.
    let mut another = under(doc(), &ada, "Install", Some(server)).await?;
    assert_eq!(at(&docs, "/guides/server/install").await?, "→ reference/server/install");
    update!(another { title: "Another" }).await?;
    assert_eq!(at(&docs, "/reference/server/install").await?, "Another");

    Ok(())
}

/// What ran since it was last asked.
struct Statements(Arc<Mutex<Vec<String>>>);

impl Statements {
    fn heard() -> Self {
        let ran = Self(Arc::default());
        let heard = Arc::clone(&ran.0);
        db::listen(move |query| {
            let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
            heard.push(query.sql.clone());
        });

        ran
    }

    fn taken(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Ten levels, each renamed: as many statements as for two.
#[laravel::test(app = site)]
async fn it_is_one_statement_where_nothing_is_found_and_none_where_something_is(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let mut line = vec![under(doc(), &ada, "A0", None).await?];
    for level in 1..10 {
        let above = line.last().map(|entry| entry.id);
        line.push(under(doc(), &ada, &format!("A{level}"), above).await?);
    }
    let was = (0..10).map(|level| format!("a{level}")).collect::<Vec<_>>().join("/");
    for entry in &mut line {
        let slug = entry.slug.replace('a', "b");
        update!(entry { slug: slug }).await?;
    }
    let is = was.replace('a', "b");
    let statements = Statements::heard();
    let taken = || statements.taken();
    let all = [Kind::Page, doc(), recipe()];
    assert_eq!(at(&all, &is).await?, "A9");
    let found = taken();
    assert!(found.iter().all(|sql| !sql.contains(TABLE)), "{found:?}");
    assert_eq!(found.len(), 1);
    assert_eq!(at(&all, &was).await?, format!("→ {is}"));
    assert_eq!(
        taken().len(),
        4,
        "what is there, who had it, where that is, and the entry"
    );
    for nowhere in ["nowhere", "a0/nowhere", "b0/b1/b2/b3/b4/b5/b6/b7/b8/nowhere"] {
        assert_eq!(at(&all, nowhere).await?, "");
        let asked = taken();
        assert_eq!(asked.len(), 2, "{nowhere}: {asked:?}");
    }
    // Deeper than entries go, or spelled as no entry is: only what is there is asked for.
    for never in [&*format!("{was}/a10"), "é", "a/%00", &*"a/".repeat(500)] {
        assert_eq!(at(&[doc()], never).await?, "");
        let asked = taken();
        assert!(asked.iter().all(|sql| !sql.contains(TABLE)), "{never}: {asked:?}");
    }

    Ok(())
}

#[laravel::test(app = site)]
async fn it_is_the_last_one_who_had_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let posts = [Kind::Post];
    let first = under(Kind::Post, &ada, "Sale", None).await?.id;
    saves(&app, &adas, "posts", first, &[("slug", "summer-sale")]).await;
    let second = under(Kind::Post, &ada, "Sale", None).await?.id;
    assert_eq!(at(&posts, "sale").await?, "Sale");
    assert_eq!(
        find_by_path(&posts, "sale").await?.expect("it is there").entry.id,
        second
    );
    saves(&app, &adas, "posts", second, &[("slug", "winter-sale")]).await;
    assert_eq!(at(&posts, "sale").await?, "→ winter-sale");
    assert_eq!(kept().await?, [format!("post 0/sale → {second}")]);
    // Gone for good: nobody is led to who had it before.
    bulk(&app, &adas, "posts", "trash", &[second]).await.assert_redirect();
    assert_eq!(at(&posts, "sale").await?, "");
    bulk(&app, &adas, "posts", "delete", &[second]).await.assert_redirect();
    assert_eq!(at(&posts, "sale").await?, "");
    assert_eq!(kept().await?, [""; 0]);

    Ok(())
}

/// One that isn't on the site answers as one that never was, and leads on once it is back.
#[laravel::test(app = site)]
async fn nobody_is_led_to_what_is_not_on_the_site(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    for (kind, screen) in [(Kind::Post, "posts"), (Kind::Page, "pages"), (doc(), "docs")] {
        let id = under(kind, &ada, "Team", None).await?.id;
        let of = [kind];
        saves(&app, &adas, screen, id, &[("slug", "people")]).await;
        for status in ["draft", "pending"] {
            saves(&app, &adas, screen, id, &[("status", status)]).await;
            assert_eq!(
                (at(&of, "team").await?, at(&of, "people").await?),
                (String::new(), String::new())
            );
            saves(&app, &adas, screen, id, &[("slug", "crew")]).await;
            for old in ["team", "people"] {
                assert_eq!(at(&of, old).await?, "→ crew", "{screen} {status}");
            }
            saves(&app, &adas, screen, id, &[("slug", "people")]).await;
        }
        // Planned for later: nowhere until then, and nothing says that there is something.
        saves(&app, &adas, screen, id, &[("published_at", "2026-12-24T10:00")]).await;
        assert_eq!(
            (at(&of, "team").await?, at(&of, "people").await?),
            (String::new(), String::new())
        );
        app.travel_to(moment(LATER));
        assert_eq!(
            (at(&of, "team").await?, at(&of, "people").await?),
            ("→ people".to_owned(), "Team".to_owned())
        );
        app.travel_to(moment(NOW));
        bulk(&app, &adas, screen, "trash", &[id]).await.assert_redirect();
        assert_eq!(at(&of, "team").await?, "");
        bulk(&app, &adas, screen, "restore", &[id]).await.assert_redirect();
        assert_eq!(at(&of, "team").await?, "");
        saves(
            &app,
            &adas,
            screen,
            id,
            &[("status", "publish"), ("published_at", "2026-12-22T10:00")],
        )
        .await;
        assert_eq!(at(&of, "team").await?, "→ people", "{screen}");
        Entry::query().filter(Entry::id.eq(id)).delete().await?;
    }

    // Under one that isn't public it is nowhere, and where that one is an old address, it still leads through it.
    let guides = under(doc(), &ada, "Guides", None).await?.id;
    let install = under(doc(), &ada, "Install", Some(guides)).await?.id;
    saves(&app, &adas, "docs", install, &[("slug", "setup")]).await;
    saves(&app, &adas, "docs", guides, &[("status", "draft")]).await;
    assert_eq!(at(&[doc()], "guides/install").await?, "");
    saves(&app, &adas, "docs", install, &[("parent", "")]).await;
    for old in ["guides/install", "guides/setup"] {
        assert_eq!(at(&[doc()], old).await?, "→ setup", "{old}");
    }

    Ok(())
}

/// A name that is planned for a new entry is the old one's until then.
#[laravel::test(app = site)]
async fn a_new_entry_takes_the_address_over_when_it_is_public(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let mut old = under(doc(), &ada, "Prices", None).await?;
    update!(old { slug: "old-prices" }).await?;
    let new = plant(doc(), &ada, "Prices", Status::Publish, moment(LATER)).await?;
    assert_eq!(at(&[doc()], "prices").await?, "→ old-prices");
    app.travel_to(moment(LATER));
    assert_eq!(
        find_by_path(&[doc()], "prices").await?.expect("it is there").entry.id,
        new.id
    );

    Ok(())
}

/// What no visitor ever saw is kept nowhere, and a save that leaves the address as it is writes nothing.
#[laravel::test(app = site)]
async fn an_address_that_was_never_public_is_not_kept(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let draft = plant(doc(), &ada, "Draft", Status::Draft, moment(NOW)).await?.id;
    let planned = plant(doc(), &ada, "Planned", Status::Publish, moment(LATER)).await?.id;
    let public = under(doc(), &ada, "Public", None).await?.id;
    let below = under(doc(), &ada, "Below", Some(public)).await?.id;
    saves(&app, &adas, "docs", draft, &[("slug", "other"), ("status", "draft")]).await;
    saves(&app, &adas, "docs", planned, &[("slug", "sooner")]).await;
    saves(&app, &adas, "docs", draft, &[]).await;
    for id in [public, below] {
        saves(&app, &adas, "docs", id, &[("title", "Called otherwise")]).await;
        saves(&app, &adas, "docs", id, &[]).await;
    }
    assert_eq!(kept().await?, [""; 0]);
    // One more statement where an address ends, and no more anywhere.
    let statements = Statements::heard();
    saves(&app, &adas, "docs", below, &[("title", "And again")]).await;
    let same = statements.taken();
    saves(&app, &adas, "docs", below, &[("slug", "beneath")]).await;
    let renamed = statements.taken();
    let written = |ran: &[String]| ran.iter().filter(|sql| sql.contains(TABLE)).count();
    assert_eq!((written(&same), written(&renamed)), (0, 1));
    assert_eq!(kept().await?, [format!("docs {public}/below → {below}")]);

    Ok(())
}

#[laravel::test(app = site)]
async fn a_program_that_writes_through_the_model_keeps_them_too(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let guides = under(doc(), &ada, "Guides", None).await?;
    let mut install = under(doc(), &ada, "Install", Some(guides.id)).await?;
    update!(install {
        parent_id: None::<i64>,
        title: "Install it"
    })
    .await?;
    assert_eq!(at(&[doc()], "guides/install").await?, "→ install");
    update!(install { status: Status::Draft }).await?;
    update!(install {
        status: Status::Publish,
        slug: "setup"
    })
    .await?;
    for old in ["guides/install", "install"] {
        assert_eq!(at(&[doc()], old).await?, "→ setup", "{old}");
    }
    // A change that is undone ends no address.
    let undone: laravel::Result<()> = db::transaction(async |_| {
        let mut entry = stored(install.id).await?.expect("it is there");
        update!(entry { slug: "nowhere" }).await?;
        Err(laravel::Error::msg("undone"))
    })
    .await;
    assert!(undone.is_err());
    assert_eq!(at(&[doc()], "setup").await?, "Install it");
    assert_eq!(kept().await?.len(), 2);
    // Of another type now: its old address is at an address of the other one's, and no reader of these can say which.
    update!(install { kind: recipe() }).await?;
    assert_eq!(at(&[doc(), recipe()], "guides/install").await?, "");
    assert_eq!(at(&[doc(), recipe()], "setup").await?, "Install it");

    Ok(())
}

/// Nothing leads through an entry that is gone, and nothing from what stands at its name by now.
#[laravel::test(app = site)]
async fn an_old_address_under_one_that_is_gone_leads_nowhere(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let install = under(doc(), &ada, "Install", None).await?.id;
    let old = under(doc(), &ada, "Old", None).await?.id;
    let parent = old.to_string();
    saves(&app, &adas, "docs", install, &[("parent", &parent)]).await;
    saves(&app, &adas, "docs", install, &[("parent", "")]).await;
    assert_eq!(at(&[doc()], "old/install").await?, "→ install");
    assert_eq!(
        kept().await?,
        [
            format!("docs 0/install → {install}"),
            format!("docs {old}/install → {install}")
        ]
    );
    bulk(&app, &adas, "docs", "trash", &[old]).await.assert_redirect();
    bulk(&app, &adas, "docs", "delete", &[old]).await.assert_redirect();
    assert_eq!(at(&[doc()], "old/install").await?, "");
    let new = under(doc(), &ada, "Old", None).await?.id;
    assert_ne!(new, old, "no key is given twice");
    assert_eq!(at(&[doc()], "old").await?, "Old");
    assert_eq!(at(&[doc()], "old/install").await?, "");

    Ok(())
}

#[laravel::test(app = site)]
async fn of_several_types_at_one_address_the_first_has_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let about = under(Kind::Page, &ada, "About", None).await?;
    for (kind, parent) in [(Kind::Page, Some(about.id)), (recipe(), None), (doc(), None)] {
        let mut entry = under(kind, &ada, "Team", parent).await?;
        update!(entry {
            slug: format!("{}-team", kind.name())
        })
        .await?;
    }
    let (page, recipe_at, doc_at) = ("→ about/page-team", "→ recipes-team", "→ docs-team");
    for (kinds, old, to) in [
        (vec![Kind::Page, recipe(), doc()], "team", page),
        (vec![recipe(), doc(), Kind::Page], "team", recipe_at),
        (vec![doc(), Kind::Page, recipe()], "team", doc_at),
        // A page is found by its slug, whatever stands before it, and no other.
        (vec![doc(), recipe(), Kind::Page], "about/team", page),
        (vec![doc(), recipe()], "about/team", ""),
        // A page that is there comes before what was there, and what is found at the whole of the path before both.
        (vec![doc(), Kind::Page], "people/about", "→ about"),
    ] {
        assert_eq!(at(&kinds, old).await?, to, "{kinds:?} {old}");
    }
    let found = find_page("/about/team/").await?.expect("it was there");
    assert_eq!((&*found.path, found.moved), ("about/page-team", true));

    Ok(())
}

/// The same answer on every database, whatever a visitor types and whatever letters something else has stored.
#[laravel::test(app = site)]
async fn an_old_address_is_one_spelling(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let guides = under(doc(), &ada, "Guides", None).await?.id;
    let install = under(doc(), &ada, "Install", Some(guides)).await?.id;
    for (id, slug) in [(install, "setup"), (guides, "handbook")] {
        saves(&app, &adas, "docs", id, &[("slug", slug)]).await;
    }
    let docs = [doc(), Kind::Page];
    for path in [
        "guides/install",
        "/guides/install/",
        "/g%75ides/install",
        "handbook/install",
        "guides/setup",
    ] {
        assert_eq!(at(&docs, path).await?, "→ handbook/setup", "{path}");
    }
    let (long, deep) = ("a".repeat(8_000), "install/".repeat(500));
    for path in [
        "Guides/install",
        "guides/Install",
        "GUIDES",
        "guides%20/install",
        "guides/install%20",
        "guidés/install",
        "guides/%00",
        "%00/install",
        "guides/%FF",
        "guides//install",
        "guides/./install",
        "guides/../install",
        "guides%2Finstall",
        "12/install",
        "..",
        ".",
        "",
        "/",
        "//",
        "%",
        &long,
        &deep,
    ] {
        assert_eq!(at(&docs, path).await?, "", "{path}");
        assert!(find_page(path).await?.is_none(), "{path}");
    }

    // Other letters than this package makes: what stands under such a one is led to, and its own old address isn't kept.
    let odd = under(doc(), &ada, "Odd", None).await?.id;
    let below = under(doc(), &ada, "Below", Some(odd)).await?.id;
    set(odd, values! { slug: "été", public_slug: "été" }).await?;
    saves(&app, &adas, "docs", below, &[("slug", "beneath")]).await;
    assert_eq!(at(&docs, "%C3%A9t%C3%A9/below").await?, "→ été/beneath");
    saves(&app, &adas, "docs", odd, &[("slug", "summer")]).await;
    assert_eq!(at(&docs, "%C3%A9t%C3%A9").await?, "");
    assert_eq!(at(&docs, "summer").await?, "Odd");

    Ok(())
}

/// The tests that make databases don't run beside each other: one of them changes the format of the rows for the whole server.
static SERVER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn is_mysql() -> bool {
    ["mysql", "mariadb"].contains(&driver().as_str())
}

async fn run(sql: impl Into<String>) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql.into()))
        .unprepared()
        .await
        .map(drop)
}

/// Leaves nothing of what the migration makes, and has `migrate` run it when it is next asked to.
async fn without() -> laravel::Result<()> {
    db::default_connection()?.schema().drop_if_exists(TABLE).await?;
    db::table("migrations")
        .filter(col("migration").eq(MIGRATION))
        .delete()
        .await
        .map(drop)
}

/// What MySQL or MariaDB says the table is.
async fn as_it_is() -> laravel::Result<String> {
    let rows = db::default_connection()?
        .query(AssertSqlSafe(format!("show create table {TABLE}")))
        .select()
        .await?;

    rows.first().expect("the table is there").try_get("Create Table")
}

/// `migrate` leaves a table of the application's own by that name as it is, and says what to do.
#[laravel::test(app = create)]
async fn a_table_of_the_applications_own_is_left_alone(_app: Application) -> laravel::Result<()> {
    let refused = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&refused);
    // MySQL and MariaDB end a test's transaction at a statement that changes a table, and the framework then finds its
    // savepoint gone: that answer is not what is asked here.
    let _ = db::transaction(async move |tx| {
        tx.schema().drop_if_exists(TABLE).await?;
        tx.query(AssertSqlSafe(format!(
            "create table {TABLE} (id integer primary key, title varchar(20))"
        )))
        .statement()
        .await?;
        *kept.lock().unwrap() = Some(old_addresses::migrate(tx).await);
        Ok(())
    })
    .await;
    let refused = refused.lock().unwrap().take().expect("the migration was run");
    let refused = refused
        .expect_err("the application's own table is in the way")
        .to_string();
    assert!(
        refused.starts_with(&format!("This migration makes tables that are there already ({TABLE})")),
        "{refused}"
    );

    Ok(())
}

/// MySQL and MariaDB keep each statement that changes a table, whatever becomes of the run it is in. Wherever one ended,
/// whoever does what `migrate` says and runs it again has what a run that came to its end leaves. And the table is made on a
/// server whose rows are in the older format, which takes no index of more than 767 bytes for a column.
#[laravel::test]
async fn a_run_that_was_cut_short_is_made_good_wherever_it_ended() -> laravel::Result<()> {
    if !is_mysql() {
        eprintln!(
            "SQLite and PostgreSQL keep nothing of a run that was cut short: this test runs on MySQL and MariaDB."
        );
        return Ok(());
    }
    let _alone = SERVER.lock().await;
    with_a_database("content_old_cut_short", str::to_owned, async |app| {
        let whole = as_it_is().await?;
        assert!(whole.contains("ascii_bin") && !whole.contains("utf8"), "{whole}");
        let statements = Statements::heard();
        without().await?;
        statements.taken();
        app.command("migrate --force").await.assert_exit_code(0);
        let made: Vec<String> = statements
            .taken()
            .into_iter()
            .filter(|sql| ["create ", "alter "].iter().any(|verb| sql.starts_with(verb)))
            .collect();
        assert!(made.len() > 1, "{made:?}");
        assert_eq!(as_it_is().await?, whole);
        for ended in 0..=made.len() {
            without().await?;
            for sql in &made[..ended] {
                run(sql.clone()).await?;
            }
            let mut again = app.command("migrate --force").await;
            if ended > 0 {
                assert_ne!(again.exit_code(), 0, "{ended}");
                let says = again.error_output();
                assert!(
                    says.contains(&format!(
                        "drop them, in this order: `{TABLE}`. Then run `migrate` again"
                    )),
                    "{says}"
                );
                run(format!("drop table {TABLE}")).await?;
                again = app.command("migrate --force").await;
            }
            assert_eq!(again.exit_code(), 0, "{ended}: {}", again.error_output());
            assert_eq!(as_it_is().await?, whole, "after {:?}", made[..ended].last());
        }

        without().await?;
        let before: Option<String> = db::default_connection()?
            .query("select @@global.innodb_default_row_format")
            .scalar()
            .await?;
        run("set global innodb_default_row_format = 'compact'").await?;
        let ran = app.command("migrate --force").await;
        run(format!(
            "set global innodb_default_row_format = '{}'",
            before.expect("a format")
        ))
        .await?;
        assert_eq!(ran.exit_code(), 0, "{}", ran.error_output());

        Ok(())
    })
    .await
}

/// Before `migrate` has run whoever asks for what is there finds it, and what needs the table is an error with nothing changed: an
/// address that leads nowhere, and a save that ends one.
#[laravel::test]
async fn before_the_migration_only_what_needs_the_table_fails() -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    with_any_site(
        "content_old_not_yet",
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let id = plant(
                Kind::Page,
                &eve,
                "Team",
                Status::Publish,
                moment("2026-12-01T00:00:00Z"),
            )
            .await?
            .id;
            let eves = enter(app, "Eve").await;
            without().await?;
            assert!(find_page("team").await?.is_some_and(|found| !found.moved));
            assert!(find_published(Kind::Page, "nobody").await?.is_none());
            assert!(find_page("nobody").await.is_err());
            saves(app, &eves, "pages", id, &[("title", "The team")]).await;

            let edit = format!("/admin/pages/{id}/edit");
            let typed = [("title", "People"), ("slug", "people"), ("status", "publish")];
            save(app, &eves, "pages", id, &typed).await.assert_status(500);
            let entry = stored(id).await?.expect("it is there");
            assert_eq!((&*entry.title, &*entry.slug), ("The team", "team"));
            app.get(&edit).with_cookies_from(&eves).await.assert_ok();

            app.command("migrate --force").await.assert_exit_code(0);
            assert!(find_page("nobody").await?.is_none());
            saves(app, &eves, "pages", id, &[("slug", "people")]).await;
            assert_eq!(at(&[Kind::Page], "team").await?, "→ people");

            Ok(())
        },
    )
    .await
}

/// Whoever reads while the table is made reads on: for the first time with nothing else going on, and then with a save that has
/// its entry already and writes it once the migration is at the entries too. Both are made. MySQL and MariaDB let nobody at
/// the entries who comes after the migration, which waits for that save: there a reader waits for it at most.
#[laravel::test]
async fn whoever_reads_and_saves_while_the_table_is_made_is_let_through() -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    with_a_database("content_old_meets_a_save", str::to_owned, async |app| {
        let eve = account_as("Eve", "editor").await?;
        let (kind, date) = (Kind::Post, moment("2026-12-01T00:00:00Z"));
        let id = plant(kind, &eve, "Before", Status::Publish, date).await?.id;
        for (saves_for, waits) in [(0, 400), (1_500, if is_mysql() { 1_900 } else { 400 })] {
            without().await?;
            let saves = laravel::task::spawn(async move {
                if saves_for == 0 {
                    return Ok(0);
                }
                db::transaction(async move |_| {
                    let row = db::table("content_entries").filter(col("id").eq(id));
                    row.clone().lock_for_update().pluck::<i64>("id").await?;
                    tokio::time::sleep(Duration::from_millis(saves_for)).await;
                    row.update(values! { title: "Saved" }).await
                })
                .await
            });
            tokio::time::sleep(Duration::from_millis(300)).await;
            let reads = laravel::task::spawn(async move {
                let mut slowest = Duration::ZERO;
                for _ in 0..40 {
                    let began = std::time::Instant::now();
                    assert!(find_published(Kind::Post, "before").await?.is_some());
                    slowest = slowest.max(began.elapsed());
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Ok::<_, laravel::Error>(slowest)
            });
            let ran = app.command("migrate --force").await;
            assert_eq!(ran.exit_code(), 0, "{}", ran.error_output());
            saves.await.expect("the save ended")?;
            let slowest = reads.await.expect("the reader ended")?;
            assert!(slowest < Duration::from_millis(waits), "{saves_for}: {slowest:?}");
            assert!(kept().await?.is_empty());
        }
        assert_eq!(stored(id).await?.expect("it is there").title, "Saved");

        Ok(())
    })
    .await
}

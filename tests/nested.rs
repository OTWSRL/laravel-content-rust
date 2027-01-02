//! A type whose entries stand under each other, as the site reads it: two of them may have one slug, each is found from the
//! top down, and what stands under one that isn't public isn't on the site.

mod common;

use common::types::{counted, doc, having, nested_docs, set, under};
use common::*;
use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use otwdesign_content::{
    ContentType, Entry, EntryLink, Found, Kind, Status, TABLE, find_by_path, find_page, find_published, links_to,
    page_tree, path_of, paths_of, published, tree_of,
};
use std::collections::BTreeSet;

const NOW: &str = "2026-12-22T10:00:00Z";
const LATER: &str = "2099-01-01T00:00:00Z";
/// No entry has this key.
const NOBODY: i64 = 987_654;

fn handbook() -> Application {
    having([nested_docs()]).create()
}

/// The title of the entry at `path`, which is at that path and no other.
async fn at(kinds: &[Kind], path: &str) -> laravel::Result<Option<String>> {
    let Some(found) = find_by_path(kinds, path).await? else {
        return Ok(None);
    };
    assert!(!found.moved, "{path}: {found:?}");
    assert!(!found.entry.body.is_empty(), "{path}: it is there whole");

    Ok(Some(found.entry.title))
}

/// The paths of what is on the site, in the order of a menu. Every way of asking says the same of each entry.
async fn on_the_site() -> laravel::Result<Vec<String>> {
    let tree = tree_of(doc()).await?;
    let all: Vec<Entry> = Entry::query().filter(Entry::kind.eq(doc())).get().await?;
    let links = links_to(&all.iter().map(|entry| entry.id).collect::<Vec<_>>()).await?;
    let listed = published(doc()).in_brief().await?;
    let paths = paths_of(&listed).await?;
    let in_the_tree: BTreeSet<i64> = tree.iter().map(|entry| entry.id).collect();

    assert_eq!(links.keys().copied().collect::<BTreeSet<_>>(), in_the_tree, "links");
    assert_eq!(
        listed.iter().map(|entry| entry.id).collect::<BTreeSet<_>>(),
        in_the_tree,
        "a list"
    );
    assert_eq!(
        published(doc()).count().await?,
        in_the_tree.len() as u64,
        "the list's count"
    );
    let first_page = published(doc()).limit(20).get().await?;
    assert_eq!(first_page.len(), in_the_tree.len().min(20), "the first page");
    assert!(first_page.iter().all(|entry| in_the_tree.contains(&entry.id)));
    for entry in &all {
        let shown = tree.iter().find(|shown| shown.id == entry.id);
        let path = shown.map(|shown| shown.path.clone());
        assert_eq!(path_of(entry).await?, path, "{}", entry.title);
        assert_eq!(paths.get(&entry.id), path.as_ref(), "{}", entry.title);
        assert_eq!(
            links.get(&entry.id).map(|link| (&link.title, &link.path)),
            path.as_ref().map(|path| (&entry.title, path))
        );
        // From one to the next there are no others either.
        let beside = published(doc()).next_to(entry).await?;
        for beside in [beside.older, beside.newer].into_iter().flatten() {
            assert!(
                in_the_tree.contains(&beside.id),
                "{} is beside {}",
                beside.title,
                entry.title
            );
        }
    }
    for shown in &tree {
        assert_eq!(shown.path.split('/').count(), shown.level + 1);
        assert_eq!(shown.path.rsplit('/').next(), Some(&*shown.public_slug));
        assert_eq!(
            at(&[doc()], &shown.path).await?.as_ref(),
            Some(&shown.title),
            "{}",
            shown.path
        );
    }

    Ok(tree.into_iter().map(|entry| entry.path).collect())
}

#[laravel::test(app = handbook)]
async fn an_entry_is_found_from_the_top_down_by_one_statement(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let install = under(doc(), &eve, "Install", None).await?;
    let mail = under(doc(), &eve, "Mail", None).await?;
    let media = under(doc(), &eve, "Media", None).await?;
    let settings = under(doc(), &eve, "Settings", Some(mail.id)).await?;
    let others = under(doc(), &eve, "Settings", Some(media.id)).await?;
    let deep = under(doc(), &eve, "Install", Some(others.id)).await?;
    for (entry, path, in_the_table) in [
        (&install, "install", "install".to_owned()),
        (&settings, "mail/settings", format!("{}/settings", mail.id)),
        (&others, "media/settings", format!("{}/settings", media.id)),
        (&deep, "media/settings/install", format!("{}/install", others.id)),
    ] {
        assert_eq!(entry.public_slug.as_ref(), Some(&in_the_table));
        assert_eq!(path_of(entry).await?.as_deref(), Some(path));
    }

    let ran = counted();
    for (asked, expected) in [
        ("install", Some(&install)),
        ("/mail/settings", Some(&settings)),
        ("/media/settings/", Some(&others)),
        ("media/settings/install", Some(&deep)),
        ("m%65dia/s%65ttings/install", Some(&deep)),
        ("settings", None),
        ("mail/install", None),
        ("media/mail/settings", None),
        ("media/settings/install/install", None),
        ("nobody/settings", None),
        ("media//settings", None),
        ("media%2Fsettings", None),
        ("/media/settings//", None),
        ("./media/settings", None),
        ("media/../media/settings", None),
        ("", None),
        ("/", None),
        ("..", None),
        ("mail/..", None),
        ("%FF/settings", None),
        ("mail%00/settings", None),
        ("mail/settings%00", None),
        // As it stands in the table, which is nobody's address.
        (&*format!("{}/settings", mail.id), None),
        (&*format!("{}%2Fsettings", mail.id), None),
    ] {
        ran();
        let found = find_by_path(&[doc()], asked).await?;
        // Where there is none, one more asks who had the address before.
        assert!(ran() <= if found.is_some() { 1 } else { 2 }, "{asked}");
        assert_eq!(
            found.as_ref().map(|found| (found.entry.id, found.moved)),
            expected.map(|entry| (entry.id, false)),
            "{asked}"
        );
        assert!(
            found.is_none_or(|found| found.entry.body.starts_with("<p>")),
            "{asked}: it is read whole"
        );
    }
    // By one slug what stands at the top is found, and by what the table has for one under another nothing is.
    assert_eq!(
        find_published(doc(), "install").await?.map(|entry| entry.id),
        Some(install.id)
    );
    for asked in ["settings".to_owned(), format!("{}/settings", mail.id)] {
        assert!(find_published(doc(), &asked).await?.is_none(), "{asked}");
    }

    Ok(())
}

/// Every server compares a text its own way. An entry answers at the one spelling it has, at each part of its path, and is
/// found whatever characters that is made of.
#[laravel::test(app = handbook)]
async fn a_path_is_held_to_the_letter(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let install = under(doc(), &eve, "Install", Some(guides.id)).await?;
    let first = under(doc(), &eve, "First", Some(install.id)).await?;
    for asked in [
        "Guides/install/first",
        "guides/Install/first",
        "guides/install/First",
        "gu\u{ed}des/install/first",
        "guides/inst\u{e1}ll/first",
        "guides /install/first",
        "guides/install /first",
        "guides/install/first ",
        "%47uides/install/first",
        // Two characters that are one letter of another kind.
        "guides/install/\u{fb01}rst",
    ] {
        assert!(find_by_path(&[doc()], asked).await?.is_none(), "{asked}");
    }

    // What an import can store: the middle one has letters with accents, a space and a sign of its own.
    let slug = "t\u{e9} am 100%";
    set(
        install.id,
        values! { slug: slug, public_slug: format!("{}/{slug}", guides.id) },
    )
    .await?;
    for (asked, expected) in [
        ("guides/t%C3%A9%20am%20100%25/first", true),
        ("guides/t\u{e9} am 100%/first", true),
        ("guides/te%20am%20100%25/first", false),
        ("guides/T%C3%89%20am%20100%25/first", false),
        ("guides/install/first", false),
    ] {
        let found = find_by_path(&[doc()], asked).await?;
        assert_eq!(found.is_some(), expected, "{asked}");
        if let Some(found) = found {
            assert_eq!(
                (found.entry.id, &*found.path),
                (first.id, "guides/t\u{e9} am 100%/first")
            );
        }
    }

    Ok(())
}

/// An entry that isn't public takes all that stands under it from the site, however deep, and nobody is told of it. When it
/// is public again all of it is back, and nothing had to be written for either.
#[laravel::test(app = handbook)]
async fn what_stands_under_one_that_is_not_public_is_not_on_the_site(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let install = under(doc(), &eve, "Install", Some(guides.id)).await?;
    under(doc(), &eve, "First", Some(install.id)).await?;
    under(doc(), &eve, "Second", Some(install.id)).await?;
    under(doc(), &eve, "Update", Some(guides.id)).await?;
    let mail = under(doc(), &eve, "Mail", None).await?;
    let everything = [
        "guides",
        "guides/install",
        "guides/install/first",
        "guides/install/second",
        "guides/update",
        "mail",
    ];
    assert_eq!(on_the_site().await?, everything);

    let without_install = ["guides", "guides/update", "mail"];
    for (which, status, at) in [
        ("a draft", Status::Draft, NOW),
        ("planned", Status::Publish, LATER),
        ("waiting for review", Status::Pending, NOW),
        ("in the Trash", Status::Trash, NOW),
    ] {
        for (hidden, left) in [(&install, &without_install[..]), (&guides, &["mail"][..])] {
            let mut hidden = stored(hidden.id).await?.expect("the entry is there");
            update!(hidden {
                status: status,
                published_at: moment(at)
            })
            .await?;
            assert_eq!(on_the_site().await?, left, "{which}: {}", hidden.title);
            for path in everything.iter().filter(|path| !left.contains(path)) {
                assert!(find_by_path(&[doc()], path).await?.is_none(), "{which}: {path}");
            }
            update!(hidden {
                status: Status::Publish,
                published_at: moment(NOW)
            })
            .await?;
            assert_eq!(on_the_site().await?, everything, "{which}: {}", hidden.title);
        }
    }

    // Something else may have stored anything: a row that stands under one that is gone, under one of another type, under
    // itself or in a ring has no way up, and is on the site nowhere.
    let page = under(Kind::Page, &eve, "About", None).await?;
    for parent in [NOBODY, page.id, install.id] {
        set(install.id, values! { parent_id: parent }).await?;
        assert_eq!(on_the_site().await?, without_install, "under {parent}");
    }
    set(install.id, values! { parent_id: guides.id }).await?;
    set(guides.id, values! { parent_id: install.id }).await?;
    assert_eq!(on_the_site().await?, ["mail"]);
    set(guides.id, values! { parent_id: None::<i64> }).await?;
    // A row that this version can't read is not public either.
    set(guides.id, values! { status: "future" }).await?;
    assert_eq!(on_the_site().await?, ["mail"]);
    assert_eq!(at(&[doc()], "mail").await?, Some(mail.title));

    Ok(())
}

/// Ten under each other are found, as deep as the admin lets anything go, and an eleventh is nowhere.
#[laravel::test(app = handbook)]
async fn an_entry_is_found_as_deep_as_entries_go(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let (mut above, mut path) = (None, String::new());
    for number in 1..=12 {
        let title = format!("Level {number:02}");
        above = Some(under(doc(), &eve, &title, above).await?.id);
        path = format!("{path}/level-{number:02}");
        let expected = (number <= 10).then_some(title);
        assert_eq!(at(&[doc()], &path).await?, expected, "{path}");
    }
    assert_eq!(on_the_site().await?.len(), 10);
    let long = vec!["a"; 500].join("/");
    assert!(find_by_path(&[doc()], &long).await?.is_none());
    assert!(find_by_path(&[doc()], &"a".repeat(8_000)).await?.is_none());

    Ok(())
}

/// The table's unique index holds two entries apart that would be at one address, and no others.
#[laravel::test(app = handbook)]
async fn two_entries_share_a_slug_where_they_stand_under_different_ones(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let mail = under(doc(), &eve, "Mail", None).await?;
    let media = under(doc(), &eve, "Media", None).await?;
    under(doc(), &eve, "Settings", Some(mail.id)).await?;
    under(doc(), &eve, "Settings", Some(media.id)).await?;
    let mut settings = under(doc(), &eve, "Settings", None).await?;
    under(doc(), &eve, "Mail", Some(mail.id)).await?;
    for (title, parent) in [
        ("Mail", None),
        ("Settings", Some(mail.id)),
        ("Settings", Some(media.id)),
    ] {
        let refused = db::transaction(async |_| under(doc(), &eve, title, parent).await).await;
        assert!(refused.is_err_and(|error| db::is_unique_violation(&error)), "{title}");
    }
    // A draft takes nobody's place, and one that is moved there is refused as an added one is.
    update!(settings {
        status: Status::Draft,
        parent_id: Some(mail.id)
    })
    .await?;
    assert_eq!(settings.public_slug, None);
    let refused = db::transaction(async |_| {
        update!(settings {
            status: Status::Publish
        })
        .await
    })
    .await;
    assert!(refused.is_err_and(|error| db::is_unique_violation(&error)));
    let mut settings = stored(settings.id).await?.expect("the entry is there");
    update!(settings {
        status: Status::Publish,
        parent_id: None::<i64>
    })
    .await?;
    assert_eq!(settings.public_slug.as_deref(), Some("settings"));

    Ok(())
}

/// One that moves takes all that stands under it along, and its row is the only one that is written.
#[laravel::test(app = handbook)]
async fn a_move_writes_one_row_and_takes_along_what_is_under_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let manuals = under(doc(), &eve, "Manuals", None).await?;
    let mut install = under(doc(), &eve, "Install", Some(guides.id)).await?;
    under(doc(), &eve, "First", Some(install.id)).await?;

    update!(install {
        parent_id: Some(manuals.id)
    })
    .await?;
    assert_eq!(
        on_the_site().await?,
        ["guides", "manuals", "manuals/install", "manuals/install/first"]
    );
    let mut guides = stored(guides.id).await?.expect("the entry is there");
    update!(guides {
        slug: "how-to",
        parent_id: Some(install.id)
    })
    .await?;
    assert_eq!(
        on_the_site().await?,
        [
            "manuals",
            "manuals/install",
            "manuals/install/first",
            "manuals/install/how-to"
        ]
    );

    Ok(())
}

/// Several types and the pages may be at one address: each path is looked up in all of them by one statement.
#[laravel::test]
async fn several_types_and_the_pages_share_an_address() -> laravel::Result<()> {
    let app = having([
        nested_docs().at("/{path}"),
        ContentType::new("reference", "Reference").nested().at("/{path}"),
    ])
    .create();
    app.scope(async || {
        app.travel_to(moment(NOW));
        let eve = account_as("Eve", "editor").await?;
        let reference = Kind::own("reference");
        let shared = [Kind::Page, doc(), reference];
        let about = under(Kind::Page, &eve, "About", None).await?;
        under(Kind::Page, &eve, "Team", Some(about.id)).await?;
        let docs = under(doc(), &eve, "Docs", None).await?;
        let mail = under(doc(), &eve, "Mail", Some(docs.id)).await?;
        under(doc(), &eve, "Team", Some(mail.id)).await?;
        let code = under(reference, &eve, "Code", None).await?;
        under(reference, &eve, "Mail", Some(code.id)).await?;
        under(Kind::Post, &eve, "News", None).await?;

        let ran = counted();
        for (asked, expected, statements) in [
            ("about", Some(("About", "about", false)), 1),
            ("about/team", Some(("Team", "about/team", false)), 1),
            ("docs", Some(("Docs", "docs", false)), 1),
            ("docs/mail", Some(("Mail", "docs/mail", false)), 1),
            ("docs/mail/team", Some(("Team", "docs/mail/team", false)), 1),
            ("code/mail", Some(("Mail", "code/mail", false)), 1),
            // A page is found by its last part, at any path that leads to nothing else.
            ("docs/team", Some(("Team", "about/team", true)), 1),
            ("team", Some(("Team", "about/team", true)), 2),
            // Where nothing is, one more asks who had the address before.
            ("code/docs", None, 2),
            ("about/mail", None, 2),
            ("nobody", None, 2),
            ("news", None, 2),
        ] {
            ran();
            let found = find_by_path(&shared, asked).await?;
            assert_eq!(ran(), statements, "{asked}");
            assert_eq!(
                found
                    .as_ref()
                    .map(|Found { entry, path, moved, .. }| (&*entry.title, &**path, *moved)),
                expected,
                "{asked}"
            );
        }
        // What one path leads to in two of them is the first one's, whichever that is.
        under(Kind::Page, &eve, "Docs", None).await?;
        under(reference, &eve, "Docs", None).await?;
        for kinds in [
            [Kind::Page, doc(), reference],
            [reference, Kind::Page, doc()],
            [doc(), reference, Kind::Page],
        ] {
            let found = find_by_path(&kinds, "docs").await?.expect("the entry is there");
            assert_eq!((found.entry.kind, found.moved), (kinds[0], false));
        }
        // Pages alone, and the posts beside them.
        let pages = find_by_path(&[Kind::Page], "elsewhere/team")
            .await?
            .expect("the page is there");
        let same = find_page("elsewhere/team").await?.expect("the page is there");
        assert_eq!(
            (pages.entry.id, pages.path, pages.moved),
            (same.page.id, same.path, same.moved)
        );
        assert_eq!(at(&[Kind::Page, Kind::Post], "news").await?.as_deref(), Some("News"));
        assert!(find_by_path(&[Kind::Page, Kind::Post], "about/news").await?.is_none());
        assert!(find_by_path(&[], "about").await?.is_none());

        // A page's place is told the way it is without any other type.
        assert_eq!(page_tree().await?, tree_of(Kind::Page).await?);

        Ok(())
    })
    .await
}

/// An entry that something else stored with the slug of another place isn't found at its own, and so neither is what stands under
/// it. No way of asking says that they are.
#[laravel::test(app = handbook)]
async fn what_was_stored_for_another_place_has_no_path(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let install = under(doc(), &eve, "Install", Some(guides.id)).await?;
    let linux = under(doc(), &eve, "Linux", Some(install.id)).await?;
    for (id, stored) in [
        (install.id, "install".to_owned()),
        (install.id, format!("{NOBODY}/install")),
        (install.id, format!("{}/", guides.id)),
        (guides.id, format!("{NOBODY}/guides")),
    ] {
        let as_it_was = common::stored(id).await?.expect("the entry").public_slug;
        set(id, values! { public_slug: stored.clone() }).await?;

        let on_the_site: &[&str] = if id == guides.id { &[] } else { &["guides"] };
        let tree = tree_of(doc()).await?;
        assert_eq!(
            tree.iter().map(|entry| &*entry.path).collect::<Vec<_>>(),
            on_the_site,
            "{stored}"
        );
        for path in ["guides", "guides/install", "guides/install/linux"] {
            assert_eq!(
                at(&[doc()], path).await?.is_some(),
                on_the_site.contains(&path),
                "{stored}: {path}"
            );
        }
        let listed = published(doc()).in_brief().await?;
        let paths: Vec<String> = paths_of(&listed).await?.into_values().collect();
        assert_eq!(paths, on_the_site, "{stored}");
        let links = links_to(&[guides.id, install.id, linux.id]).await?;
        let links: Vec<&str> = links.values().map(|link| &*link.path).collect();
        assert_eq!(links, on_the_site, "{stored}");

        set(id, values! { public_slug: as_it_was }).await?;
    }
    assert_eq!(
        on_the_site().await?,
        ["guides", "guides/install", "guides/install/linux"]
    );

    Ok(())
}

/// A menu's entries are of any type, and each is linked to where it is found.
#[laravel::test(app = handbook)]
async fn links_say_where_each_of_them_is_by_one_statement(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let about = under(Kind::Page, &eve, "About", None).await?;
    let team = under(Kind::Page, &eve, "Team", Some(about.id)).await?;
    let post = under(Kind::Post, &eve, "News", None).await?;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let install = under(doc(), &eve, "Install", Some(guides.id)).await?;
    let draft = plant(doc(), &eve, "Draft", Status::Draft, moment(NOW)).await?;
    let below = under(doc(), &eve, "Below", Some(draft.id)).await?;
    // Stored by something else, or of a type that is no longer said.
    let lost = plant(Kind::Post, &eve, "Lost", Status::Publish, moment(NOW)).await?;
    set(lost.id, values! { "type": "recipes" }).await?;
    set(post.id, values! { parent_id: about.id }).await?;

    let asked = [
        install.id, team.id, post.id, guides.id, draft.id, below.id, lost.id, NOBODY, 0, -7, install.id,
    ];
    let ran = counted();
    let links = links_to(&asked).await?;
    assert_eq!(ran(), 1);
    let said: Vec<(i64, Kind, &str, &str)> = links
        .iter()
        .map(|(id, EntryLink { kind, title, path, .. })| (*id, *kind, &**title, &**path))
        .collect();
    assert_eq!(
        said,
        [
            (team.id, Kind::Page, "Team", "about/team"),
            (post.id, Kind::Post, "News", "news"),
            (guides.id, doc(), "Guides", "guides"),
            (install.id, doc(), "Install", "guides/install"),
        ]
    );
    ran();
    assert!(links_to(&[]).await?.is_empty());
    assert_eq!(ran(), 0);

    // The paths of a list of every type, with a statement for each type that has something under something.
    let mut listed = Vec::new();
    for kind in [Kind::Post, Kind::Page, doc()] {
        listed.extend(published(kind).in_brief().await?);
    }
    ran();
    let paths = paths_of(&listed).await?;
    assert_eq!(ran(), 2);
    let expected: Vec<(i64, String)> = said.iter().map(|(id, _, _, path)| (*id, (*path).to_owned())).collect();
    let mut found: Vec<(i64, String)> = paths.into_iter().collect();
    found.retain(|(id, _)| *id != about.id);
    assert_eq!(found, expected);

    Ok(())
}

/// What a program writes is held to what an address can have in it. A draft may have any slug: nobody finds it by it.
#[laravel::test(app = handbook)]
async fn an_entry_is_not_published_under_a_slug_that_no_address_has(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let entry = async |slug: String, status: Status| {
        create!(Entry {
            kind: doc(),
            title: "Install",
            slug: slug,
            body: "",
            excerpt: "",
            status: status,
            author_id: eve.id,
            published_at: moment(NOW),
            month: 0,
        })
        .await
    };
    for slug in ["", "..", "a/b", &*format!("{}/install", guides.id)] {
        let refused = entry(slug.to_owned(), Status::Publish).await.expect_err("no slug");
        let said = refused.to_string();
        assert!(
            said.contains("the type `docs`") && said.contains("can't be a part of an address"),
            "{said}"
        );
        let mut draft = entry(slug.to_owned(), Status::Draft).await?;
        assert_eq!(draft.public_slug, None);
        assert!(
            update!(draft {
                status: Status::Publish
            })
            .await
            .is_err(),
            "{slug}"
        );
    }
    assert_eq!(on_the_site().await?, ["guides"]);
    let rows = db::table(TABLE).filter(Entry::status.eq(Status::Draft)).count().await?;
    assert_eq!(rows, 4);

    Ok(())
}

//! A type whose entries stand under each other, in the admin: what becomes of a name that is taken, what the form and the list say
//! of an entry that isn't on the site, and where those go that stood under a deleted one.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::types::{doc, docs, having, nested_docs, set, under};
use common::*;
use laravel::db::{self, values};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{ContentType, Entry, Found, Kind, Status, find_by_path, path_of};
use serde_json::{Value, json};

const NOW: &str = "2026-12-22T10:00:00Z";
const LATER: &str = "2099-01-01T00:00:00Z";
/// No entry has this key.
const NOBODY: i64 = 987_654;

fn handbook() -> Application {
    having([nested_docs()]).create()
}

/// Somebody at the screen of a type.
struct At<'a> {
    app: &'a Application,
    session: &'a TestResponse,
    screen: &'static str,
}

impl At<'_> {
    /// Adds an entry through the form, and returns its key.
    async fn adds(&self, title: &str, parent: Option<i64>, status: &str) -> i64 {
        let parent = parent.map(|parent| parent.to_string()).unwrap_or_default();
        let pairs = [("title", title), ("parent", &*parent), ("status", status)];
        let sent = add(self.app, self.session, self.screen, &pairs).await;
        sent.assert_added(self.screen);
        let to = sent.header("location").unwrap_or_default().to_owned();

        to.split('/')
            .rev()
            .nth(1)
            .and_then(|id| id.parse().ok())
            .expect("a key")
    }

    /// Saves the form of the entry `id` with its slug and its parent as given, and everything else as it is.
    async fn saves(&self, id: i64, slug: &str, parent: Option<i64>) -> laravel::Result<Value> {
        let edit = format!("/admin/{}/{id}/edit", self.screen);
        let entry = stored(id).await?.expect("it is there");
        let parent = parent.map(|parent| parent.to_string()).unwrap_or_default();
        let pairs = [
            ("title", &*entry.title),
            ("slug", slug),
            ("body", &*entry.body),
            ("parent", &*parent),
            (
                "status",
                if entry.status == Status::Draft {
                    "draft"
                } else {
                    "publish"
                },
            ),
        ];
        let sent = save(self.app, self.session, self.screen, id, &pairs).await;
        sent.assert_redirect_to(&edit);

        Ok(errors(self.app, &sent, &edit).await)
    }

    /// What the list says in its Date column of the entry titled `title`, and whether its row leads to the site or to a preview.
    async fn row(&self, title: &str) -> (String, Option<String>, bool) {
        self.row_of("", title).await
    }

    /// The same, in the list as `query` asks for it.
    async fn row_of(&self, query: &str, title: &str) -> (String, Option<String>, bool) {
        let list = page(self.app, self.session, &format!("/admin/{}{query}", self.screen)).await;
        let rows = list["rows"].as_array().expect("rows").clone();
        let row = rows
            .iter()
            .find(|row| row["cells"]["title"] == title)
            .unwrap_or_else(|| panic!("no row titled {title}"));

        (
            row["cells"]["date"].as_str().unwrap_or_default().to_owned(),
            row["at"].as_str().map(str::to_owned),
            row["preview"] == true,
        )
    }

    /// The form of the entry `id`, and what it says under the field `key`.
    async fn help(&self, id: i64, key: &str) -> (Value, String) {
        let form = page(self.app, self.session, &format!("/admin/{}/{id}/edit", self.screen)).await;
        let fields = form["fields"].as_array().expect("fields").clone();
        let field = fields.iter().find(|field| field["key"] == key).expect("the field");

        (form, field["help"].as_str().unwrap_or_default().to_owned())
    }

    async fn deletes(&self, ids: &[i64]) -> String {
        bulk(self.app, self.session, self.screen, "trash", ids)
            .await
            .assert_redirect();
        let sent = bulk(self.app, self.session, self.screen, "delete", ids).await;

        notice(self.app, &sent, &format!("/admin/{}", self.screen)).await["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

/// The slug of the entry `id`, and where a visitor finds it. What is found there is that entry.
async fn named(id: i64) -> laravel::Result<(String, Option<String>)> {
    let entry = stored(id).await?.expect("it is there");
    let path = path_of(&entry).await?;
    if let Some(path) = &path {
        let found = find_by_path(&[entry.kind], path).await?;
        assert!(
            matches!(&found, Some(Found { entry, moved: false, .. }) if entry.id == id),
            "{path}: {found:?}"
        );
    }

    Ok((entry.slug, path))
}

fn at(slug: &str, path: &str) -> (String, Option<String>) {
    (slug.to_owned(), Some(path.to_owned()))
}

#[laravel::test(app = handbook)]
async fn a_name_is_an_entrys_own_among_those_under_the_same_parent(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let eve = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let guides = eve.adds("Guides", None, "publish").await;
    let reference = eve.adds("Reference", None, "publish").await;
    let first = eve.adds("Install", Some(guides), "publish").await;
    let other = eve.adds("Install", Some(reference), "publish").await;
    let top = eve.adds("Install", None, "publish").await;
    let again = eve.adds("Install", Some(guides), "publish").await;
    assert_eq!(named(first).await?, at("install", "guides/install"));
    assert_eq!(named(other).await?, at("install", "reference/install"));
    assert_eq!(named(top).await?, at("install", "install"));
    assert_eq!(named(again).await?, at("install-2", "guides/install-2"));

    // A draft needs no address, and has the name that was asked for until it does.
    let draft = eve.adds("Install", Some(guides), "draft").await;
    assert_eq!(named(draft).await?, ("install".to_owned(), None));
    set(draft, values! { title: "Install" }).await?;

    // Saved as they are shown, they stay. Typed again, a name that is taken gets the next number there.
    for (id, slug) in [(first, "install"), (again, "install-2")] {
        assert_eq!(eve.saves(id, slug, Some(guides)).await?, json!({}));
    }
    assert_eq!(named(first).await?, at("install", "guides/install"));
    assert_eq!(named(again).await?, at("install-2", "guides/install-2"));
    assert_eq!(eve.saves(again, "install", Some(guides)).await?, json!({}));
    assert_eq!(named(again).await?, at("install-2", "guides/install-2"));

    // Moved, each takes its name along: to where it is free, and to where it isn't.
    assert_eq!(eve.saves(first, "install", Some(reference)).await?, json!({}));
    assert_eq!(named(first).await?, at("install-2", "reference/install-2"));
    assert_eq!(eve.saves(first, "install-2", None).await?, json!({}));
    assert_eq!(named(first).await?, at("install-2", "install-2"));
    assert_eq!(eve.saves(first, "install", Some(guides)).await?, json!({}));
    assert_eq!(named(first).await?, at("install", "guides/install"));
    // What stands under a moved one goes along, by its key: nothing of it is written.
    let deep = eve.adds("Linux", Some(first), "publish").await;
    assert_eq!(eve.saves(first, "install", Some(other)).await?, json!({}));
    assert_eq!(named(deep).await?, at("linux", "reference/install/install/linux"));

    Ok(())
}

#[laravel::test(app = handbook)]
async fn a_name_is_as_long_as_it_can_be_with_the_key_before_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let eve = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let guides = eve.adds("Guides", None, "publish").await;
    let install = eve.adds("Install", Some(guides), "publish").await;
    let (form, _) = eve.help(install, "slug").await;
    let slug = form["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == "slug")
        .unwrap();
    assert_eq!(slug["max"], 180);

    let longest = "a".repeat(180);
    assert_eq!(eve.saves(install, &longest, Some(guides)).await?, json!({}));
    assert_eq!(named(install).await?, at(&longest, &format!("guides/{longest}")));
    // A title makes one that leaves room for a number.
    let titled = eve.adds(&"b".repeat(240), Some(guides), "publish").await;
    let twin = eve.adds(&"b".repeat(240), Some(guides), "publish").await;
    assert_eq!(named(titled).await?.0, "b".repeat(166));
    assert_eq!(named(twin).await?.0, format!("{}-2", "b".repeat(166)));
    // A longer one is refused at the admin's door, and at the resource's own, in words.
    let refused = eve.saves(install, &"c".repeat(181), Some(guides)).await?;
    assert!(
        refused["slug"].as_str().is_some_and(|said| said.contains("180")),
        "{refused}"
    );
    // The longest again: a number doesn't fit behind it.
    let third = eve.adds("Third", Some(guides), "publish").await;
    assert_eq!(
        eve.saves(third, &longest, Some(guides)).await?,
        json!({ "slug": "Another published entry has that slug, and it is too long to be given a number. Type a shorter one." })
    );

    Ok(())
}

/// How many statements ran since the last asking.
fn counted() -> impl Fn() -> usize {
    let ran: Arc<Mutex<usize>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |_| *seen.lock().unwrap_or_else(PoisonError::into_inner) += 1);

    move || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner))
}

#[laravel::test(app = handbook)]
async fn the_form_and_the_list_say_why_an_entry_is_not_on_the_site(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    role_with(
        "docs_writer",
        &["access_admin", "edit_docs", "publish_docs", "edit_published_docs"],
    )
    .await?;
    let kit = account_as("Kit", "docs_writer").await?;
    let (eves, kits) = (enter(&app, "Eve").await, enter(&app, "Kit").await);
    let eves = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let kits = At {
        app: &app,
        session: &kits,
        screen: "docs",
    };
    let guides = under(doc(), &eve, "Guides", None).await?;
    let server = under(doc(), &kit, "Server", Some(guides.id)).await?;
    let install = under(doc(), &kit, "Install", Some(server.id)).await?;
    let published = "Published 2026/12/22 at 10:00 am";
    let public = async |at: &At<'_>| -> laravel::Result<()> {
        assert_eq!(
            at.row("Install").await,
            (published.to_owned(), Some("guides/server/install".to_owned()), false)
        );
        let (form, help) = at.help(install.id, "status").await;
        assert_eq!(
            (&form["site"]["at"], &*help),
            (&json!("/docs/guides/server/install"), "")
        );

        Ok(())
    };
    public(&eves).await?;
    public(&kits).await?;

    for (is, change) in [
        ("is a draft", values! { status: "draft", public_slug: None::<String> }),
        ("is a draft", values! { status: "archived" }),
        (
            "is pending review",
            values! { status: "pending", public_slug: None::<String> },
        ),
        ("is scheduled for later", values! { published_at: moment(LATER) }),
        (
            "is in the Trash",
            values! { status: "trash", trashed_status: "publish", public_slug: None::<String> },
        ),
        ("has no address", values! { public_slug: ".." }),
    ] {
        set(guides.id, change).await?;
        for (who, why) in [
            (&eves, format!("“Guides” {is}")),
            // What they aren't shown is not named. One that is public they are shown wherever it stands.
            (
                &kits,
                if is == "has no address" {
                    format!("“Guides” {is}")
                } else {
                    "what it stands under isn't published".to_owned()
                },
            ),
        ] {
            assert_eq!(
                who.row("Install").await,
                (format!("{published}. Not on the site: {why}"), None, true),
                "{is}"
            );
            let (form, help) = who.help(install.id, "status").await;
            assert_eq!(help, format!("Not on the site: {why}."));
            assert_eq!(form["site"], json!({ "previews": true }), "{is}");
            // It can be saved as it is shown.
            assert_eq!(
                who.saves(install.id, "install", Some(server.id)).await?,
                json!({}),
                "{is}"
            );
        }
        assert_eq!(
            path_of(&stored(install.id).await?.expect("it is there")).await?,
            None,
            "{is}"
        );
        set(
            guides.id,
            values! { status: "publish", trashed_status: None::<String>, public_slug: "guides", published_at: moment(NOW) },
        )
        .await?;
        public(&eves).await?;
    }

    // The nearest of two is named, and their own to who wrote it.
    set(guides.id, values! { status: "draft", public_slug: None::<String> }).await?;
    set(server.id, values! { status: "draft", public_slug: None::<String> }).await?;
    for who in [&eves, &kits] {
        assert_eq!(
            who.row("Install").await.0,
            format!("{published}. Not on the site: “Server” is a draft")
        );
    }
    // One that isn't published itself says what it is, and no more.
    assert!(eves.row("Server").await.0.starts_with("Draft. Last Modified"));
    assert_eq!(eves.help(server.id, "status").await.1, "");
    // What it stood under was taken away by something else: with no parent to choose, a save puts it at the top.
    db::table("content_entries")
        .filter(Entry::id.eq(server.id))
        .delete()
        .await?;
    assert_eq!(
        eves.row("Install").await,
        (
            format!("{published}. Not on the site: what it stands under is gone"),
            None,
            true
        )
    );
    let (form, help) = eves.help(install.id, "status").await;
    assert_eq!(help, "Not on the site: what it stands under is gone.");
    assert_eq!(form["values"]["parent"], "");
    assert_eq!(eves.saves(install.id, "install", None).await?, json!({}));
    assert_eq!(named(install.id).await?, at("install", "install"));

    Ok(())
}

/// One statement for the whole page of the list, and none where nothing in it stands under anything.
#[laravel::test(app = handbook)]
async fn a_page_of_the_list_asks_once_for_all_that_is_above_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let mut tops = Vec::new();
    for number in 0..5 {
        tops.push(under(doc(), &eve, &format!("Part {number}"), None).await?.id);
    }
    let visits = async || page(&app, &eves, "/admin/docs").await;
    visits().await;
    let ran = counted();
    visits().await;
    let without = ran();
    for (number, top) in tops.iter().enumerate() {
        let mut above = *top;
        for deep in 0..2 {
            above = under(doc(), &eve, &format!("Chapter {number} {deep}"), Some(above))
                .await?
                .id;
        }
    }
    set(tops[0], values! { status: "draft", public_slug: None::<String> }).await?;
    ran();
    let list = visits().await;
    assert_eq!(ran(), without + 1);
    assert_eq!(list["shown"]["total"], 15);
    assert_eq!(levels(&list).iter().max(), Some(&2));

    Ok(())
}

#[laravel::test(app = handbook)]
async fn what_stood_under_a_deleted_entry_goes_up_with_its_name(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at_docs = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let guides = under(doc(), &eve, "Guides", None).await?.id;
    let old = under(doc(), &eve, "Old", Some(guides)).await?.id;
    // Taken where they go: by one that is there, and by one that is there under the next number.
    let there = under(doc(), &eve, "Install", Some(guides)).await?.id;
    let second = under(doc(), &eve, "Install 2", Some(guides)).await?.id;
    let install = under(doc(), &eve, "Install", Some(old)).await?.id;
    let update_it = under(doc(), &eve, "Update", Some(old)).await?.id;
    let third = under(doc(), &eve, "Install 3", Some(old)).await?.id;
    let deep = under(doc(), &eve, "Linux", Some(install)).await?.id;
    let draft = plant(doc(), &eve, "Install", Status::Draft, moment(NOW)).await?.id;
    set(draft, values! { parent_id: old }).await?;
    // A page that says it stands there is nothing of this type's.
    let stray = under(Kind::Page, &eve, "Stray", Some(old)).await?.id;
    assert_eq!(named(deep).await?, at("linux", "guides/old/install/linux"));

    assert_eq!(at_docs.deletes(&[old]).await, "1 doc permanently deleted.");

    for (id, slug, path) in [
        (there, "install", "guides/install"),
        (second, "install-2", "guides/install-2"),
        (third, "install-3", "guides/install-3"),
        (install, "install-4", "guides/install-4"),
        (update_it, "update", "guides/update"),
        (deep, "linux", "guides/install-4/linux"),
    ] {
        assert_eq!(named(id).await?, at(slug, path));
    }
    let parents = async |id| stored(id).await.map(|entry| entry.expect("it is there").parent_id);
    assert_eq!(named(draft).await?, ("install".to_owned(), None));
    assert_eq!(parents(draft).await?, Some(guides));
    assert_eq!(parents(stray).await?, Some(old));

    // Two that meet at the top from two places, with one that is there: the lowest key has the name where nobody has it yet.
    let media = under(doc(), &eve, "Media", None).await?.id;
    let mail = under(doc(), &eve, "Mail", None).await?.id;
    let media_settings = under(doc(), &eve, "Settings", Some(media)).await?.id;
    let mail_settings = under(doc(), &eve, "Settings", Some(mail)).await?.id;
    let mail_guides = under(doc(), &eve, "Guides", Some(mail)).await?.id;
    assert_eq!(at_docs.deletes(&[mail, media]).await, "2 docs permanently deleted.");
    assert_eq!(named(media_settings).await?, at("settings", "settings"));
    assert_eq!(named(mail_settings).await?, at("settings-2", "settings-2"));
    assert_eq!(named(mail_guides).await?, at("guides-2", "guides-2"));

    // A whole branch: what stays goes to the nearest one above that stays.
    let low = under(doc(), &eve, "Low", Some(deep)).await?.id;
    assert_eq!(at_docs.deletes(&[deep, install]).await, "2 docs permanently deleted.");
    assert_eq!(named(low).await?, at("low", "guides/low"));
    // Deleted with what is under it, nothing is left to go anywhere.
    assert_eq!(
        at_docs
            .deletes(&[guides, there, second, third, update_it, low, draft])
            .await,
        "7 docs permanently deleted."
    );

    Ok(())
}

/// Thousands go up by as many statements as one does, and a few more for each whose name is taken.
#[laravel::test(app = handbook)]
async fn however_many_go_up_it_is_as_many_statements(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at_docs = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let ran = counted();
    let mut statements = Vec::new();
    for count in [1_usize, 2_000] {
        let part = under(doc(), &eve, "Part", None).await?.id;
        let rows = (0..count).map(|number| {
            laravel::model::row!(Entry {
                kind: doc(),
                title: format!("Chapter {count} {number}"),
                slug: format!("chapter-{count}-{number}"),
                public_slug: format!("{part}/chapter-{count}-{number}"),
                body: "",
                excerpt: "",
                status: Status::Publish,
                author_id: eve.id,
                parent_id: part,
                published_at: moment(NOW),
                month: 202_612,
            })
        });
        let mut rows: Vec<_> = rows.collect();
        while !rows.is_empty() {
            let rest = rows.split_off(rows.len().min(500));
            Entry::insert(std::mem::replace(&mut rows, rest)).await?;
        }
        bulk(&app, &eves, "docs", "trash", &[part]).await.assert_redirect();
        ran();
        bulk(&app, &eves, "docs", "delete", &[part]).await.assert_redirect();
        statements.push(ran());
        let left = Entry::query()
            .filter(Entry::title.like(format!("Chapter {count} %")) & Entry::parent_id.is_null())
            .filter(Entry::public_slug.like("chapter-%"))
            .count()
            .await?;
        assert_eq!(left, count as u64);
    }
    assert_eq!(statements[0], statements[1]);
    let (_, found_at, _) = at_docs.row_of("?s=Chapter+1+0", "Chapter 1 0").await;
    assert_eq!(found_at.as_deref(), Some("chapter-1-0"));

    Ok(())
}

/// A program deletes one through the model: what stood under it goes up as in the admin. One that it deletes with a query takes
/// nobody along, and what is under it says that it isn't on the site.
#[laravel::test(app = handbook)]
async fn a_program_that_deletes_an_entry_leaves_none_behind(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let guides = under(doc(), &eve, "Guides", None).await?;
    let old = under(doc(), &eve, "Old", Some(guides.id)).await?;
    let install = under(doc(), &eve, "Install", Some(old.id)).await?;
    let twin = under(doc(), &eve, "Install", Some(guides.id)).await?;
    old.delete().await?;
    assert_eq!(named(install.id).await?, at("install-2", "guides/install-2"));
    assert_eq!(named(twin.id).await?, at("install", "guides/install"));
    // The one above is gone too, by a query: to the top.
    let lost = under(doc(), &eve, "Lost", Some(twin.id)).await?;
    let found = under(doc(), &eve, "Found", Some(lost.id)).await?;
    db::table("content_entries")
        .filter(Entry::id.eq(twin.id))
        .delete()
        .await?;
    assert_eq!(named(lost.id).await?.1, None);
    lost.delete().await?;
    assert_eq!(named(found.id).await?, at("found", "found"));
    // A page is as it always was.
    let about = under(Kind::Page, &eve, "About", None).await?;
    let team = under(Kind::Page, &eve, "Team", Some(about.id)).await?;
    about.delete().await?;
    assert_eq!(named(team.id).await?, at("team", "team"));
    assert!(stored(team.id).await?.is_some_and(|team| team.parent_id.is_some()));

    Ok(())
}

/// What can't be above an entry: itself, what is under it, one of another type, one in the Trash, one that isn't there, and one
/// with no room under it. Each is refused at the form's door and at the resource's own.
#[laravel::test(app = handbook)]
async fn an_entry_stands_under_those_of_its_own_type(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at_docs = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let mut line = vec![under(doc(), &eve, "Level 1", None).await?.id];
    for level in 2..=10 {
        line.push(
            under(doc(), &eve, &format!("Level {level}"), line.last().copied())
                .await?
                .id,
        );
    }
    assert_eq!(
        named(line[9]).await?.1.unwrap_or_default().split('/').count(),
        10,
        "ten levels are on the site"
    );
    let about = under(Kind::Page, &eve, "About", None).await?.id;
    let post = plant(Kind::Post, &eve, "Hello", Status::Publish, moment(NOW)).await?.id;
    let binned = plant(doc(), &eve, "Binned", Status::Trash, moment(NOW)).await?.id;
    let none = json!({ "parent": "Choose one of the options for Parent." });
    for parent in [line[0], line[4], about, post, binned, NOBODY] {
        assert_eq!(at_docs.saves(line[0], "level-1", Some(parent)).await?, none, "{parent}");
        if parent != line[0] && parent != line[4] {
            let key = parent.to_string();
            let refused = add(
                &app,
                &eves,
                "docs",
                &[("title", "Stray"), ("status", "publish"), ("parent", &*key)],
            )
            .await;
            assert_eq!(errors(&app, &refused, "/admin/docs/new").await, none, "{parent}");
        }
    }
    let deep = json!({
        "parent": "Docs go 10 levels deep at most, and under that parent this doc would go deeper. Choose a parent nearer the top."
    });
    let key = line[9].to_string();
    let refused = add(
        &app,
        &eves,
        "docs",
        &[("title", "Stray"), ("status", "publish"), ("parent", &*key)],
    )
    .await;
    assert_eq!(errors(&app, &refused, "/admin/docs/new").await, deep);
    let branch = under(doc(), &eve, "Branch", None).await?.id;
    under(doc(), &eve, "Leaf", Some(branch)).await?;
    assert_eq!(at_docs.saves(branch, "branch", Some(line[8])).await?, deep);
    assert_eq!(at_docs.saves(branch, "branch", Some(line[7])).await?, json!({}));
    assert_eq!(Entry::query().filter(Entry::title.eq("Stray")).count().await?, 0);

    // An eleventh level, as two who move at one moment can leave it: no address leads there, and it says so.
    let eleventh = under(doc(), &eve, "Eleventh", Some(line[9])).await?;
    assert_eq!(named(eleventh.id).await?.1, None);
    let (_, help) = at_docs.help(eleventh.id, "status").await;
    assert_eq!(help, "Not on the site: it is more than 10 levels deep.");

    Ok(())
}

/// The pages at `/{path}`, with two types there too: a nested one and a flat one.
fn at_one_root() -> Application {
    having([
        ContentType::new("docs", "Docs").singular("Doc").nested().at("/{path}"),
        ContentType::new("recipes", "Recipes").singular("Recipe").at("/{slug}"),
        // At an address of its own, whoever has the name elsewhere.
        ContentType::new("events", "Events")
            .singular("Event")
            .at("/events/{slug}"),
    ])
    .with_env("CONTENT_PAGE_ADDRESS", "/{path}")
    .create()
}

#[laravel::test(app = at_one_root)]
async fn types_at_one_address_share_the_names_at_its_top(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let [pages, docs, recipes, events, posts] = ["pages", "docs", "recipes", "events", "posts"].map(|screen| At {
        app: &app,
        session: &adas,
        screen,
    });
    let shared = [Kind::Page, doc(), Kind::own("recipes")];
    let about = pages.adds("About", None, "publish").await;
    let team = pages.adds("Team", Some(about), "publish").await;
    let doc_about = docs.adds("About", None, "publish").await;
    let doc_team = docs.adds("Team", None, "publish").await;
    let under_about = docs.adds("Team", Some(doc_about), "publish").await;
    let recipe = recipes.adds("About", None, "publish").await;
    let event = events.adds("About", None, "publish").await;
    let post = posts.adds("About", None, "publish").await;
    let late = pages.adds("About", None, "publish").await;
    for (id, slug, path) in [
        (about, "about", "about"),
        (team, "team", "about/team"),
        (doc_about, "about-2", "about-2"),
        // A page is found by its name wherever it stands.
        (doc_team, "team-2", "team-2"),
        (under_about, "team", "about-2/team"),
        (recipe, "about-3", "about-3"),
        (late, "about-4", "about-4"),
    ] {
        let entry = stored(id).await?.expect("it is there");
        assert_eq!(entry.slug, slug);
        let found = find_by_path(&shared, path).await?.expect("something is there");
        assert_eq!((found.entry.id, found.moved), (id, false), "{path}");
    }
    for id in [event, post] {
        assert_eq!(stored(id).await?.expect("it is there").slug, "about");
    }
    // The other way round, a page may not have what a document has, and what stands deeper is in nobody's way.
    assert_eq!(pages.saves(late, "about-2", None).await?, json!({}));
    assert_eq!(stored(late).await?.expect("it is there").slug, "about-2-2");
    assert_eq!(docs.saves(under_about, "team", None).await?, json!({}));
    assert_eq!(stored(under_about).await?.expect("it is there").slug, "team-3");

    Ok(())
}

/// Posts and pages at one root, and a type at an address of its own: names are where they always were.
fn posts_and_pages_at_one_root() -> Application {
    having([docs()])
        .with_env("CONTENT_PAGE_ADDRESS", "/{path}")
        .with_env("CONTENT_POST_ADDRESS", "/{slug}")
        .create()
}

#[laravel::test(app = posts_and_pages_at_one_root)]
async fn posts_and_pages_are_held_apart_by_nobody_as_before(app: Application) -> laravel::Result<()> {
    account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    for screen in ["pages", "posts", "docs"] {
        let at = At {
            app: &app,
            session: &adas,
            screen,
        };
        let id = at.adds("About", None, "publish").await;
        assert_eq!(stored(id).await?.expect("it is there").slug, "about", "{screen}");
    }

    Ok(())
}

/// A type that was flat is said to be nested now, and the other way round: what stood nowhere stands at the top, and what has a
/// place it can't have any more gets its address with the next save.
#[laravel::test(app = flat)]
async fn a_type_that_is_flat_now_gives_an_entry_its_address_with_the_next_save(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at_docs = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let guides = under(doc(), &eve, "Guides", None).await?.id;
    let install = under(doc(), &eve, "Install", Some(guides)).await?.id;
    let twin = under(doc(), &eve, "Install", None).await?.id;
    let sent = save(
        &app,
        &eves,
        "docs",
        install,
        &[("title", "Install"), ("slug", "install"), ("status", "publish")],
    )
    .await;
    sent.assert_redirect();
    let entry = stored(install).await?.expect("it is there");
    assert_eq!((entry.parent_id, &*entry.slug), (None, "install-2"));
    assert_eq!(entry.public_slug.as_deref(), Some("install-2"));
    assert_eq!(at_docs.row("Guides").await.1.as_deref(), Some("guides"));
    assert_eq!(stored(twin).await?.expect("it is there").slug, "install");

    Ok(())
}

fn flat() -> Application {
    having([docs()]).create()
}

/// Something else stored a name that no address can have: it stays while nobody publishes, and is made one that can.
#[laravel::test(app = handbook)]
async fn a_name_no_address_can_have_is_made_one_that_can(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at_docs = At {
        app: &app,
        session: &eves,
        screen: "docs",
    };
    let guides = under(doc(), &eve, "Guides", None).await?.id;
    let stored_as = async |name: &str| {
        create!(Entry {
            kind: doc(),
            title: format!("Called {name}"),
            slug: name,
            body: "",
            excerpt: "",
            status: Status::Draft,
            author_id: eve.id,
            parent_id: guides,
            published_at: moment(NOW),
            month: 0,
        })
        .await
        .map(|entry| entry.id)
    };
    for (name, made) in [("how/to", "howto"), ("..", "docs")] {
        let id = stored_as(name).await?;
        assert_eq!(
            at_docs.saves(id, name, Some(guides)).await?,
            json!({}),
            "a draft keeps {name}"
        );
        assert_eq!(named(id).await?, (name.to_owned(), None));
        // Stored as published by such a name, or by one of another place: it says so, and the next save mends it.
        for stored in [format!("{guides}/{name}"), "free".to_owned(), String::new()] {
            set(
                id,
                values! { status: "publish", slug: name, public_slug: stored.clone() },
            )
            .await?;
            let why = "it has no address until it is saved";
            let (date, found_at, previews) = at_docs.row(&format!("Called {name}")).await;
            assert!(
                date.ends_with(&format!(". Not on the site: {why}")),
                "{stored:?}: {date}"
            );
            assert_eq!((found_at, previews), (None, true), "{stored:?}");
            assert_eq!(at_docs.help(id, "status").await.1, format!("Not on the site: {why}."));
        }
        assert_eq!(at_docs.saves(id, name, Some(guides)).await?, json!({}), "{name}");
        assert_eq!(named(id).await?, at(made, &format!("guides/{made}")));
    }

    // One that is longer than the form takes stays where something else published it, and is refused in words where it has no
    // address yet: a person's own word is never cut.
    let long = "x".repeat(190);
    let id = stored_as(&long).await?;
    let publish = [
        ("title", "Something"),
        ("slug", &*long),
        ("parent", &*guides.to_string()),
        ("status", "publish"),
    ];
    let refused = save(&app, &eves, "docs", id, &publish).await;
    assert_eq!(
        errors(&app, &refused, &format!("/admin/docs/{id}/edit")).await,
        json!({ "slug": "A slug can be at most 180 characters. Type a shorter one." })
    );
    set(
        id,
        values! { status: "publish", public_slug: format!("{guides}/{long}") },
    )
    .await?;
    assert_eq!(at_docs.saves(id, &long, Some(guides)).await?, json!({}));
    assert_eq!(named(id).await?, at(&long, &format!("guides/{long}")));

    Ok(())
}

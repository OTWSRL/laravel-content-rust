//! Pages: a parent and an order, and nothing that makes a page its own ancestor.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use laravel::db::{self, values};
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE};
use serde_json::{Value, json};

fn options(props: &Value, key: &str) -> Vec<String> {
    props["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == key)
        .unwrap_or_else(|| panic!("no field named {key}"))["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option[1].as_str().unwrap().to_owned())
        .collect()
}

fn keys(props: &Value) -> Vec<String> {
    props["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["key"].as_str().unwrap().to_owned())
        .collect()
}

#[laravel::test(app = create)]
async fn a_page_has_a_parent_and_an_order(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let company = plant(Kind::Page, &eve, "Company", Status::Publish, at).await?;
    let team = plant(Kind::Page, &eve, "Team", Status::Draft, at).await?;
    let binned = plant(Kind::Page, &eve, "Binned", Status::Draft, at).await?;
    let post = plant(Kind::Post, &eve, "A post", Status::Publish, at).await?;
    bulk(&app, &eves, "pages", "trash", &[binned.id]).await;

    // A page's form has a parent and an order, and a post's has categories and tags.
    let new = page(&app, &eves, "/admin/pages/new").await;
    assert_eq!(
        keys(&new),
        [
            "title",
            "slug",
            "body",
            "excerpt",
            "status",
            "published_at",
            "parent",
            "menu_order",
            "author"
        ]
    );
    assert_eq!(
        keys(&page(&app, &eves, "/admin/posts/new").await),
        [
            "title",
            "slug",
            "body",
            "excerpt",
            "status",
            "published_at",
            "categories",
            "tags",
            "author"
        ]
    );
    // The parents offered are the pages there are, by title: none from the Trash, and no post.
    assert_eq!(options(&new, "parent"), ["Company", "Team"]);
    assert_eq!(new["values"]["author"], "Eve");

    add(
        &app,
        &eves,
        "pages",
        &[
            ("title", "History"),
            ("status", "publish"),
            ("parent", &company.id.to_string()),
            ("menu_order", "20"),
        ],
    )
    .await
    .assert_redirect_to("/admin/pages");
    let history = titled("History").await?;
    assert_eq!(
        (history.kind, history.parent_id, history.menu_order),
        (Kind::Page, Some(company.id), 20)
    );
    let edit = format!("/admin/pages/{}/edit", history.id);
    let form = page(&app, &eves, &edit).await;
    assert_eq!(form["values"]["parent"], company.id.to_string());
    assert_eq!(form["values"]["menu_order"], "20");
    assert_eq!(options(&form, "parent"), ["Company", "Team"]);

    // Moved under another page, given another place, and then to the top.
    let with = |parent: &str, order: &str| {
        vec![
            ("title", "History".to_owned()),
            ("status", "publish".to_owned()),
            ("parent", parent.to_owned()),
            ("menu_order", order.to_owned()),
        ]
    };
    let send = async |pairs: Vec<(&str, String)>| {
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(key, value)| (*key, value.as_str())).collect();
        save(&app, &eves, "pages", history.id, &pairs).await
    };
    send(with(&team.id.to_string(), "-3")).await.assert_redirect_to(&edit);
    let now = stored(history.id).await?.unwrap();
    assert_eq!((now.parent_id, now.menu_order), (Some(team.id), -3));
    send(with("", "")).await.assert_redirect_to(&edit);
    let now = stored(history.id).await?.unwrap();
    assert_eq!((now.parent_id, now.menu_order), (None, 0));

    // An order that is no whole number, and a parent that is no page a person could choose,
    // are refused by name, at the admin's door and at the resource's own.
    let refused = send(with("", "first")).await;
    refused.assert_redirect_to(&edit);
    assert_eq!(
        errors(&app, &refused, &edit).await,
        json!({ "menu_order": "Order is a whole number, such as 0 or 10." })
    );
    for parent in [
        history.id.to_string(),
        binned.id.to_string(),
        post.id.to_string(),
        "999999".to_owned(),
        "0".to_owned(),
        format!("{} or 1=1", company.id),
    ] {
        let refused = send(with(&parent, "0")).await;
        refused.assert_redirect_to(&edit);
        assert_eq!(
            errors(&app, &refused, &edit).await,
            json!({ "parent": "Choose one of the options for Parent." }),
            "{parent:?}"
        );
        let direct = app
            .put(format!("/admin/direct/pages/{}", history.id))
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", "History"),
                ("status", "publish"),
                ("parent", &parent),
            ]))
            .await;
        assert!(direct.text().starts_with("refused"), "{parent:?}: {}", direct.text());
        assert!(direct.text().contains("parent"), "{parent:?}: {}", direct.text());
        assert_eq!(stored(history.id).await?.unwrap().parent_id, None, "{parent:?}");
    }
    // A new page under a post, or under a page in the Trash, is refused the same way.
    for parent in [post.id, binned.id] {
        let direct = app
            .post("/admin/direct/pages")
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", "Stray"),
                ("status", "draft"),
                ("parent", &parent.to_string()),
            ]))
            .await;
        assert!(direct.text().starts_with("refused"), "{}", direct.text());
    }
    assert_eq!(Entry::query().filter(Entry::title.eq("Stray")).count().await?, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_page_is_never_put_under_itself_or_under_what_is_under_it(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let mut made = Vec::new();
    for title in ["Top", "Middle", "Bottom", "Beside"] {
        made.push(plant(Kind::Page, &eve, title, Status::Publish, at).await?);
    }
    let (top, middle, bottom, beside) = (&made[0], &made[1], &made[2], &made[3]);
    let put_under = async |page: &Entry, parent: Option<&Entry>| {
        let parent = parent.map(|parent| parent.id.to_string()).unwrap_or_default();
        app.put(format!("/admin/direct/pages/{}", page.id))
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", page.title.as_str()),
                ("status", "publish"),
                ("parent", &parent),
            ]))
            .await
            .text()
    };
    assert_eq!(put_under(middle, Some(top)).await, "saved");
    assert_eq!(put_under(bottom, Some(middle)).await, "saved");

    // Top can't go under Middle or Bottom, nor Middle under Bottom, nor anything under itself.
    for (page, parent) in [
        (top, middle),
        (top, bottom),
        (middle, bottom),
        (top, top),
        (bottom, bottom),
    ] {
        let answer = put_under(page, Some(parent)).await;
        assert!(
            answer.starts_with("refused"),
            "{} under {}: {answer}",
            page.title,
            parent.title
        );
    }
    let parents = async || -> laravel::Result<Vec<Option<i64>>> {
        let mut parents = Vec::new();
        for page in &made {
            parents.push(stored(page.id).await?.unwrap().parent_id);
        }
        Ok(parents)
    };
    assert_eq!(parents().await?, [None, Some(top.id), Some(middle.id), None]);
    // The form offers every page but the page itself, the pages under it among them: leaving
    // those out would mean reading what is under the page for every form. The save is what
    // refuses them, as it did above. The parent the page has comes first.
    let form = page(&app, &eves, &format!("/admin/pages/{}/edit", top.id)).await;
    assert_eq!(options(&form, "parent"), ["Beside", "Bottom", "Middle"]);
    let form = page(&app, &eves, &format!("/admin/pages/{}/edit", middle.id)).await;
    assert_eq!(options(&form, "parent"), ["Top", "Beside", "Bottom"]);
    // What is allowed still goes through.
    assert_eq!(put_under(top, Some(beside)).await, "saved");
    assert_eq!(put_under(bottom, None).await, "saved");
    assert_eq!(put_under(top, Some(bottom)).await, "saved");
    assert_eq!(parents().await?, [Some(bottom.id), Some(top.id), None, None]);

    // Deleted for good, a page gives its children to its own parent, as in WordPress.
    bulk(&app, &eves, "pages", "trash", &[top.id]).await;
    assert_eq!(
        stored(middle.id).await?.unwrap().parent_id,
        Some(top.id),
        "the Trash changes nothing yet"
    );
    bulk(&app, &eves, "pages", "delete", &[top.id]).await;
    assert!(stored(top.id).await?.is_none());
    assert_eq!(stored(middle.id).await?.unwrap().parent_id, Some(bottom.id));

    Ok(())
}

async fn set_parent(page: i64, parent: Option<i64>) -> laravel::Result<()> {
    db::table(TABLE)
        .filter(db::col("id").eq(page))
        .update(values! { parent_id: parent })
        .await?;

    Ok(())
}

async fn parent_of(page: i64) -> laravel::Result<Option<i64>> {
    Ok(stored(page).await?.expect("the page is there").parent_id)
}

/// What the reviewer showed: someone who may delete their own pages deleted a draft of theirs
/// that stood above an editor's page, and the editor's page lost its place in the tree. The
/// children of a deleted page go to its own parent, and to the nearest page above that stays
/// when several levels are deleted together.
#[laravel::test(app = create)]
async fn a_deleted_pages_children_go_to_its_own_parent(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    role_with("page_keeper", &["access_admin", "edit_pages", "delete_pages"]).await?;
    let kit = account_as("Kit", "page_keeper").await?;
    let (eves, kits) = (enter(&app, "Eve").await, enter(&app, "Kit").await);
    let at = moment("2026-12-01T00:00:00Z");
    let mut ids = Vec::new();
    for (title, author, status) in [
        ("Company", &eve, Status::Publish),
        ("Kit's draft", &kit, Status::Draft),
        ("Team", &eve, Status::Publish),
        ("History", &eve, Status::Publish),
        ("Kit's other", &kit, Status::Draft),
        ("Deep", &eve, Status::Publish),
        ("A post", &eve, Status::Publish),
    ] {
        let kind = if title == "A post" { Kind::Post } else { Kind::Page };
        ids.push(plant(kind, author, title, status, at).await?.id);
    }
    let (company, kits_draft, team, history, kits_other, deep, post) =
        (ids[0], ids[1], ids[2], ids[3], ids[4], ids[5], ids[6]);
    // Company ─ Kit's draft ─ Team and History; Kit's other, on top, ─ Deep.
    set_parent(kits_draft, Some(company)).await?;
    set_parent(team, Some(kits_draft)).await?;
    set_parent(history, Some(kits_draft)).await?;
    set_parent(deep, Some(kits_other)).await?;
    // A post that says it is under the page, which only something else could have written,
    // is no page's child and is left as it is.
    set_parent(post, Some(kits_draft)).await?;

    // The editor's published pages are not Kit's to touch.
    bulk(&app, &kits, "pages", "trash", &[team]).await.assert_forbidden();
    // Kit's own drafts are, and deleting them leaves the editor's pages in the tree.
    bulk(&app, &kits, "pages", "trash", &[kits_draft, kits_other]).await;
    let answered = bulk(&app, &kits, "pages", "delete", &[kits_draft, kits_other]).await;
    assert_eq!(
        notice(&app, &answered, "/admin/pages").await["message"],
        "2 pages permanently deleted."
    );
    assert_eq!(parent_of(team).await?, Some(company));
    assert_eq!(parent_of(history).await?, Some(company));
    assert_eq!(parent_of(deep).await?, None, "its parent was a top page");
    assert_eq!(parent_of(post).await?, Some(kits_draft));

    // Several levels deleted together: Company and Team go, and what was under Team goes to
    // the top, where Company was.
    set_parent(deep, Some(team)).await?;
    bulk(&app, &eves, "pages", "trash", &[company, team]).await;
    bulk(&app, &eves, "pages", "delete", &[company, team]).await;
    assert_eq!(parent_of(deep).await?, None);
    assert_eq!(parent_of(history).await?, None);
    assert_eq!(Entry::query().filter(Entry::kind.eq(Kind::Page)).count().await?, 2);

    Ok(())
}

/// Pages go ten levels deep. A save or a move that would make an eleventh is refused with a
/// sentence that says so, at the admin's door and at the resource's own.
#[laravel::test(app = create)]
async fn pages_go_ten_levels_deep_and_no_deeper(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let too_deep = "Pages go 10 levels deep at most, and under that parent this page would go deeper. Choose a parent \
                    nearer the top.";
    // Ten pages, each added under the one before, through the admin.
    let mut line: Vec<i64> = Vec::new();
    for level in 1..=10 {
        let parent = line.last().map(i64::to_string).unwrap_or_default();
        add(
            &app,
            &eves,
            "pages",
            &[
                ("title", &format!("Level {level:02}")),
                ("status", "draft"),
                ("parent", &parent),
            ],
        )
        .await
        .assert_redirect_to("/admin/pages");
        line.push(titled(&format!("Level {level:02}")).await?.id);
    }
    assert_eq!(parent_of(line[9]).await?, Some(line[8]));

    // The tenth level is among the choices, as every page is: a form reads nothing of what is
    // above or under a page. An eleventh level is refused, by name, when it is sent.
    let new = page(&app, &eves, "/admin/pages/new").await;
    let offered = options(&new, "parent");
    assert_eq!(offered.len(), 10);
    let direct = app
        .post("/admin/direct/pages")
        .with_cookies_from(&eves)
        .form(common::form(&[
            ("title", "Level 11"),
            ("status", "draft"),
            ("parent", &line[9].to_string()),
        ]))
        .await;
    assert!(
        direct.text().starts_with("refused") && direct.text().contains(too_deep),
        "{}",
        direct.text()
    );
    assert_eq!(Entry::query().filter(Entry::title.eq("Level 11")).count().await?, 0);

    // A page with a page under it takes two levels: it fits under the eighth and not the ninth.
    let pair = plant(Kind::Page, &eve, "Pair", Status::Draft, moment("2026-12-01T00:00:00Z")).await?;
    let under = plant(
        Kind::Page,
        &eve,
        "Under pair",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    set_parent(under.id, Some(pair.id)).await?;
    let edit = format!("/admin/pages/{}/edit", pair.id);
    let form = page(&app, &eves, &edit).await;
    let offered = options(&form, "parent");
    // Both are among the choices; the save below takes the one and refuses the other.
    assert!(offered.contains(&"Level 08".to_owned()) && offered.contains(&"Level 09".to_owned()));
    let put_under = async |parent: i64| {
        app.put(format!("/admin/direct/pages/{}", pair.id))
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", "Pair"),
                ("status", "draft"),
                ("parent", &parent.to_string()),
            ]))
            .await
            .text()
    };
    let answer = put_under(line[8]).await;
    assert!(answer.starts_with("refused") && answer.contains(too_deep), "{answer}");
    assert_eq!(parent_of(pair.id).await?, None);
    assert_eq!(put_under(line[7]).await, "saved");
    assert_eq!(parent_of(pair.id).await?, Some(line[7]));
    // Through the admin's own form the sentence stands beside the field.
    let refused = save(
        &app,
        &eves,
        "pages",
        pair.id,
        &[("title", "Pair"), ("status", "draft"), ("parent", &line[8].to_string())],
    )
    .await;
    refused.assert_redirect_to(&edit);
    assert!(errors(&app, &refused, &edit).await["parent"].is_string());
    // A page whose own save changes nothing about its place is saved wherever it is.
    let last = format!("/admin/pages/{}/edit", line[9]);
    save(
        &app,
        &eves,
        "pages",
        line[9],
        &[
            ("title", "Level 10, renamed"),
            ("status", "draft"),
            ("parent", &line[8].to_string()),
        ],
    )
    .await
    .assert_redirect_to(&last);
    assert_eq!(stored(line[9]).await?.unwrap().title, "Level 10, renamed");

    Ok(())
}

/// Rows in a shape the admin never makes: a loop among the parents, a chain far deeper than
/// the limit with its keys running against the tree, a parent that isn't there and a parent
/// that is a post. Two moves at the same moment, or something else, can leave them. Every
/// screen still opens, and each such page can be moved again.
#[laravel::test(app = create)]
async fn a_tree_in_any_shape_opens_and_can_be_mended(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    let made = async |title: &str, kind: Kind| -> laravel::Result<i64> {
        Ok(plant(kind, &eve, title, Status::Draft, at).await?.id)
    };
    let (one, two, three) = (
        made("Loop one", Kind::Page).await?,
        made("Loop two", Kind::Page).await?,
        made("Loop three", Kind::Page).await?,
    );
    let (orphan, under_post, free) = (
        made("Orphan", Kind::Page).await?,
        made("Under a post", Kind::Page).await?,
        made("Free", Kind::Page).await?,
    );
    let post = made("A post", Kind::Post).await?;
    let mut chain = Vec::new();
    for number in 0..40 {
        chain.push(made(&format!("Chain {number:02}"), Kind::Page).await?);
    }
    set_parent(one, Some(two)).await?;
    set_parent(two, Some(three)).await?;
    set_parent(three, Some(one)).await?;
    set_parent(orphan, Some(999_999)).await?;
    set_parent(under_post, Some(post)).await?;
    // Each page of the chain under the page with the next key: the last one is on top.
    for pair in chain.windows(2) {
        set_parent(pair[0], Some(pair[1])).await?;
    }

    // Every screen opens.
    visit(&app, &eves, "/admin/pages").await.assert_ok();
    let new = page(&app, &eves, "/admin/pages/new").await;
    let offered = options(&new, "parent");
    for title in ["Loop one", "Loop two", "Loop three", "Orphan", "Under a post", "Free"] {
        assert!(
            offered.contains(&title.to_owned()),
            "{title} is offered as any top page is"
        );
    }
    // Every page of the chain is among the choices: which of them has room under it is asked
    // when one is chosen.
    assert_eq!(offered.iter().filter(|title| title.starts_with("Chain")).count(), 40);
    for id in [one, two, three, orphan, under_post, chain[0], chain[39], chain[20]] {
        let form = page(&app, &eves, &format!("/admin/pages/{id}/edit")).await;
        assert!(form["values"]["title"].is_string());
    }
    // A parent that isn't there, or isn't a page, reads as no parent.
    for id in [orphan, under_post] {
        let form = page(&app, &eves, &format!("/admin/pages/{id}/edit")).await;
        assert_eq!(form["values"]["parent"], "");
    }
    // Saved from its form as the form shows it, such a page is a top page in the table too.
    let edit = format!("/admin/pages/{orphan}/edit");
    let seen = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    let mut sent = common::form(&[
        ("title", "Orphan"),
        ("slug", "orphan"),
        ("status", "draft"),
        ("parent", ""),
    ]);
    sent.push(("seen".to_owned(), seen));
    app.put(&edit)
        .with_cookies_from(&eves)
        .form(sent)
        .await
        .assert_redirect_to(&edit);
    assert_eq!(parent_of(orphan).await?, None);
    // Pages go under it, and under the one whose parent is a post.
    let put_under = async |page: i64, title: &str, parent: Option<i64>| {
        let parent = parent.map(|parent| parent.to_string()).unwrap_or_default();
        app.put(format!("/admin/direct/pages/{page}"))
            .with_cookies_from(&eves)
            .form(common::form(&[
                ("title", title),
                ("status", "draft"),
                ("parent", &parent),
            ]))
            .await
            .text()
    };
    assert_eq!(put_under(free, "Free", Some(under_post)).await, "saved");

    // A page of the loop takes a page under it, can't go under what is under it, and is moved
    // out of the loop like any other page.
    assert_eq!(put_under(free, "Free", Some(two)).await, "saved");
    assert!(put_under(two, "Loop two", Some(free)).await.starts_with("refused"));
    assert!(put_under(one, "Loop one", Some(three)).await.starts_with("refused"));
    // Under a page outside the loop it goes, with what is under it: the count of the levels
    // under a page leaves the page itself out, so round a loop it ends where it comes back to
    // the page, and the move takes the page out of the loop. The others follow it: the loop is
    // gone.
    assert_eq!(put_under(one, "Loop one", Some(orphan)).await, "saved");
    assert_eq!(parent_of(one).await?, Some(orphan));
    assert_eq!(parent_of(three).await?, Some(one));
    assert_eq!(put_under(three, "Loop three", None).await, "saved");
    assert_eq!(parent_of(three).await?, None);
    assert_eq!(put_under(one, "Loop one", Some(free)).await, "saved");

    // The chain is far deeper than the limit. Nothing goes under its deep pages, the top of
    // it can't go anywhere, and its pages can be moved up from the bottom.
    assert!(put_under(free, "Free", Some(chain[0])).await.contains("levels deep"));
    assert!(
        put_under(chain[39], "Chain 39", Some(orphan))
            .await
            .contains("levels deep")
    );
    assert_eq!(put_under(chain[0], "Chain 00", Some(orphan)).await, "saved");
    assert_eq!(put_under(chain[5], "Chain 05", None).await, "saved");
    assert_eq!(parent_of(chain[5]).await?, None);
    // Deleting pages from the middle of it hands their children up, loop or no loop.
    bulk(&app, &eves, "pages", "trash", &[chain[20], chain[21], one, two]).await;
    bulk(&app, &eves, "pages", "delete", &[chain[20], chain[21], one, two])
        .await
        .assert_redirect_to("/admin/pages");
    assert_eq!(parent_of(chain[19]).await?, Some(chain[22]));
    // Two pages that are each under the other, deleted together with a page under one of them
    // left behind: the walk for the page that takes it ends, at no page.
    let (left, right, under) = (
        made("Loop left", Kind::Page).await?,
        made("Loop right", Kind::Page).await?,
        made("Under the loop", Kind::Page).await?,
    );
    set_parent(left, Some(right)).await?;
    set_parent(right, Some(left)).await?;
    set_parent(under, Some(left)).await?;
    bulk(&app, &eves, "pages", "trash", &[left, right]).await;
    bulk(&app, &eves, "pages", "delete", &[left, right])
        .await
        .assert_redirect_to("/admin/pages");
    assert_eq!(parent_of(under).await?, None);

    Ok(())
}

/// The parent picker is a read of the pages. It offers someone who may not edit other
/// people's pages their own and the public ones, and takes no other from them.
#[laravel::test(app = create)]
async fn the_parents_offered_are_pages_the_person_is_shown(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    role_with("page_writer", &["access_admin", "edit_pages", "publish_pages"]).await?;
    let pat = account_as("Pat", "page_writer").await?;
    let pats = enter(&app, "Pat").await;
    let at = moment("2026-12-01T00:00:00Z");
    plant(Kind::Page, &eve, "Eve's public", Status::Publish, at).await?;
    let secret = plant(Kind::Page, &eve, "Eve's secret plan", Status::Draft, at).await?;
    let later = plant(
        Kind::Page,
        &eve,
        "Eve's launch",
        Status::Publish,
        moment("2027-03-01T00:00:00Z"),
    )
    .await?;
    plant(Kind::Page, &pat, "Pat's own", Status::Draft, at).await?;

    let new = page(&app, &pats, "/admin/pages/new").await;
    assert_eq!(options(&new, "parent"), ["Eve's public", "Pat's own"]);
    for hidden in [&secret, &later] {
        let refused = add(
            &app,
            &pats,
            "pages",
            &[
                ("title", "Under it"),
                ("status", "draft"),
                ("parent", &hidden.id.to_string()),
            ],
        )
        .await;
        refused.assert_redirect_to("/admin/pages/new");
        let direct = app
            .post("/admin/direct/pages")
            .with_cookies_from(&pats)
            .form(common::form(&[
                ("title", "Under it"),
                ("status", "draft"),
                ("parent", &hidden.id.to_string()),
            ]))
            .await;
        assert!(direct.text().starts_with("refused"), "{}", direct.text());
    }
    assert_eq!(Entry::query().filter(Entry::title.eq("Under it")).count().await?, 0);

    Ok(())
}

/// What the second review showed: a deleted page's children go to its parent, whoever they
/// belong to, so a page can come to stand under a page its author isn't shown; its form then
/// showed a parent that was none of its choices, and saved as shown it was refused.
///
/// A page keeps the parent it has among its choices. One its author isn't shown is offered to
/// that page alone, without its title, and the form saves as it is shown.
#[laravel::test(app = create)]
async fn a_page_left_under_a_parent_its_author_is_not_shown_saves_as_shown(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    role_with(
        "page_writer",
        &["access_admin", "edit_pages", "publish_pages", "delete_pages"],
    )
    .await?;
    let pat = account_as("Pat", "page_writer").await?;
    let (eves, pats) = (enter(&app, "Eve").await, enter(&app, "Pat").await);
    let at = moment("2026-12-01T00:00:00Z");
    // Eve's secret ─ Pat's middle ─ Pat's own. Pat was shown the middle page, their own.
    let secret = plant(Kind::Page, &eve, "Eve's secret plan", Status::Draft, at).await?;
    let middle = plant(Kind::Page, &pat, "Pat's middle", Status::Draft, at).await?;
    let own = plant(Kind::Page, &pat, "Pat's own", Status::Draft, at).await?;
    let other = plant(Kind::Page, &pat, "Pat's other", Status::Draft, at).await?;
    set_parent(middle.id, Some(secret.id)).await?;
    set_parent(own.id, Some(middle.id)).await?;
    // Pat deletes the middle page: its child goes to its parent, which is Eve's.
    bulk(&app, &pats, "pages", "trash", &[middle.id])
        .await
        .assert_redirect();
    bulk(&app, &pats, "pages", "delete", &[middle.id])
        .await
        .assert_redirect();
    assert_eq!(parent_of(own.id).await?, Some(secret.id));

    let edit = format!("/admin/pages/{}/edit", own.id);
    let form = page(&app, &pats, &edit).await;
    assert_eq!(form["values"]["parent"], secret.id.to_string());
    // The parent is among the choices, and its title is not: Pat is not shown that page.
    assert_eq!(options(&form, "parent"), ["(a page you are not shown)", "Pat's other"]);
    assert!(
        !form.to_string().contains("secret plan"),
        "nothing of the hidden page's title"
    );
    // Nobody else's page is offered it, and it isn't offered to a new page.
    assert_eq!(
        options(
            &page(&app, &pats, &format!("/admin/pages/{}/edit", other.id)).await,
            "parent"
        ),
        ["Pat's own"]
    );
    assert_eq!(
        options(&page(&app, &pats, "/admin/pages/new").await, "parent"),
        ["Pat's other", "Pat's own"]
    );
    // Saved as shown, through the admin's own look at the form, it is saved and stays where it is.
    let mut sent = common::form(&[
        ("title", "Pat's own, saved"),
        ("status", "draft"),
        ("parent", &secret.id.to_string()),
        ("menu_order", "0"),
    ]);
    sent.push(("seen".to_owned(), form["seen"].as_str().unwrap().to_owned()));
    let saved = app.put(&edit).with_cookies_from(&pats).form(sent).await;
    saved.assert_redirect_to(&edit);
    assert_eq!(notice(&app, &saved, &edit).await["kind"], "success");
    let now = stored(own.id).await?.unwrap();
    assert_eq!(
        (now.title.as_str(), now.parent_id),
        ("Pat's own, saved", Some(secret.id))
    );
    // The hidden page is still nobody's to choose: another page of Pat's is refused under it,
    // and Pat's page, once moved away, is not let back.
    let refused = save(
        &app,
        &pats,
        "pages",
        other.id,
        &[
            ("title", "Pat's other"),
            ("status", "draft"),
            ("parent", &secret.id.to_string()),
        ],
    )
    .await;
    assert_eq!(
        errors(&app, &refused, &format!("/admin/pages/{}/edit", other.id)).await["parent"],
        "Choose one of the options for Parent."
    );
    save(
        &app,
        &pats,
        "pages",
        own.id,
        &[("title", "Pat's own"), ("status", "draft"), ("parent", "")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(parent_of(own.id).await?, None);
    let back = save(
        &app,
        &pats,
        "pages",
        own.id,
        &[
            ("title", "Pat's own"),
            ("status", "draft"),
            ("parent", &secret.id.to_string()),
        ],
    )
    .await;
    assert!(errors(&app, &back, &edit).await["parent"].is_string());
    assert_eq!(parent_of(own.id).await?, None);
    // The editor, who is shown the page, reads its title among the choices as ever.
    set_parent(own.id, Some(secret.id)).await?;
    assert!(options(&page(&app, &eves, &edit).await, "parent").contains(&"Eve's secret plan".to_owned()));

    Ok(())
}

/// Plants `count` draft pages of `author` under `parent`, a few hundred rows to a statement.
async fn children_under(parent: i64, author: &Account, title: &str, count: usize) -> laravel::Result<()> {
    let at = moment("2026-12-01T00:00:00Z");
    let numbers: Vec<usize> = (0..count).collect();
    for some in numbers.chunks(500) {
        let rows: Vec<_> = some
            .iter()
            .map(|number| {
                values! {
                    "type": "page",
                    title: format!("{title} {number}"),
                    slug: format!("child-{number}"),
                    body: "",
                    excerpt: "",
                    status: "draft",
                    author_id: author.id,
                    parent_id: parent,
                    menu_order: 0,
                    published_at: at,
                    month: 202_612,
                    created_at: at,
                    updated_at: at,
                }
            })
            .collect();
        db::table(TABLE).insert(rows).await?;
    }

    Ok(())
}

/// What a review showed: a page with more child pages than the database takes values in one
/// statement could never be deleted, because the deletion named every child by its key, and
/// anyone who may add pages could put that many under a page of someone else's. The children
/// are named by what they are, the pages under the deleted one: no statement of a deletion
/// grows with their number.
#[laravel::test(app = create)]
async fn a_page_is_deleted_however_many_child_pages_it_has(app: Application) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    role_with("page_writer", &["access_admin", "edit_pages"]).await?;
    let kit = account_as("Kit", "page_writer").await?;
    let eves = enter(&app, "Eve").await;
    let at = moment("2026-12-01T00:00:00Z");
    // SQLite takes 32,766 values in a statement, and the three servers 65,535.
    let many = if driver() == "sqlite" { 33_000 } else { 70_000 };
    // Each statement as it was sent, and how many values were sent with it.
    let statements = Arc::new(Mutex::new(Vec::<(String, usize)>::new()));
    let seen = Arc::clone(&statements);
    db::listen(move |query| {
        seen.lock()
            .unwrap()
            .push((query.sql.to_lowercase(), query.bindings.len()));
    });
    let sent = || std::mem::take(&mut *statements.lock().unwrap());

    let mut asked = Vec::new();
    for children in [2, many] {
        let top = plant(Kind::Page, &eve, &format!("Top {children}"), Status::Publish, at).await?;
        let middle = plant(Kind::Page, &eve, &format!("Middle {children}"), Status::Publish, at).await?;
        set_parent(middle.id, Some(top.id)).await?;
        // Someone who may only add pages puts theirs under the editor's.
        children_under(middle.id, &kit, &format!("Under {children}"), children).await?;
        let under = async |parent: i64| {
            Entry::query()
                .filter(Entry::parent_id.eq(parent) & Entry::title.starts_with(format!("Under {children} ")))
                .count()
                .await
        };
        assert_eq!(under(middle.id).await?, u64::try_from(children).unwrap());

        bulk(&app, &eves, "pages", "trash", &[middle.id])
            .await
            .assert_redirect();
        sent();
        let answered = bulk(&app, &eves, "pages", "delete", &[middle.id]).await;
        answered.assert_redirect();
        asked.push(sent());
        assert_eq!(
            notice(&app, &answered, "/admin/pages").await["message"],
            "1 page permanently deleted.",
            "{children} children"
        );
        assert!(stored(middle.id).await?.is_none(), "{children} children");
        // Every child went to the deleted page's own parent, and none is left behind.
        assert_eq!(under(top.id).await?, u64::try_from(children).unwrap());
        assert_eq!(under(middle.id).await?, 0);
    }
    // The deletion of the page with two children and of the page with tens of thousands sent the
    // same statements, to the letter: nothing in them is written once for each child.
    assert_eq!(asked[0], asked[1]);
    let most = asked[1].iter().map(|(_, values)| *values).max().unwrap_or_default();
    assert!(most < 100, "one statement was sent {most} values");

    Ok(())
}

/// The admin holds a lookup's value to a line of text and then asks the resource whether it is
/// a choice to take on. This package answers yes for one key of one screen, a page's parent,
/// whose value its own look judges before anything is written; for every other key, and for
/// that key at a post, it answers no, so a lookup added to a screen later stores nothing until
/// it is given a rule of its own. (A review made the answer yes for every key, and no test saw
/// it.)
#[laravel::test(app = create)]
async fn only_a_pages_parent_is_a_choice_the_screens_take_on(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for (screen, key, answer) in [
        ("pages", "parent", "yes"),
        ("posts", "parent", "no"),
        ("pages", "author", "no"),
        ("pages", "status", "no"),
        ("pages", "Parent", "no"),
        ("pages", "parent_id", "no"),
        ("posts", "author", "no"),
    ] {
        let answered = app
            .get(format!("/admin/direct/{screen}/choice/{key}"))
            .with_cookies_from(&eves)
            .await;
        answered.assert_ok();
        assert_eq!(answered.text(), answer, "{screen} {key}");
    }

    Ok(())
}

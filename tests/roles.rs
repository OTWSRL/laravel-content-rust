//! Every role against every action: what `admin:install` gives each of WordPress's five roles,
//! and what each may then do to which entry, at the list, the form, the save and the bulk
//! actions alike.

mod common;

use std::collections::BTreeSet;

use common::*;
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};

/// What a door answers for one person and one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// It opens, or does what was asked.
    Does,
    /// It refuses, and nothing is changed.
    Refuses,
    /// It answers as if the entry weren't there.
    NotThere,
}

use Answer::{Does, NotThere, Refuses};

const ROLES: [&str; 4] = ["administrator", "editor", "author", "contributor"];

/// Whose entry, and in which status.
const ENTRIES: [(&str, Status); 8] = [
    ("author", Status::Draft),
    ("author", Status::Pending),
    ("author", Status::Publish),
    ("contributor", Status::Draft),
    ("contributor", Status::Pending),
    ("contributor", Status::Publish),
    ("editor", Status::Draft),
    ("editor", Status::Publish),
];

/// What the edit screen, the save and "Move to Trash" answer, in WordPress's words: an
/// administrator and an editor may touch every post; an author their own; a contributor their
/// own until it is published. Someone else's unpublished post isn't theirs even to see.
fn expected(role: &str, owner: &str, status: Status) -> Answer {
    let own = role == owner;
    match (role, own, status) {
        ("administrator" | "editor", _, _) | ("author", true, _) => Does,
        ("contributor", true, Status::Publish) => Refuses,
        ("contributor", true, _) => Does,
        (_, false, Status::Publish) => Refuses,
        _ => NotThere,
    }
}

/// The same for an entry that is in the Trash and was `status` before. Nobody is shown someone
/// else's entry there unless they may edit it, whatever it was.
fn expected_in_trash(role: &str, owner: &str, status: Status) -> Answer {
    match (expected(role, owner, status), role == owner) {
        (Refuses, false) => NotThere,
        (answer, _) => answer,
    }
}

fn account_of<'a>(people: &'a People, role: &str) -> &'a Account {
    match role {
        "administrator" => &people.administrator,
        "editor" => &people.editor,
        "author" => &people.author,
        "contributor" => &people.contributor,
        _ => &people.subscriber,
    }
}

async fn sessions(app: &Application, people: &People) -> Vec<(&'static str, TestResponse)> {
    let mut sessions = Vec::new();
    for role in ROLES {
        sessions.push((role, enter(app, &account_of(people, role).name).await));
    }

    sessions
}

/// An entry of `owner`'s in `status`, an hour old.
async fn entry_of(people: &People, owner: &str, status: Status, title: &str) -> laravel::Result<Entry> {
    let at = laravel::now().timestamp() - laravel::time::SignedDuration::from_hours(1);

    plant(Kind::Post, account_of(people, owner), title, status, at).await
}

async fn into_trash(mut entry: Entry) -> laravel::Result<Entry> {
    let was = entry.status;
    update!(entry {
        status: Status::Trash,
        trashed_status: was
    })
    .await?;

    Ok(entry)
}

#[laravel::test(app = create)]
async fn install_gives_each_role_what_wordpress_gives_it(_app: Application) -> laravel::Result<()> {
    people().await?;
    let content = |held: Vec<String>| -> Vec<String> {
        let mut held: Vec<String> = held
            .into_iter()
            .filter(|name| name.ends_with("_posts") || name.ends_with("_pages"))
            .collect();
        held.sort();
        held
    };
    let all_of = |what: &str| -> Vec<String> {
        let mut names: Vec<String> = [
            "edit",
            "edit_others",
            "publish",
            "edit_published",
            "delete",
            "delete_others",
            "delete_published",
        ]
        .iter()
        .map(|name| format!("{name}_{what}"))
        .collect();
        names.sort();
        names
    };
    let everything: Vec<String> = {
        let mut names = [all_of("posts"), all_of("pages")].concat();
        names.sort();
        names
    };

    assert_eq!(content(held_by_role("administrator").await?), everything);
    assert_eq!(content(held_by_role("editor").await?), everything);
    assert_eq!(
        content(held_by_role("author").await?),
        [
            "delete_posts",
            "delete_published_posts",
            "edit_posts",
            "edit_published_posts",
            "publish_posts"
        ]
    );
    assert_eq!(
        content(held_by_role("contributor").await?),
        ["delete_posts", "edit_posts"]
    );
    assert_eq!(content(held_by_role("subscriber").await?), Vec::<String>::new());
    // The names are the ones the package says it registers.
    assert_eq!(otwdesign_content::capability::POSTS.publish, "publish_posts");
    assert_eq!(
        otwdesign_content::capability::PAGES.delete_others,
        "delete_others_pages"
    );
    assert_eq!(Kind::Page.capabilities().edit, "edit_pages");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_menu_and_the_screens_are_for_those_who_hold_the_capability(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let page_of_eves = plant(
        Kind::Page,
        &people.editor,
        "About",
        Status::Publish,
        moment("2026-01-01T00:00:00Z"),
    )
    .await?;
    let post_of_eves = plant(
        Kind::Post,
        &people.editor,
        "News",
        Status::Publish,
        moment("2026-01-01T00:00:00Z"),
    )
    .await?;
    for (role, posts, pages) in [
        ("administrator", true, true),
        ("editor", true, true),
        ("author", true, false),
        ("contributor", true, false),
        ("subscriber", false, false),
    ] {
        let session = enter(&app, &account_of(&people, role).name).await;
        let menu: Vec<String> = page(&app, &session, "/admin").await["admin"]["menu"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(menu.contains(&"Posts".to_owned()), posts, "{role}: {menu:?}");
        assert_eq!(menu.contains(&"Pages".to_owned()), pages, "{role}: {menu:?}");

        for (screen, allowed, id) in [("posts", posts, post_of_eves.id), ("pages", pages, page_of_eves.id)] {
            let list = visit(&app, &session, &format!("/admin/{screen}")).await;
            let new = visit(&app, &session, &format!("/admin/{screen}/new")).await;
            if allowed {
                list.assert_ok();
                new.assert_ok();
                continue;
            }
            // Without the capability every door of the screen is shut, and nothing is written.
            list.assert_forbidden();
            new.assert_forbidden();
            visit(&app, &session, &format!("/admin/{screen}/{id}/edit"))
                .await
                .assert_forbidden();
            add(&app, &session, screen, &[("title", "Mine now"), ("status", "draft")])
                .await
                .assert_forbidden();
            save(
                &app,
                &session,
                screen,
                id,
                &[("title", "Mine now"), ("status", "publish")],
            )
            .await
            .assert_forbidden();
            for action in ["trash", "restore", "delete"] {
                bulk(&app, &session, screen, action, &[id]).await.assert_forbidden();
            }
            app.post(format!("/admin/direct/{screen}"))
                .with_cookies_from(&session)
                .form(form(&[("title", "Mine now"), ("status", "draft")]))
                .await
                .assert_forbidden();
            app.put(format!("/admin/direct/{screen}/{id}"))
                .with_cookies_from(&session)
                .form(form(&[("title", "Mine now"), ("status", "publish")]))
                .await
                .assert_forbidden();
        }
    }
    assert_eq!(titled("About").await?.id, page_of_eves.id);
    assert_eq!(titled("News").await?.id, post_of_eves.id);
    assert_eq!(Entry::query().count().await?, 2, "nothing was added");

    Ok(())
}

/// The edit screen and the save, for each role and each entry. The save is asked twice: through
/// the admin, which asks `find` first, and straight at the resource's `update`, which has to
/// refuse by itself.
#[laravel::test(app = create)]
async fn each_role_opens_and_saves_what_wordpress_lets_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let sessions = sessions(&app, &people).await;
    for (owner, status) in ENTRIES {
        let title = format!("{owner} {}", status.name());
        let entry = entry_of(&people, owner, status, &title).await?;
        let edit = format!("/admin/posts/{}/edit", entry.id);
        let sent = [("title", "Changed"), ("status", status.name())];
        for (role, session) in &sessions {
            let answer = expected(role, owner, status);
            let case = format!("{role} and {owner}'s {} post", status.name());

            let form_page = visit(&app, session, &edit).await;
            let through_admin = save(&app, session, "posts", entry.id, &sent).await;
            let after_admin = stored(entry.id).await?.unwrap().title;
            let mut back = stored(entry.id).await?.unwrap();
            update!(back { title: title.as_str() }).await?;
            let direct = app
                .put(format!("/admin/direct/posts/{}", entry.id))
                .with_cookies_from(session)
                .form(form(&sent))
                .await;
            let after_direct = stored(entry.id).await?.unwrap().title;
            let mut back = stored(entry.id).await?.unwrap();
            update!(back { title: title.as_str() }).await?;

            match answer {
                Does => {
                    form_page.assert_ok();
                    through_admin.assert_redirect_to(&edit);
                    direct.assert_ok();
                    assert_eq!(direct.text(), "saved", "{case}");
                    assert_eq!(
                        (after_admin.as_str(), after_direct.as_str()),
                        ("Changed", "Changed"),
                        "{case}"
                    );
                }
                Refuses => {
                    form_page.assert_forbidden();
                    through_admin.assert_forbidden();
                    direct.assert_forbidden();
                    assert_eq!(
                        (after_admin.as_str(), after_direct.as_str()),
                        (title.as_str(), title.as_str()),
                        "{case}"
                    );
                }
                NotThere => {
                    form_page.assert_not_found();
                    through_admin.assert_not_found();
                    direct.assert_ok();
                    assert_eq!(direct.text(), "gone", "{case}");
                    assert_eq!(
                        (after_admin.as_str(), after_direct.as_str()),
                        (title.as_str(), title.as_str()),
                        "{case}"
                    );
                }
            }
        }
    }

    Ok(())
}

/// The three bulk actions, for each role and each entry: the same rule as the edit screen,
/// asked of each ticked entry.
#[laravel::test(app = create)]
async fn each_role_trashes_restores_and_deletes_what_wordpress_lets_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let sessions = sessions(&app, &people).await;
    let mut case_number = 0;
    for (owner, status) in ENTRIES {
        for (role, session) in &sessions {
            for action in ["trash", "restore", "delete"] {
                case_number += 1;
                let case = format!("{role}, {action}, {owner}'s {} post", status.name());
                let entry = entry_of(&people, owner, status, &format!("Case {case_number}")).await?;
                let (entry, answer) = if action == "trash" {
                    (entry, expected(role, owner, status))
                } else {
                    (into_trash(entry).await?, expected_in_trash(role, owner, status))
                };
                let before = (entry.status, entry.trashed_status);

                let answered = bulk(&app, session, "posts", action, &[entry.id]).await;
                let after = stored(entry.id)
                    .await?
                    .map(|entry| (entry.status, entry.trashed_status));

                match (answer, action) {
                    (Does, "trash") => assert_eq!(after, Some((Status::Trash, Some(status))), "{case}"),
                    // Restored, an entry is a draft, whatever it was.
                    (Does, "restore") => assert_eq!(after, Some((Status::Draft, None)), "{case}"),
                    (Does, _) => assert_eq!(after, None, "{case}"),
                    (Refuses, _) => {
                        answered.assert_forbidden();
                        assert_eq!(after, Some(before), "{case}");
                    }
                    (NotThere, _) => {
                        answered.assert_redirect_to("/admin/posts");
                        assert_eq!(after, Some(before), "{case}");
                        let said = notice(&app, &answered, "/admin/posts").await;
                        assert_eq!(said["kind"], "error", "{case}: {said}");
                    }
                }
                if answer == Does {
                    answered.assert_redirect_to("/admin/posts");
                    let said = notice(&app, &answered, "/admin/posts").await;
                    assert_eq!(said["kind"], "success", "{case}: {said}");
                }
            }
        }
    }

    Ok(())
}

/// What a role is refused has no box in its list, and what it may do has one: in the Trash and outside it.
#[laravel::test(app = create)]
async fn a_list_has_a_box_beside_what_the_role_may_delete_and_no_other(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let titled = |owner: &str, status: Status| format!("{owner}'s {}", status.name());
    let mut planted = Vec::new();
    for (owner, status) in ENTRIES {
        planted.push(entry_of(&people, owner, status, &titled(owner, status)).await?);
    }

    for (view, asked) in [
        ("", expected as fn(&str, &str, Status) -> Answer),
        ("?view=trash", expected_in_trash),
    ] {
        for (role, session) in &sessions(&app, &people).await {
            let list = page(&app, session, &format!("/admin/posts{view}")).await;
            let those = |answer: Answer| -> BTreeSet<String> {
                ENTRIES
                    .into_iter()
                    .filter(|(owner, status)| asked(role, owner, *status) == answer)
                    .map(|(owner, status)| titled(owner, status))
                    .collect()
            };
            let without = BTreeSet::from_iter(unticked(&list));
            let with: BTreeSet<String> = titles(&list).into_iter().filter(|one| !without.contains(one)).collect();

            assert_eq!(without, those(Refuses), "{role}, {view}: without a box");
            assert_eq!(with, those(Does), "{role}, {view}: with a box");
        }
        for entry in planted.drain(..) {
            into_trash(entry).await?;
        }
    }

    // Whoever writes in other people's and deletes their own alone opens those and doesn't tick them.
    let capabilities = [
        "edit_posts",
        "edit_others_posts",
        "edit_published_posts",
        "delete_posts",
    ];
    role_with("corrector", &[&["access_admin"], &capabilities[..]].concat()).await?;
    let cor = account_as("Cor", "corrector").await?;
    let at = laravel::now().timestamp() - laravel::time::SignedDuration::from_hours(1);
    plant(Kind::Post, &cor, "Their own", Status::Draft, at).await?;
    plant(Kind::Post, &people.editor, "The editor's", Status::Publish, at).await?;
    let list = page(&app, &enter(&app, "Cor").await, "/admin/posts").await;
    assert_eq!(
        BTreeSet::from_iter(titles(&list)),
        BTreeSet::from(["Their own".to_owned(), "The editor's".to_owned()])
    );
    assert_eq!(
        (locked(&list), unticked(&list)),
        (vec![], vec!["The editor's".to_owned()])
    );

    Ok(())
}

/// "Move to Trash" stands on an entry's form and under its row for whoever may move it, and for nobody else.
#[laravel::test(app = create)]
async fn the_trash_is_offered_for_one_entry_to_whoever_may_move_it_there(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    // Somebody who writes in everything and deletes their own alone.
    let writes = ["edit_others_posts", "edit_published_posts"];
    let deletes = ["delete_posts", "delete_published_posts"];
    role_with(
        "corrector",
        &[&["access_admin", "edit_posts"], &writes[..], &deletes[..]].concat(),
    )
    .await?;
    let cor = account_as("Cor", "corrector").await?;
    let at = laravel::now().timestamp() - laravel::time::SignedDuration::from_hours(1);
    let cors = plant(Kind::Post, &cor, "corrector's publish", Status::Publish, at).await?;
    let mut planted = vec![("corrector", Status::Publish, cors)];
    for (owner, status) in ENTRIES {
        let title = format!("{owner}'s {}", status.name());
        planted.push((owner, status, entry_of(&people, owner, status, &title).await?));
    }
    let mut sessions = sessions(&app, &people).await;
    sessions.push(("corrector", enter(&app, "Cor").await));

    let trash = serde_json::json!("trash");
    let on_rows = |action: &&serde_json::Value| action["row"] == true;
    for (role, session) in &sessions {
        let list = page(&app, session, "/admin/posts").await;
        let offered = list["resource"]["bulk_actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(on_rows);
        assert_eq!(offered.map(|action| &action["key"]), Some(&trash), "{role}");
        for (owner, status, entry) in &planted {
            let case = format!("{role}, {owner}'s {}", status.name());
            let moves = if *role == "corrector" {
                owner == role
            } else {
                expected(role, owner, *status) == Does
            };

            let row = list["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"].as_str() == Some(&entry.id.to_string()));
            let under = row.is_some_and(|row| {
                let without = row["without"].as_array().is_some_and(|keys| keys.contains(&trash));
                row["locked"] != true && !without
            });
            assert_eq!(under, moves, "{case}: under its row");

            let form = visit(&app, session, &format!("/admin/posts/{}/edit", entry.id)).await;
            if form.status().as_u16() != 200 {
                assert!(!moves, "{case}: its form is shut");
                continue;
            }
            let form = page(&app, session, &format!("/admin/posts/{}/edit", entry.id)).await;
            let on_it: Vec<&serde_json::Value> = form["actions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|action| &action["key"])
                .collect();
            assert_eq!(on_it, if moves { vec![&trash] } else { vec![] }, "{case}: on its form");
        }
    }

    // In the Trash there is nothing left to move.
    into_trash(entry_of(&people, "editor", Status::Draft, "In the Trash").await?).await?;
    let binned = page(&app, &sessions[0].1, "/admin/posts?view=trash").await;
    assert_eq!(binned["rows"][0]["without"], serde_json::json!(["trash"]));
    assert!(unticked(&binned).is_empty());

    Ok(())
}

/// One ticked entry that isn't the person's to delete refuses the whole request: their own
/// entries beside it are left as they are. And an entry they aren't shown is passed over, while
/// their own beside it are acted on.
#[laravel::test(app = create)]
async fn a_bulk_action_is_refused_whole_by_one_entry_that_is_not_theirs(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let arts = enter(&app, "Art").await;
    let own = entry_of(&people, "author", Status::Draft, "Own draft").await?;
    let also_own = entry_of(&people, "author", Status::Publish, "Own published").await?;
    let published = entry_of(&people, "editor", Status::Publish, "Eve's published").await?;
    let hidden = entry_of(&people, "editor", Status::Draft, "Eve's draft").await?;
    let status = async |id: i64| -> laravel::Result<Status> { Ok(stored(id).await?.unwrap().status) };

    for action in ["trash", "delete", "restore"] {
        bulk(&app, &arts, "posts", action, &[own.id, published.id, also_own.id])
            .await
            .assert_forbidden();
        assert_eq!(status(own.id).await?, Status::Draft, "{action}");
        assert_eq!(status(also_own.id).await?, Status::Publish, "{action}");
        assert_eq!(status(published.id).await?, Status::Publish, "{action}");
    }
    // Eve's draft is not there for Art: his own two go to the Trash, and hers stays.
    let answered = bulk(&app, &arts, "posts", "trash", &[own.id, hidden.id, also_own.id]).await;
    answered.assert_redirect_to("/admin/posts");
    assert_eq!(
        notice(&app, &answered, "/admin/posts").await["message"],
        "2 posts moved to the Trash."
    );
    assert_eq!(status(own.id).await?, Status::Trash);
    assert_eq!(status(also_own.id).await?, Status::Trash);
    assert_eq!(status(hidden.id).await?, Status::Draft);

    Ok(())
}

/// Roles one capability short of each rule, made as an application would make them. "Only
/// editors hold it today" is a default, not a guard: each capability is asked for by name.
#[laravel::test(app = create)]
async fn each_capability_is_asked_for_by_name(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let base = ["access_admin", "edit_posts", "delete_posts"];
    let with = |more: &[&'static str]| -> Vec<&'static str> { [&base[..], more].concat() };
    role_with("others", &with(&["edit_others_posts", "delete_others_posts"])).await?;
    role_with("published", &with(&["edit_published_posts", "delete_published_posts"])).await?;
    role_with("publisher", &with(&["publish_posts"])).await?;
    // Everything but the capability that opens the screen.
    role_with(
        "no_base",
        &[
            "access_admin",
            "edit_others_posts",
            "edit_published_posts",
            "publish_posts",
            "delete_others_posts",
            "delete_published_posts",
        ],
    )
    .await?;
    // Everything for editing and nothing for deleting, and the other way round.
    role_with(
        "writer",
        &[
            "access_admin",
            "edit_posts",
            "edit_others_posts",
            "edit_published_posts",
            "publish_posts",
        ],
    )
    .await?;
    for (name, role) in [
        ("Otto", "others"),
        ("Pia", "published"),
        ("Pub", "publisher"),
        ("Nob", "no_base"),
        ("Wim", "writer"),
    ] {
        account_as(name, role).await?;
    }
    let draft = entry_of(&people, "editor", Status::Draft, "Eve's draft").await?;
    let published = entry_of(&people, "editor", Status::Publish, "Eve's published").await?;
    let edit = |entry: &Entry| format!("/admin/posts/{}/edit", entry.id);
    let unchanged = async |entry: &Entry| -> laravel::Result<bool> {
        let now = stored(entry.id).await?.unwrap();
        Ok((now.status, now.title.as_str()) == (entry.status, entry.title.as_str()))
    };

    // `edit_others_posts` and `delete_others_posts` stop at what is published.
    let ottos = enter(&app, "Otto").await;
    visit(&app, &ottos, &edit(&draft)).await.assert_ok();
    visit(&app, &ottos, &edit(&published)).await.assert_forbidden();
    save(
        &app,
        &ottos,
        "posts",
        published.id,
        &[("title", "Otto's"), ("status", "publish")],
    )
    .await
    .assert_forbidden();
    bulk(&app, &ottos, "posts", "trash", &[published.id])
        .await
        .assert_forbidden();
    assert!(unchanged(&published).await?);
    // And publish nothing: Otto's form offers Draft and Pending, and a draft stays one.
    let statuses = page(&app, &ottos, &edit(&draft)).await["fields"][4]["options"].clone();
    assert_eq!(
        statuses,
        serde_json::json!([["draft", "Draft"], ["pending", "Pending Review"]])
    );

    // `edit_published_posts` and `delete_published_posts` stop at one's own. Someone else's
    // published post is seen and shut; someone else's draft isn't there.
    let pias = enter(&app, "Pia").await;
    visit(&app, &pias, &edit(&published)).await.assert_forbidden();
    visit(&app, &pias, &edit(&draft)).await.assert_not_found();
    bulk(&app, &pias, "posts", "trash", &[published.id])
        .await
        .assert_forbidden();
    assert!(unchanged(&published).await?);

    // `publish_posts` alone publishes one's own and opens nobody else's.
    let pubs = enter(&app, "Pub").await;
    add(&app, &pubs, "posts", &[("title", "Pub's own"), ("status", "publish")])
        .await
        .assert_redirect_to("/admin/posts");
    assert_eq!(titled("Pub's own").await?.status, Status::Publish);
    visit(&app, &pubs, &edit(&published)).await.assert_forbidden();
    // Published, it is shut to its own author, who may not edit what is published.
    let own = titled("Pub's own").await?;
    visit(&app, &pubs, &edit(&own)).await.assert_forbidden();

    // Without `edit_posts` the screen is shut, whatever else is held.
    let nobs = enter(&app, "Nob").await;
    visit(&app, &nobs, "/admin/posts").await.assert_forbidden();
    visit(&app, &nobs, &edit(&draft)).await.assert_forbidden();
    add(&app, &nobs, "posts", &[("title", "Nob's"), ("status", "draft")])
        .await
        .assert_forbidden();
    bulk(&app, &nobs, "posts", "trash", &[draft.id])
        .await
        .assert_forbidden();

    // Whoever may edit everything and delete nothing is offered no bulk action, and has none.
    let wims = enter(&app, "Wim").await;
    let list = page(&app, &wims, "/admin/posts").await;
    assert_eq!(list["resource"]["bulk_actions"], serde_json::json!([]));
    for action in ["trash", "restore", "delete"] {
        bulk(&app, &wims, "posts", action, &[draft.id]).await.assert_forbidden();
    }
    assert!(unchanged(&draft).await?);
    assert_eq!(Entry::query().count().await?, 3);

    Ok(())
}

/// The resource asks for its own capabilities itself. The admin asks first, at its own routes;
/// asked straight, with nothing in front, the resource still refuses whoever lacks `edit_posts`
/// or `delete_posts`, whatever else they hold, and runs no action it doesn't have.
#[laravel::test(app = create)]
async fn the_resource_itself_asks_for_the_capability_and_names_every_action(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    // Everything for other people's and published posts, and neither of the two that come first.
    role_with(
        "no_base",
        &[
            "access_admin",
            "edit_others_posts",
            "edit_published_posts",
            "publish_posts",
            "delete_others_posts",
            "delete_published_posts",
        ],
    )
    .await?;
    account_as("Nob", "no_base").await?;
    let (nobs, eves) = (enter(&app, "Nob").await, enter(&app, "Eve").await);
    let draft = entry_of(&people, "editor", Status::Draft, "Eve's draft").await?;
    let direct_bulk = async |session: &TestResponse, action: &str, id: i64| {
        app.post("/admin/direct/posts/bulk")
            .with_cookies_from(session)
            .form([("action", action.to_owned()), ("ids[]", id.to_string())])
            .await
    };

    app.put(format!("/admin/direct/posts/{}", draft.id))
        .with_cookies_from(&nobs)
        .form(form(&[("title", "Nob's now"), ("status", "publish")]))
        .await
        .assert_forbidden();
    for action in ["trash", "restore", "delete"] {
        direct_bulk(&nobs, action, draft.id).await.assert_forbidden();
    }
    // An action the screen doesn't have is refused for an editor too, and does nothing: least
    // of all the action that deletes.
    for action in ["publish", "destroy", "Delete", "deletes", ""] {
        direct_bulk(&eves, action, draft.id).await.assert_forbidden();
    }
    let now = stored(draft.id).await?.expect("the draft is still there");
    assert_eq!((now.title.as_str(), now.status), ("Eve's draft", Status::Draft));
    // The same door does what it is asked when the action is one of the three.
    let trashed = direct_bulk(&eves, "trash", draft.id).await;
    trashed.assert_ok();
    assert!(
        trashed.text().contains("1 post moved to the Trash."),
        "{}",
        trashed.text()
    );
    assert_eq!(stored(draft.id).await?.unwrap().status, Status::Trash);

    Ok(())
}

/// Posts and pages have capabilities of their own. Holding every one for posts opens no page.
#[laravel::test(app = create)]
async fn a_capability_for_posts_opens_no_page(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let page_of_eves = plant(
        Kind::Page,
        &people.author,
        "Art's page",
        Status::Draft,
        moment("2026-01-01T00:00:00Z"),
    )
    .await?;
    let arts = enter(&app, "Art").await;

    // The page is Art's own by its author, and still not his: he holds nothing for pages. Its
    // id names nothing on the Posts screen, which he does hold.
    visit(&app, &arts, &format!("/admin/pages/{}/edit", page_of_eves.id))
        .await
        .assert_forbidden();
    visit(&app, &arts, &format!("/admin/posts/{}/edit", page_of_eves.id))
        .await
        .assert_not_found();
    save(
        &app,
        &arts,
        "posts",
        page_of_eves.id,
        &[("title", "A post now"), ("status", "publish")],
    )
    .await
    .assert_not_found();
    let direct = app
        .put(format!("/admin/direct/posts/{}", page_of_eves.id))
        .with_cookies_from(&arts)
        .form(form(&[("title", "A post now"), ("status", "publish")]))
        .await;
    assert_eq!(direct.text(), "gone");
    for action in ["trash", "delete", "restore"] {
        let answered = bulk(&app, &arts, "posts", action, &[page_of_eves.id]).await;
        answered.assert_redirect_to("/admin/posts");
        assert_eq!(
            notice(&app, &answered, "/admin/posts").await["kind"],
            "error",
            "{action}"
        );
    }
    let now = stored(page_of_eves.id).await?.unwrap();
    assert_eq!(
        (now.kind, now.status, now.title.as_str()),
        (Kind::Page, Status::Draft, "Art's page")
    );
    assert!(titles(&page(&app, &arts, "/admin/posts").await).is_empty());

    Ok(())
}

/// Two capabilities meet at a bulk action, and each decides its own thing: `edit_others_posts`
/// whether the person is shown someone else's entry at all, `delete_others_posts` whether they
/// may delete one they are shown.
#[laravel::test(app = create)]
async fn a_bulk_action_is_shown_by_one_capability_and_allowed_by_another(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let eve = account_as("Eve", "editor").await?;
    role_with(
        "remover",
        &[
            "access_admin",
            "edit_posts",
            "delete_posts",
            "delete_others_posts",
            "delete_published_posts",
        ],
    )
    .await?;
    role_with(
        "reader",
        &["access_admin", "edit_posts", "edit_others_posts", "delete_posts"],
    )
    .await?;
    account_as("Rem", "remover").await?;
    account_as("Rae", "reader").await?;
    let (rems, raes) = (enter(&app, "Rem").await, enter(&app, "Rae").await);
    let at = moment("2026-12-01T00:00:00Z");
    let draft = plant(Kind::Post, &eve, "Eve's draft", Status::Draft, at).await?;
    let public = plant(Kind::Post, &eve, "Eve's public", Status::Publish, at).await?;

    // Without `edit_others_posts`, another's draft is not there: the answer an id of nothing gets.
    for id in [draft.id, 999_999] {
        let answered = bulk(&app, &rems, "posts", "trash", &[id]).await;
        answered.assert_redirect_to("/admin/posts");
        assert_eq!(
            notice(&app, &answered, "/admin/posts").await["message"],
            "No posts were moved to the Trash."
        );
    }
    assert_eq!(stored(draft.id).await?.unwrap().status, Status::Draft);
    // What the public reads is shown to everyone, and `delete_others_posts` then decides.
    bulk(&app, &rems, "posts", "trash", &[public.id])
        .await
        .assert_redirect_to("/admin/posts");
    assert_eq!(stored(public.id).await?.unwrap().status, Status::Trash);
    // With `edit_others_posts` and without `delete_others_posts`, the draft is shown and is
    // not theirs to delete.
    bulk(&app, &raes, "posts", "trash", &[draft.id])
        .await
        .assert_forbidden();
    assert_eq!(stored(draft.id).await?.unwrap().status, Status::Draft);

    Ok(())
}

/// Whether a statement that reads entries asks whose they are among its conditions: the author
/// is named after its `where`, and not only in the list of what is read.
fn asks_whose(sql: &str) -> bool {
    sql.to_lowercase()
        .split_once(" where ")
        .is_some_and(|(_, conditions)| conditions.contains("author_id"))
}

/// An entry the person isn't shown is not read for its form: the statement that would read it
/// asks for it as theirs or as public, so its body, however long, never leaves the database and
/// costs the answer no time. What is sent for it is what is sent for an entry that isn't there.
#[laravel::test(app = create)]
async fn an_entry_a_person_is_not_shown_is_not_read_for_its_form(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let people = people().await?;
    let cys = enter(&app, "Cy").await;
    let hidden = plant(
        Kind::Post,
        &people.editor,
        "Eve's long draft",
        Status::Draft,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let ran: std::sync::Arc<std::sync::Mutex<Vec<(String, usize)>>> = std::sync::Arc::default();
    let seen = std::sync::Arc::clone(&ran);
    laravel::db::listen(move |query| {
        seen.lock().unwrap().push((query.sql.clone(), query.bindings.len()));
    });
    let asked = async |id: i64| {
        ran.lock().unwrap().clear();
        visit(&app, &cys, &format!("/admin/posts/{id}/edit"))
            .await
            .assert_not_found();
        let ran: Vec<(String, usize)> = ran.lock().unwrap().clone();
        ran
    };

    let for_hidden = asked(hidden.id).await;
    let for_nothing = asked(999_999).await;
    assert_eq!(for_hidden, for_nothing);
    let reads: Vec<&String> = for_hidden
        .iter()
        .map(|(sql, _)| sql)
        .filter(|sql| sql.contains("content_entries") && sql.contains("body"))
        .collect();
    assert_eq!(reads.len(), 1, "{for_hidden:?}");
    assert!(asks_whose(reads[0]), "{}", reads[0]);
    // The same through a save, which the admin answers from the same reading.
    ran.lock().unwrap().clear();
    save(
        &app,
        &cys,
        "posts",
        hidden.id,
        &[("title", "Taken"), ("status", "draft")],
    )
    .await
    .assert_not_found();
    let for_a_save: Vec<String> = ran.lock().unwrap().iter().map(|(sql, _)| sql.clone()).collect();
    assert!(
        for_a_save
            .iter()
            .filter(|sql| sql.contains("content_entries") && sql.contains("body"))
            .all(|sql| asks_whose(sql)),
        "{for_a_save:?}"
    );

    Ok(())
}

/// The statements a request sends, in the order it sends them, in small letters and without
/// the quotes each database puts round a name.
fn statements() -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
    let ran: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
    let seen = std::sync::Arc::clone(&ran);
    laravel::db::listen(move |query| {
        seen.lock()
            .unwrap()
            .push(query.sql.to_lowercase().replace(['`', '"'], ""));
    });

    ran
}

/// A statement that holds the rows it reads. SQLite holds no rows: one writer works at a time
/// there, and the framework sends the read as it is.
fn holds(sql: &str) -> bool {
    sql.contains("for update")
}

/// The reading of ticked entries, with nothing held or to hold them: both read the same columns.
fn reads_the_ticked(sql: &str) -> bool {
    sql.starts_with("select id, status, trashed_status, author_id, published_at, created_at, parent_id")
}

/// What a statement asks for after its table: its conditions and its order, without the long
/// list of what it reads.
fn asked(sql: &str) -> String {
    let conditions = sql.rsplit_once(" where ").map_or(sql, |(_, conditions)| conditions);

    conditions.chars().take(300).collect()
}

/// How many entries a statement names by their keys.
fn named(sql: &str) -> usize {
    let Some((_, keys)) = asked(sql)
        .split_once("id in (")
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
    else {
        return 0;
    };

    keys.split(')').next().unwrap_or_default().split(',').count()
}

/// A row is held only once it is the person's to act on, and rows are asked for in the order of
/// their keys. Held before anyone asks whose they are, ticked rows would keep an editor's actions
/// and a visitor's page waiting for somebody who may change none of them; and held in whatever order
/// the table gives them, bulk actions over the same posts end each other. Both are read here from what is sent to the database: nothing that holds a row
/// is sent for entries that aren't the person's, and whatever holds rows names their order.
/// `tests/concurrency.py` sends the requests themselves, at once, on each server.
#[laravel::test(app = create)]
async fn a_row_is_held_only_once_it_is_the_persons_and_rows_are_held_in_key_order(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let people = people().await?;
    let (eve, cy) = (&people.editor, &people.contributor);
    let at = moment("2026-12-01T00:00:00Z");
    let mut hidden = Vec::new();
    for number in 0..5 {
        hidden.push(
            plant(Kind::Post, eve, &format!("Eve's {number}"), Status::Draft, at)
                .await?
                .id,
        );
    }
    let public = plant(Kind::Post, eve, "Eve's public", Status::Publish, at).await?.id;
    let mut own = Vec::new();
    for number in 0..3 {
        own.push(
            plant(Kind::Post, cy, &format!("Cy's {number}"), Status::Draft, at)
                .await?
                .id,
        );
    }
    let (eves, cys) = (enter(&app, "Eve").await, enter(&app, "Cy").await);
    let ran = statements();
    // What was sent about entries since the last asking.
    let sent = || -> Vec<String> {
        std::mem::take(&mut *ran.lock().unwrap())
            .into_iter()
            .filter(|sql| sql.contains("content_entries"))
            .collect()
    };
    // Nothing written, and no read that holds rows: on a server that read says so, and on
    // every database it is the one that names the order of the keys.
    let only_read = |sent: &[String]| {
        sent.iter().all(|sql| {
            sql.starts_with("select") && !holds(sql) && !asked(sql).contains("order by content_entries.id asc")
        })
    };
    let on_a_server = driver() != "sqlite";

    // Other people's hidden entries, and ids of nothing: read once, with nothing held, and
    // nothing more is asked of them.
    for (action, ids) in [
        ("trash", hidden.clone()),
        ("restore", hidden.clone()),
        ("delete", hidden.clone()),
        ("trash", vec![999_998, 999_999]),
    ] {
        sent();
        let answer = bulk(&app, &cys, "posts", action, &ids).await;
        answer.assert_redirect();
        let now = sent();
        let looks: Vec<&String> = now.iter().filter(|sql| reads_the_ticked(sql)).collect();
        assert_eq!(looks.len(), 1, "{action}: one look at the ticked");
        assert!(!looks[0].contains("order by"), "{action}: {}", asked(looks[0]));
        assert!(only_read(&now), "{action}: nothing is held or written");
        assert_eq!(notice(&app, &answer, "/admin/posts").await["kind"], "error", "{action}");
    }
    // The same through a save: a hidden entry's row is never asked for to hold.
    sent();
    save(
        &app,
        &cys,
        "posts",
        hidden[0],
        &[("title", "Taken"), ("status", "draft")],
    )
    .await
    .assert_not_found();
    assert!(only_read(&sent()), "a save of a hidden entry holds nothing");
    // The admin never hands on a save of an entry it couldn't read. The resource says the same
    // by itself, to whatever else calls it: asked past the admin, it looks before it holds.
    let direct = app
        .put(format!("/admin/direct/posts/{}", hidden[0]))
        .with_cookies_from(&cys)
        .form(form(&[("title", "Taken"), ("status", "draft")]))
        .await;
    assert_eq!(direct.text(), "gone");
    let past_the_admin = sent();
    assert!(
        !past_the_admin.is_empty() && only_read(&past_the_admin),
        "the resource's own save holds nothing"
    );
    let direct = app
        .put(format!("/admin/direct/posts/{public}"))
        .with_cookies_from(&cys)
        .form(form(&[("title", "Taken"), ("status", "publish")]))
        .await;
    direct.assert_forbidden();
    assert!(only_read(&sent()), "a save that is refused holds nothing");
    // One entry that is shown and not theirs to delete refuses the request before anything is
    // held, their own entries beside it included.
    sent();
    bulk(&app, &cys, "posts", "trash", &[own[0], public, own[1]])
        .await
        .assert_forbidden();
    assert!(only_read(&sent()), "a refused action holds nothing");
    for id in &own {
        assert_eq!(stored(*id).await?.unwrap().status, Status::Draft);
    }

    // Their own entries among other people's: only theirs are held, in the order of their keys,
    // however they were ticked.
    sent();
    let ticked = [hidden[3], own[2], hidden[1], own[0], 999_999, own[1]];
    bulk(&app, &cys, "posts", "trash", &ticked).await.assert_redirect();
    let now = sent();
    let reads: Vec<&String> = now.iter().filter(|sql| reads_the_ticked(sql)).collect();
    assert_eq!(reads.len(), 2, "a look, then the hold");
    let (look, hold) = (reads[0], reads[1]);
    assert!(!look.contains("order by") && !holds(look), "{}", asked(look));
    assert_eq!((named(look), named(hold)), (6, 3), "{} / {}", asked(look), asked(hold));
    assert!(
        asked(hold).contains("order by content_entries.id asc"),
        "{}",
        asked(hold)
    );
    if on_a_server {
        let (order, update) = (hold.find("order by"), hold.find("for update"));
        assert!(
            update.is_some() && order < update,
            "the order comes before the hold: {}",
            asked(hold)
        );
    }
    let first_hold = now.iter().position(|sql| sql == hold).unwrap();
    assert!(only_read(&now[..first_hold]), "what comes before the hold only reads");
    for id in &own {
        assert_eq!(stored(*id).await?.unwrap().status, Status::Trash);
    }
    for id in &hidden {
        assert_eq!(stored(*id).await?.unwrap().status, Status::Draft);
    }

    // Every statement that holds rows names their order: a save's and a bulk action's. A
    // deletion of pages holds the pages it deletes. Their child pages are not held with them,
    // because a page may have more of them than a statement takes keys: the statement that
    // gives them their new parent names them by the page they are under.
    let parent = plant(Kind::Page, eve, "Parent", Status::Draft, at).await?;
    let mut child = plant(Kind::Page, eve, "Child", Status::Draft, at).await?;
    laravel::model::update!(child { parent_id: parent.id }).await?;
    sent();
    save(
        &app,
        &eves,
        "posts",
        hidden[0],
        &[("title", "Saved"), ("status", "draft")],
    )
    .await
    .assert_redirect();
    bulk(&app, &eves, "posts", "trash", &hidden).await.assert_redirect();
    bulk(&app, &eves, "posts", "restore", &hidden).await.assert_redirect();
    bulk(&app, &eves, "pages", "trash", &[parent.id])
        .await
        .assert_redirect();
    bulk(&app, &eves, "pages", "delete", &[parent.id])
        .await
        .assert_redirect();
    let all = sent();
    let ordered: Vec<&String> = all
        .iter()
        .filter(|sql| sql.starts_with("select") && asked(sql).contains("order by content_entries.id asc"))
        .filter(|sql| reads_the_ticked(sql) || sql.contains(" body"))
        .collect();
    assert_eq!(ordered.len(), 5, "a save and four bulk actions each hold once");
    // The deletion holds the page, as the move to the Trash did.
    assert_eq!((named(ordered[3]), named(ordered[4])), (1, 1));
    // One statement gives the child its new parent. It names the deleted page and no child.
    let handed_on: Vec<&String> = all
        .iter()
        .filter(|sql| sql.starts_with("update") && asked(sql).contains("parent_id in ("))
        .collect();
    assert_eq!(handed_on.len(), 1, "{all:?}");
    let handed_on = handed_on[0];
    match driver().as_str() {
        // PostgreSQL holds rows in the order a read returns them: the children are asked for in
        // the order of their keys, by what they are under, and written as they are held.
        "postgres" => assert!(
            handed_on.contains(
                "where id in (select id from content_entries where type = $3 and parent_id in ($4) \
                 and id not in ($5) order by id for update)"
            ),
            "{handed_on}"
        ),
        // MySQL and MariaDB hold every row a statement passes, and by the index on the parent the
        // places beside those too: it is given the children's keys as a table, and looks each up.
        "mysql" | "mariadb" => assert!(
            handed_on.contains("json_table(?") && handed_on.contains("force index (primary)"),
            "{handed_on}"
        ),
        _ => assert!(asked(handed_on).contains("parent_id in (?)"), "{handed_on}"),
    }
    if on_a_server {
        let holding: Vec<&String> = all.iter().filter(|sql| holds(sql)).collect();
        // The five reads that hold, and on PostgreSQL the children's statement.
        assert_eq!(holding.len(), if driver() == "postgres" { 6 } else { 5 });
        for sql in holding {
            let (order, update) = (sql.find("order by"), sql.find("for update"));
            assert!(order.is_some() && order < update, "{}", asked(sql));
        }
    }
    assert_eq!(stored(child.id).await?.unwrap().parent_id, None);
    // MySQL and MariaDB hold every row a statement passes on its way, and choose the way
    // themselves. There the read that holds rows, and every write of rows named by their keys,
    // is told to go by the key: it then passes the rows it names and no others. A deletion doesn't take
    // that from a list, and the children of a deleted page may be too many for one: these get the keys as a table
    // (`on_a_server::a_change_of_many_holds_those_and_no_others` asks the server what each holds).
    if ["mysql", "mariadb"].contains(&driver().as_str()) {
        let by_many_keys: Vec<&String> = all
            .iter()
            .filter(|sql| holds(sql) || !sql.starts_with("select"))
            .filter(|sql| sql.contains("straight_join") || asked(sql).contains("id in ("))
            .collect();
        // The four bulk actions' holds (a save's names one key, and is found by it alone), two
        // moves to the Trash (posts, a page), a restore, a page deleted, and its child's new parent.
        assert_eq!(
            by_many_keys.len(),
            9,
            "{:?}",
            by_many_keys.iter().map(|sql| asked(sql)).collect::<Vec<_>>()
        );
        for sql in by_many_keys {
            assert!(
                sql.contains("force index (primary)"),
                "{}",
                sql.chars().take(120).collect::<String>()
            );
            assert_eq!(
                sql.starts_with("delete") || sql.contains("json_table"),
                sql.contains("straight_join"),
                "{}",
                asked(sql)
            );
        }
    }

    Ok(())
}

/// Someone may be let delete other people's posts and not be shown their drafts. Whoever may move an entry to the Trash is shown it there, and may restore it.
#[laravel::test(app = create)]
async fn whoever_may_trash_an_entry_may_restore_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment("2026-12-22T10:00:00Z"));
    let people = people().await?;
    let eve = &people.editor;
    role_with(
        "remover",
        &[
            "access_admin",
            "edit_posts",
            "delete_posts",
            "delete_others_posts",
            "delete_published_posts",
        ],
    )
    .await?;
    account_as("Rem", "remover").await?;
    let rems = enter(&app, "Rem").await;
    let at = moment("2026-12-01T00:00:00Z");
    let public = plant(Kind::Post, eve, "Eve's public", Status::Publish, at).await?;
    let draft = plant(Kind::Post, eve, "Eve's draft", Status::Draft, at).await?;
    let scheduled = plant(
        Kind::Post,
        eve,
        "Eve's scheduled",
        Status::Publish,
        moment("2026-12-25T00:00:00Z"),
    )
    .await?;
    let binned = async |entry: i64| -> laravel::Result<()> {
        let mut entry = stored(entry).await?.unwrap();
        let was = entry.status;
        laravel::model::update!(entry {
            status: Status::Trash,
            trashed_status: was
        })
        .await?;
        Ok(())
    };
    binned(draft.id).await?;
    binned(scheduled.id).await?;

    // What Rem is shown: the public post, and nothing of the two that never were public, in
    // the Trash or anywhere.
    let list = page(&app, &rems, "/admin/posts").await;
    assert_eq!(titles(&list), ["Eve's public"]);
    assert_eq!(counts(&list)["trash"], 0);
    // Rem may delete it and not edit it: a box, and no way into its form.
    assert_eq!(
        (locked(&list), unticked(&list)),
        (vec!["Eve's public".to_owned()], vec![])
    );
    let answer = bulk(&app, &rems, "posts", "trash", &[public.id]).await;
    assert_eq!(
        notice(&app, &answer, "/admin/posts").await["message"],
        "1 post moved to the Trash."
    );
    // It is in Rem's Trash, shut: Rem may not edit it.
    let trash = page(&app, &rems, "/admin/posts?view=trash").await;
    assert_eq!(titles(&trash), ["Eve's public"]);
    assert_eq!(
        (locked(&trash), unticked(&trash)),
        (vec!["Eve's public".to_owned()], vec![])
    );
    assert_eq!(
        (counts(&trash)["trash"], trash["shown"]["total"].as_u64()),
        (1, Some(1))
    );
    // The two that never were public are passed over, ticked beside it or alone.
    let answer = bulk(&app, &rems, "posts", "restore", &[draft.id, scheduled.id]).await;
    assert_eq!(notice(&app, &answer, "/admin/posts").await["kind"], "error");
    let answer = bulk(&app, &rems, "posts", "restore", &[public.id, draft.id, scheduled.id]).await;
    assert_eq!(
        notice(&app, &answer, "/admin/posts").await["message"],
        "1 post restored from the Trash."
    );
    let restored = stored(public.id).await?.unwrap();
    assert_eq!((restored.status, restored.trashed_status), (Status::Draft, None));
    for id in [draft.id, scheduled.id] {
        assert_eq!(stored(id).await?.unwrap().status, Status::Trash);
    }
    // Restored, it is a draft of Eve's, which Rem is not shown; and Rem's own form opens none of them.
    assert!(titles(&page(&app, &rems, "/admin/posts").await).is_empty());
    for id in [public.id, draft.id, scheduled.id] {
        visit(&app, &rems, &format!("/admin/posts/{id}/edit"))
            .await
            .assert_not_found();
    }

    // Someone who may delete other people's and not what is published is shown it in the Trash,
    // and is refused, as they would have been refused moving it there.
    role_with(
        "sweeper",
        &["access_admin", "edit_posts", "delete_posts", "delete_others_posts"],
    )
    .await?;
    account_as("Swe", "sweeper").await?;
    let swes = enter(&app, "Swe").await;
    binned(public.id).await?;
    let mut again = stored(public.id).await?.unwrap();
    laravel::model::update!(again {
        trashed_status: Status::Publish
    })
    .await?;
    assert_eq!(
        titles(&page(&app, &swes, "/admin/posts?view=trash").await),
        ["Eve's public"]
    );
    bulk(&app, &swes, "posts", "restore", &[public.id])
        .await
        .assert_forbidden();
    // A contributor, who deletes only their own, is shown nothing of it.
    let cys = enter(&app, "Cy").await;
    assert!(titles(&page(&app, &cys, "/admin/posts?view=trash").await).is_empty());
    let answer = bulk(&app, &cys, "posts", "restore", &[public.id]).await;
    assert_eq!(notice(&app, &answer, "/admin/posts").await["kind"], "error");
    assert_eq!(stored(public.id).await?.unwrap().status, Status::Trash);

    Ok(())
}

/// A bulk action looks twice at each ticked entry: before it holds anything, to hold only what
/// is the person's to act on, and again once the rows are held. Between the two an entry can
/// stop being one the person is shown: its author takes it back to a draft, or schedules it.
/// The second look asks that again, and leaves alone what the person is no longer shown.
///
/// Here the clock stands in for the author. Someone who deletes other people's posts without
/// editing them is shown the ones that are public, and a published post whose date has not
/// come is not public. The clock is put back, to before the post's date, at the moment the
/// action asks for the rows it holds: after its first look, and before its second.
#[laravel::test(app = create)]
async fn the_look_behind_the_rows_asks_again_whether_the_person_is_shown_the_entry(
    app: Application,
) -> laravel::Result<()> {
    let published_at = moment("2026-12-22T10:00:00Z");
    let (before, after) = (moment("2026-12-22T09:00:00Z"), moment("2026-12-22T11:00:00Z"));
    app.travel_to(after);
    let eve = account_as("Eve", "editor").await?;
    role_with(
        "remover",
        &[
            "access_admin",
            "edit_posts",
            "delete_posts",
            "delete_others_posts",
            "delete_published_posts",
        ],
    )
    .await?;
    account_as("Rem", "remover").await?;
    let rems = enter(&app, "Rem").await;
    let steady = plant(Kind::Post, &eve, "Stays public", Status::Publish, published_at).await?;
    let taken_back = plant(Kind::Post, &eve, "Taken back", Status::Publish, published_at).await?;

    // With the clock left alone the post is public at both looks, and Rem moves it to the Trash.
    bulk(&app, &rems, "posts", "trash", &[steady.id])
        .await
        .assert_redirect();
    assert_eq!(stored(steady.id).await?.unwrap().status, Status::Trash);

    // The clock goes back when the action asks for the rows it holds.
    let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (clock, once) = (app.clone(), std::sync::Arc::clone(&armed));
    laravel::db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        if reads_the_ticked(&sql)
            && sql.contains("order by content_entries.id asc")
            && once.swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            clock.travel_to(before);
        }
    });
    let answered = bulk(&app, &rems, "posts", "trash", &[taken_back.id]).await;
    answered.assert_redirect();
    assert!(
        !armed.load(std::sync::atomic::Ordering::SeqCst),
        "the clock went back while the action was under way"
    );
    // It is not theirs to see any more, so it is left as it is, and they are told nothing was moved.
    assert_eq!(stored(taken_back.id).await?.unwrap().status, Status::Publish);
    app.travel_to(after);
    assert_eq!(
        notice(&app, &answered, "/admin/posts").await["message"],
        "No posts were moved to the Trash."
    );

    Ok(())
}

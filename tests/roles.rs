//! Every role against every action: what `admin:install` gives each of WordPress's five roles,
//! and what each may then do to which entry, at the list, the form, the save and the bulk
//! actions alike.

mod common;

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
        .filter(|sql| sql.contains("otw_content_entries") && sql.contains("body"))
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
            .filter(|sql| sql.contains("otw_content_entries") && sql.contains("body"))
            .all(|sql| asks_whose(sql)),
        "{for_a_save:?}"
    );

    Ok(())
}

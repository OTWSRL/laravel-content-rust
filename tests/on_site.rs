//! Where a post or a page is seen on the site, and its preview: that a link leads where a visitor finds the entry, that
//! a preview is for whoever may edit it at that moment, and that neither changes what anybody else is shown.

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use common::*;
use laravel::db::{self, AssertSqlSafe, col, values};
use laravel::http::{Middleware, Next};
use laravel::model::update;
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::view::Html;
use otwdesign_content::{ContentServiceProvider, Entry, Kind, Status, TABLE};
use serde_json::{Value, json};
use spatie_permission::HasRoles;

const NOW: &str = "2026-12-20T10:00:00Z";
const LATER: &str = "2099-01-01T00:00:00Z";

fn create() -> Application {
    on_site().create()
}

fn status(response: &TestResponse) -> u16 {
    response.status().as_u16()
}

async fn get(app: &Application, session: &TestResponse, path: &str) -> TestResponse {
    app.get(path).with_cookies_from(session).await
}

/// Keeps what was typed into the form of the entry `id`, and answers its mark.
async fn typed(app: &Application, session: &TestResponse, id: i64, words: [&str; 3]) -> String {
    typed_into(app, session, &format!("/admin/posts/{id}"), words).await
}

async fn typed_into(
    app: &Application,
    session: &TestResponse,
    entry: &str,
    [title, body, excerpt]: [&str; 3],
) -> String {
    let kept = app
        .post(format!("{entry}/autosave"))
        .json(json!({ "values": { "title": title, "body": body, "excerpt": excerpt } }))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await;
    kept.assert_ok();

    kept.json()["mark"].as_str().expect("a mark").to_owned()
}

/// How the row of the entry titled `title` says where it is seen.
fn seen(list: &Value, title: &str) -> (Option<String>, bool) {
    let row = list["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["cells"]["title"] == title)
        .unwrap_or_else(|| panic!("no row titled {title}"));

    (row["at"].as_str().map(str::to_owned), row["preview"] == true)
}

/// Every column of the entry `id`, those the model doesn't have among them, as texts.
async fn whole(id: i64) -> laravel::Result<BTreeMap<String, String>> {
    let sql = format!("select * from {TABLE} where id = {id}");
    let rows = db::connection(&driver())?.query(AssertSqlSafe(sql)).select().await?;
    let row = rows.first().expect("the entry is there");
    let mut all = BTreeMap::new();
    for name in row.column_names() {
        let text = row
            .try_get::<Option<String>>(name)
            .map(|text| format!("{text:?}"))
            .or_else(|_| row.try_get::<Option<i64>>(name).map(|number| format!("{number:?}")))
            .or_else(|_| row.try_get::<Option<Timestamp>>(name).map(|at| format!("{at:?}")))?;
        all.insert(name.to_owned(), text);
    }

    Ok(all)
}

/// Listens to the statements that run. The function hands over those since the last call.
fn statements() -> impl Fn() -> Vec<String> {
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard = Arc::clone(&ran);
    db::listen(move |query| heard.lock().unwrap().push(query.sql.clone()));

    move || std::mem::take(&mut *ran.lock().unwrap())
}

/// An entry is linked to while a visitor finds it, and offered a preview while none does.
#[laravel::test(app = create)]
async fn an_entry_is_linked_to_while_a_visitor_finds_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, cons) = (enter(&app, "Eve").await, enter(&app, "Cy").await);
    let art = &people.author;
    for (title, status, at) in [
        ("Out", Status::Publish, NOW),
        ("Coming", Status::Publish, LATER),
        ("Draft", Status::Draft, NOW),
        ("Waiting", Status::Pending, NOW),
        ("Binned", Status::Trash, NOW),
    ] {
        plant(Kind::Post, art, title, status, moment(at)).await?;
        plant(Kind::Page, art, title, status, moment(at)).await?;
    }
    for (screen, pattern, address) in [("posts", "/blog/{slug}", "/blog/out"), ("pages", "/{slug}", "/out")] {
        let list = page(&app, &eves, &format!("/admin/{screen}")).await;
        assert_eq!(list["resource"]["site"], pattern);
        assert_eq!(seen(&list, "Out"), (Some("out".to_owned()), false));
        for title in ["Coming", "Draft", "Waiting"] {
            assert_eq!(seen(&list, title), (None, true), "{title}");
        }
        let bin = page(&app, &eves, &format!("/admin/{screen}?view=trash")).await;
        assert_eq!(seen(&bin, "Binned"), (None, false));
        assert!(bin["resource"].get("site").is_none(), "no row says anything of it");

        // The address in the list is one a visitor is answered at.
        app.get(address).await.assert_ok();
        let kind = if screen == "posts" { Kind::Post } else { Kind::Page };
        for (title, at) in [
            ("Out", Some(address)),
            ("Coming", None),
            ("Draft", None),
            ("Waiting", None),
        ] {
            let entry = Entry::query()
                .filter(Entry::title.eq(title))
                .filter(Entry::kind.eq(kind))
                .first()
                .await?
                .unwrap();
            let form = page(&app, &eves, &format!("/admin/{screen}/{}/edit", entry.id)).await;
            assert_eq!(form["site"]["at"].as_str(), at, "{title}");
            assert_eq!(form["site"]["previews"], true, "{title}");
            assert!(
                form["values"].get("public_slug").is_none(),
                "no field, and no browser's"
            );
        }
        let new = page(&app, &eves, &format!("/admin/{screen}/new")).await;
        assert_eq!(new["site"], json!({ "previews": true }));
    }

    // Somebody else's, which is public and not theirs to open: they find it as a visitor does.
    let list = page(&app, &cons, "/admin/posts").await;
    assert_eq!(locked(&list), ["Out"]);
    assert_eq!(seen(&list, "Out"), (Some("out".to_owned()), false));

    // What is said after a save names the entry.
    let out = titled("Out").await?.id;
    let saved = save(
        &app,
        &eves,
        "posts",
        out,
        &[
            ("title", "Out"),
            ("body", "<p>x</p>"),
            ("status", "publish"),
            ("slug", "outside"),
        ],
    )
    .await;
    let form = page(&app, &saved, &format!("/admin/posts/{out}/edit")).await;
    assert_eq!(form["admin"]["notice"]["record"], out.to_string());
    assert_eq!(form["site"]["at"], "/blog/outside");

    Ok(())
}

/// A slug is what somebody typed, and in a row that something else wrote it is anything: the link is to one page of the
/// site's own blog, whatever it holds.
#[laravel::test(app = create)]
async fn a_stored_slug_leads_nowhere_else(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    for (title, slug, at) in [
        ("Other host", "//evil.example", Some("%2F%2Fevil.example")),
        ("Backslashes", "\\\\evil.example", Some("%5C%5Cevil.example")),
        ("Script", "javascript:alert(1)", Some("javascript%3Aalert%281%29")),
        ("Way out", "../admin/logout", Some("..%2Fadmin%2Flogout")),
        ("Markup", "\"><script>", Some("%22%3E%3Cscript%3E")),
        ("Query", "a?preview=1#x", Some("a%3Fpreview%3D1%23x")),
        ("Pattern", "{slug}", Some("%7Bslug%7D")),
        ("Up", "..", None),
        ("Empty", "", None),
    ] {
        let id = plant(Kind::Post, &people.author, title, Status::Publish, moment(NOW))
            .await?
            .id;
        db::table(TABLE)
            .filter(col("id").eq(id))
            .update(values! { slug: slug, public_slug: slug })
            .await?;
        let list = page(&app, &eves, "/admin/posts").await;
        assert_eq!(seen(&list, title).0.as_deref(), at, "{title}");
        let form = page(&app, &eves, &format!("/admin/posts/{id}/edit")).await;
        assert_eq!(
            form["site"]["at"].as_str().map(str::to_owned),
            at.map(|at| format!("/blog/{at}")),
            "{title}"
        );
        if let Some(at) = at {
            let shown = app.get(format!("/blog/{at}")).await;
            shown.assert_ok();
            assert!(shown.text().contains(title), "the link of {title} leads to it");
        }
    }

    Ok(())
}

/// For everybody there is, and an entry in every state: whoever the edit screen opens to is shown the preview, and
/// everybody else is answered as the edit screen answers them.
#[laravel::test(app = create)]
async fn a_preview_opens_to_whoever_the_form_opens_to(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let writers = [
        &people.administrator,
        &people.editor,
        &people.author,
        &people.contributor,
    ];
    let mut entries = Vec::new();
    for kind in [Kind::Post, Kind::Page] {
        for writer in writers {
            for (status, at) in [
                (Status::Draft, NOW),
                (Status::Pending, NOW),
                (Status::Publish, NOW),
                (Status::Publish, LATER),
                (Status::Trash, NOW),
            ] {
                let title = format!("{} {} {status:?} {at}", writer.name, kind.name());
                let id = plant(kind, writer, &title, status, moment(at)).await?.id;
                entries.push((if kind == Kind::Post { "posts" } else { "pages" }, id, title));
            }
        }
    }
    let (mut shown, mut refused) = (0, 0);
    for name in ["Ada", "Eve", "Art", "Cy", "Sue"] {
        let session = enter(&app, name).await;
        for (screen, id, title) in &entries {
            let form = get(&app, &session, &format!("/admin/{screen}/{id}/edit")).await;
            let preview = get(&app, &session, &format!("/admin/{screen}/{id}/preview")).await;
            assert_eq!(status(&form), status(&preview), "{name}: {title}");
            assert_eq!(
                status(&preview) == 200,
                preview.text().contains(&format!("<p>{title}</p>")),
                "{name}: {title}"
            );
            if status(&preview) == 200 {
                shown += 1
            } else {
                refused += 1
            }
            // The other screen has no such entry, nor has either a preview of what there isn't.
            let other = if *screen == "posts" { "pages" } else { "posts" };
            assert_ne!(
                status(&get(&app, &session, &format!("/admin/{other}/{id}/preview")).await),
                200
            );
        }
        for id in ["0", "999999", "07", "+7", "x", "-1", "9223372036854775808"] {
            assert_ne!(
                status(&get(&app, &session, &format!("/admin/posts/{id}/preview")).await),
                200,
                "{id}"
            );
        }
    }
    assert!(shown > 60 && refused > 60, "{shown} shown, {refused} refused");
    for (screen, id, title) in &entries {
        let guest = app.get(format!("/admin/{screen}/{id}/preview")).await;
        guest.assert_redirect_to("/admin/login");
        assert!(!guest.text().contains(title));
    }

    Ok(())
}

/// Whatever happens to an entry or to a person a moment before, the next look is answered by it.
#[laravel::test(app = create)]
async fn a_preview_is_asked_for_anew_each_time(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, art) = (enter(&app, "Art").await, &people.author);
    let look = async |id: i64| status(&get(&app, &arts, &format!("/admin/posts/{id}/preview")).await);
    let mine = async |title: &str| {
        let entry = plant(Kind::Post, art, title, Status::Draft, moment(NOW)).await?;
        assert_eq!(look(entry.id).await, 200, "{title}");
        Ok::<_, laravel::Error>(entry)
    };

    let mut given = mine("Given away").await?;
    update!(given {
        author_id: people.editor.id
    })
    .await?;
    assert_eq!(look(given.id).await, 404);
    let mut binned = mine("Binned").await?;
    update!(binned {
        status: Status::Trash,
        trashed_status: Some(Status::Draft)
    })
    .await?;
    assert_eq!(look(binned.id).await, 404);
    let deleted = mine("Deleted").await?;
    deleted.clone().delete().await?;
    assert_eq!(look(deleted.id).await, 404);

    // Published, and then no longer theirs to edit.
    let mut out = mine("Published").await?;
    update!(out {
        status: Status::Publish
    })
    .await?;
    assert_eq!(look(out.id).await, 200);
    art.remove_role("author").await?;
    art.assign_role("contributor").await?;
    assert_eq!(look(out.id).await, 403, "a contributor edits nothing that is published");
    art.remove_role("contributor").await?;
    assert_eq!(look(out.id).await, 403);
    let left = app.post("/admin/logout").with_cookies_from(&arts).await;
    left.assert_redirect_to("/admin/login");
    assert_eq!(look(out.id).await, 302);

    Ok(())
}

/// What happens while the request for it is being answered: the site's middleware runs once the admin has asked who may
/// see the preview, and before the page is drawn.
#[derive(Clone, Copy)]
struct Meanwhile(&'static str);

impl Middleware for Meanwhile {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        db::default_connection()?.query(self.0).statement().await?;

        Ok(next.run(request).await)
    }
}

/// A preview shows the entry as it is by the time it is drawn, so it is asked once more who may see that.
#[laravel::test]
async fn a_preview_is_asked_for_once_more_when_the_entry_is_read() -> laravel::Result<()> {
    for (meanwhile, answer) in [
        ("update content_entries set author_id = 0", 404),
        (
            "update content_entries set status = 'trash', trashed_status = 'draft'",
            404,
        ),
        (
            "update content_entries set status = 'publish', public_slug = 'mine', author_id = 0",
            403,
        ),
        ("delete from content_entries", 404),
        ("update content_entries set menu_order = 7", 200),
    ] {
        let content = otwdesign_content::service_provider()
            .previews(Kind::Post, show)
            .previews_behind(Meanwhile(meanwhile));
        let app = seen_at("/blog/{slug}", "", content).create();
        app.scope(async || {
            let people = people().await?;
            let arts = enter(&app, "Art").await;
            let id = plant(Kind::Post, &people.author, "Mine", Status::Draft, moment(NOW))
                .await?
                .id;
            let preview = get(&app, &arts, &format!("/admin/posts/{id}/preview")).await;
            assert_eq!(status(&preview), answer, "{meanwhile}");
            assert_eq!(preview.text().contains("<h1>Mine</h1>"), answer == 200);

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

/// One's own unsaved words stand in it, and nobody else's in anybody's; and what somebody typed who may not write any
/// HTML has nothing in it that runs.
#[laravel::test(app = create)]
async fn a_preview_has_ones_own_words(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts, adas) = (
        enter(&app, "Eve").await,
        enter(&app, "Art").await,
        enter(&app, "Ada").await,
    );
    let id = plant(Kind::Post, &people.author, "Stored", Status::Draft, moment(NOW))
        .await?
        .id;
    let address = format!("/admin/posts/{id}/preview");
    let stored_page = "<h1>Stored</h1><p></p><p>Stored</p>";

    let mark = typed(
        &app,
        &arts,
        id,
        [
            "Typed",
            "<p onclick=\"steal()\">Mine</p><script>steal()</script>",
            "Short",
        ],
    )
    .await;
    let own = get(&app, &arts, &format!("{address}/{mark}")).await;
    // The filter leaves the words of what it takes out.
    assert_eq!(own.text(), "<h1>Typed</h1><p>Short</p><p>Mine</p>steal()");
    assert_eq!(get(&app, &arts, &address).await.text(), stored_page);
    // The address handed on: everybody else is shown the entry.
    for session in [&eves, &adas] {
        assert_eq!(
            get(&app, session, &format!("{address}/{mark}")).await.text(),
            stored_page
        );
    }
    // One who has typed something too is shown their own by their own mark. An Editor writes the HTML they write.
    let eve = typed(&app, &eves, id, ["Eve's", "<script>mine()</script>", ""]).await;
    assert_eq!(
        get(&app, &eves, &format!("{address}/{eve}")).await.text(),
        "<h1>Eve's</h1><p></p><script>mine()</script>"
    );
    assert_eq!(
        get(&app, &arts, &format!("{address}/{eve}")).await.text(),
        own.text(),
        "her mark opens nothing of hers"
    );

    // Saved: the same address shows the entry.
    let drawn = page(&app, &arts, &format!("/admin/posts/{id}/edit")).await;
    app.put(format!("/admin/posts/{id}/edit"))
        .form(
            [
                form(&[("title", "Saved"), ("body", "<p>Saved</p>"), ("status", "draft")]),
                vec![
                    ("seen".to_owned(), drawn["seen"].as_str().unwrap().to_owned()),
                    ("autosave".to_owned(), mark.clone()),
                ],
            ]
            .concat(),
        )
        .with_cookies_from(&arts)
        .await
        .assert_redirect_to(format!("/admin/posts/{id}/edit"));
    assert_eq!(
        get(&app, &arts, &format!("{address}/{mark}")).await.text(),
        "<h1>Saved</h1><p></p><p>Saved</p>"
    );

    Ok(())
}

/// Words that can't be shown as they were typed are an error, and not the page with the ones from before.
#[laravel::test(app = create)]
async fn words_that_cannot_be_read_are_not_the_old_ones(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let arts = enter(&app, "Art").await;
    let id = plant(Kind::Post, &people.author, "Stored", Status::Draft, moment(NOW))
        .await?
        .id;
    let mark = typed(&app, &arts, id, ["Typed", "<p>Typed</p>", ""]).await;
    db::table("content_autosaves")
        .filter(col("entry_id").eq(id))
        .update(values! { body: "<p>Cut" })
        .await?;
    let answer = get(&app, &arts, &format!("/admin/posts/{id}/preview/{mark}")).await;
    assert_eq!(status(&answer), 500);
    assert!(!answer.text().contains("<h1>"), "{}", answer.text());

    Ok(())
}

/// A preview is looked at: nothing of the entry, of what is kept beside it, or of the next save is another by it.
#[laravel::test(app = create)]
async fn a_preview_changes_nothing(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
    let id = plant(Kind::Post, &people.author, "Stored", Status::Draft, moment(NOW))
        .await?
        .id;
    let edit = format!("/admin/posts/{id}/edit");
    let mark = typed(&app, &arts, id, ["Typed", "<p>Typed</p>", ""]).await;
    let kept = async || {
        db::table("content_autosaves")
            .select(["title"])
            .filter(col("entry_id").eq(id))
            .pluck::<String>("title")
            .await
    };
    let before = (whole(id).await?, kept().await?, page(&app, &arts, &edit).await);
    let ran = statements();
    for session in [&arts, &eves] {
        for path in ["", "/x", &format!("/{mark}")] {
            get(&app, session, &format!("/admin/posts/{id}/preview{path}"))
                .await
                .assert_ok();
        }
    }
    let ran = ran();
    assert!(
        ran.iter()
            .all(|sql| sql.trim_start().to_lowercase().starts_with("select")),
        "{ran:#?}"
    );
    let after = (whole(id).await?, kept().await?, page(&app, &arts, &edit).await);
    assert_eq!(before.0, after.0);
    assert_eq!(before.1, after.1);
    assert_eq!(before.2["seen"], after.2["seen"]);
    assert_eq!(before.2["history"], after.2["history"]);
    save(
        &app,
        &arts,
        "posts",
        id,
        &[("title", "Typed"), ("body", "<p>Typed</p>"), ("status", "draft")],
    )
    .await
    .assert_redirect_to(&edit);
    assert_eq!(stored(id).await?.unwrap().title, "Typed");

    Ok(())
}

/// A page that saves the entry it draws, to count its visitors say, would save what somebody has typed.
#[laravel::test]
async fn a_page_that_saves_what_it_draws_changes_nothing_in_a_preview() -> laravel::Result<()> {
    async fn counts(mut entry: Entry) -> laravel::Result<Html> {
        update!(entry {
            menu_order: entry.menu_order + 1
        })
        .await?;
        show(entry).await
    }
    let app = seen_at(
        "/blog/{slug}",
        "",
        otwdesign_content::service_provider().previews(Kind::Post, counts),
    )
    .create();
    app.scope(async || {
        let people = people().await?;
        let arts = enter(&app, "Art").await;
        let mut entry = plant(Kind::Post, &people.author, "Stored", Status::Draft, moment(NOW)).await?;
        let mark = typed(&app, &arts, entry.id, ["Typed", "<p>Typed</p>", ""]).await;
        let before = whole(entry.id).await?;
        for path in [String::new(), format!("/{mark}")] {
            let answer = get(&app, &arts, &format!("/admin/posts/{}/preview{path}", entry.id)).await;
            assert_eq!(status(&answer), 500);
        }
        assert_eq!(whole(entry.id).await?, before);
        // Anywhere else an entry is saved as ever.
        update!(entry {
            menu_order: entry.menu_order + 1
        })
        .await?;
        assert!(counts(entry).await?.to_string().contains("Stored"));

        Ok(())
    })
    .await
}

/// What a visitor is answered is byte for byte, header for header and statement for statement what it was, with whatever
/// words in the address.
#[laravel::test]
async fn a_visitor_is_answered_as_without_previews() -> laravel::Result<()> {
    let mut answers = Vec::new();
    for app in [
        seen_at("", "", otwdesign_content::service_provider()).create(),
        on_site().create(),
    ] {
        let answered = app
            .scope(async || {
                let people = people().await?;
                let id = plant(Kind::Post, &people.author, "Out", Status::Publish, moment(NOW))
                    .await?
                    .id;
                plant(Kind::Post, &people.author, "Draft", Status::Draft, moment(NOW)).await?;
                let arts = enter(&app, "Art").await;
                let mark = typed(&app, &arts, id, ["Typed", "<p>Typed</p>", ""]).await;
                let ran = statements();
                let mut answered = Vec::new();
                for query in [
                    String::new(),
                    format!("?preview=true&preview_id={id}&autosave={mark}"),
                    "?preview=1".to_owned(),
                    format!("/{mark}"),
                    "/preview".to_owned(),
                ] {
                    for slug in ["out", "draft", "nothing"] {
                        // Signed in or not: the site's page knows nobody.
                        for session in [None, Some(&arts)] {
                            let request = app.get(format!("/blog/{slug}{query}"));
                            let answer = match session {
                                Some(session) => request.with_cookies_from(session).await,
                                None => request.await,
                            };
                            let headers: Vec<String> = answer
                                .headers()
                                .iter()
                                .filter(|(name, _)| !["set-cookie", "date", "x-request-id"].contains(&name.as_str()))
                                .map(|(name, value)| format!("{name}: {value:?}"))
                                .collect();
                            assert!(!answer.text().contains("Typed"));
                            assert_eq!(status(&answer) == 200, slug == "out" && !query.starts_with('/'));
                            answered.push((status(&answer), headers, answer.text(), ran().len()));
                        }
                    }
                }

                Ok::<_, laravel::Error>(answered)
            })
            .await?;
        answers.push(answered);
    }
    assert_eq!(answers[0], answers[1]);

    Ok(())
}

/// Lists and forms run the statements they ran, wherever the entries are seen. A preview runs those that say who may see
/// it and what it says, as its form does, and one that reads the entry for the page, whose own come on top: this one's
/// has none. The words typed are one more, and a look at whether what is kept is news is another. There is no category
/// here, so a post asks by itself whether posts were left without one: that comes with the categories where there are any.
#[laravel::test]
async fn links_cost_no_statement_and_a_preview_about_what_its_form_costs() -> laravel::Result<()> {
    let mut ran = Vec::new();
    for app in [bare().create(), on_site().create()] {
        let counted = app
            .scope(async || {
                let people = people().await?;
                let eves = enter(&app, "Eve").await;
                let id = plant(Kind::Post, &people.author, "Out", Status::Publish, moment(NOW))
                    .await?
                    .id;
                let page = plant(Kind::Page, &people.author, "About", Status::Publish, moment(NOW))
                    .await?
                    .id;
                let statements = statements();
                let mut counted = Vec::new();
                for path in [
                    "/admin/posts".to_owned(),
                    format!("/admin/posts/{id}/edit"),
                    "/admin/posts/new".to_owned(),
                    "/admin/pages".to_owned(),
                    format!("/admin/pages/{page}/edit"),
                    format!("/admin/posts/{id}/preview"),
                    format!("/admin/pages/{page}/preview"),
                ] {
                    get(&app, &eves, &path).await;
                    counted.push(statements().len());
                }
                let mark = typed(&app, &eves, id, ["Typed", "<p>Typed</p>", ""]).await;
                statements();
                for path in [format!("/{mark}"), "/1".to_owned()] {
                    get(&app, &eves, &format!("/admin/posts/{id}/preview{path}")).await;
                    counted.push(statements().len());
                }
                let page = format!("/admin/pages/{page}");
                let mark = typed_into(&app, &eves, &page, ["Typed", "<p>Typed</p>", ""]).await;
                statements();
                get(&app, &eves, &format!("{page}/preview/{mark}")).await;
                counted.push(statements().len());

                Ok::<_, laravel::Error>(counted)
            })
            .await?;
        ran.push(counted);
    }
    assert_eq!(ran[0][..5], ran[1][..5], "with links and without");
    assert_eq!(
        ran[1][5..],
        [8, 5, 9, 10, 6],
        "a post, a page, a post with the words typed and by a mark that isn't there any more, a page with the words typed"
    );

    Ok(())
}

/// On another host there are links to it and no preview, and nothing says there might be.
#[laravel::test]
async fn a_site_on_another_host_is_linked_to_and_not_previewed() -> laravel::Result<()> {
    let app = seen_at(
        "https://www.example.com/blog/{slug}",
        "https://www.example.com/{slug}",
        otwdesign_content::service_provider()
            .previews(Kind::Post, show)
            .previews(Kind::Page, show),
    )
    .create();
    app.scope(async || {
        let people = people().await?;
        let eves = enter(&app, "Eve").await;
        let out = plant(Kind::Post, &people.author, "Out", Status::Publish, moment(NOW))
            .await?
            .id;
        let draft = plant(Kind::Post, &people.author, "Draft", Status::Draft, moment(NOW))
            .await?
            .id;
        let list = page(&app, &eves, "/admin/posts").await;
        assert_eq!(list["resource"]["site"], "https://www.example.com/blog/{slug}");
        assert_eq!(seen(&list, "Draft"), (None, false));
        let form = page(&app, &eves, &format!("/admin/posts/{out}/edit")).await;
        assert_eq!(form["site"], json!({ "at": "https://www.example.com/blog/out" }));
        assert!(
            page(&app, &eves, &format!("/admin/posts/{draft}/edit"))
                .await
                .get("site")
                .is_none()
        );
        for id in [out, draft] {
            assert_eq!(
                status(&get(&app, &eves, &format!("/admin/posts/{id}/preview")).await),
                404
            );
        }

        Ok(())
    })
    .await
}

/// Until the site says where its entries are, nothing in the admin says anything of it. A page that was handed over all the
/// same is said to wait for it.
#[laravel::test]
async fn without_an_address_there_is_nothing() -> laravel::Result<()> {
    for content in [
        otwdesign_content::service_provider(),
        otwdesign_content::service_provider().previews(Kind::Post, show),
    ] {
        let app = seen_at("", "", content).create();
        app.scope(async || {
            let people = people().await?;
            let eves = enter(&app, "Eve").await;
            let out = plant(Kind::Post, &people.author, "Out", Status::Publish, moment(NOW))
                .await?
                .id;
            let list = page(&app, &eves, "/admin/posts").await;
            assert!(list["resource"].get("site").is_none());
            assert_eq!(seen(&list, "Out"), (None, false));
            assert!(
                page(&app, &eves, &format!("/admin/posts/{out}/edit"))
                    .await
                    .get("site")
                    .is_none()
            );
            assert_eq!(
                status(&get(&app, &eves, &format!("/admin/posts/{out}/preview")).await),
                404
            );

            Ok::<_, laravel::Error>(())
        })
        .await?;
    }

    Ok(())
}

/// An address that is none stops the start, whoever reads the line: it says which setting, what is wrong, and what to write.
#[laravel::test]
async fn an_address_that_is_none_stops_the_start() {
    let content = || -> ContentServiceProvider<Account> { otwdesign_content::service_provider() };
    for (post, page, said) in [
        (
            "/blog",
            "",
            "CONTENT_POST_ADDRESS is `/blog`, which has no `{slug}` in it, where the name of what is shown stands. Write a \
             path such as `/blog/{slug}`, or, where the site is on another host than the admin, an address such as \
             `https://www.example.com/blog/{slug}`. Or leave it unset, and nothing in the admin links there.",
        ),
        (
            "/blog/{slug}",
            "//evil.example/{slug}",
            "CONTENT_PAGE_ADDRESS is `//evil.example/{slug}`, which isn't written as a browser writes it. Write \
             `/evil.example/{slug}`, if that is where it is. Or leave it unset, and nothing in the admin links there.",
        ),
    ] {
        let failed = seen_at(post, page, content()).create().boot().await.expect_err(said);
        assert!(failed.to_string().ends_with(said), "{failed}");
    }
    // What stops the start is logged, and a password is in no log, whatever else is wrong with the address.
    for address in [
        "https://me:only-mine@example.test/{slug}",
        "https://me:only-mine@example.test/blog",
    ] {
        let failed = seen_at(address, "", content()).create().boot().await;
        let said = failed.expect_err("an address with a password in it").to_string();
        assert!(
            said.contains("CONTENT_POST_ADDRESS is an address with an `@` in it, which has"),
            "{said}"
        );
        assert!(!said.contains("only-mine"), "{said}");
    }
}

/// A row that something else wrote, in a shape the model can't read, has a form and no preview yet: that is no error.
#[laravel::test(app = create)]
async fn a_row_that_cannot_be_read_is_no_error(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let id = plant(Kind::Post, &people.author, "Odd", Status::Draft, moment(NOW))
        .await?
        .id;
    db::table(TABLE)
        .filter(col("id").eq(id))
        .update(values! { created_at: Option::<Timestamp>::None })
        .await?;
    get(&app, &eves, &format!("/admin/posts/{id}/edit")).await.assert_ok();
    let list = page(&app, &eves, "/admin/posts").await;
    assert_eq!(seen(&list, "Odd"), (None, false));
    assert_eq!(
        status(&get(&app, &eves, &format!("/admin/posts/{id}/preview")).await),
        404
    );
    save(
        &app,
        &eves,
        "posts",
        id,
        &[("title", "Mended"), ("body", "<p>x</p>"), ("status", "draft")],
    )
    .await;
    let mended = get(&app, &eves, &format!("/admin/posts/{id}/preview")).await;
    assert_eq!(mended.text(), "<h1>Mended</h1><p></p><p>x</p>");

    Ok(())
}

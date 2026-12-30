//! The featured image: who has the box, what a save may store, what becomes of it when its picture
//! is deleted, and that no save undoes what someone else chose meanwhile. The library is a list
//! kept in memory (`common::pictures`): this package knows none.

mod common;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use common::pictures::{HILLS, NAMED, PAPER, Pictures, SEA, with_pictures};
use common::*;
use laravel::db::{self, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, TABLE, find_published, published};
use serde_json::{Value, json};
use spatie_permission::{PermissionConfig, PermissionRegistrar};

const AT: &str = "2026-12-01T00:00:00Z";

/// The field of the featured image as a page has it, or `null` where the form has no such box.
fn field(props: &Value) -> Value {
    props["fields"]
        .as_array()
        .expect("a form has fields")
        .iter()
        .find(|field| field["key"] == "featured_media")
        .cloned()
        .unwrap_or_default()
}

/// What a save sends of a post that is `title`, with `picture` as its featured image, and nothing
/// of the image for `None`, as a form without the box.
fn sent(title: &str, picture: Option<&str>) -> Vec<(String, String)> {
    let mut pairs = vec![("title", title), ("status", "draft")];
    pairs.extend(picture.map(|picture| ("featured_media", picture)));

    form(&pairs)
}

async fn featured(id: i64) -> laravel::Result<Option<i64>> {
    Ok(stored(id).await?.expect("the entry is there").featured_media)
}

/// Gives the entry `id` the featured image `picture`, whatever the library says of it.
async fn give(id: i64, picture: impl Into<Option<i64>>) -> laravel::Result<()> {
    let picture: Option<i64> = picture.into();
    db::table(TABLE)
        .filter(db::col("id").eq(id))
        .update(values! { featured_media: picture })
        .await?;

    Ok(())
}

fn number(id: &str) -> i64 {
    id.parse().expect("a picture named by a number")
}

/// The host, a post and a page of Art the author's, and the library.
struct Site {
    app: Application,
    pictures: Pictures,
}

fn site() -> Site {
    let (app, pictures) = with_pictures();

    Site {
        app: app.create(),
        pictures,
    }
}

/// Saves the entry at `edit`, and gives what is wrong with the form then, `null` when it was
/// saved.
async fn saved(app: &Application, session: &TestResponse, edit: &str, sent: Vec<(String, String)>) -> Value {
    let answered = app.put(edit).with_cookies_from(session).form(sent).await;
    answered.assert_redirect_to(edit);
    // One reading of the page: what a save said is said once.
    let props = page(app, &answered, edit).await;
    let (said, errors) = (&props["admin"]["notice"], &props["errors"]);
    if said["kind"] == "success" {
        assert_eq!(*errors, json!({}));
        return Value::Null;
    }

    errors.clone()
}

const NO_PICTURE: &str = "Choose a picture for Featured image from the library.";

/// Whether a save was refused because the entry isn't the one the form showed any more.
fn is_stale(said: &Value) -> bool {
    said.get("_stale").is_some()
}

#[laravel::test]
async fn an_entrys_featured_image_is_chosen_replaced_and_removed() -> laravel::Result<()> {
    let Site { app, pictures } = site();
    app.scope(async || {
        people().await?;
        let arts = enter(&app, "Art").await;
        let eves = enter(&app, "Eve").await;
        for (screen, kind, session) in [("posts", Kind::Post, &arts), ("pages", Kind::Page, &eves)] {
            // The form that adds one: the box, empty, the last at the side but for the author, whom only she chooses.
            pictures.asked();
            let props = page(&app, session, &format!("/admin/{screen}/new")).await;
            let box_of = field(&props);
            assert_eq!(
                (&box_of["label"], &box_of["group"]),
                (&json!("Featured image"), &json!("Featured image"))
            );
            assert_eq!(
                (&box_of["type"], &box_of["pictures"]),
                (&json!("attachment"), &json!(true))
            );
            assert_eq!(box_of.get("attachment"), None);
            assert_eq!(
                box_of["buttons"],
                json!(["Set featured image", "Replace", "Remove featured image"])
            );
            let sides: Vec<&Value> = props["fields"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|field| !field["group"].is_null())
                .collect();
            let last: Vec<&Value> = sides.iter().rev().map(|field| &field["key"]).take(2).collect();
            assert_eq!(last.contains(&&json!("author_id")), screen == "pages");
            assert_eq!(last[usize::from(screen == "pages")], "featured_media");
            assert_eq!(pictures.asked(), Vec::<String>::new());

            // Added with one, the entry has it: its form shows the picture, and so do the pages of
            // the site.
            let title = format!("With a picture on {screen}");
            add(
                &app,
                session,
                screen,
                &[("title", &title), ("status", "publish"), ("featured_media", HILLS)],
            )
            .await
            .assert_redirect();
            let entry = titled(&title).await?;
            assert_eq!(entry.featured_media, Some(number(HILLS)));
            let edit = format!("/admin/{screen}/{}/edit", entry.id);
            let props = page(&app, session, &edit).await;
            assert_eq!(props["values"]["featured_media"], HILLS);
            assert_eq!(field(&props)["attachment"]["name"], "hills.png");
            let read = find_published(kind, &entry.slug).await?.expect("it is published");
            assert_eq!(read.featured_media, Some(number(HILLS)));
            assert_eq!(
                published(kind)
                    .get()
                    .await?
                    .iter()
                    .map(|entry| entry.featured_media)
                    .collect::<Vec<_>>(),
                [Some(number(HILLS))]
            );

            // Another in its place, none, and one again.
            for (picture, held) in [(SEA, Some(12)), ("", None), (HILLS, Some(11))] {
                let mut pairs = vec![("title", title.as_str()), ("status", "publish")];
                pairs.push(("featured_media", picture));
                assert_eq!(saved(&app, session, &edit, form(&pairs)).await, Value::Null);
                assert_eq!(featured(entry.id).await?, held);
            }

            // The Trash and back takes nothing from it.
            bulk(&app, &eves, screen, "trash", &[entry.id]).await.assert_redirect();
            assert_eq!(featured(entry.id).await?, Some(11));
            bulk(&app, &eves, screen, "restore", &[entry.id])
                .await
                .assert_redirect();
            assert_eq!(featured(entry.id).await?, Some(11));
        }

        // A save that moves a page writes its picture as any other does, and leaves the pages
        // above alone.
        let page_of = titled("With a picture on pages").await?;
        let above = plant(Kind::Page, &named("Eve").await?, "Above", Status::Publish, moment(AT)).await?;
        give(above.id, number(SEA)).await?;
        for (picture, held) in [(Some(HILLS), 11), (Some(SEA), 12)] {
            for parent in [above.id.to_string(), String::new()] {
                let mut moved = sent("With a picture on pages", picture);
                moved.extend(form(&[("parent", &parent)]));
                let edit = format!("/admin/pages/{}/edit", page_of.id);
                assert_eq!(saved(&app, &eves, &edit, moved).await, Value::Null);
                assert_eq!(featured(page_of.id).await?, Some(held));
            }
        }
        assert_eq!(featured(above.id).await?, Some(12));

        Ok(())
    })
    .await
}

#[laravel::test]
async fn only_a_picture_of_the_library_is_stored() -> laravel::Result<()> {
    let Site { app, pictures } = site();
    app.scope(async || {
        let people = people().await?;
        let arts = enter(&app, "Art").await;
        let post = plant(Kind::Post, &people.author, "A post", Status::Draft, moment(AT)).await?;
        give(post.id, number(HILLS)).await?;
        let edit = format!("/admin/posts/{}/edit", post.id);

        // No such file, a file that is no picture, and what can't name one.
        for wrong in ["999", PAPER, "0", "-1", "011", "12.0", "12 13", "x"] {
            let said = saved(&app, &arts, &edit, sent("A post, late", Some(wrong))).await;
            assert_eq!(said, json!({ "featured_media": NO_PICTURE }), "{wrong}");
            let refused = add(
                &app,
                &arts,
                "posts",
                &[("title", "Another"), ("status", "draft"), ("featured_media", wrong)],
            )
            .await;
            refused.assert_redirect_to("/admin/posts/new");
            assert_eq!(
                errors(&app, &refused, "/admin/posts/new").await,
                json!({ "featured_media": NO_PICTURE }),
                "{wrong}"
            );
        }
        // A library may name its records by anything, and an entry keeps a number.
        let said = saved(&app, &arts, &edit, sent("A post, late", Some(NAMED))).await;
        assert_eq!(
            said,
            json!({
                "featured_media": "This site's library doesn't name its pictures by a number, so none of them can be \
                                   an entry's featured image."
            })
        );
        let kept = stored(post.id).await?.unwrap();
        assert_eq!((kept.title.as_str(), kept.featured_media), ("A post", Some(11)));
        assert_eq!(Entry::query().count().await?, 1);

        // A library that can't be read: nothing is saved with a picture that is new, and the form
        // of an entry that has one doesn't show it as having none. What asks nothing works.
        pictures.fails(true);
        let status = async |path: &str| visit(&app, &arts, path).await.status().as_u16();
        assert_eq!(status(&edit).await, 500);
        let failed = app
            .put(&edit)
            .with_cookies_from(&arts)
            .form(sent("A post, late", Some(SEA)))
            .await;
        assert_eq!(failed.status().as_u16(), 500);
        assert_eq!(stored(post.id).await?.unwrap().title, "A post");
        assert_eq!(
            (status("/admin/posts").await, status("/admin/posts/new").await),
            (200, 200)
        );
        pictures.fails(false);
        assert_eq!(
            saved(&app, &arts, &edit, sent("A post, saved", Some(SEA))).await,
            Value::Null
        );

        Ok(())
    })
    .await
}

/// The box is for whoever may upload, as in WordPress: a contributor may not, and neither may
/// anyone where the application has no library.
#[laravel::test]
async fn whoever_may_not_choose_has_no_box_and_leaves_the_image_as_it_is() -> laravel::Result<()> {
    let Site { app, pictures } = site();
    app.scope(async || {
        let people = people().await?;
        let post = plant(Kind::Post, &people.contributor, "Cy's post", Status::Draft, moment(AT)).await?;
        give(post.id, number(HILLS)).await?;
        let edit = format!("/admin/posts/{}/edit", post.id);
        let cys = enter(&app, "Cy").await;
        for path in ["/admin/posts/new", &edit] {
            let props = page(&app, &cys, path).await;
            assert_eq!(field(&props), Value::Null, "{path}");
            assert_eq!(props["values"].get("featured_media"), None, "{path}");
        }

        // Saved without it, the entry keeps it; sent by hand, it is dropped with every value that
        // names no field of the form.
        for picture in [None, Some(SEA), Some(""), Some("999")] {
            assert_eq!(saved(&app, &cys, &edit, sent("Cy's post", picture)).await, Value::Null);
            assert_eq!(featured(post.id).await?, Some(11), "{picture:?}");
        }
        add(
            &app,
            &cys,
            "posts",
            &[("title", "Cy's other"), ("status", "draft"), ("featured_media", SEA)],
        )
        .await
        .assert_redirect();
        assert_eq!(titled("Cy's other").await?.featured_media, None);
        // Nothing of all this was the library's to answer.
        assert_eq!(pictures.asked(), Vec::<String>::new());

        // Handed to the screens themselves, past the admin: refused, whatever is asked for.
        for picture in [SEA, ""] {
            let direct = app
                .put(format!("/admin/direct/posts/{}", post.id))
                .with_cookies_from(&cys)
                .form(sent("Cy's post", Some(picture)))
                .await;
            assert_eq!(direct.status().as_u16(), 403, "{picture:?}: {}", direct.text());
            assert_eq!(featured(post.id).await?, Some(11));
        }
        let direct = app
            .post("/admin/direct/posts")
            .with_cookies_from(&cys)
            .form(sent("Cy's third", Some(SEA)))
            .await;
        assert_eq!(direct.status().as_u16(), 403);
        assert_eq!(Entry::query().count().await?, 2);
        // The one it has is no choice.
        let direct = app
            .put(format!("/admin/direct/posts/{}", post.id))
            .with_cookies_from(&cys)
            .form(sent("Cy's post, saved", Some(HILLS)))
            .await;
        assert_eq!(direct.text(), "saved");
        assert_eq!(featured(post.id).await?, Some(11));

        Ok(())
    })
    .await
}

#[laravel::test(app = create)]
async fn without_a_library_there_is_no_box(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let adas = enter(&app, "Ada").await;
    let post = plant(Kind::Post, &people.administrator, "A post", Status::Draft, moment(AT)).await?;
    give(post.id, 7).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);
    for path in ["/admin/posts/new", "/admin/pages/new", &edit] {
        let props = page(&app, &adas, path).await;
        assert_eq!(field(&props), Value::Null, "{path}");
        // Not a byte of it: neither the box nor its value.
        assert!(!props.to_string().contains("featured"), "{path}");
    }
    assert_eq!(
        saved(&app, &adas, &edit, sent("A post, saved", Some("8"))).await,
        Value::Null
    );
    assert_eq!(featured(post.id).await?, Some(7));

    Ok(())
}

/// An author's post whose picture an editor chose, and one whose picture is gone: neither stands in
/// the way of a save.
#[laravel::test]
async fn a_picture_that_was_deleted_is_no_picture_and_goes_with_the_next_save() -> laravel::Result<()> {
    let Site { app, pictures } = site();
    app.scope(async || {
        let people = people().await?;
        let arts = enter(&app, "Art").await;
        let post = plant(Kind::Post, &people.author, "A post", Status::Draft, moment(AT)).await?;
        give(post.id, number(SEA)).await?;
        let edit = format!("/admin/posts/{}/edit", post.id);
        let open = page(&app, &arts, &edit).await;
        assert_eq!(field(&open)["attachment"]["name"], "sea.png");

        // Deleted while the form stands open: saved as it was drawn, nothing is wrong with it, and
        // the library isn't asked.
        pictures.lose(SEA);
        pictures.asked();
        let mut late = sent("A post, late", Some(SEA));
        late.push(("seen".to_owned(), open["seen"].as_str().unwrap().to_owned()));
        let answered = app.put(&edit).with_cookies_from(&arts).form(late).await;
        assert_eq!(pictures.asked(), Vec::<String>::new());
        assert_eq!(notice(&app, &answered, &edit).await["kind"], "success");
        assert_eq!(featured(post.id).await?, Some(12));

        // Opened now, the box has no picture to show: the page empties it, and what it then sends
        // is saved, though the form was drawn with the id.
        let open = page(&app, &arts, &edit).await;
        assert_eq!(open["values"]["featured_media"], SEA);
        assert_eq!(field(&open).get("attachment"), None);
        pictures.asked();
        let mut emptied = sent("A post, again", Some(""));
        emptied.push(("seen".to_owned(), open["seen"].as_str().unwrap().to_owned()));
        let answered = app.put(&edit).with_cookies_from(&arts).form(emptied).await;
        assert_eq!(pictures.asked(), Vec::<String>::new());
        assert_eq!(notice(&app, &answered, &edit).await["kind"], "success");
        assert_eq!(featured(post.id).await?, None);

        // Nor can it be chosen again.
        let said = saved(&app, &arts, &edit, sent("A post", Some(SEA))).await;
        assert_eq!(said, json!({ "featured_media": NO_PICTURE }));

        // What something else stored that is no id at all is none, and goes the same way.
        give(post.id, -1).await?;
        let open = page(&app, &arts, &edit).await;
        assert_eq!(open["values"]["featured_media"], "");
        assert_eq!(saved(&app, &arts, &edit, sent("A post", Some(""))).await, Value::Null);
        assert_eq!(featured(post.id).await?, None);

        Ok(())
    })
    .await
}

/// Two people with the same entry open: the image is held to the form's own rule.
#[laravel::test]
async fn an_image_chosen_since_a_form_was_opened_stands() -> laravel::Result<()> {
    let Site { app, pictures } = site();
    app.scope(async || {
        let people = people().await?;
        let (arts, eves) = (enter(&app, "Art").await, enter(&app, "Eve").await);
        let post = plant(Kind::Post, &people.author, "A post", Status::Draft, moment(AT)).await?;
        let edit = format!("/admin/posts/{}/edit", post.id);
        let marked = |picture: &str, open: &Value| {
            let mut sent = sent("A post, by Art", Some(picture));
            sent.push(("seen".to_owned(), open["seen"].as_str().unwrap().to_owned()));
            sent
        };

        // Eve chooses one, and then takes it off again, each time with Art's form open.
        for chosen in [HILLS, ""] {
            let open = page(&app, &arts, &edit).await;
            assert_eq!(
                saved(&app, &eves, &edit, sent("A post", Some(chosen))).await,
                Value::Null
            );
            let held = featured(post.id).await?;
            for picture in ["", HILLS, SEA] {
                let said = saved(&app, &arts, &edit, marked(picture, &open)).await;
                assert!(is_stale(&said), "{chosen:?}, {picture:?}: {said}");
                assert_eq!(featured(post.id).await?, held);
                assert_eq!(stored(post.id).await?.unwrap().title, "A post");
            }
        }

        // The right to upload is taken away while the save is on its way, once the admin has asked
        // the library for the picture: behind the row the person is read again, and nothing is
        // saved.
        pictures.demotes((people.author.id, "author", "contributor"));
        let refused = app
            .put(&edit)
            .with_cookies_from(&arts)
            .form(sent("A post, by Art", Some(SEA)))
            .await;
        assert_eq!(refused.status().as_u16(), 403, "{}", refused.text());
        assert_eq!(stored(post.id).await?.unwrap().title, "A post");
        assert_eq!(featured(post.id).await?, None);
        // The same at an add.
        let account = named("Art").await?;
        spatie_permission::HasRoles::remove_role(&account, "contributor").await?;
        spatie_permission::HasRoles::assign_role(&account, "author").await?;
        pictures.demotes((people.author.id, "author", "contributor"));
        let refused = add(
            &app,
            &arts,
            "posts",
            &[("title", "Another"), ("status", "draft"), ("featured_media", SEA)],
        )
        .await;
        assert_eq!(refused.status().as_u16(), 403, "{}", refused.text());
        assert_eq!(Entry::query().count().await?, 1);

        Ok(())
    })
    .await
}

/// Whether the next reading of an entry's body arms the change below.
static WATCH: AtomicBool = AtomicBool::new(false);
/// Whether [`CHOOSES`] is written at the next asking of what an account holds.
static ARMED: AtomicBool = AtomicBool::new(false);
/// The entry that is given another image then, and the image.
static CHOOSES: Mutex<Option<(i64, Option<i64>)>> = Mutex::new(None);

/// The host with a registrar whose `before` callback decides nothing, and is where a test acts
/// inside a request (as in `tests/meanwhile.rs`): it gives an entry another image, as someone
/// else's save would at that moment.
fn with_an_image_chosen_meanwhile() -> Application {
    with_pictures()
        .0
        .with_services(|app| {
            app.singleton(|app| async move {
                let config = app.config().section::<PermissionConfig>().clone();

                Ok(PermissionRegistrar::new(config)?.before(|_| async move {
                    if ARMED.swap(false, Ordering::SeqCst) {
                        let chosen = CHOOSES.lock().unwrap().take();
                        if let Some((entry, picture)) = chosen {
                            give(entry, picture).await?;
                        }
                    }

                    Ok(None)
                }))
            });
        })
        .create()
}

/// An image that is sent back as the entry has it is asked of nobody. When someone chose another
/// between the admin's look at the entry and the save's hold on it, it is a choice that nobody
/// judged: the save changes nothing, also where it carries no mark of what its form showed.
#[laravel::test(app = with_an_image_chosen_meanwhile)]
async fn an_image_that_nobody_judged_is_not_put_back_over_a_newer_one(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let arts = enter(&app, "Art").await;
    let post = plant(Kind::Post, &people.author, "A post", Status::Draft, moment(AT)).await?;
    // Not in the library: nobody could choose it now.
    give(post.id, 77).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);
    db::listen(|query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        if sql.starts_with("select")
            && sql.contains(" body")
            && sql.contains("content_entries")
            && WATCH.swap(false, Ordering::SeqCst)
        {
            ARMED.store(true, Ordering::SeqCst);
        }
    });
    assert_eq!(saved(&app, &arts, &edit, sent("A post", Some("77"))).await, Value::Null);

    for (chosen, sent_with) in [(Some(12), Some("77")), (None, Some("77"))] {
        give(post.id, 77).await?;
        *CHOOSES.lock().unwrap() = Some((post.id, chosen));
        WATCH.store(true, Ordering::SeqCst);
        let said = saved(&app, &arts, &edit, sent("A post, late", sent_with)).await;
        assert!(
            CHOOSES.lock().unwrap().is_none(),
            "the image was chosen while the save was under way"
        );
        assert!(is_stale(&said), "{said}");
        assert_eq!(featured(post.id).await?, chosen);
        assert_eq!(stored(post.id).await?.unwrap().title, "A post");
    }

    // A save of someone who has no box says nothing of the image, and leaves the newer one.
    let cys = enter(&app, "Cy").await;
    let post = plant(Kind::Post, &people.contributor, "Cy's post", Status::Draft, moment(AT)).await?;
    give(post.id, 77).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);
    *CHOOSES.lock().unwrap() = Some((post.id, Some(12)));
    WATCH.store(true, Ordering::SeqCst);
    assert_eq!(
        saved(&app, &cys, &edit, sent("Cy's post, late", Some("77"))).await,
        Value::Null
    );
    assert!(CHOOSES.lock().unwrap().is_none());
    assert_eq!(featured(post.id).await?, Some(12));

    Ok(())
}

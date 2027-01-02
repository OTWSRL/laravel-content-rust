//! A type that a program writes: everybody reads its entries in the admin and nobody changes one there, and what another
//! package keeps of them on their form is saved.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::pictures::{HILLS, with_pictures};
use common::server::{another, with_any_site};
use common::types::{docs, set, under};
use common::*;
use laravel::db::{self, values};
use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use otwdesign_admin::{Admin, Extension, Field, Invalid, Person, RegistersAdmin, Values};
use otwdesign_content::{
    About, Change, ContentChanged, ContentType, Entry, Kind, RegistersContent, Status, find_by_path,
};
use serde_json::{Value, json};

laravel::db::migrations!(fn kept_words = "tests/boxes");

const NOW: &str = "2026-12-22T10:00:00Z";

fn reference() -> Kind {
    Kind::own("references")
}

/// The type, which people may write or a program alone.
fn references(read_only: bool) -> ContentType {
    let references = ContentType::new("references", "References")
        .singular("Reference")
        .nested()
        .at("/{path}")
        .previews(show);

    if read_only { references.read_only() } else { references }
}

/// A box on its form, for a line that is kept beside an entry.
struct Note;

impl Extension for Note {
    fn id(&self) -> &str {
        "note"
    }

    fn title(&self) -> Option<&str> {
        Some("Note")
    }

    async fn fields(&self, _: &Request, _: Option<&str>) -> laravel::Result<Vec<Field>> {
        Ok(vec![Field::text("note", "Note").max(30)])
    }

    async fn load(&self, id: &str) -> laravel::Result<Values> {
        let note = noted(id.parse().unwrap_or_default()).await?;

        Ok(note
            .map(|note| Values::from([("note".to_owned(), note)]))
            .unwrap_or_default())
    }

    async fn save(&self, id: &str, values: &Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        let record: i64 = id.parse().unwrap_or_default();
        db::table("kept_words")
            .upsert(
                db::values! { screen: "references", record: record, words: values["note"].clone() },
                ["screen", "record"],
                ["words"],
            )
            .await?;

        Ok(if values["note"] == "no" {
            Err(Invalid::field("note", "Not that."))
        } else {
            Ok(())
        })
    }

    async fn gone(&self, ids: &[String]) -> laravel::Result<()> {
        let ids: Vec<i64> = ids.iter().filter_map(|id| id.parse().ok()).collect();
        db::table("kept_words")
            .filter(db::col("screen").eq("references") & db::col("record").is_in(ids))
            .delete()
            .await?;

        Ok(())
    }
}

async fn noted(id: i64) -> laravel::Result<Option<String>> {
    db::table("kept_words")
        .filter(db::col("screen").eq("references") & db::col("record").eq(id))
        .value("words")
        .await
}

fn with(builder: ApplicationBuilder, read_only: bool) -> ApplicationBuilder {
    builder.with_migrations(kept_words()).with_services(move |app| {
        app.content().content_type(references(read_only)).content_type(docs());
        app.admin().extend("references", Note);
    })
}

fn site() -> Application {
    with(bare(), true).create()
}

/// Everything the entry `id` says of itself.
async fn row(id: i64) -> laravel::Result<Value> {
    Ok(serde_json::to_value(stored(id).await?)?)
}

/// What is sent for the box.
fn note(note: &str) -> String {
    json!({ "note": note }).to_string()
}

#[laravel::test]
async fn no_door_of_the_admin_changes_an_entry() -> laravel::Result<()> {
    with_any_site(
        "content_read_only",
        |app| with(app, false),
        async |app| {
            app.travel_to(moment(NOW));
            let ada = account_as("Ada", "administrator").await?;
            let adas = enter(app, "Ada").await;
            // From when people could write them: one with an earlier version and with words that nobody saved.
            let above = under(reference(), &ada, "Fields", None).await?.id;
            let id = under(reference(), &ada, "Text", Some(above)).await?.id;
            let binned = under(reference(), &ada, "Gone", None).await?.id;
            let parent = above.to_string();
            let second = [
                ("title", "Text"),
                ("slug", "text"),
                ("body", "<p>Second</p>"),
                ("parent", &*parent),
                ("status", "publish"),
            ];
            save(app, &adas, "references", id, &second).await.assert_redirect();
            let kept = typed(app, &adas, "references", id, ["Text", "<p>Third</p>", ""]).await;
            let autosave = kept.json()["mark"].as_str().expect("a mark").to_owned();
            bulk(app, &adas, "references", "trash", &[binned])
                .await
                .assert_redirect();
            let version: i64 = db::table("content_revisions").value("id").await?.expect("a version");

            let app = &another(app, |app| with(app, true));
            app.scope(async || {
                app.travel_to(moment("2026-12-23T10:00:00Z"));
                let adas = enter(app, "Ada").await;
                let all = async || -> laravel::Result<String> {
                    let entries: Vec<Entry> = Entry::query().order_by(Entry::id.asc()).get().await?;

                    Ok(serde_json::to_string(&entries)?)
                };
                let before = all().await?;

                let list = page(app, &adas, "/admin/references").await;
                assert_eq!(list["resource"]["creatable"], false);
                assert_eq!(list["resource"]["bulk_actions"], json!([]));
                assert!(!list["admin"]["menu"].to_string().contains("references/new"));
                assert!(list["admin"]["menu"].to_string().contains("docs/new"));
                let edit = format!("/admin/references/{id}/edit");
                let drawn = page(app, &adas, &edit).await;
                assert_eq!(drawn["values"]["body"], "<p>Second</p>");
                for field in drawn["fields"].as_array().expect("fields") {
                    let of_the_box = field["key"] == "box-note";
                    assert_eq!(field["disabled"] == true, !of_the_box, "{field}");
                    assert!(field["required"] == false || of_the_box, "{field}");
                }
                assert_eq!(drawn["history"], Value::Null);

                let changed = [
                    ("title", "Changed"),
                    ("slug", "changed"),
                    ("body", "<p>Changed</p>"),
                    ("excerpt", "Changed"),
                    ("parent", ""),
                    ("menu_order", "7"),
                    ("status", "draft"),
                    ("published_at", "2026-01-01T00:00"),
                    ("author_id", "987654"),
                ];
                save(app, &adas, "references", id, &changed).await.assert_redirect();
                assert_eq!(errors(app, &adas, &edit).await, json!({}));
                add(app, &adas, "references", &changed).await.assert_status(404);
                for path in ["/admin/references/new", &*format!("/admin/references/{id}/revisions")] {
                    visit(app, &adas, path).await.assert_status(404);
                }
                for (action, one) in [("trash", id), ("restore", binned), ("delete", binned)] {
                    bulk(app, &adas, "references", action, &[one]).await.assert_status(403);
                }
                typed(app, &adas, "references", id, ["Changed", "<p>Changed</p>", ""])
                    .await
                    .assert_status(404);
                for path in [
                    "/admin/references/autosave".to_owned(),
                    format!("/admin/references/{id}/revisions/{version}/restore"),
                    format!("/admin/references/{id}/revisions/autosave/restore"),
                ] {
                    let sent = app
                        .post(&path)
                        .with_cookies_from(&adas)
                        .json(json!({
                            "form": "f".repeat(32), "seen": drawn["seen"], "mark": autosave, "values": { "title": "Changed" }
                        }))
                        .await;
                    sent.assert_status(404);
                }
                assert_eq!(all().await?, before);
                // The preview is the entry as it is, also by the mark of what was typed when people could write it.
                for mark in [String::new(), format!("/{autosave}")] {
                    let shown = app
                        .get(format!("/admin/references/{id}/preview{mark}"))
                        .with_cookies_from(&adas)
                        .await;
                    shown.assert_ok();
                    assert!(shown.text().contains("<p>Second</p>"), "{}", shown.text());
                }

                Ok::<_, laravel::Error>(())
            })
            .await
        },
    )
    .await
}

/// Whoever draws the entry's page anew when it changes hears of it: the page may show what is in the box.
#[laravel::test]
async fn what_another_package_keeps_of_an_entry_is_saved_and_told_of() -> laravel::Result<()> {
    let told: Arc<Mutex<Vec<ContentChanged>>> = Arc::default();
    let hears = Arc::clone(&told);
    let taken = move || std::mem::take(&mut *told.lock().unwrap_or_else(PoisonError::into_inner));
    let app = with(bare(), true)
        .with_events(move |events, _| {
            events.listen_at_dispatch(move |event: Event<ContentChanged>| {
                hears
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(ContentChanged::clone(&event));
                async {}
            });
        })
        .create();
    app.scope(async || {
        app.travel_to(moment(NOW));
        let people = people().await?;
        let id = under(reference(), &people.editor, "Text", None).await?.id;
        let draft = plant(reference(), &people.editor, "Draft", Status::Draft, moment(NOW))
            .await?
            .id;
        taken();
        app.travel(1.hour());
        let before = [row(id).await?, row(draft).await?];
        let eves = enter(&app, "Eve").await;
        for (one, public) in [(id, true), (draft, false)] {
            let edit = format!("/admin/references/{one}/edit");
            let saved = save(
                &app,
                &eves,
                "references",
                one,
                &[("box-note", &note("Read this first"))],
            )
            .await;
            saved.assert_redirect_to(&edit);
            assert_eq!(notice(&app, &saved, &edit).await["message"], "Reference updated.");
            assert_eq!(noted(one).await?.as_deref(), Some("Read this first"));
            let told = taken();
            assert_eq!(told.len(), 1, "{told:?}");
            assert_eq!(
                (told[0].about, &told[0].ids, told[0].change, told[0].public),
                (About::Entries(reference()), &vec![one], Change::Saved, public)
            );
        }
        // A box that refuses keeps nothing, and nobody is told.
        let edit = format!("/admin/references/{id}/edit");
        let refused = save(&app, &eves, "references", id, &[("box-note", &note("no"))]).await;
        assert_eq!(
            errors(&app, &refused, &edit).await,
            json!({ "box-note-note": "Not that." })
        );
        assert_eq!(noted(id).await?.as_deref(), Some("Read this first"));
        assert!(taken().is_empty());
        assert_eq!([row(id).await?, row(draft).await?], before);

        // Who may not edit the entry may not write beside it either.
        role_with("author", &["edit_references", "edit_published_references"]).await?;
        let arts = enter(&app, "Art").await;
        for (one, status) in [(id, 403), (draft, 404)] {
            save(&app, &arts, "references", one, &[("box-note", &note("Mine"))])
                .await
                .assert_status(status);
            assert_eq!(noted(one).await?.as_deref(), Some("Read this first"));
        }
        assert!(taken().is_empty());

        Ok(())
    })
    .await
}

/// Its form asks for no choices, since there is nothing to choose: one statement for each of what it shows.
#[laravel::test(app = site)]
async fn its_form_shows_where_it_stands_and_offers_nothing_else(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let above = under(reference(), &ada, "Fields", None).await?.id;
    let id = under(reference(), &ada, "Text", Some(above)).await?.id;
    under(reference(), &ada, "Other", None).await?;
    for (one, parents) in [(id, json!([[above.to_string(), "Fields"]])), (above, json!([]))] {
        let drawn = page(&app, &adas, &format!("/admin/references/{one}/edit")).await;
        let field = |key: &str| {
            let fields = drawn["fields"].as_array().expect("fields").clone();
            fields.into_iter().find(|field| field["key"] == key).expect("the field")
        };
        assert_eq!(field("parent")["options"], parents);
        assert_eq!(
            field("title")["help"],
            "This reference is written by a program. It can be read here and not changed."
        );
        assert_eq!(field("slug")["help"], Value::Null);
        assert_eq!(drawn["values"]["author"], "Ada");
    }

    // One that no visitor finds says why, as in a type that people write.
    let mut above = stored(above).await?.expect("it is there");
    update!(above { status: Status::Draft }).await?;
    let drawn = page(&app, &adas, &format!("/admin/references/{id}/edit")).await;
    let status = drawn["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .find(|field| field["key"] == "status");
    let help = status.expect("the status")["help"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        help.starts_with("Not on the site: ") && help.contains("Fields"),
        "{help}"
    );

    Ok(())
}

/// Nobody chooses an image there, so the box is for the one that is shown.
#[laravel::test]
async fn an_image_is_shown_where_there_is_one() {
    let app = with(with_pictures().0, true).create();
    app.scope(async || {
        let ada = account_as("Ada", "administrator").await?;
        let adas = enter(&app, "Ada").await;
        let with_one = under(reference(), &ada, "Seen", None).await?.id;
        let without = under(reference(), &ada, "Unseen", None).await?.id;
        let hills: i64 = HILLS.parse()?;
        set(with_one, values! { featured_media: hills }).await?;
        for (id, shown) in [(with_one, Some("hills.png")), (without, None)] {
            let drawn = page(&app, &adas, &format!("/admin/references/{id}/edit")).await;
            let fields = drawn["fields"].as_array().expect("fields");
            let image = fields.iter().find(|field| field["key"] == "featured_media");
            assert_eq!(image.map(|image| &image["disabled"]), shown.map(|_| &Value::Bool(true)));
            assert_eq!(
                image.and_then(|image| image["attachment"]["name"].as_str()),
                shown,
                "{image:?}"
            );
        }

        laravel::Result::<()>::Ok(())
    })
    .await
    .expect("the forms are drawn");
}

/// Two things of the admin that are about something else write to them as to all others: whose an entry is when a user is deleted,
/// and the address of a file that was moved.
#[laravel::test(app = site)]
async fn a_user_who_goes_and_a_file_that_moves_are_seen_to_as_everywhere(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let adas = enter(&app, "Ada").await;
    let id = under(reference(), &people.author, "Text", None).await?.id;
    let answered = app
        .post(format!("/admin/users/delete?ids={}", people.author.id))
        .with_cookies_from(&adas)
        .header("accept", "application/json")
        .json(json!({ "action": "delete", "values": { "to": people.editor.id.to_string() } }))
        .await;
    answered.assert_ok();
    let mut texts = laravel::resolve::<Admin>().await?.texts_holding("<p>Text</p>");
    while let Some(found) = texts.next().await? {
        for text in found {
            assert!(text.rewrite("<p>Words</p>").await?);
        }
    }
    let now = stored(id).await?.expect("it is there");
    assert_eq!((now.author_id, &*now.body), (people.editor.id, "<p>Words</p>"));

    Ok(())
}

/// A program writes them as it writes any other entry, and place, old address and everything else are kept for it.
#[laravel::test(app = site)]
async fn a_program_writes_them_through_the_model(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let above = under(reference(), &ada, "Fields", None).await?;
    let mut text = under(reference(), &ada, "Text", Some(above.id)).await?;
    update!(text {
        slug: "words",
        body: "<p>Written again</p>"
    })
    .await?;
    for (asked, moved) in [("fields/words", false), ("fields/text", true)] {
        let found = find_by_path(&[reference()], asked).await?.expect(asked);
        assert_eq!((found.entry.id, found.moved), (text.id, moved), "{asked}");
    }
    let id = text.id;
    above.delete().await?;
    assert_eq!(stored(id).await?.expect("it is there").parent_id, None);

    // One that is nobody's, with no more said of it than there is to say.
    let number = create!(Entry {
        kind: reference(),
        title: "Number",
        slug: "number",
        body: "<p>A number</p>",
        status: Status::Publish,
        author_id: 0,
        published_at: moment(NOW),
    })
    .await?;
    let id = number.id;
    assert_eq!(
        (&*number.excerpt, number.month, number.public_slug.as_deref()),
        ("", 202_612, Some("number"))
    );
    assert!(find_by_path(&[reference()], "number").await?.is_some());
    let adas = enter(&app, "Ada").await;
    let listed = page(&app, &adas, "/admin/references").await;
    let rows = listed["rows"].as_array().expect("rows");
    let its = rows
        .iter()
        .find(|row| row["cells"]["title"] == "Number")
        .expect("its row");
    assert_eq!(its["cells"]["author"], "—");
    let edit = format!("/admin/references/{id}/edit");
    assert_eq!(page(&app, &adas, &edit).await["values"]["body"], "<p>A number</p>");
    // What a box keeps of it goes with it, whoever deletes it.
    save(&app, &adas, "references", id, &[("box-note", &note("Look here"))])
        .await
        .assert_redirect_to(&edit);
    assert_eq!(noted(id).await?.as_deref(), Some("Look here"));
    number.delete().await?;
    assert_eq!(noted(id).await?, None);

    Ok(())
}

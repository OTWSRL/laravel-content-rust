//! What a name is: what somebody typed, without what nobody sees of it. Two people who write what looks the same write the
//! same, and nobody chooses for another how a name is written or where its page is.

mod common;

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{TermKind, filed, find_term};
use serde_json::json;
use spatie_tags::Tags;

const TAG: &str = "content_tag";
const CATEGORY: &str = "content_category";

const ENGLAND: &str = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
const SCOTLAND: &str = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
const FAMILY: &str = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
const THREE_PEOPLE: &str = "\u{1f468}\u{1f469}\u{1f467}";

async fn typed(app: &Application, session: &TestResponse, title: &str, names: &str) -> TestResponse {
    let post = [("title", title), ("status", "publish"), ("tags", names)];

    add(app, session, "posts", &post).await
}

/// A contributor puts a name on a draft with characters in it that nobody sees. An editor who types the name later gets
/// the tag, and it says and is found at what anybody would think.
#[laravel::test(app = create)]
async fn nobody_hides_anything_in_a_name(app: Application) -> laravel::Result<()> {
    account_as("Cy", "contributor").await?;
    account_as("Eve", "editor").await?;
    let (cys, eves) = (enter(&app, "Cy").await, enter(&app, "Eve").await);
    for (number, (planted, plain, slug)) in [
        ("Sp\u{200b}ort", "Sport", "sport"),
        ("Ele\u{e0068}\u{e0069}ctions", "Elections", "elections"),
        ("News\u{202e}", "News", "news"),
        ("\u{2066}Tra\u{ad}vel", "Travel", "travel"),
        ("Food\u{1f3f4}\u{e0068}\u{e0069}", "Food\u{1f3f4}", "foodblack-flag"),
    ]
    .into_iter()
    .enumerate()
    {
        typed(&app, &cys, &format!("Draft {number}"), planted)
            .await
            .assert_redirect();
        typed(&app, &eves, &format!("Post {number}"), plain)
            .await
            .assert_redirect();
        let post = titled(&format!("Post {number}")).await?;
        let shown = filed(std::slice::from_ref(&post))
            .await?
            .remove(&post.id)
            .expect("its tags");
        let shown: Vec<(&str, &str)> = shown.tags.iter().map(|tag| (&*tag.name, &*tag.slug)).collect();
        assert_eq!(shown, [(plain, slug)], "{planted:?}");
    }
    // The Tags and the Categories screens keep a name the same way, one that is added and one that is changed.
    for (screen, kind) in [("tags", TAG), ("categories", CATEGORY)] {
        let added = add(&app, &eves, screen, &[("name", "Ga\u{200b}rden")]).await;
        added.assert_redirect();
        let garden = term(kind, "Garden").await?;
        let changed = save(&app, &eves, screen, garden, &[("name", "Har\u{e0062}bour")]).await;
        changed.assert_redirect();
        assert_eq!(terms_called(kind, "Harbour").await?, [garden]);
    }

    Ok(())
}

/// Where a character that isn't drawn makes another word or another picture of what is, it stays.
#[laravel::test(app = create)]
async fn what_makes_another_picture_makes_another_name(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for (title, names) in [("Flags", [ENGLAND, SCOTLAND]), ("People", [FAMILY, THREE_PEOPLE])] {
        for again in ["", " again"] {
            let title = format!("{title}{again}");
            typed(&app, &eves, &title, &names.join(", ")).await.assert_redirect();
            let mut there = names_on(titled(&title).await?.id).await?;
            let mut names = names.map(str::to_owned).to_vec();
            there.sort();
            names.sort();
            assert_eq!(there, names, "{title}");
        }
    }
    // A letter that isn't joined to the next is written so, and is the same word.
    let word = "\u{645}\u{6cc}\u{200c}\u{634}\u{648}\u{62f}";
    typed(&app, &eves, "Persian", word).await.assert_redirect();
    typed(&app, &eves, "Persian too", &word.replace('\u{200c}', ""))
        .await
        .assert_redirect();
    assert_eq!(names_on(titled("Persian too").await?.id).await?, [word]);

    Ok(())
}

/// Nothing to be seen is no name, by whatever character it is typed.
#[laravel::test(app = create)]
async fn a_name_of_nothing_is_none(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for (number, nothing) in [
        "\u{2800}",
        "\u{3164}",
        "\u{115f}",
        "\u{200b}\u{200c}\u{200d}",
        "\u{e0068}\u{e007f}",
    ]
    .into_iter()
    .enumerate()
    {
        let sent = typed(&app, &eves, &format!("Nothing {number}"), &format!("Rust, {nothing}")).await;
        let there = terms_called(TAG, nothing).await?;
        assert_eq!(there, [0_i64; 0], "{nothing:?}");
        let said = errors(&app, &sent, "/admin/posts/new").await;
        assert!(said["tags"].is_string(), "{nothing:?}: {said}");
        for screen in ["tags", "categories"] {
            let sent = add(&app, &eves, screen, &[("name", nothing)]).await;
            let said = errors(&app, &sent, &format!("/admin/{screen}")).await;
            assert!(said["name"].is_string(), "{screen}, {nothing:?}: {said}");
        }
    }
    assert_eq!(terms_called(TAG, "Rust").await?, [0_i64; 0]);

    Ok(())
}

/// An import deletes a tag without looking after foreign keys and begins the numbers anew. The next tag has that number, and
/// nothing else of the one that is gone, whoever makes it.
#[laravel::test(app = create)]
async fn a_number_that_is_given_again_brings_nothing_with_it(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        // As a superuser of PostgreSQL's and any user of MySQL's may, for a session: `on_a_server` has it.
        return Ok(());
    }
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for theirs in [true, false] {
        let rust = [("name", "Rust"), ("description", "About Rust")];
        add(&app, &eves, "tags", &rust).await.assert_redirect();
        let rust = term(TAG, "Rust").await?;
        db::query!("pragma foreign_keys = off").statement().await?;
        db::table("tags").filter(col("id").eq(rust)).delete().await?;
        db::query!("pragma foreign_keys = on").statement().await?;
        db::table("sqlite_sequence")
            .filter(col("name").eq("tags"))
            .update(values! { seq: rust - 1 })
            .await?;
        let made = if theirs {
            Tags::new("en")?.create(json!({ "en": "Pottery" }), Some(TAG)).await?.id
        } else {
            add(&app, &eves, "tags", &[("name", "Paint")]).await.assert_redirect();
            term(TAG, "Paint").await?
        };
        assert_eq!(made, rust, "it has the number of the one that is gone");
        let slug = if theirs { "pottery" } else { "paint" };
        let row = db::table("content_terms").filter(col("tag_id").eq(made));
        assert_eq!(row.clone().value::<String>("slug").await?.as_deref(), Some(slug));
        assert_eq!(row.value::<String>("description").await?.as_deref(), Some(""));
        assert!(find_term(TermKind::Tag, "rust").await?.is_none() || !theirs);
        db::table("tags").filter(col("id").eq(made)).delete().await?;
        db::table("content_terms")
            .filter(col("tag_id").eq(made))
            .delete()
            .await?;
    }

    Ok(())
}

/// The default category has lost its mark, to a backup put back by half or to a query. It is that one again, whatever its
/// address or its name is by now, and no second is made beside it.
#[laravel::test(app = create)]
async fn a_default_category_without_its_mark_is_found_by_its_name(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    typed(&app, &eves, "One", "").await.assert_redirect();
    let default = term(CATEGORY, "Uncategorized").await?;
    for (number, slug) in ["uncategorized", "anything-else"].into_iter().enumerate() {
        db::table("content_terms")
            .filter(col("tag_id").eq(default))
            .update(values! { default_of: None::<String>, slug: slug })
            .await?;
        let title = format!("After {number}");
        typed(&app, &eves, &title, "").await.assert_redirect();
        assert_eq!(terms_called(CATEGORY, "Uncategorized").await?, [default], "{slug}");
        assert_eq!(carried(titled(&title).await?.id).await?, [default], "{slug}");
    }

    Ok(())
}

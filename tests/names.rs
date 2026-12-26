//! What a name is: what somebody typed, without what nobody sees of it. Two people who write what looks the same write
//! the same, and nobody chooses for another how a name is written or where its page is.

mod common;

use common::*;
use laravel::db::{self, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status, TermKind, filed, find_term};
use serde_json::json;
use spatie_tags::{HasTags, Tags};

const TAG: &str = "content_tag";
const CATEGORY: &str = "content_category";

const ENGLAND: &str = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
const SCOTLAND: &str = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
const FAMILY: &str = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
const THREE_PEOPLE: &str = "\u{1f468}\u{1f469}\u{1f467}";
/// "Paint" with one character that isn't drawn behind each letter.
const fn between(character: char) -> [char; 10] {
    [
        'P', character, 'a', character, 'i', character, 'n', character, 't', character,
    ]
}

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
        // A flag of nobody's, with a text in place of whose it is.
        (
            "Vote\u{1f3f4}\u{e0068}\u{e0069}\u{e0076}\u{e0065}\u{e0073}\u{e007f}",
            "Vote\u{1f3f4}",
            "voteblack-flag",
        ),
        // The joiners and the selectors of a form do nothing behind a letter that has no other form.
        (&*String::from_iter(between('\u{200c}')), "Paint", "paint"),
        ("Ro\u{200d}ck", "Rock", "rock"),
        ("J\u{e0100}a\u{e013f}z\u{fe0f}z\u{fe00}", "Jazz", "jazz"),
        ("Bl\u{e0148}ue\u{e01ef}s", "Blues", "blues"),
        // A form its script doesn't have.
        ("北\u{fe03}京\u{fe0d}", "北京", "bei-jing"),
        ("က\u{fe01}ခ\u{fe0d}", "ကခ", "kkh"),
        ("Ta\u{640}ble", "Table", "table"),
        ("Clim\u{34f}ate", "Climate", "climate"),
        ("C\u{fe0f}++", "C++", "c"),
        ("Mu\u{180e}s\u{115f}i\u{1160}c", "Music", "music"),
        ("Far        away", "Far away", "far-away"),
        ("Wide\u{a0}\u{2003} \u{2800}open", "Wide\u{a0}open", "wide-open"),
        ("Dots\u{2800}", "Dots", "dots"),
    ]
    .into_iter()
    .enumerate()
    {
        let title = format!("Draft {number}");
        let draft = [("title", &*title), ("status", "draft"), ("tags", planted)];
        let sent = add(&app, &cys, "posts", &draft).await;
        let said = errors(&app, &sent, "/admin/posts/new").await;
        // What turns a text round is no part of any field's.
        if planted.contains(['\u{202e}', '\u{2066}']) {
            assert!(said["tags"].is_string(), "{planted:?}: {said}");
        } else {
            assert_eq!(said, json!({}), "{planted:?}");
            let first = names_on(titled(&title).await?.id).await?;
            assert_eq!(first, [plain], "{planted:?} as it is kept");
        }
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

/// What has a character written otherwise is kept, and there may be many of them in a name: so few that nothing can be
/// read out of them, whichever script they stand in.
#[laravel::test(app = create)]
async fn a_name_has_no_room_for_a_text_that_nobody_sees(app: Application) -> laravel::Result<()> {
    account_as("Cy", "contributor").await?;
    account_as("Eve", "editor").await?;
    let (cys, eves) = (enter(&app, "Cy").await, enter(&app, "Eve").await);
    let behind = |of: &str, marks: &[char]| -> String {
        let marks = marks.iter().cycle();
        of.chars()
            .zip(marks)
            .flat_map(|(letter, mark)| [letter, *mark])
            .collect()
    };
    for (number, (plain, marks, at_most)) in [
        (
            "北京旅行攻略北京旅行攻略北京旅行攻略",
            &['\u{e0125}', '\u{e0100}', '\u{e013f}'][..],
            2,
        ),
        ("北京旅行攻略北京旅行攻略北京旅行攻略二", &['\u{fe00}', '\u{fe01}'], 8),
        ("ကခဂဃငစဆဇညဋဌဍဎဏတ", &['\u{fe00}'], 8),
        ("محمدمحمدمحمدمحمد", &['\u{200d}', '\u{200c}'], 8),
        ("सससससससससससस", &['\u{200c}'], 8),
        ("🍕🍔🍟🌭🍿🧂🥓🥚🍳🧇🥞🧈", &['\u{fe0f}', '\u{200d}', '\u{fe0e}'], 8),
        ("سلامسلامسلامسلام", &['\u{640}'], 8),
    ]
    .into_iter()
    .enumerate()
    {
        let (planted, title) = (behind(plain, marks), format!("Draft {number}"));
        let draft = [("title", &*title), ("status", "draft"), ("tags", &planted)];
        add(&app, &cys, "posts", &draft).await.assert_redirect();
        let title = format!("Post {number}");
        typed(&app, &eves, &title, plain).await.assert_redirect();
        let shown = names_on(titled(&title).await?.id).await?;
        let hidden = shown
            .concat()
            .chars()
            .filter(|character| marks.contains(character))
            .count();
        assert_eq!(
            shown.concat().chars().count(),
            plain.chars().count() + hidden,
            "{shown:?}"
        );
        assert!((1..=at_most).contains(&hidden), "{plain} has {hidden}");
    }

    Ok(())
}

/// Where a character that isn't drawn makes another word or another picture of what is, it stays.
#[laravel::test(app = create)]
async fn what_makes_another_picture_makes_another_name(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for title in ["Flags", "Flags again"] {
        typed(&app, &eves, title, &[ENGLAND, SCOTLAND].join(", "))
            .await
            .assert_redirect();
        let mut there = names_on(titled(title).await?.id).await?;
        there.sort();
        assert_eq!(there, [ENGLAND, SCOTLAND], "{title}");
    }
    let slugs = db::table("content_terms").order_by(col("slug").asc());
    assert_eq!(
        slugs.pluck::<String>("slug").await?,
        ["black-flag", "black-flag-2", "uncategorized"]
    );
    // What is only written otherwise stays as it was written, and is the same name: a letter that isn't joined to the
    // next in Persian and is in Sinhala, a family and its three people, a sign in colours, a character in another of
    // its forms.
    for (number, (written, without)) in [
        ("\u{645}\u{6cc}\u{200c}\u{634}\u{648}\u{62f}", '\u{200c}'),
        ("\u{dc1}\u{dca}\u{200d}\u{dbb}\u{dd3}", '\u{200d}'),
        (FAMILY, '\u{200d}'),
        ("\u{2600}\u{fe0f}", '\u{fe0f}'),
        ("1\u{fe0f}\u{20e3}", '\u{fe0f}'),
        ("\u{8fbb}\u{e0100}", '\u{e0100}'),
        // One picture of two, the first of them in colours: a heart on fire, a flag.
        ("\u{2764}\u{fe0f}\u{200d}\u{1f525}", '\u{200d}'),
        ("\u{1f3f3}\u{fe0f}\u{200d}\u{1f308}", '\u{200d}'),
        ("\u{1820}\u{180b}\u{182d}", '\u{180b}'),
        // The last letter of a Mongolian word that stands apart from it, and an Old Korean syllable that begins with
        // none.
        ("\u{182a}\u{1822}\u{182d}\u{180e}\u{1821}", '\u{180e}'),
        ("\u{115f}\u{1161}\u{11ab}", '\u{115f}'),
        ("\u{1100}\u{1160}\u{11ab}", '\u{1160}'),
        // Two that nobody draws as one look the same whether or not they are joined.
        ("\u{26bd}\u{200d}\u{26be}", '\u{200d}'),
    ]
    .into_iter()
    .enumerate()
    {
        let title = format!("Written {number}");
        typed(&app, &eves, &title, written).await.assert_redirect();
        assert_eq!(names_on(titled(&title).await?.id).await?, [written]);
        let title = format!("Written {number} again");
        typed(&app, &eves, &title, &written.replace(without, ""))
            .await
            .assert_redirect();
        assert_eq!(names_on(titled(&title).await?.id).await?, [written], "{written:?}");
    }
    assert_eq!(terms_called(TAG, THREE_PEOPLE).await?, [0_i64; 0]);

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
        "\u{640}\u{640}",
        "\u{e0068}\u{e007f}",
        "\u{1d159}",
        "\u{13441}",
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

/// Names that make one address have it with a number behind it. Past the last number a name has one that only it can
/// have, so two people who type it in the same moment are held apart by the index as before.
#[laravel::test(app = create)]
async fn a_name_past_the_numbers_has_an_address_of_its_own(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    let of_one_address: Vec<String> = ["e", "é", "è", "ê", "ë"]
        .iter()
        .flat_map(|a| ["e", "é", "è", "ê", "ë"].map(|b| format!("Z{a}{b}d")))
        .collect();
    for name in &of_one_address[..21] {
        Tags::new("en")?.create(json!({ "en": name }), Some(TAG)).await?;
    }
    let slug_of = async |name: &str| {
        let row = db::table("content_terms").filter(col("tag_id").eq(term(TAG, name).await?));
        row.value::<String>("slug").await.map(|slug| slug.expect("its row"))
    };
    let is_its_own = |slug: &str| slug.len() == "zeed-".len() + 13 && slug.starts_with("zeed-");
    let last = &of_one_address[21];
    let add_it = async || {
        add(&app, &eves, "tags", &[("name", last)]).await.assert_redirect();
    };
    add_it().await;
    let had = slug_of(last).await?;
    assert!(is_its_own(&had), "{had}");
    // Nobody can tell which one it will be, and have it first.
    let digest = <sha2::Sha256 as sha2::Digest>::digest(last.to_lowercase().as_bytes());
    let told: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_ne!(had, format!("zeed-{}", &told[..13]));
    // It is the name's and not the moment's.
    db::table("tags")
        .filter(col("id").eq(term(TAG, last).await?))
        .delete()
        .await?;
    app.command("content:mend-tags --forget").await.assert_exit_code(0);
    add_it().await;
    assert_eq!(slug_of(last).await?, had);
    // One that was given it and is called something else now is in nobody's way.
    let renamed = json!({ "en": "Another" }).to_string();
    let row = db::table("tags").filter(col("id").eq(term(TAG, last).await?));
    row.update(values! { name: renamed }).await?;
    app.command("content:mend-tags").await.assert_exit_code(0);
    add_it().await;
    let now = slug_of(last).await?;
    assert!(now.starts_with("zeed-") && now != had, "{now}");

    Ok(())
}

/// An import deletes a category without looking after foreign keys and begins the numbers anew. The next one the
/// application makes has that number, and nothing else of the one that is gone. This package makes none with such a
/// number: a backup that is being put back looks the same.
#[laravel::test(app = create)]
async fn a_number_that_is_given_again_brings_nothing_with_it(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        // As a superuser of PostgreSQL's and any user of MySQL's may, for a session: `on_a_server` has it.
        return Ok(());
    }
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(&app, "Eve").await;
    for theirs in [true, false] {
        // The one that is under it is there first: the numbers go on behind the last.
        let under = add_category(&app, &eves, "Under it", None).await?;
        let rust = [("name", "Rust"), ("description", "About Rust")];
        add(&app, &eves, "categories", &rust).await.assert_redirect();
        let rust = term(CATEGORY, "Rust").await?;
        db::table("content_terms")
            .filter(col("tag_id").eq(under))
            .update(values! { parent_id: rust })
            .await?;
        let post = plant(
            Kind::Post,
            &eve,
            "Of Rust",
            Status::Draft,
            moment("2026-12-22T10:00:00Z"),
        )
        .await?;
        post.taggable().attach(&[rust, under]).await?;
        db::query!("pragma foreign_keys = off").statement().await?;
        db::table("tags").filter(col("id").eq(rust)).delete().await?;
        db::query!("pragma foreign_keys = on").statement().await?;
        db::table("sqlite_sequence")
            .filter(col("name").eq("tags"))
            .update(values! { seq: rust - 1 })
            .await?;
        let made = if theirs {
            let made = Tags::new("en")?
                .create(json!({ "en": "Pottery" }), Some(CATEGORY))
                .await?
                .id;
            assert_eq!(made, rust, "it has the number of the one that is gone");
            made
        } else {
            refuses_the_number(&app, &eves, rust).await?;
            app.command("content:mend-tags --forget --most")
                .await
                .assert_exit_code(0);
            add(&app, &eves, "tags", &[("name", "Paint")]).await.assert_redirect();
            term(TAG, "Paint").await?
        };
        let under_it = db::table("content_terms").filter(col("parent_id").eq(rust));
        assert_eq!(under_it.count().await?, 0, "theirs: {theirs}, it has what was under it");
        // What Spatie's table says is on a post is on it. The command has taken it away before the other was made.
        let on_it = carried(post.id).await?;
        assert_eq!((on_it.contains(&rust), on_it.contains(&under)), (theirs, true));
        let slug = if theirs { "pottery" } else { "paint" };
        let row = db::table("content_terms").filter(col("tag_id").eq(made));
        assert_eq!(row.clone().value::<String>("slug").await?.as_deref(), Some(slug));
        assert_eq!(row.value::<String>("description").await?.as_deref(), Some(""));
        assert!(find_term(TermKind::Tag, "rust").await?.is_none() || !theirs);
        db::table("tags")
            .filter(col("id").is_in([made, under]))
            .delete()
            .await?;
    }

    Ok(())
}

/// The default category has lost its mark, to a backup put back by half or to a query. It is that one again, whatever
/// its address or its name is by now, and no second is made beside it.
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
    // Its whole row is gone, and it is a category like one that a query wrote.
    db::table("content_terms")
        .filter(col("tag_id").eq(default))
        .delete()
        .await?;
    typed(&app, &eves, "After all", "").await.assert_redirect();
    assert_eq!(terms_called(CATEGORY, "Uncategorized").await?, [default]);
    assert_eq!(carried(titled("After all").await?.id).await?, [default]);

    Ok(())
}

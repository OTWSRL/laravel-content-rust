//! Rows this version doesn't know: what something else wrote into the table in a shape the
//! package never writes. A date that is missing or can't be read, a published row without the
//! slug the public finds it by, and on SQLite, where a column takes anything, a date in another
//! spelling and a value of another kind.
//!
//! The rule is one for all of them, whatever it is that can't be read. Such a
//! row is an error at no door. It is public nowhere, it is in no answer given to someone who
//! isn't shown other people's entries (not a row, a count, a month or a search's total), and
//! whoever edits other people's entries is shown it as a draft, opens it, and by saving it or
//! moving it to the Trash makes it a row this version knows.

mod common;

use common::*;
use laravel::db::{self, AssertSqlSafe, col, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status, TABLE, find_published, published};
use serde_json::{Value, json};

const NOW: &str = "2026-12-22T10:00:00Z";

/// One shape of row: a column, and what is written into it, as SQL.
struct Shape {
    column: &'static str,
    value: &'static str,
    /// Whether moving the row to the Trash is enough to make it one this version knows. It isn't
    /// for a value of the wrong kind in a column the Trash doesn't write.
    trash_mends: bool,
}

const fn date(column: &'static str, value: &'static str) -> Shape {
    Shape {
        column,
        value,
        trash_mends: true,
    }
}

const fn kind_of_value(column: &'static str, value: &'static str) -> Shape {
    Shape {
        column,
        value,
        trash_mends: false,
    }
}

const DATES: [&str; 3] = ["published_at", "created_at", "updated_at"];

/// Every shape such a row can have, in every column it can stand in.
fn shapes() -> Vec<Shape> {
    let mut shapes = vec![
        // On every database: no date at all where the table allows it, and a published row
        // without its public slug.
        date("created_at", "NULL"),
        date("updated_at", "NULL"),
        date("public_slug", "NULL"),
    ];
    let dates: &[&str] = match driver().as_str() {
        "postgres" => &[
            "'infinity'",
            "'-infinity'",
            "'294276-01-01'",
            "'4713-01-01 BC'",
            "'10000-01-01'",
            "'9999-12-31 23:59:59'",
            "'9999-12-30 00:00:00.000001'",
            "'0999-12-31 23:59:59.999999'",
            "'0001-01-01'",
        ],
        "sqlite" => &[
            "''",
            "' 2026-12-01T00:00:00+00:00'",
            "'2026-12-01T00:00:00+00:00 '",
            "2461376.5",
            "1796083200",
            "'1796083200'",
            "'not a date'",
            "'NULL'",
            "x'0001'",
            // The bytes of a date as the framework spells it, kept as bytes and not as text.
            "x'323032362D31322D30315430303A30303A30302B30303A3030'",
            "'2026'",
            "'2026-12-01'",
            "'2026-12-01 00:00:00'",
            "'2026-12-01T00:00:00Z'",
            "'2026-12-01T00:00:00+01:00'",
            "'2026-12-01T00:00:00.1+00:00'",
            "'2026-12-01T00:00+00:00'",
            "'2026-13-01T00:00:00+00:00'",
            "'2026-02-30T00:00:00+00:00'",
            "'2026-12-01T25:00:00+00:00'",
            "'2026-12-01T00:61:00+00:00'",
            "'2026-12-01T00:00:60+00:00'",
            "'0999-12-31T23:59:59+00:00'",
            "'9999-12-31T00:00:00+00:00'",
            "'0000-00-00T00:00:00+00:00'",
            "'-2026-12-01T00:00:00+00:00'",
            "'２０２６-12-01T00:00:00+00:00'",
        ],
        _ => &[
            "'0000-00-00 00:00:00'",
            "'9999-12-31 23:59:59'",
            "'9999-12-30 00:00:00.000001'",
            "'0999-12-31 23:59:59.999999'",
            "'0001-01-01 00:00:00'",
            "'2026-00-00 00:00:00'",
            "'2026-05-00 00:00:00'",
            "'2026-02-31 00:00:00'",
            "'2026-11-31 10:00:00'",
            "'2026-02-29 12:00:00'",
        ],
    };
    for column in DATES {
        shapes.extend(dates.iter().map(|value| date(column, value)));
    }
    if driver() == "sqlite" {
        // A column takes a value of any kind there.
        shapes.extend([
            kind_of_value("title", "x'00FF'"),
            kind_of_value("slug", "x'00FF'"),
            kind_of_value("body", "x'00FF'"),
            kind_of_value("excerpt", "x'00FF'"),
            kind_of_value("status", "x'00FF'"),
            kind_of_value("author_id", "'nobody'"),
            kind_of_value("author_id", "1.5"),
            kind_of_value("author_id", "x'00'"),
            kind_of_value("menu_order", "'first'"),
            kind_of_value("menu_order", "9223372036854775807"),
            kind_of_value("month", "'December'"),
            kind_of_value("month", "9223372036854775807"),
            kind_of_value("parent_id", "'top'"),
            kind_of_value("featured_media", "'hills.png'"),
            kind_of_value("featured_media", "1.5"),
            kind_of_value("public_slug", "x'00FF'"),
            kind_of_value("trashed_status", "x'00FF'"),
        ]);
    }

    shapes
}

/// Writes `shape` into the row `id`, past the model, as something else would.
async fn write(shape: &Shape, id: i64) -> laravel::Result<()> {
    // Written by the test from the list above: nothing here was typed by anyone.
    let value = db::raw!(AssertSqlSafe(shape.value.to_owned()));
    let row = db::table(TABLE).filter(col("id").eq(id));
    match shape.column {
        "published_at" => row.update(values! { published_at: value }).await?,
        "created_at" => row.update(values! { created_at: value }).await?,
        "updated_at" => row.update(values! { updated_at: value }).await?,
        "public_slug" => row.update(values! { public_slug: value }).await?,
        "title" => row.update(values! { title: value }).await?,
        "slug" => row.update(values! { slug: value }).await?,
        "body" => row.update(values! { body: value }).await?,
        "excerpt" => row.update(values! { excerpt: value }).await?,
        "status" => row.update(values! { status: value }).await?,
        "author_id" => row.update(values! { author_id: value }).await?,
        "menu_order" => row.update(values! { menu_order: value }).await?,
        "month" => row.update(values! { month: value }).await?,
        "parent_id" => row.update(values! { parent_id: value }).await?,
        "featured_media" => row.update(values! { featured_media: value }).await?,
        "trashed_status" => row.update(values! { trashed_status: value }).await?,
        other => panic!("no such column: {other}"),
    };

    Ok(())
}

/// The plain list carries every view's count and every month; a view and a search each have
/// their own rows and total.
const LISTS: [&str; 3] = ["", "?view=publish", "?s=Planted"];

/// Everything a list tells a person: its rows, its total, its views' counts and its months.
async fn told(app: &Application, session: &TestResponse, screen: &str) -> Value {
    let mut all = Vec::new();
    for query in LISTS {
        let answer = visit(app, session, &format!("/admin/{screen}{query}")).await;
        assert_eq!(answer.status(), 200, "{screen}{query}");
        let list = answer.json()["props"].clone();
        all.push(json!({
            "query": query,
            "titles": titles(&list),
            "total": list["shown"]["total"],
            "views": list["resource"]["views"],
            "filters": list["resource"]["filters"],
        }));
    }

    Value::Array(all)
}

/// Whether a list's row is the entry `id`: the admin sends a row's key as text.
fn is_row(row: &Value, id: i64) -> bool {
    row["id"]
        .as_str()
        .map_or_else(|| row["id"].as_i64() == Some(id), |key| key.parse() == Ok(id))
}

/// What the site is handed, by both of its functions, and how many it counts. Without the bodies it is the same entries,
/// and so is a first page that has place for all of them, which PostgreSQL is asked for in other words.
async fn site(kind: Kind) -> laravel::Result<(Vec<String>, u64)> {
    let entries = published(kind).get().await?;
    let keys: Vec<i64> = entries.iter().map(|entry| entry.id).collect();
    assert!(keys.len() <= 20, "a first page has no place for {}", keys.len());
    for in_brief in [
        published(kind).in_brief().await?,
        published(kind).limit(20).in_brief().await?,
    ] {
        assert_eq!(in_brief.iter().map(|entry| entry.id).collect::<Vec<_>>(), keys);
    }

    Ok((
        entries.into_iter().map(|entry| entry.title).collect(),
        published(kind).count().await?,
    ))
}

/// Plants one row of each shape in turn, as a post that was public a moment before, and asks
/// every door.
async fn every_door_for(app: &Application, kind: Kind, screen: &str) -> laravel::Result<usize> {
    app.travel_to(moment(NOW));
    let people = people().await?;
    let art = &people.author;
    let at = moment("2026-12-01T00:00:00Z");
    plant(kind, art, "Real", Status::Publish, at).await?;
    let (eves, arts, cys) = (enter(app, "Eve").await, enter(app, "Art").await, enter(app, "Cy").await);
    // Pages are an editor's: for them the two who aren't shown other people's entries are two
    // roles made for the test.
    let (arts, cys) = if kind == Kind::Page {
        role_with(
            "page_author",
            &[
                "access_admin",
                "edit_pages",
                "publish_pages",
                "edit_published_pages",
                "delete_pages",
                "delete_published_pages",
            ],
        )
        .await?;
        role_with("page_contributor", &["access_admin", "edit_pages", "delete_pages"]).await?;
        account_as("Pat", "page_author").await?;
        account_as("Con", "page_contributor").await?;
        (enter(app, "Pat").await, enter(app, "Con").await)
    } else {
        (arts, cys)
    };
    if matches!(driver().as_str(), "mysql" | "mariadb") {
        // A date with no day, and a day its month doesn't have, are stored only where the
        // server isn't told to refuse them.
        db::query!("SET SESSION sql_mode = 'ALLOW_INVALID_DATES'")
            .statement()
            .await?;
    }

    let shapes = shapes();
    for (number, shape) in shapes.iter().enumerate() {
        let what = format!("{} = {} ({screen})", shape.column, shape.value);
        let title = format!("Planted {number}");
        let slug = format!("planted-{number}");
        let before = (told(app, &arts, screen).await, told(app, &cys, screen).await);
        let editors = told(app, &eves, screen).await;
        let on_site = site(kind).await?;
        let entry = plant(kind, art, &title, Status::Publish, at).await?;
        let id = entry.id;
        // The control: as planted, it is public.
        assert_eq!(site(kind).await?.1, on_site.1 + 1, "{what}: public as planted");
        write(shape, id).await?;
        let stored: i64 = db::table(TABLE)
            .filter(col("id").eq(id))
            .count()
            .await?
            .try_into()
            .unwrap();
        assert_eq!(stored, 1, "{what}: the row is there");

        // The site: handed nothing of it, counted nowhere, and no error.
        assert_eq!(site(kind).await?, on_site, "{what}");
        assert!(find_published(kind, &slug).await?.is_none(), "{what}");
        // Whoever isn't shown other people's entries, its own author included, is told what
        // they were told before it was there: every list, count, month and search.
        assert_eq!(told(app, &arts, screen).await, before.0, "{what}: its author");
        assert_eq!(told(app, &cys, screen).await, before.1, "{what}: a contributor");
        let edit = format!("/admin/{screen}/{id}/edit");
        for session in [&arts, &cys] {
            visit(app, session, &edit).await.assert_not_found();
            let answer = bulk(app, session, screen, "trash", &[id]).await;
            answer.assert_redirect();
            let said = notice(app, &answer, &format!("/admin/{screen}")).await;
            assert_eq!(said["kind"], "error", "{what}: {said}");
            save(app, session, screen, id, &[("title", "Mine now"), ("status", "draft")])
                .await
                .assert_not_found();
        }
        // Whoever edits other people's is shown it, as a draft, in every list it belongs in.
        let drafts = page(app, &eves, &format!("/admin/{screen}?view=draft")).await;
        let row = drafts["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| is_row(row, id))
            .unwrap_or_else(|| panic!("{what}: not among the drafts: {drafts}"));
        let cell = row["cells"]["date"].as_str().unwrap_or_default();
        assert!(cell.starts_with("Draft"), "{what}: {cell}");
        assert_eq!(
            [&row["locked"], &row["closed"], &row["without"]],
            [&Value::Null; 3],
            "{what}: open to the editor: {row}"
        );
        // And in no other view: the counts say so, and each view's rows are its count.
        let (counted, was) = (counts(&drafts), &editors[0]["views"]);
        for (place, view) in ["publish", "future", "draft", "pending", "trash"]
            .into_iter()
            .enumerate()
        {
            let more = u64::from(view == "draft");
            assert_eq!(
                Some(counted[view]),
                was[place]["count"].as_u64().map(|count| count + more),
                "{what}: {view}"
            );
        }
        if kind == Kind::Page {
            // The parent picker, which reads every page, opens too.
            visit(app, &eves, "/admin/pages/new").await.assert_ok();
        }
        let form = page(app, &eves, &edit).await;
        assert_eq!(form["values"]["status"], "draft", "{what}");

        if shape.trash_mends && number % 2 == 1 {
            // Moved to the Trash, it is a row this version knows, and can be deleted for good.
            bulk(app, &eves, screen, "trash", &[id]).await.assert_redirect();
            let trash = page(app, &eves, &format!("/admin/{screen}?view=trash")).await;
            assert!(
                trash["rows"].as_array().unwrap().iter().any(|row| is_row(row, id)),
                "{what}: in the Trash: {trash}"
            );
            let answer = bulk(app, &eves, screen, "delete", &[id]).await;
            let said = notice(app, &answer, &format!("/admin/{screen}")).await;
            assert_eq!(said["kind"], "success", "{what}: {said}");
            assert_eq!(db::table(TABLE).filter(col("id").eq(id)).count().await?, 0, "{what}");
        } else {
            // Saved from its form, it is a row this version knows: published, and out.
            let saved = save(
                app,
                &eves,
                screen,
                id,
                &[("title", &title), ("slug", &slug), ("status", "publish")],
            )
            .await;
            saved.assert_redirect_to(&edit);
            assert_eq!(notice(app, &saved, &edit).await["kind"], "success", "{what}");
            let found = find_published(kind, &slug).await?;
            assert_eq!(
                found.map(|entry| entry.title),
                Some(title.clone()),
                "{what}: public once saved"
            );
            assert_eq!(site(kind).await?.1, on_site.1 + 1, "{what}");
            // And out of the way of the next shape.
            bulk(app, &eves, screen, "trash", &[id]).await.assert_redirect();
            bulk(app, &eves, screen, "delete", &[id]).await.assert_redirect();
        }
        assert_eq!(site(kind).await?, on_site, "{what}: as before");
    }

    Ok(shapes.len())
}

#[laravel::test(app = create)]
async fn a_post_that_cannot_be_read_is_an_error_at_no_door_and_a_draft_for_an_editor(
    app: Application,
) -> laravel::Result<()> {
    let shapes = every_door_for(&app, Kind::Post, "posts").await?;
    assert!(shapes >= 21, "{shapes} shapes were planted");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_page_that_cannot_be_read_is_an_error_at_no_door_and_a_draft_for_an_editor(
    app: Application,
) -> laravel::Result<()> {
    let shapes = every_door_for(&app, Kind::Page, "pages").await?;
    assert!(shapes >= 21, "{shapes} shapes were planted");

    Ok(())
}

/// A row with no date at all that can be read: the date it is published under and the date it
/// was last saved. The list has no date to show beside its status, and shows the status alone.
#[laravel::test(app = create)]
async fn a_row_with_no_date_that_can_be_read_is_listed_by_its_status_alone(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let entry = plant(
        Kind::Post,
        &eve,
        "Undated",
        Status::Publish,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    let unreadable = match driver().as_str() {
        "postgres" => "'infinity'",
        "sqlite" => "'never'",
        _ => {
            db::query!("SET SESSION sql_mode = 'ALLOW_INVALID_DATES'")
                .statement()
                .await?;
            "'0000-00-00 00:00:00'"
        }
    };
    write(&date("published_at", unreadable), entry.id).await?;
    write(&date("updated_at", "NULL"), entry.id).await?;

    let eves = enter(&app, "Eve").await;
    let list = page(&app, &eves, "/admin/posts").await;
    assert_eq!(titles(&list), ["Undated"]);
    assert_eq!(list["rows"][0]["cells"]["date"], "Draft");
    assert_eq!((counts(&list)["draft"], counts(&list)["publish"]), (1, 0));
    // With a date it was last saved on, that date is beside the status.
    write(
        &date(
            "updated_at",
            if driver() == "sqlite" {
                "'2026-12-02T08:30:00+00:00'"
            } else {
                "'2026-12-02 08:30:00'"
            },
        ),
        entry.id,
    )
    .await?;
    let list = page(&app, &eves, "/admin/posts").await;
    assert_eq!(
        list["rows"][0]["cells"]["date"],
        "Draft. Last Modified 2026/12/02 at 8:30 am"
    );

    Ok(())
}

/// The other side of the rule: what the framework itself writes is a row this version knows. A
/// date with no fraction of a second, and with one of three, six or nine digits, written into
/// each of the three dates as SQLite would hold it, leaves the entry public.
#[laravel::test(app = create)]
async fn every_spelling_the_framework_writes_is_a_date_this_version_reads(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let entry = plant(
        Kind::Post,
        &eve,
        "Written",
        Status::Publish,
        moment("2026-12-01T00:00:00Z"),
    )
    .await?;
    if driver() != "sqlite" {
        return Ok(());
    }
    for (number, spelling) in [
        "'2026-12-01T08:30:00+00:00'",
        "'2026-12-01T08:30:00.123+00:00'",
        "'2026-12-01T08:30:00.123456+00:00'",
        "'2026-12-01T08:30:00.123456789+00:00'",
        "'1000-01-01T00:00:00+00:00'",
    ]
    .into_iter()
    .enumerate()
    {
        for column in DATES {
            write(&date(column, spelling), entry.id).await?;
            assert_eq!(
                site(Kind::Post).await?,
                (vec!["Written".to_owned()], 1),
                "{column} = {spelling}"
            );
            assert!(
                find_published(Kind::Post, "written").await?.is_some(),
                "{column} = {spelling} ({number})"
            );
        }
    }

    Ok(())
}

/// A small generator of numbers, the same on every run: the inputs below are not ones anybody
/// chose, and a failure can be run again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        // Knuth's multiplier, and the high bits.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.roll() % bound
    }
}

/// Dates nobody chose. Five hundred moments from the whole range an entry's date may lie in,
/// with every length of fraction the framework writes, are each handed out, and in the order of
/// the moments: on SQLite that order is the order of their texts, which is what the one spelling
/// is for.
///
/// Then, on SQLite, three thousand texts made by breaking such dates at random (a character
/// changed, dropped, doubled or added, at three lengths up to a megabyte) are written into the
/// date. Whatever the text, nothing fails: the site's functions answer, every row the database
/// calls one this version knows is one the model reads, and an editor's list opens.
#[laravel::test(app = create)]
async fn dates_nobody_chose_are_read_in_order_or_are_rows_this_version_does_not_know(
    app: Application,
) -> laravel::Result<()> {
    let eve = account_as("Eve", "editor").await?;
    let mut dice = Dice(20_261_222);
    let (first, last) = (moment("1000-01-01T00:00:00Z"), moment("9999-12-30T00:00:00Z"));
    let span = u64::try_from(last.as_second() - first.as_second()).unwrap();
    let mut moments = vec![
        first,
        last,
        moment("2026-12-22T10:00:00Z"),
        moment("2026-12-22T10:00:00.5Z"),
    ];
    while moments.len() < 500 {
        let second = first.as_second() + i64::try_from(dice.below(span)).unwrap();
        // No fraction, or one of milliseconds, of microseconds.
        let nanos = match dice.below(3) {
            0 => 0,
            1 => dice.below(1_000) * 1_000_000,
            _ => dice.below(1_000_000) * 1_000,
        };
        moments.push(laravel::time::Timestamp::new(second, i32::try_from(nanos).unwrap()).unwrap());
    }
    moments.sort();
    moments.dedup();
    for (number, at) in moments.iter().enumerate() {
        plant(Kind::Post, &eve, &format!("At {number}"), Status::Publish, *at).await?;
    }
    // As late as a test's clock goes: every date before then has come, and the later ones,
    // which reach to the last day an entry's date may be, have not.
    let late = moment("2500-01-01T00:00:00Z");
    app.travel_to(late);
    let handed: Vec<String> = published(Kind::Post)
        .get()
        .await?
        .into_iter()
        .map(|entry| entry.title)
        .collect();
    let due = moments.iter().filter(|at| **at <= late).count();
    assert!(due > 50 && moments.len() - due > 50, "{due} of {}", moments.len());
    let wanted: Vec<String> = (0..due).rev().map(|number| format!("At {number}")).collect();
    assert_eq!(handed, wanted, "every date that has come is read, newest first");
    // And at any moment between, exactly the ones before it.
    let from = moments
        .iter()
        .position(|at| *at > moment("1970-01-02T00:00:00Z"))
        .unwrap();
    for _ in 0..40 {
        let now = moments[from + usize::try_from(dice.below((due - from) as u64)).unwrap()];
        app.travel_to(now);
        let due = moments.iter().filter(|at| **at <= now).count() as u64;
        assert_eq!(published(Kind::Post).count().await?, due, "at {now}");
    }
    if driver() != "sqlite" {
        return Ok(());
    }

    app.travel_to(late);
    let ids: Vec<i64> = db::table(TABLE).order_by("id").pluck("id").await?;
    let mut broken = 0;
    for round in 0..3_000_u64 {
        let id = ids[usize::try_from(round).unwrap() % ids.len()];
        let at = moments[usize::try_from(dice.below(moments.len() as u64)).unwrap()];
        // The framework's own spelling of a moment, then broken.
        let mut text: Vec<char> = format!("{at:.6}").replace('Z', "+00:00").chars().collect();
        for _ in 0..=dice.below(3) {
            let place = usize::try_from(dice.below(text.len() as u64 + 1)).unwrap();
            let other = [
                '0', '9', '1', ':', '-', 'T', ' ', '+', '.', 'Z', '\'', 'é', '\u{0}', '%', '*', '[',
            ];
            let character = other[usize::try_from(dice.below(other.len() as u64)).unwrap()];
            match dice.below(4) {
                0 if place < text.len() => text[place] = character,
                1 if place < text.len() => {
                    text.remove(place);
                }
                2 if place < text.len() => text.insert(place, text[place]),
                _ => text.insert(place, character),
            }
        }
        // Three lengths: as it is, a thousand characters more, and a megabyte more.
        let tail = match round % 300 {
            0 => 1_000_000,
            n if n % 10 == 0 => 1_000,
            _ => 0,
        };
        text.extend(std::iter::repeat_n('7', tail));
        let text: String = text.into_iter().collect();
        let column = DATES[usize::try_from(round).unwrap() % 3];
        let row = db::table(TABLE).filter(col("id").eq(id));
        match column {
            "published_at" => row.update(values! { published_at: text }).await?,
            "created_at" => row.update(values! { created_at: text }).await?,
            _ => row.update(values! { updated_at: text }).await?,
        };
        broken += 1;
        if round % 250 == 249 {
            // Every row the database calls known is read by the model here, or this fails.
            let handed = published(Kind::Post).get().await?;
            assert!(handed.len() <= moments.len());
            assert_eq!(handed.len() as u64, published(Kind::Post).count().await?);
        }
    }
    assert_eq!(broken, 3_000);
    let started = std::time::Instant::now();
    let handed = published(Kind::Post).get().await?;
    assert_eq!(handed.len() as u64, published(Kind::Post).count().await?);
    assert!(
        handed.len() < moments.len(),
        "some of the broken dates are rows this version doesn't know"
    );
    let eves = enter(&app, "Eve").await;
    for query in ["", "?view=draft", "?view=publish", "?s=At", "?sort=date"] {
        visit(&app, &eves, &format!("/admin/posts{query}")).await.assert_ok();
    }
    // With megabytes of text in the dates of ten rows, six readings of the table take a moment.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );

    Ok(())
}

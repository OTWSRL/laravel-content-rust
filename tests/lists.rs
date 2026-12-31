//! The list: its views and their counts, the search, the order, the month filter, and what
//! each person is shown of other people's entries.

mod common;

use common::*;
use laravel::model::update;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::json;

const NOW: &str = "2026-12-22T10:00:00Z";

/// Eve, an editor, has entries in every state; Art, an author, and Cy, a contributor, have a
/// few of their own.
async fn library() -> laravel::Result<People> {
    let people = people().await?;
    let (eve, art, cy) = (&people.editor, &people.author, &people.contributor);
    for (author, title, status, at) in [
        (eve, "Banana bread", Status::Publish, "2026-12-10T08:00:00Z"),
        (eve, "Apple pie", Status::Publish, "2026-11-03T08:00:00Z"),
        (eve, "Cherry tart", Status::Publish, "2027-01-05T08:00:00Z"),
        (eve, "Date squares", Status::Draft, "2026-12-21T08:00:00Z"),
        (eve, "Elderflower fizz", Status::Pending, "2026-12-20T08:00:00Z"),
        (eve, "Fig rolls", Status::Publish, "2026-10-01T08:00:00Z"),
        (art, "Ginger snaps", Status::Publish, "2026-12-15T08:00:00Z"),
        (art, "Honey cake", Status::Draft, "2026-12-18T08:00:00Z"),
        (cy, "Iced buns", Status::Draft, "2026-12-19T08:00:00Z"),
        (cy, "Jam tarts", Status::Publish, "2026-11-20T08:00:00Z"),
    ] {
        plant(Kind::Post, author, title, status, moment(at)).await?;
    }
    let mut trashed = titled("Fig rolls").await?;
    update!(trashed {
        status: Status::Trash,
        trashed_status: Status::Publish
    })
    .await?;
    plant(
        Kind::Page,
        eve,
        "Kitchen notes",
        Status::Publish,
        moment("2026-12-01T08:00:00Z"),
    )
    .await?;

    Ok(people)
}

#[laravel::test(app = create)]
async fn the_views_hold_what_their_counts_say(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    library().await?;
    let eves = enter(&app, "Eve").await;

    // Newest first, the Trash left out, and no page among the posts.
    let all = page(&app, &eves, "/admin/posts").await;
    assert_eq!(
        titles(&all),
        [
            "Cherry tart",
            "Date squares",
            "Elderflower fizz",
            "Iced buns",
            "Honey cake",
            "Ginger snaps",
            "Banana bread",
            "Jam tarts",
            "Apple pie"
        ]
    );
    assert_eq!(all["shown"]["total"], 9);
    assert_eq!(
        all["resource"]["views"],
        json!([
            { "key": "publish", "label": "Published", "count": 4 },
            { "key": "future", "label": "Scheduled", "count": 1 },
            { "key": "draft", "label": "Drafts", "count": 3 },
            { "key": "pending", "label": "Pending", "count": 1 },
            { "key": "trash", "label": "Trash", "count": 1 },
        ])
    );
    for (view, rows) in [
        (
            "publish",
            vec!["Ginger snaps", "Banana bread", "Jam tarts", "Apple pie"],
        ),
        ("future", vec!["Cherry tart"]),
        ("draft", vec!["Date squares", "Iced buns", "Honey cake"]),
        ("pending", vec!["Elderflower fizz"]),
        ("trash", vec!["Fig rolls"]),
    ] {
        let shown = page(&app, &eves, &format!("/admin/posts?view={view}")).await;
        assert_eq!(titles(&shown), rows, "{view}");
        assert_eq!(shown["shown"]["total"], rows.len(), "{view}");
        assert_eq!(counts(&shown)[view], rows.len() as u64, "{view}");
    }
    // A view the screen doesn't have is the whole list.
    assert_eq!(titles(&page(&app, &eves, "/admin/posts?view=private").await).len(), 9);

    // What each row says: the author's name, and the date with the status in words.
    let cells = |title: &str| -> serde_json::Value {
        all["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["cells"]["title"] == title)
            .unwrap()["cells"]
            .clone()
    };
    assert_eq!(
        cells("Ginger snaps"),
        json!({
            "title": "Ginger snaps", "author": "Art", "categories": "—", "tags": "—",
            "date": "Published 2026/12/15 at 8:00 am"
        })
    );
    assert_eq!(cells("Cherry tart")["date"], "Scheduled 2027/01/05 at 8:00 am");
    assert_eq!(
        cells("Date squares")["date"],
        "Draft. Last Modified 2026/12/22 at 10:00 am"
    );
    assert_eq!(
        cells("Elderflower fizz")["date"],
        "Pending Review. Last Modified 2026/12/22 at 10:00 am"
    );
    assert_eq!(cells("Iced buns")["author"], "Cy");
    let trash = page(&app, &eves, "/admin/posts?view=trash").await;
    assert_eq!(
        trash["rows"][0]["cells"]["date"],
        "Trash. Last Modified 2026/12/22 at 10:00 am"
    );
    // The pages have a list of their own.
    assert_eq!(titles(&page(&app, &eves, "/admin/pages").await), ["Kitchen notes"]);

    Ok(())
}

/// "Date" begins with the latest, as in WordPress. The posts stand by it already, so their first click turns them round.
#[laravel::test(app = create)]
async fn the_date_begins_with_the_latest_and_the_posts_open_by_it(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    library().await?;
    let eves = enter(&app, "Eve").await;
    let column = |shown: &serde_json::Value, key: &str| -> serde_json::Value {
        let columns = shown["resource"]["columns"].as_array().unwrap();
        columns.iter().find(|column| column["key"] == key).unwrap().clone()
    };
    let sorts = |key: &str, label: &str| json!({ "key": key, "label": label, "sortable": true, "numeric": false });

    let posts = page(&app, &eves, "/admin/posts").await;
    let mut date = sorts("date", "Date");
    date["highest_first"] = true.into();
    let pages = page(&app, &eves, "/admin/pages").await;
    assert_eq!(column(&pages, "date"), date, "the pages stand as a tree");
    date["opens_sorted"] = true.into();
    assert_eq!(column(&posts, "date"), date);
    for shown in [&posts, &pages] {
        assert_eq!(column(shown, "title"), sorts("title", "Title"));
    }

    // What the header says is so in each view, and for a search.
    for narrowed in ["", "view=publish&", "view=draft&", "view=trash&", "s=a&"] {
        let as_opened = titles(&page(&app, &eves, &format!("/admin/posts?{narrowed}")).await);
        let by_date = page(&app, &eves, &format!("/admin/posts?{narrowed}orderby=date&order=desc")).await;
        assert!(!as_opened.is_empty(), "{narrowed}");
        assert_eq!(as_opened, titles(&by_date), "{narrowed}");
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn the_list_is_searched_sorted_and_narrowed_by_month(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    library().await?;
    let eves = enter(&app, "Eve").await;
    let listed = async |query: &str| -> serde_json::Value { page(&app, &eves, &format!("/admin/posts?{query}")).await };

    // The search is by title, whatever the capitals, within the view and the month chosen.
    assert_eq!(titles(&listed("s=tart").await), ["Cherry tart", "Jam tarts"]);
    assert_eq!(titles(&listed("s=TART").await), ["Cherry tart", "Jam tarts"]);
    assert_eq!(listed("s=tart").await["shown"]["total"], 2);
    assert_eq!(titles(&listed("s=tart&view=publish").await), ["Jam tarts"]);
    assert_eq!(
        titles(&listed("s=fig").await),
        Vec::<String>::new(),
        "the Trash is not in All"
    );
    assert_eq!(titles(&listed("s=fig&view=trash").await), ["Fig rolls"]);
    // It reads no body, and a pattern's characters match only themselves.
    for nothing in ["%3Cp%3E", "%25", "_", "a%25e", "Kitchen"] {
        assert_eq!(
            titles(&listed(&format!("s={nothing}")).await),
            Vec::<String>::new(),
            "{nothing}"
        );
    }
    // The counts above the list stay those of the whole list.
    assert_eq!(counts(&listed("s=tart").await)["publish"], 4);

    // Sorted by title and by date, each way; anything else is the list's own order.
    assert_eq!(
        titles(&listed("orderby=title&order=asc").await)[..3],
        ["Apple pie", "Banana bread", "Cherry tart"]
    );
    assert_eq!(
        titles(&listed("orderby=title&order=desc").await)[..3],
        ["Jam tarts", "Iced buns", "Honey cake"]
    );
    assert_eq!(
        titles(&listed("orderby=date&order=asc").await)[..3],
        ["Apple pie", "Jam tarts", "Banana bread"]
    );
    assert_eq!(titles(&listed("orderby=date&order=desc").await)[0], "Cherry tart");
    assert_eq!(titles(&listed("orderby=author&order=asc").await)[0], "Cherry tart");
    assert_eq!(titles(&listed("orderby=body&order=asc").await)[0], "Cherry tart");

    // "All dates" offers the months there are entries in, newest first, the Trash's included.
    assert_eq!(
        listed("").await["resource"]["filters"],
        json!([{ "key": "month", "label": "All dates", "options": [
            ["2027-01", "January 2027"],
            ["2026-12", "December 2026"],
            ["2026-11", "November 2026"],
            ["2026-10", "October 2026"],
        ] }, { "key": "category", "label": "All Categories", "options": [] }])
    );
    let november = listed("filter[month]=2026-11").await;
    assert_eq!(titles(&november), ["Jam tarts", "Apple pie"]);
    assert_eq!(november["shown"]["total"], 2);
    assert_eq!(november["shown"]["filters"], json!({ "month": "2026-11" }));
    assert_eq!(
        titles(&listed("filter[month]=2026-12&view=draft").await),
        ["Date squares", "Iced buns", "Honey cake"]
    );
    assert_eq!(listed("filter[month]=2026-12&view=draft").await["shown"]["total"], 3);
    assert_eq!(titles(&listed("filter[month]=2026-11&s=apple").await), ["Apple pie"]);
    assert_eq!(titles(&listed("filter[month]=2026-10").await), Vec::<String>::new());
    assert_eq!(titles(&listed("filter[month]=2026-10&view=trash").await), ["Fig rolls"]);
    // A month the filter doesn't offer narrows nothing.
    for unknown in ["2025-01", "2026-13", "december", "2026-11%27%20or%201%3D1"] {
        assert_eq!(
            titles(&listed(&format!("filter[month]={unknown}")).await).len(),
            9,
            "{unknown}"
        );
    }

    Ok(())
}

/// Someone who may not edit other people's entries is shown their own, and what the public can
/// read anyway. Other people's drafts are in none of the rows, the counts, the months or the
/// search, and an entry that is shown and isn't theirs to open is shown shut.
#[laravel::test(app = create)]
async fn a_person_is_shown_only_what_is_theirs_to_read(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    library().await?;
    let (cys, arts) = (enter(&app, "Cy").await, enter(&app, "Art").await);

    let all = page(&app, &cys, "/admin/posts").await;
    assert_eq!(
        titles(&all),
        ["Iced buns", "Ginger snaps", "Banana bread", "Jam tarts", "Apple pie"]
    );
    assert_eq!(all["shown"]["total"], 5);
    // Cy's draft is open to him. His published piece and everyone else's are shut.
    assert_eq!(locked(&all), ["Ginger snaps", "Banana bread", "Jam tarts", "Apple pie"]);
    assert_eq!(unticked(&all), locked(&all));
    assert_eq!(
        counts(&all).into_iter().collect::<Vec<_>>(),
        [
            ("draft".to_owned(), 1),
            ("future".to_owned(), 0),
            ("pending".to_owned(), 0),
            ("publish".to_owned(), 4),
            ("trash".to_owned(), 0),
        ]
    );
    assert_eq!(
        all["resource"]["filters"][0]["options"],
        json!([["2026-12", "December 2026"], ["2026-11", "November 2026"]])
    );
    for (query, rows) in [
        ("view=draft", vec!["Iced buns"]),
        ("view=pending", vec![]),
        ("view=future", vec![]),
        ("view=trash", vec![]),
        // Titles that are there, and not his to read: nothing answers for them.
        ("s=Date", vec![]),
        ("s=Elderflower", vec![]),
        ("s=Cherry", vec![]),
        ("s=Honey", vec![]),
        ("s=Fig&view=trash", vec![]),
        ("s=e&view=draft", vec!["Iced buns"]),
        (
            "filter[month]=2027-01",
            vec!["Iced buns", "Ginger snaps", "Banana bread", "Jam tarts", "Apple pie"],
        ),
        (
            "orderby=title&order=asc",
            vec!["Apple pie", "Banana bread", "Ginger snaps", "Iced buns", "Jam tarts"],
        ),
    ] {
        let shown = page(&app, &cys, &format!("/admin/posts?{query}")).await;
        assert_eq!(titles(&shown), rows, "{query}");
        assert_eq!(shown["shown"]["total"], rows.len(), "{query}");
    }

    // An author is shown their own in every state, open; the rest as a contributor is.
    let all = page(&app, &arts, "/admin/posts").await;
    assert_eq!(
        titles(&all),
        ["Honey cake", "Ginger snaps", "Banana bread", "Jam tarts", "Apple pie"]
    );
    assert_eq!(locked(&all), ["Banana bread", "Jam tarts", "Apple pie"]);
    assert_eq!(unticked(&all), locked(&all));
    // When the scheduled entry's time has come, it is public, and so it is shown.
    app.travel_to(moment("2027-01-05T08:00:00Z"));
    let cys = enter(&app, "Cy").await;
    let all = page(&app, &cys, "/admin/posts").await;
    assert_eq!(titles(&all)[0], "Cherry tart");
    assert_eq!(counts(&all)["publish"], 5);

    Ok(())
}

/// The authors' names come in one query for the page, and an author who is gone leaves a dash.
#[laravel::test(app = create)]
async fn a_long_list_is_paged_and_an_author_who_is_gone_leaves_a_dash(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let gone = account_as("Gone", "author").await?;
    for number in 1..=24 {
        let at = moment("2026-12-01T00:00:00Z") + laravel::time::SignedDuration::from_hours(number);
        plant(Kind::Post, &eve, &format!("Entry {number:02}"), Status::Publish, at).await?;
    }
    plant(
        Kind::Post,
        &gone,
        "Orphan",
        Status::Publish,
        moment("2026-11-01T00:00:00Z"),
    )
    .await?;
    gone.delete().await?;
    let eves = enter(&app, "Eve").await;

    let first = page(&app, &eves, "/admin/posts").await;
    assert_eq!(titles(&first).len(), 20);
    assert_eq!(titles(&first)[0], "Entry 24");
    assert_eq!(
        (first["shown"]["total"].clone(), first["shown"]["pages"].clone()),
        (json!(25), json!(2))
    );
    let second = page(&app, &eves, "/admin/posts?paged=2").await;
    assert_eq!(
        titles(&second),
        ["Entry 04", "Entry 03", "Entry 02", "Entry 01", "Orphan"]
    );
    assert_eq!(second["rows"][4]["cells"]["author"], "—");
    // An editor still opens the orphan, and its form says the same.
    let orphan = titled("Orphan").await?;
    let form = page(&app, &eves, &format!("/admin/posts/{}/edit", orphan.id)).await;
    let author = form["fields"].as_array().unwrap().last().unwrap();
    assert_eq!(author["key"], "author_id");
    assert_eq!(author["options"], json!([[orphan.author_id.to_string(), "—"]]));
    // A page past the end leads back to the last one.
    visit(&app, &eves, "/admin/posts?paged=9")
        .await
        .assert_redirect_to("/admin/posts?paged=2");
    assert_eq!(Entry::query().count().await?, 25);

    Ok(())
}

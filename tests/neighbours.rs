//! The entry before one and the entry after it, and a list with the oldest first.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, values};
use laravel::model::update;
use laravel::testing::prelude::*;
use otwdesign_content::{Brief, Entry, Kind, Neighbours, Published, Status, TABLE, published};
use spatie_tags::HasTags;

const NOW: &str = "2026-12-22T10:00:00Z";
/// The moment twenty of the posts were published at.
const CROWDED: &str = "2026-12-10T12:00:00Z";

/// The statements that ran, without the marks each database puts around a name.
fn heard() -> impl Fn() -> Vec<String> {
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase().replace(['`', '"'], "");
        seen.lock().unwrap_or_else(PoisonError::into_inner).push(sql);
    });

    move || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner))
}

fn posts() -> Published {
    published(Kind::Post)
}

fn keys(neighbours: &Neighbours) -> (Option<i64>, Option<i64>) {
    let key = |brief: &Option<Brief>| brief.as_ref().map(|brief| brief.id);

    (key(&neighbours.older), key(&neighbours.newer))
}

/// Holds the neighbours of every entry of `list` against the list itself: the next one in it and the one before.
async fn as_in_the_list(which: &str, list: &Published) -> laravel::Result<usize> {
    let entries = list.clone().get().await?;
    for (place, entry) in entries.iter().enumerate() {
        let found = list.clone().next_to(entry).await?;
        let newer = place.checked_sub(1).and_then(|place| entries.get(place));
        let expected = (entries.get(place + 1), newer);
        assert_eq!(
            keys(&found),
            (expected.0.map(|entry| entry.id), expected.1.map(|entry| entry.id)),
            "{which}, beside {}",
            entry.title
        );
        for (found, entry) in [(found.older, expected.0), (found.newer, expected.1)] {
            let (Some(found), Some(entry)) = (found, entry) else {
                continue;
            };
            assert_eq!((found.kind, &found.title), (entry.kind, &entry.title), "{which}");
            assert_eq!(Some(&found.public_slug), entry.public_slug.as_ref(), "{which}");
            assert_eq!(found.published_at, entry.published_at, "{which}");
        }
    }

    Ok(entries.len())
}

/// Forty public posts, twenty of them of one second, with everything that isn't public among them. A category and a tag
/// are on some of them, and another category on more than a hundred posts besides.
struct Site {
    local: i64,
}

async fn site(app: &Application) -> laravel::Result<Site> {
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let eves = enter(app, "Eve").await;
    let news = add_category(app, &eves, "News", None).await?;
    let local = add_category(app, &eves, "Local", Some(news)).await?;
    let wide = add_category(app, &eves, "Wide", None).await?;
    add(app, &eves, "tags", &[("name", "Rust"), ("slug", "rust")])
        .await
        .assert_redirect();
    let rust = term("content_tag", "Rust").await?;
    let crowded = moment(CROWDED);
    for number in 0..40_i64 {
        let at = match number {
            0..10 => moment(&format!("2026-12-01T{number:02}:00:00Z")),
            10..30 => crowded,
            _ => moment(&format!("2026-12-20T{:02}:00:00Z", number - 30)),
        };
        let post = plant(Kind::Post, &eve, &format!("Post {number:02}"), Status::Publish, at).await?;
        let under: Vec<i64> = [
            (number % 3 == 0, news),
            (number % 5 == 0, local),
            (number % 4 == 1, rust),
        ]
        .into_iter()
        .filter_map(|(is, term)| is.then_some(term))
        .collect();
        post.taggable().attach(&under).await?;
        // Beside each second one stands something nobody is shown, of the same moment.
        if number % 2 == 0 {
            let (status, kind) = match number % 8 {
                0 => (Status::Draft, Kind::Post),
                2 => (Status::Pending, Kind::Post),
                4 => (Status::Trash, Kind::Post),
                _ => (Status::Publish, Kind::Page),
            };
            let hidden = plant(kind, &eve, &format!("Beside {number:02}"), status, at).await?;
            hidden.taggable().attach(&[news, rust]).await?;
        }
    }
    for (title, at) in [
        ("Tomorrow", "2026-12-23T10:00:00Z"),
        ("Next year", "2027-01-23T10:00:00Z"),
    ] {
        let planned = plant(Kind::Post, &eve, title, Status::Publish, moment(at)).await?;
        planned.taggable().attach(&[news, local, rust]).await?;
    }
    let at = moment("2026-11-01T00:00:00Z");
    let rows: Vec<_> = (0..120)
        .map(|number| {
            values! {
                "type": "post",
                title: format!("Wide {number:03}"),
                slug: format!("wide-{number}"),
                public_slug: format!("wide-{number}"),
                body: "<p>Wide</p>",
                excerpt: "",
                status: "publish",
                author_id: eve.id,
                menu_order: 0,
                // Four of a second, and an hour to the next four.
                published_at: at + std::time::Duration::from_secs(3_600 * (number / 4)),
                month: 202_611,
                created_at: at,
                updated_at: at,
            }
        })
        .collect();
    db::table(TABLE).insert(rows).await?;
    for post in posts().filter(Entry::title.starts_with("Wide ")).get().await? {
        post.taggable().attach(&[wide]).await?;
    }

    Ok(Site { local })
}

/// Whatever the list is narrowed to, an entry's neighbours are the ones it stands between there.
#[laravel::test(app = create)]
async fn an_entry_has_the_neighbours_it_has_in_the_list(app: Application) -> laravel::Result<()> {
    site(&app).await?;
    for (which, list, many) in [
        (
            "the posts of a year",
            posts().filter(Entry::title.starts_with("Post")),
            40,
        ),
        ("the pages", published(Kind::Page), 5),
        ("a category's, and those under it", posts().in_category("news"), 19),
        ("one below it", posts().in_category("local"), 8),
        ("a tag's", posts().tagged("rust"), 10),
        ("both", posts().tagged("rust").in_category("news"), 5),
        ("a category's of more than a hundred", posts().in_category("wide"), 120),
        (
            "some of a category's",
            posts().in_category("wide").filter(Entry::title.contains("5")),
            21,
        ),
        ("nobody's", posts().filter(Entry::author_id.eq(987_654)), 0),
    ] {
        assert_eq!(as_in_the_list(which, &list).await?, many, "{which}");
    }

    // From the newest down to the oldest, each is met once; and up again.
    let all = posts().get().await?;
    assert_eq!(all.len(), 160);
    let (mut down, mut up) = (vec![all[0].id], vec![all[159].id]);
    let mut here = all[0].clone();
    while let Some(older) = posts().next_to(&here).await?.older {
        down.push(older.id);
        assert!(down.len() <= 160, "it never ends: {down:?}");
        here = stored(older.id).await?.unwrap();
    }
    while let Some(newer) = posts().next_to(&here).await?.newer {
        up.push(newer.id);
        assert!(up.len() <= 160, "it never ends: {up:?}");
        here = stored(newer.id).await?.unwrap();
    }
    assert_eq!(down, all.iter().map(|entry| entry.id).collect::<Vec<_>>());
    up.reverse();
    assert_eq!(up, down);

    // The same list from its other end.
    let mut oldest_first: Vec<i64> = posts()
        .oldest_first()
        .get()
        .await?
        .iter()
        .map(|entry| entry.id)
        .collect();
    let in_brief = posts().oldest_first().limit(3).offset(1).in_brief().await?;
    assert_eq!(
        in_brief.iter().map(|entry| entry.id).collect::<Vec<_>>(),
        oldest_first[1..4]
    );
    oldest_first.reverse();
    assert_eq!(oldest_first, down);
    assert_eq!(posts().oldest_first().count().await?, 160);

    Ok(())
}

/// The entry itself needn't be public: a preview shows one that isn't yet, and a page may have read one a moment before
/// it was withdrawn. It has the public ones on both sides of its date, and is never its own neighbour.
#[laravel::test(app = create)]
async fn an_entry_that_is_not_public_has_those_it_would_stand_between(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    let post = async |number: usize| titled(&format!("Post {number:02}")).await;
    let beside = async |entry: &Entry| -> laravel::Result<[Option<String>; 2]> {
        let found = posts().next_to(entry).await?;
        Ok([found.older, found.newer].map(|brief| brief.map(|brief| brief.title)))
    };
    let some = |title: &str| Some(title.to_owned());

    // One of twenty of the same second, in hand from before.
    let withdrawn = post(20).await?;
    let mut now = withdrawn.clone();
    for status in [Status::Draft, Status::Pending, Status::Trash] {
        update!(now { status: status }).await?;
        assert_eq!(
            beside(&withdrawn).await?,
            [some("Post 19"), some("Post 21")],
            "{status:?}"
        );
        // The others pass over it.
        assert_eq!(beside(&post(21).await?).await?, [some("Post 19"), some("Post 22")]);
    }
    now.delete().await?;
    assert_eq!(beside(&withdrawn).await?, [some("Post 19"), some("Post 21")]);
    // Given another date meanwhile, it isn't what stands beside its old place.
    let moved = post(5).await?;
    let mut later = moved.clone();
    update!(later {
        published_at: moment("2026-12-01T05:20:00Z")
    })
    .await?;
    assert_eq!(beside(&moved).await?, [some("Post 04"), some("Post 06")]);
    assert_eq!(beside(&later).await?, [some("Post 04"), some("Post 06")]);

    // What is still to come has what is newest before it, and nothing that is still to come itself.
    for title in ["Tomorrow", "Next year"] {
        assert_eq!(beside(&titled(title).await?).await?, [some("Post 39"), None], "{title}");
    }
    let planned = titled("Next year").await?;
    let within = posts().in_category("local").next_to(&planned).await?;
    assert_eq!(within.older.map(|brief| brief.title), some("Post 35"));
    assert_eq!(within.newer, None);
    // A draft of the same second as twenty others, and a page among the posts.
    assert_eq!(
        beside(&titled("Beside 12").await?).await?,
        [some("Post 12"), some("Post 13")]
    );
    assert_eq!(
        beside(&titled("Beside 14").await?).await?,
        [some("Post 14"), some("Post 15")]
    );
    // Once its time has come, it is one of them.
    app.travel_to(moment("2026-12-23T10:00:00Z"));
    assert_eq!(beside(&post(39).await?).await?, [some("Post 38"), some("Tomorrow")]);
    app.travel_to(moment(NOW));

    // An entry nobody has stored, at the ends of what a date can be.
    let mut nowhere = post(0).await?;
    nowhere.id = 987_654;
    nowhere.published_at = laravel::time::Timestamp::MIN;
    assert_eq!(beside(&nowhere).await?, [None, some("Wide 000")]);
    nowhere.published_at = laravel::time::Timestamp::MAX;
    assert_eq!(beside(&nowhere).await?, [some("Post 39"), None]);

    // The only one there is, and none.
    let only = post(35).await?;
    let its_own = || posts().filter(Entry::id.eq(only.id));
    assert_eq!(its_own().next_to(&only).await?, Neighbours::default());
    assert_eq!(
        its_own().in_category("local").next_to(&only).await?,
        Neighbours::default()
    );
    for nothing in ["nothing-here", "Local", "", "local\0"] {
        assert_eq!(
            posts().in_category(nothing).next_to(&only).await?,
            Neighbours::default()
        );
        assert_eq!(posts().tagged(nothing).next_to(&only).await?, Neighbours::default());
    }
    // A page of the list is no bound to them.
    assert_eq!(
        posts().limit(1).offset(30).next_to(&only).await?,
        posts().next_to(&only).await?
    );
    // A category that loses what it has.
    only.taggable().detach(&[site.local]).await?;
    assert_eq!(
        posts()
            .in_category("local")
            .next_to(&only)
            .await?
            .older
            .map(|brief| brief.title),
        some("Post 30")
    );

    Ok(())
}

/// The steps SQLite takes for `sql`, whatever its values are.
async fn steps(sql: &str) -> laravel::Result<Vec<String>> {
    #[derive(db::FromRow)]
    struct Step {
        detail: String,
    }

    let sql = format!("explain query plan {}", sql.replace('?', "'2'"));
    let steps: Vec<Step> = db::default_connection()?
        .query(db::AssertSqlSafe(sql))
        .select_as()
        .await?;

    Ok(steps.into_iter().map(|step| step.detail).collect())
}

/// SQLite has no statistics until somebody has it make them, and goes by them from then on. Here as many pages as there are
/// posts share twenty moments, as what was brought in together does. For the post that follows another it then went through all
/// posts behind that one, by each of the four statuses there are, and put them in order.
#[laravel::test(app = create)]
async fn statistics_lead_nobody_past_an_entrys_place(app: Application) -> laravel::Result<()> {
    if driver() != "sqlite" {
        return Ok(());
    }
    app.travel_to(moment(NOW));
    let eve = account_as("Eve", "editor").await?;
    let row = |kind: &str, number: u64, hours: u64| {
        let at = moment("2026-01-01T00:00:00Z") + std::time::Duration::from_secs(3_600 * hours);

        values! {
            "type": kind,
            title: format!("Entry {number}"),
            slug: format!("entry-{number}"),
            public_slug: format!("entry-{number}"),
            body: "",
            excerpt: "",
            status: "publish",
            author_id: eve.id,
            menu_order: 0,
            published_at: at,
            month: 202_601,
            created_at: at,
            updated_at: at,
        }
    };
    for numbers in (0..1_000).collect::<Vec<u64>>().chunks(200) {
        let rows: Vec<_> = numbers
            .iter()
            .flat_map(|number| [row("post", *number, number * 5), row("page", *number, number % 20 * 5)])
            .collect();
        db::table(TABLE).insert(rows).await?;
    }
    db::default_connection()?.query("analyze").unprepared().await?;

    let heard = heard();
    for number in [150, 300, 430] {
        let slug = format!("entry-{number}");
        let post = posts().filter(Entry::slug.eq(&slug)).get().await?.remove(0);
        heard();
        let beside = posts().next_to(&post).await?;
        let titles = [beside.older, beside.newer].map(|brief| brief.map(|brief| brief.title));
        assert_eq!(
            titles,
            [number - 1, number + 1].map(|number| Some(format!("Entry {number}")))
        );
        // The plan is made for the values: the day the post is of, and today.
        let sql = heard()
            .remove(0)
            .replace("published_at <= ?", &format!("published_at <= '{NOW}'"))
            .replace('?', &format!("'{}'", post.published_at));
        let steps = steps(&sql).await?;
        let own = steps.iter().filter(|step| {
            step.contains("content_entries_type_status_published_at_index (type=? AND status=? AND published_at")
        });
        assert_eq!(own.count(), 6, "{number}: {steps:#?}");
        for slow in ["MULTI-INDEX OR", "TEMP B-TREE"] {
            assert!(!steps.iter().any(|step| step.contains(slow)), "{number}: {steps:#?}");
        }
    }

    Ok(())
}

/// Both neighbours are one statement, and in a category two, none of which asks for a body. Each goes to its place in the
/// list: SQLite by the entry's own date and by none of the bounds every date has, MySQL and MariaDB by the date and the key
/// in the index they are told, PostgreSQL by a moment it is asked for without a second order to put it in.
#[laravel::test(app = create)]
async fn the_neighbours_are_looked_for_from_their_place(app: Application) -> laravel::Result<()> {
    site(&app).await?;
    let post = titled("Post 20").await?;
    let on_mysql = matches!(driver().as_str(), "mysql" | "mariadb");
    let heard = heard();
    for (which, list, statements) in [
        ("all", posts(), 1),
        ("a category on few", posts().in_category("news"), 2),
        ("a category on many", posts().in_category("wide"), 2),
        ("a category and a tag", posts().in_category("news").tagged("rust"), 2),
        ("a category that isn't there", posts().in_category("nothing-here"), 1),
    ] {
        heard();
        list.next_to(&post).await?;
        let ran = heard();
        assert_eq!(ran.len(), statements, "{which}: {ran:#?}");
        // Each column that is asked of the entries' own table is named, and none of them is the body.
        for sql in &ran {
            for asked in sql
                .split("select ")
                .filter_map(|part| part.split_once(" from content_entries"))
            {
                assert!(
                    !asked.0.contains("body") && !asked.0.contains('*'),
                    "{which}: {}",
                    asked.0
                );
            }
        }
        let Some(by_dates) = ran
            .iter()
            .find(|sql| sql.contains("union all") && sql.contains("excerpt"))
        else {
            // Among the few that a category has, by their keys: SQLite would take an index that every post is in.
            let few = ran
                .iter()
                .filter(|sql| sql.contains("from content_entries not indexed"))
                .count();
            assert_eq!(
                few,
                usize::from(driver() == "sqlite" && statements == 2),
                "{which}: {ran:#?}"
            );
            assert!(which != "all" && which != "a category on many", "{which}: {ran:#?}");
            continue;
        };
        match driver().as_str() {
            "sqlite" => {
                let steps = steps(by_dates).await?;
                let own: Vec<&String> = steps
                    .iter()
                    .filter(|step| step.contains("SEARCH content_entries"))
                    .collect();
                assert_eq!(own.len(), 6, "{which}: {steps:#?}");
                for step in own {
                    let (_, by) = step
                        .split_once(
                            "content_entries_type_status_published_at_index (type=? AND status=? AND published_at",
                        )
                        .unwrap_or_else(|| panic!("{which}: {steps:#?}"));
                    let place = [
                        "=?)",
                        "=? AND rowid<?)",
                        "=? AND rowid>?)",
                        "<?)",
                        ">? AND published_at<?)",
                    ];
                    assert!(place.contains(&by), "{which}: {step}");
                }
                assert!(
                    !steps.iter().any(|step| step.contains("SCAN content_entries")),
                    "{steps:#?}"
                );
                // The plan doesn't say which of two bounds it goes by. It is the first, and the year 1000 is no place
                // to begin at: with 20,000 posts that took 15 ms in place of 0.14.
                assert_eq!(by_dates.matches("+published_at >= ?").count(), 6, "{which}: {by_dates}");
                assert!(
                    !by_dates.replace("+published_at", "").contains("published_at >= ?"),
                    "{which}: {by_dates}"
                );
                // A date bound without the mark has it compile the statement at each run.
                assert!(!by_dates.contains("published_at = ?"), "{which}: {by_dates}");
            }
            "postgres" => {}
            _ => {
                let told = "from content_entries force index (content_entries_type_status_published_at_index)";
                // Each part of a statement costs them what a statement of its own does.
                assert_eq!(by_dates.matches(told).count(), 2, "{by_dates}");
                for (than, order) in [("<", "desc"), (">", "asc")] {
                    for part in [
                        format!(
                            "(content_entries.published_at {than} ? or (content_entries.published_at = ? and content_entries.id {than} ?))"
                        ),
                        format!("order by content_entries.published_at {order}, content_entries.id {order} limit 1"),
                    ] {
                        assert_eq!(by_dates.matches(&part).count(), 1, "{part}: {by_dates}");
                    }
                }
            }
        }
        // Each entry is asked whether it is in the category. Of all that are in it SQLite
        // and MariaDB would make a list, each time.
        let asked = by_dates.matches("1 = (select 1 from taggables").count();
        let asks = match driver().as_str() {
            _ if which == "all" => 0,
            "postgres" => 0,
            _ if on_mysql => 2,
            _ => 6,
        };
        assert_eq!(asked, asks, "{which}: {by_dates}");
        let of_the_moment = "order by content_entries.published_at";
        assert_eq!(by_dates.matches(of_the_moment).count(), 2, "{by_dates}");
        // One moment, and not one of several: PostgreSQL would join them, from the far end of the list.
        let moments = by_dates.matches("published_at = (select").count();
        assert_eq!(moments, if on_mysql { 0 } else { 2 }, "{by_dates}");
    }

    Ok(())
}

/// How many entries of an index MySQL or MariaDB has gone on to from the one before, on this connection.
async fn passed() -> laravel::Result<u64> {
    let counted: Vec<(String, String)> = db::default_connection()?
        .query("show session status where variable_name in ('Handler_read_next', 'Handler_read_prev')")
        .select_as()
        .await?;
    assert_eq!(counted.len(), 2, "{counted:?}");

    Ok(counted.iter().map(|(_, passed)| passed.parse::<u64>().unwrap()).sum())
}

/// An import may give thousands of posts one date. Whoever goes from one to the next meets each of them, and MySQL and
/// MariaDB go to the place among them at once.
#[laravel::test(app = create)]
async fn among_hundreds_of_one_second_each_has_its_neighbours(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    for (title, at) in [("Before", "2026-12-09T12:00:00Z"), ("After", "2026-12-11T12:00:00Z")] {
        plant(Kind::Post, &ada, title, Status::Publish, moment(at)).await?;
    }
    let at = moment(CROWDED);
    let crowd: Vec<_> = (0..600)
        .map(|n| {
            values! {
                "type": "post", title: format!("One {n}"), slug: format!("one-{n}"), public_slug: format!("one-{n}"),
                body: "", excerpt: "", status: "publish", author_id: 1, menu_order: 0, published_at: at, month: 202_612,
                created_at: at, updated_at: at,
            }
        })
        .collect();
    for some in crowd.chunks(200) {
        db::table(TABLE).insert(some.to_vec()).await?;
    }

    let on_mysql = matches!(driver().as_str(), "mysql" | "mariadb");
    for (which, older, newer) in [
        ("One 0", "Before", "One 1"),
        ("One 300", "One 299", "One 301"),
        ("One 599", "One 598", "After"),
    ] {
        let one = titled(which).await?;
        let begun = if on_mysql { passed().await? } else { 0 };
        let beside = posts().next_to(&one).await?;
        let passed = if on_mysql { passed().await? - begun } else { 0 };
        let titles = [beside.older, beside.newer].map(|brief| brief.map(|brief| brief.title));
        assert_eq!(titles, [Some(older.to_owned()), Some(newer.to_owned())], "{which}");
        assert!(passed <= 4, "beside {which} it went past {passed}");
    }

    Ok(())
}

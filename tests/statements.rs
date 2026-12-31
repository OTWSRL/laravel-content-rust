//! What the statements about entries say: only words of this package's own stand in one, whatever is asked for is bound to
//! it, and PostgreSQL makes one plan for the lists a site asks for over and over.

mod common;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, AssertSqlSafe, values};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use otwdesign_content::{
    Entry, Kind, Status, TABLE, find_page, find_published, page_tree, post_counts, published, tags,
};

const NOW: &str = "2026-12-22T10:00:00Z";
const AT: &str = "2021-03-04T05:06:07Z";

/// The statements that ran, as they were sent.
fn heard() -> impl Fn() -> Vec<String> {
    let ran: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&ran);
    db::listen(move |query| {
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(query.sql.to_string());
    });

    move || std::mem::take(&mut *ran.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The one of `ran` that reads entries, or the last where there are more.
fn about_entries(ran: &[String]) -> String {
    let found = ran.iter().rfind(|sql| sql.contains("content_entries"));

    found
        .unwrap_or_else(|| panic!("no statement about entries: {ran:#?}"))
        .clone()
}

/// The texts that stand between quotes in `sql`.
fn quoted(sql: &str) -> impl Iterator<Item = &str> {
    sql.split('\'').skip(1).step_by(2)
}

/// Whatever comes from a request, a site's code or a row is bound, dates and keys included. What stands in a statement
/// is a fixed word of this package or a number the framework puts there itself, as for a limit.
#[laravel::test(app = create)]
async fn what_is_asked_for_never_stands_in_the_statement(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let cara = account_as("Cara", "contributor").await?;
    let adas = enter(&app, "Ada").await;
    let caras = enter(&app, "Cara").await;
    add_category(&app, &adas, "Askedcategory", None).await?;
    let post = plant(Kind::Post, &cara, "Askedtitle", Status::Publish, moment(AT)).await?;
    let page = plant(Kind::Page, &ada, "Askedpage", Status::Publish, moment(AT)).await?;
    // Keys that no count and no limit has.
    for (entry, key) in [(post.id, 987_651_i64), (page.id, 987_652)] {
        db::table(TABLE)
            .filter(Entry::id.eq(entry))
            .update(values! { id: key })
            .await?;
    }
    let post = Entry::find(987_651).await?.expect("it has that key now");

    let queries = heard();
    let posts = || published(Kind::Post);
    find_published(Kind::Post, "askedslug' or 'a' = 'a").await?;
    find_page("askedparent/askedpage").await?;
    page_tree().await?;
    posts().filter(Entry::title.eq("Askedtitle")).limit(3).get().await?;
    posts()
        .in_category("askedcategory")
        .tagged("askedtag")
        .in_brief()
        .await?;
    posts().next_to(&post).await?;
    posts().in_category("askedcategory").next_to(&post).await?;
    for session in [&adas, &caras] {
        for query in [
            "",
            "?s=Askedtitle",
            "?filter[month]=2021-03",
            "?filter[category]=987653",
            "?view=publish",
            "?view=future",
            "?view=draft",
            "?view=pending",
            "?view=trash",
            "?view=askedview",
        ] {
            visit(&app, session, &format!("/admin/posts{query}")).await;
            visit(&app, session, &format!("/admin/pages{query}")).await;
        }
        visit(&app, session, "/admin/posts/987651/edit").await;
    }
    let ran = queries();
    assert!(ran.len() > 80, "the screens were asked: {}", ran.len());

    let mut words = BTreeSet::new();
    for sql in ran.iter().filter(|sql| sql.contains("content_entries")) {
        for asked in ["asked", "2021", "2026", "987651", "987652", "987653", "202103"] {
            assert!(!sql.to_lowercase().contains(asked), "{asked}: {sql}");
        }
        words.extend(quoted(sql).map(str::to_owned));
    }
    // The empty text stands for the body of a page above the one that was asked for, which isn't read.
    let ours: &[&str] = match driver().as_str() {
        "postgres" => &[
            "",
            "post",
            "page",
            "draft",
            "pending",
            "publish",
            "trash",
            "1000-01-01T00:00:00Z",
            "9999-12-30T00:00:00Z",
        ],
        // What a column holds and how a date is spelled there are asked with words too: see the text below.
        "sqlite" => return Ok(()),
        _ => &[""],
    };
    let ours: BTreeSet<String> = ours.iter().map(|word| (*word).to_owned()).collect();
    assert_eq!(words, ours);

    Ok(())
}

/// The rule for what is public is said to PostgreSQL in two ways, by how far a list goes, and to the other databases in one.
/// Whichever way it is said, and by whichever door, the same entries are found: here among rows that differ from a public
/// one in one thing each, those that lie exactly on a bound among them.
#[laravel::test(app = create)]
async fn every_way_of_asking_finds_the_same_entries(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let category = add_category(&app, &adas, "Filed", None).await?;
    // This one has the same, and so many more that aren't there that it has not few.
    let crowded = add_category(&app, &adas, "Crowded", None).await?;
    let nobodys: Vec<_> = (987_001..=987_101)
        .map(|key| values! { tag_id: crowded, taggable_id: key, taggable_type: "content_entry" })
        .collect();
    db::table("taggables").insert(nobodys).await?;
    let mut its_tags = Vec::new();
    for name in ["marked", "unseen"] {
        add(&app, &adas, "tags", &[("name", name)]).await.assert_redirect();
        let of_that_name = db::table("content_terms").filter(db::col("slug").eq(name));
        its_tags.push(of_that_name.value::<i64>("tag_id").await?.expect("the tag is there"));
    }
    let (tag, unseen) = (its_tags[0], its_tags[1]);
    let date = |column: &str, at: &str| match column {
        "published_at" => values! { published_at: moment(at) },
        "created_at" => values! { created_at: moment(at) },
        _ => values! { updated_at: moment(at) },
    };
    let mut rows = vec![
        (values! { title: "As the package writes it" }, true),
        (values! { public_slug: None::<String> }, false),
        (values! { created_at: None::<Timestamp> }, false),
        (date("published_at", NOW), true),
        (date("published_at", "2026-12-22T10:00:01Z"), false),
        (date("published_at", "0999-12-31T23:59:59Z"), false),
        (date("created_at", "1000-01-01T00:00:00Z"), true),
        (date("created_at", "0999-12-31T23:59:59Z"), false),
        (date("updated_at", "9999-12-30T00:00:00Z"), true),
        (date("updated_at", "9999-12-30T00:00:01Z"), false),
    ];
    for status in [
        "Publish", "PUBLISH", "publish ", " publish", "publis_", "publis%", "future", "draft", "trash", "",
    ] {
        rows.push((values! { status: status }, false));
    }
    for (remembered, public) in [
        ("draft", true),
        ("trash", true),
        ("publish", true),
        ("Publish", false),
        ("x", false),
    ] {
        rows.push((values! { trashed_status: remembered }, public));
    }
    for kind in ["Post", "post ", "page", "news"] {
        rows.push((values! { "type": kind }, false));
    }
    let mut public = BTreeSet::new();
    let mut slugs = Vec::new();
    for (number, (values, is_public)) in rows.into_iter().enumerate() {
        let at = moment(AT) + laravel::time::SignedDuration::from_secs(i64::try_from(number)?);
        let post = plant(Kind::Post, &ada, &format!("Row {number}"), Status::Publish, at).await?;
        db::table(TABLE).filter(Entry::id.eq(post.id)).update(values).await?;
        // One tag is on all of them, and the other on those alone that nobody sees.
        for term in [Some(category), Some(crowded), Some(tag), (!is_public).then_some(unseen)]
            .into_iter()
            .flatten()
        {
            db::table("taggables")
                .insert(values! { tag_id: term, taggable_id: post.id, taggable_type: "content_entry" })
                .await?;
        }
        if is_public {
            public.insert(post.id);
        }
        slugs.push(post.slug);
    }

    let posts = || published(Kind::Post);
    let keys = |entries: Vec<Entry>| entries.iter().map(|entry| entry.id).collect::<BTreeSet<i64>>();
    for (way, list) in [
        ("the first page", posts().limit(20)),
        ("a longer one", posts().limit(21)),
        ("all of them", posts()),
        ("the oldest first", posts().oldest_first().limit(20)),
        (
            "by a condition of the site's",
            posts().filter(Entry::id.gt(0)).limit(20),
        ),
        ("in a category", posts().in_category("filed").limit(20)),
        ("in a category that has more", posts().in_category("crowded").limit(20)),
        ("with a tag", posts().tagged("marked").limit(20)),
    ] {
        assert_eq!(keys(list.clone().get().await?), public, "{way}");
        let brief = list.clone().in_brief().await?;
        assert_eq!(
            brief.iter().map(|entry| entry.id).collect::<BTreeSet<_>>(),
            public,
            "{way}, in brief"
        );
        assert_eq!(list.count().await?, public.len() as u64, "{way}, counted");
    }
    let mut paged = BTreeSet::new();
    for page in 0..30 {
        paged.extend(keys(posts().limit(1).offset(page).get().await?));
    }
    assert_eq!(paged, public, "one by one");
    let mut found = BTreeSet::new();
    for slug in &slugs {
        found.extend(find_published(Kind::Post, slug).await?.map(|post| post.id));
    }
    assert_eq!(found, public, "by the address");
    for narrowed in [
        posts(),
        posts().in_category("filed"),
        posts().in_category("crowded"),
        posts().filter(Entry::id.gt(0)),
    ] {
        let mut beside = BTreeSet::new();
        let mut at = posts().limit(1).get().await?.pop();
        while let Some(post) = at {
            beside.insert(post.id);
            let older = narrowed.clone().next_to(&post).await?.older;
            at = match older {
                Some(older) => Entry::find(older.id).await?,
                None => None,
            };
        }
        assert_eq!(beside, public, "from one to the next");
    }
    let used: Vec<i64> = tags(45).await?.iter().map(|tag| tag.id).collect();
    assert_eq!(used, [tag], "the tags that are in use");
    let number = public.len() as u64;
    let counts = post_counts(&[category, tag, unseen]).await?;
    assert_eq!(counts, [(category, number), (tag, number)].into(), "of each term's");
    let listed = common::page(&app, &adas, "/admin/posts?view=publish").await;
    assert_eq!(listed["shown"]["total"], number, "in the admin");

    Ok(())
}

/// The statements that say who may see what, as they are sent to each database, letter for letter. One that changes is
/// a change to every site: `tests/statements` says what it was.
#[laravel::test(app = create)]
async fn the_statements_are_the_ones_we_know(app: Application) -> laravel::Result<()> {
    app.travel_to(moment(NOW));
    let cara = account_as("Cara", "contributor").await?;
    account_as("Ada", "administrator").await?;
    let post = plant(Kind::Post, &cara, "A post", Status::Publish, moment(AT)).await?;
    let adas = enter(&app, "Ada").await;
    let caras = enter(&app, "Cara").await;
    // From a hundred and one on a category has many, and is asked for in another way.
    let news = add_category(&app, &adas, "News", None).await?;
    let links: Vec<_> = (1..=101)
        .map(|key| values! { tag_id: news, taggable_id: key, taggable_type: "content_entry" })
        .collect();
    db::table("taggables").insert(links).await?;
    let queries = heard();

    let mut texts = Vec::new();
    let mut say = |name: &str| {
        let sql = about_entries(&queries());
        // A condition to a line, so that a difference is one that can be read.
        let lines = sql
            .replace(" and ", "\nand ")
            .replace(" or ", "\nor ")
            .replace(" union all ", "\nunion all\n");
        texts.push(format!("-- {name}\n{lines}\n"));
    };
    find_published(Kind::Post, "a-post").await?;
    say("find_published");
    published(Kind::Page).limit(10).get().await?;
    say("published");
    published(Kind::Page).limit(10).offset(20).get().await?;
    say("published, further on");
    published(Kind::Post).in_category("news").limit(10).get().await?;
    say("published, in a category");
    published(Kind::Post).in_category("news").get().await?;
    say("published, all of a category");
    published(Kind::Post).in_category("small").get().await?;
    say("published, all of a category with few");
    published(Kind::Post).in_category("news").count().await?;
    say("published, counted in a category");
    published(Kind::Post)
        .filter(Entry::author_id.eq(7))
        .limit(10)
        .get()
        .await?;
    say("published, narrowed by the site");
    published(Kind::Post).count().await?;
    say("published, counted");
    tags(45).await?;
    say("the tags most posts have");
    published(Kind::Post).next_to(&post).await?;
    say("next_to");
    visit(&app, &adas, "/admin/posts").await;
    say("the list of posts, for an administrator");
    visit(&app, &adas, "/admin/posts?view=draft").await;
    say("the drafts, for an administrator");
    visit(&app, &caras, "/admin/posts").await;
    say("the list of posts, for a contributor");
    visit(&app, &caras, "/admin/posts?view=trash").await;
    say("the Trash, for a contributor");

    let texts = texts.join("\n");
    let known = format!("{}/tests/statements/{}.sql", env!("CARGO_MANIFEST_DIR"), driver());
    let sent = format!("{}/{}.sql", env!("CARGO_TARGET_TMPDIR"), driver());
    std::fs::write(&sent, &texts)?;
    assert!(
        std::fs::read_to_string(&known).is_ok_and(|known| known == texts),
        "{known} says otherwise. What was sent is in {sent}"
    );

    Ok(())
}

/// The site on one connection, which keeps the statements it has prepared.
fn on_one_connection() -> Application {
    bare().with_env("DB_MAX_CONNECTIONS", "1").create()
}

/// How PostgreSQL runs the statement `sql` that this connection has prepared: a plan for all values names them `$1`.
async fn plan_of(sql: &str) -> laravel::Result<String> {
    let connection = db::default_connection()?;
    let (name, values): (String, i32) = db::table("pg_prepared_statements")
        .filter(db::col("statement").eq(sql))
        .select([
            db::raw!("name"),
            db::raw!("coalesce(array_length(parameter_types, 1), 0)"),
        ])
        .first()
        .await?
        .expect("the connection has prepared it");
    let nulls = vec!["null"; usize::try_from(values)?].join(", ");
    let run = if nulls.is_empty() {
        name
    } else {
        format!("{name}({nulls})")
    };
    let plan: Vec<(String,)> = connection
        .query(AssertSqlSafe(format!("explain execute {run}")))
        .select_as()
        .await?;

    Ok(plan.into_iter().map(|(line,)| line).collect::<Vec<_>>().join("\n"))
}

/// PostgreSQL makes one plan for the lists a site asks for all the time, and doesn't plan them anew at each run. Planning
/// took most of the time of these statements. On another database this test has nothing to hold.
#[laravel::test(app = on_one_connection)]
async fn postgresql_plans_a_list_once(app: Application) -> laravel::Result<()> {
    if driver() != "postgres" {
        println!("skipped: only PostgreSQL chooses between one plan for all values and one for each run");
        return Ok(());
    }
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?;
    let adas = enter(&app, "Ada").await;
    let post = plant(Kind::Post, &ada, "A post", Status::Publish, moment(AT)).await?;
    let numbers: Vec<i64> = (0..3_000).collect();
    for some in numbers.chunks(500) {
        let rows: Vec<_> = some
            .iter()
            .map(|number| {
                let at = Timestamp::from_second(1_600_000_000 + number * 3_600).expect("a date");
                values! {
                    "type": if number % 9 == 0 { "page" } else { "post" }, title: format!("Bulk {number}"),
                    slug: format!("bulk-{number}"), body: "", excerpt: "", status: "publish",
                    public_slug: format!("bulk-{number}"), author_id: ada.id, menu_order: 1, published_at: at,
                    month: 202_011, created_at: at, updated_at: at,
                }
            })
            .collect();
        db::table(TABLE).insert(rows).await?;
    }
    db::default_connection()?
        .query(AssertSqlSafe(format!("analyze {TABLE}")))
        .unprepared()
        .await?;

    let queries = heard();
    let posts = || published(Kind::Post);
    let mut lists = Vec::new();
    // Five runs with a plan of their own come first.
    for _ in 0..8 {
        lists.clear();
        queries();
        posts().limit(10).get().await?;
        lists.push(("published", about_entries(&queries())));
        posts().limit(10).in_brief().await?;
        lists.push(("in_brief", about_entries(&queries())));
        posts().next_to(&post).await?;
        lists.push(("next_to", about_entries(&queries())));
        find_published(Kind::Post, "bulk-1").await?;
        lists.push(("find_published", about_entries(&queries())));
    }
    for (name, sql) in lists {
        let plan = plan_of(&sql).await?;
        assert!(plan.contains("$1"), "{name} is planned anew at each run:\n{plan}");
    }
    // The admin's lists have no value left in them but those a person asks for.
    visit(&app, &adas, "/admin/posts?view=draft").await;
    let drafts = about_entries(&queries());
    assert!(!drafts.contains('$'), "{drafts}");

    Ok(())
}

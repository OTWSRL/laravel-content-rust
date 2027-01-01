//! A list of a category or a tag: whether it has few entries or many, the list is the same one.

mod common;

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use common::*;
use laravel::db::{self, AssertSqlSafe, values};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use otwdesign_content::{Entry, Kind, Published, TABLE, published};

const NOW: &str = "2026-12-22T10:00:00Z";
/// What a category or a tag has at most to be one with few entries.
const FEW: i64 = 100;
/// The entries of the longest list that is one statement on a server.
const PAGE: u64 = 100;
/// Posts that are public, of which three follow in the same second each time.
const PUBLIC: i64 = 260;
/// Posts that aren't, and pages that are.
const OTHERS: i64 = 60;

/// The statements about entries that ran.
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

/// The posts of a site, by the numbers they were added with: those below [`PUBLIC`] are public. After them come as many
/// that aren't as [`OTHERS`], drafts, planned ones and some in the Trash, and as many pages.
struct Site {
    first: i64,
    /// All that is public, the newest first: its key, and who wrote it.
    public: Vec<(i64, i64)>,
}

async fn site(app: &Application) -> laravel::Result<Site> {
    app.travel_to(moment(NOW));
    let ada = account_as("Ada", "administrator").await?.id;
    let eve = account_as("Eve", "editor").await?.id;
    let rows: Vec<_> = (0..PUBLIC + 2 * OTHERS)
        .map(|number| {
            let (kind, status) = match (number, number % 3) {
                (..PUBLIC, _) | (_, 0) => ("post", "publish"),
                (_, 1) => ("post", "draft"),
                _ => ("post", "trash"),
            };
            let kind = if number < PUBLIC + OTHERS { kind } else { "page" };
            // One that is published and not public yet is a planned one.
            let later = if number >= PUBLIC && kind == "post" {
                2 * 366 * 86_400
            } else {
                0
            };
            let at = 1_760_000_000 + number.div_euclid(3) * 7_200 + later;
            let at = Timestamp::from_second(at).expect("a date");
            values! {
                "type": kind, title: format!("Number {number}"), slug: format!("number-{number}"), excerpt: "",
                body: format!("<p>{number}</p>"), status: status, author_id: if number % 4 == 0 { eve } else { ada },
                public_slug: (status == "publish").then(|| format!("number-{number}")), menu_order: 0,
                published_at: at, month: 202_510, created_at: at, updated_at: at,
            }
        })
        .collect();
    for some in rows.chunks(100) {
        db::table(TABLE).insert(some.to_vec()).await?;
    }
    let first = Entry::query().min::<i64>(Entry::id).await?.expect("there are some");
    let public: Vec<(i64, i64)> = published(Kind::Post)
        .get()
        .await?
        .iter()
        .map(|post| (post.id, post.author_id))
        .collect();
    assert_eq!(public.len(), usize::try_from(PUBLIC)?);

    Ok(Site { first, public })
}

/// Has PostgreSQL count what its tables hold, as it does by itself a minute after they were filled.
async fn look_over() -> laravel::Result<()> {
    if driver() == "postgres" {
        for table in [TABLE, "taggables", "tags", "content_terms"] {
            let count = AssertSqlSafe(format!("analyze {table}"));
            db::default_connection()?.query(count).unprepared().await?;
        }
    }

    Ok(())
}

impl Site {
    /// Files the entries with these numbers under a new category or tag, `kind`, with the slug `slug`.
    async fn file(&self, kind: &str, slug: &str, numbers: &[i64]) -> laravel::Result<i64> {
        let name = format!("{{\"en\":\"{slug}\"}}");
        db::table("tags")
            .insert(values! { name: name.clone(), slug: name, "type": kind, order_column: 1 })
            .await?;
        let term = db::table("tags").max::<i64>("id").await?.expect("it was added");
        db::table("content_terms")
            .insert(values! { tag_id: term, kind: kind, slug: slug, name_key: slug, description: "" })
            .await?;
        for some in numbers.chunks(100) {
            let links: Vec<_> = some
                .iter()
                .map(
                    |number| values! { tag_id: term, taggable_id: self.first + number, taggable_type: "content_entry" },
                )
                .collect();
            db::table("taggables").insert(links).await?;
        }

        Ok(term)
    }

    /// The public posts among these, the newest first, or those of them that `author` wrote.
    fn of(&self, numbers: &BTreeSet<i64>, author: Option<i64>) -> Vec<i64> {
        self.public
            .iter()
            .filter(|(key, wrote)| {
                numbers.contains(&(key - self.first)) && author.is_none_or(|author| author == *wrote)
            })
            .map(|(key, _)| *key)
            .collect()
    }
}

/// Holds `list` against the keys it has to give, in their order: whole and page by page, both ways round, with bodies and
/// without, and counted.
async fn holds(which: &str, list: &Published, expected: &[i64]) -> laravel::Result<()> {
    let backwards: Vec<i64> = expected.iter().rev().copied().collect();
    for (list, expected) in [(list.clone(), expected), (list.clone().oldest_first(), &*backwards)] {
        let whole = list.clone().get().await?;
        assert_eq!(
            whole.iter().map(|post| post.id).collect::<Vec<_>>(),
            expected,
            "{which}"
        );
        assert!(
            whole.iter().all(|post| post.body.starts_with("<p>")),
            "{which}, with its body"
        );
        assert_eq!(list.clone().count().await?, expected.len() as u64, "{which}, counted");

        // Pages of nineteen, to the last one, the one past it and one far beyond.
        for page in (0..=expected.len() / 19 + 1).chain([1_000]) {
            let (from, to) = ((page * 19).min(expected.len()), ((page + 1) * 19).min(expected.len()));
            let its = list.clone().limit(19).offset(page as u64 * 19);
            let brief: Vec<i64> = its.clone().in_brief().await?.iter().map(|post| post.id).collect();
            assert_eq!(brief, expected[from..to], "{which}, page {page}");
            assert_eq!(its.count().await?, (to - from) as u64, "{which}, page {page}, counted");
        }
        // As long as a page may be, and one longer.
        for limit in [PAGE, PAGE + 1] {
            let its = list.clone().offset(7).limit(limit);
            let to = expected.len().min(7 + usize::try_from(limit)?);
            let expected = &expected[expected.len().min(7)..to];
            let entries: Vec<i64> = its.clone().get().await?.iter().map(|post| post.id).collect();
            assert_eq!(entries, expected, "{which}, {limit} of them");
            let brief: Vec<i64> = its.in_brief().await?.iter().map(|post| post.id).collect();
            assert_eq!(brief, expected, "{which}, {limit} of them in brief");
        }
        let one: Vec<i64> = list.limit(1).get().await?.iter().map(|post| post.id).collect();
        assert_eq!(one, expected[..expected.len().min(1)], "{which}, the first");
    }

    Ok(())
}

/// Around the number that says whether there are few, among posts that aren't public and pages, below another category,
/// and with a condition of the site's.
#[laravel::test(app = create)]
async fn a_list_is_the_same_whether_a_category_has_few_entries_or_many(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    let eve = site
        .public
        .iter()
        .map(|(_, wrote)| *wrote)
        .max()
        .expect("she wrote some");
    let hidden = PUBLIC..PUBLIC + OTHERS;
    let pages = PUBLIC + OTHERS..PUBLIC + 2 * OTHERS;
    let cases: Vec<(&str, Vec<i64>)> = vec![
        ("one-fewer", (0..FEW - 1).collect()),
        ("exactly", (0..FEW).collect()),
        ("one-more", (0..=FEW).collect()),
        ("spread", (0..PUBLIC).filter(|number| number % 2 == 0).collect()),
        // Few that are public, by themselves, and as many as there may be or one more with those that aren't.
        ("exactly-with-hidden", (0..FEW - OTHERS).chain(hidden.clone()).collect()),
        (
            "one-more-with-hidden",
            (0..=FEW - OTHERS).chain(hidden.clone()).collect(),
        ),
        ("exactly-with-pages", (0..FEW - OTHERS).chain(pages.clone()).collect()),
        ("one-more-with-pages", (0..=FEW - OTHERS).chain(pages.clone()).collect()),
        ("many-beside-hidden", (0..=FEW).chain(hidden.clone()).collect()),
        ("none-of-them-public", hidden.chain(pages).collect()),
        ("three", vec![1, 130, 259]),
        ("empty", Vec::new()),
    ];
    for (slug, numbers) in &cases {
        site.file("content_category", slug, numbers).await?;
        site.file("content_tag", slug, numbers).await?;
    }
    look_over().await?;
    for (slug, numbers) in cases {
        let numbers: BTreeSet<i64> = numbers.into_iter().collect();
        let (all, eves) = (site.of(&numbers, None), site.of(&numbers, Some(eve)));
        let posts = || published(Kind::Post);
        holds(slug, &posts().in_category(slug), &all).await?;
        holds(&format!("{slug}, a tag"), &posts().tagged(slug), &all).await?;
        let by_eve = |list: Published| list.filter(Entry::author_id.eq(eve));
        holds(
            &format!("{slug}, by one author"),
            &by_eve(posts()).in_category(slug),
            &eves,
        )
        .await?;
        holds(
            &format!("{slug}, by one author, said last"),
            &by_eve(posts().tagged(slug)),
            &eves,
        )
        .await?;
    }
    holds(
        "one that isn't there",
        &published(Kind::Post).in_category("nowhere"),
        &[],
    )
    .await?;

    // A category has what those below it have: sixty and forty, or forty-one, or some of the same ones, each once.
    for (slug, below, same) in [
        ("sixty", 40, 0),
        ("sixty-more", 41, 0),
        ("forty-twice", 40, 40),
        ("sixty-twice", 60, 60),
    ] {
        let (upper, lower) = (0..60, (60 - same)..(60 - same + below));
        let parent = site
            .file("content_category", slug, &upper.clone().collect::<Vec<_>>())
            .await?;
        let child = format!("{slug}-below");
        let child = site
            .file("content_category", &child, &lower.clone().collect::<Vec<_>>())
            .await?;
        db::table("content_terms")
            .filter(db::col("tag_id").eq(child))
            .update(values! { parent_id: parent })
            .await?;
        let all = site.of(&upper.chain(lower).collect(), None);
        holds(slug, &published(Kind::Post).in_category(slug), &all).await?;
    }

    Ok(())
}

/// Several of them together: each may have few entries or many, and the one with few may be named first or last.
#[laravel::test(app = create)]
async fn a_category_and_a_tag_together_have_what_is_in_both(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    let sets: [(&str, Vec<i64>); 5] = [
        ("few", (0..PUBLIC).filter(|number| number % 13 == 0).collect()),
        ("others", (0..40).collect()),
        ("many", (0..PUBLIC).filter(|number| number % 2 == 0).collect()),
        ("most", (20..PUBLIC + OTHERS).collect()),
        ("none", Vec::new()),
    ];
    for (slug, numbers) in &sets {
        site.file("content_category", slug, numbers).await?;
        site.file("content_tag", slug, numbers).await?;
    }
    look_over().await?;
    for (category, its) in &sets {
        for (tag, tags) in &sets {
            let both: BTreeSet<i64> = its.iter().filter(|number| tags.contains(number)).copied().collect();
            let both = site.of(&both, None);
            let which = format!("{category} and {tag}");
            holds(&which, &published(Kind::Post).in_category(category).tagged(tag), &both).await?;
        }
    }
    let three: BTreeSet<i64> = (20..PUBLIC).filter(|number| number % 26 == 0).collect();
    let list = published(Kind::Post).tagged("many").in_category("few").tagged("most");
    holds("three of them", &list, &site.of(&three, None)).await?;

    Ok(())
}

/// Around the number that says whether there are few, in a category whose entries are under those below it, one of them under
/// two: by itself, and together with a tag and with another category around the same number, where the one may have few and
/// the other one more. Nothing is counted by two of the ways, and nothing by none.
#[laravel::test(app = create)]
async fn at_the_limit_every_entry_is_counted_once(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    // By how many links a category has with those below it. One entry has two of them.
    let links: Vec<i64> = (FEW - 1..=FEW + 2).collect();
    for number in &links {
        let some = |numbers: Range<i64>| numbers.collect::<Vec<_>>();
        let slug = format!("under-{number}");
        let parent = site.file("content_category", &slug, &some(0..10)).await?;
        for (below, its) in [("one", 10..41), ("other", 40..number - 1)] {
            let slug = format!("{below}-{number}");
            let child = site.file("content_category", &slug, &some(its)).await?;
            db::table("content_terms")
                .filter(db::col("tag_id").eq(child))
                .update(values! { parent_id: parent })
                .await?;
        }
        for kind in ["content_category", "content_tag"] {
            let slug = format!("on-{number}");
            site.file(kind, &slug, &some(5..5 + number)).await?;
        }
    }
    look_over().await?;
    for number in &links {
        let posts = || published(Kind::Post).in_category(&format!("under-{number}"));
        let all = site.of(&(0..number - 1).collect(), None);
        holds(&format!("{number} links"), &posts(), &all).await?;
        for others in &links {
            let both = site.of(&(5..(number - 1).min(5 + others)).collect(), None);
            let (slug, which) = (format!("on-{others}"), format!("{number} links and {others}"));
            holds(&format!("{which}, a tag"), &posts().tagged(&slug), &both).await?;
            holds(&format!("{which}, a category"), &posts().in_category(&slug), &both).await?;
        }
    }

    Ok(())
}

/// A list with nothing in it, asked for again and again, whichever way it is read. MySQL 8.0.19 ends at the second time where
/// a union was planned in a part of the statement that turned out empty, as the way that isn't taken always does
/// (Bug #30438038, mended in 8.0.20).
#[laravel::test(app = create)]
async fn a_way_that_is_not_taken_can_be_planned_again(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    for (slug, numbers) in [("many", 0..PUBLIC), ("few", 0..3)] {
        site.file("content_category", slug, &numbers.collect::<Vec<_>>())
            .await?;
    }
    look_over().await?;
    let posts = |category| published(Kind::Post).in_category(category);
    let nobody = || posts("many").filter(Entry::id.eq(0));
    for turn in 1..=10 {
        for (which, list) in [
            ("none of many", posts("many").limit(0)),
            ("none of few", posts("few").limit(0)),
            ("none that is there", nobody()),
            ("none of them, ten at most", nobody().limit(10)),
            ("none in two", nobody().in_category("few").limit(10)),
            ("a tag that isn't there", posts("many").tagged("nowhere").limit(10)),
            ("a tag that isn't there, all of it", posts("many").tagged("nowhere")),
            ("a category that isn't there", posts("nowhere").limit(10)),
        ] {
            let rows = list.clone().get().await?.len();
            assert_eq!(rows, 0, "{which}, turn {turn}");
            assert_eq!(list.in_brief().await?.len(), 0, "{which}, in brief, turn {turn}");
        }
        assert_eq!(nobody().count().await?, 0, "turn {turn}");
        // Of another length each time, so that it takes the place of what the last one left.
        let other = "x".repeat(turn * 3_000);
        db::table("content_entries")
            .filter(db::col("slug").eq(other))
            .count()
            .await?;
        assert_eq!(posts("few").limit(10).get().await?.len(), 3, "turn {turn}");
        assert_eq!(posts("many").limit(10).get().await?.len(), 10, "turn {turn}");
    }

    Ok(())
}

/// How many statements a list takes. A page of one and a count are one, wherever the database is another program and each is
/// a way there and back. A longer list takes a short one before for each category or tag, until one has few, and on SQLite,
/// which is in this program, every list does. MySQL and MariaDB aren't asked about a tag. A list without either is one
/// statement everywhere, and says nothing of what entries carry.
#[laravel::test(app = create)]
async fn a_page_within_a_category_is_one_statement_but_on_sqlite(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    let all: Vec<_> = (0..PUBLIC).collect();
    site.file("content_category", "few", &[1, 2, 3]).await?;
    site.file("content_category", "many", &all).await?;
    site.file("content_tag", "few", &[1, 2, 3]).await?;
    site.file("content_tag", "many", &all).await?;
    let posts = || published(Kind::Post);
    let queries = heard();
    // On SQLite, on PostgreSQL, and on MySQL and MariaDB.
    let database = match driver().as_str() {
        "sqlite" => 0,
        "postgres" => 1,
        _ => 2,
    };
    for (list, narrowed, statements) in [
        (posts(), false, [1, 1, 1]),
        (posts().limit(10), false, [1, 1, 1]),
        (posts().offset(30).limit(PAGE + 1), false, [1, 1, 1]),
        (posts().filter(Entry::author_id.gt(0)), false, [1, 1, 1]),
        (posts().in_category("few").limit(10), true, [2, 1, 1]),
        (posts().in_category("many").limit(PAGE), true, [2, 1, 1]),
        (posts().in_category("many").offset(50).limit(PAGE), true, [2, 1, 1]),
        (posts().in_category("many").limit(PAGE + 1), true, [2, 2, 2]),
        (posts().in_category("few").limit(PAGE + 1), true, [2, 2, 2]),
        (posts().in_category("many"), true, [2, 2, 2]),
        (posts().in_category("many").offset(50), true, [2, 2, 2]),
        (posts().in_category("no-such-category").limit(10), true, [2, 1, 1]),
        (posts().in_category("no-such-category"), true, [2, 2, 2]),
        (posts().tagged("few").limit(PAGE), true, [2, 1, 1]),
        (posts().tagged("few"), true, [2, 2, 1]),
        (posts().tagged("many").limit(PAGE), true, [2, 1, 1]),
        (posts().tagged("many").limit(PAGE + 1), true, [2, 2, 1]),
        (posts().in_category("few").tagged("many").limit(10), true, [2, 1, 1]),
        (posts().in_category("few").tagged("many"), true, [2, 2, 2]),
        (posts().in_category("many").tagged("few").limit(10), true, [3, 1, 1]),
        (posts().in_category("many").tagged("few"), true, [3, 3, 2]),
        (posts().in_category("many").tagged("many"), true, [3, 3, 2]),
    ] {
        let expected = statements[database];
        list.clone().get().await?;
        let whole = queries();
        list.clone().in_brief().await?;
        let brief = queries();
        list.count().await?;
        let count = queries();
        for (ran, expected) in [
            (whole, expected),
            (brief, expected),
            (count, if database == 0 { expected } else { 1 }),
        ] {
            assert_eq!(ran.len(), expected, "{ran:#?}");
            assert!(ran.iter().all(|sql| sql.contains("taggables") == narrowed), "{ran:#?}");
        }
    }

    Ok(())
}

/// Up to the number that says whether there are few they are read by their keys, and from one more on by their dates. For a
/// long list, and on SQLite for every one, those are two statements. The one of a page has both ways in it, and is the same
/// whatever there is.
#[laravel::test(app = create)]
async fn a_hundred_are_read_by_their_keys_and_one_more_by_the_dates(app: Application) -> laravel::Result<()> {
    let site = site(&app).await?;
    for (slug, number) in [("three", 3), ("hundred", FEW), ("one-more", FEW + 1), ("all", PUBLIC)] {
        site.file("content_category", slug, &(0..number).collect::<Vec<_>>())
            .await?;
    }
    let queries = heard();
    for (limit, by_what_there_is) in [(PAGE, driver() == "sqlite"), (PAGE + 1, true)] {
        let mut asked = Vec::new();
        for slug in ["three", "hundred", "one-more", "all"] {
            published(Kind::Post).in_category(slug).limit(limit).get().await?;
            asked.push(queries().pop().expect("a list is a statement"));
        }
        let [three, hundred, one_more, all] = &*asked else {
            panic!("four lists: {asked:#?}");
        };
        assert_eq!((three, one_more), (hundred, all));
        assert_eq!(
            hundred != one_more,
            by_what_there_is,
            "{limit}: {hundred}\n\n{one_more}"
        );
    }

    Ok(())
}

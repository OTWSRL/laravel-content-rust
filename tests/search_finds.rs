//! What a visitor's words find: what is public at that moment, the best first, with a piece of its text.

mod common;

use std::sync::{Arc, Mutex, Once};

use common::log::{keep_the_log, logged};
use common::searching::{content, having_word, post, rows};
use common::server::{another_host, with_any_host};
use common::types::{counted, doc, docs, nested_docs, set, under};
use common::*;
use laravel::db;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::view::View;
use otwdesign_content::{ContentType, Kind, Search, SearchFor, Status, search_for};

const NOW: &str = "2026-12-22T10:00:00Z";

/// Runs `test` with a site that has a search, `types`, and a database of its own: MySQL finds by its index only what is kept for
/// good.
async fn with_a_search(
    name: &str,
    types: impl IntoIterator<Item = ContentType>,
    test: impl AsyncFn(&Application, &Account) -> laravel::Result<()>,
) -> laravel::Result<()> {
    with_any_host(
        name,
        content(Search::new(), types),
        |app| app,
        async |app| {
            app.travel_to(moment(NOW));
            let eve = account_as("Eve", "editor").await?;

            test(app, &eve).await
        },
    )
    .await
}

/// The titles on the first page of what `search` finds, and how many it says that there are.
async fn of(search: SearchFor) -> laravel::Result<(Vec<String>, u64)> {
    let page = search.page(1).await?.expect("there is always a first page");

    Ok((
        page.entries.into_iter().map(|found| found.entry.title).collect(),
        page.total,
    ))
}

/// The titles of what `typed` finds, which is as many as it says.
async fn found(typed: &str) -> laravel::Result<Vec<String>> {
    let (titles, total) = of(search_for(typed)).await?;
    assert_eq!(titles.len() as u64, total, "of {typed}");

    Ok(titles)
}

#[laravel::test]
async fn nothing_is_found_or_counted_that_is_not_public() -> laravel::Result<()> {
    with_a_search("content_search_public", [nested_docs()], async |app, eve| {
        let now = moment(NOW);
        for (status, title) in [
            (Status::Draft, "A draft garden"),
            (Status::Pending, "A pending garden"),
            (Status::Trash, "A binned garden"),
            (Status::Publish, "A public garden"),
        ] {
            for kind in [Kind::Post, Kind::Page, doc()] {
                plant(kind, eve, title, status, now).await?;
            }
        }
        let planned = plant(Kind::Post, eve, "A planned garden", Status::Publish, now + 1.hour()).await?;
        assert_eq!(of(search_for("garden")).await?.1, 3);
        assert_eq!(found("garden").await?, ["A public garden"; 3]);
        for secret in ["draft", "pending", "binned", "planned"] {
            assert_eq!(found(secret).await?, Vec::<String>::new(), "{secret}");
            assert_eq!(search_for(secret).any_word().keys().await?.total, 0, "{secret}");
        }

        // Nor does the work say that there is one: a word that only such an entry has is asked for as often as one that none has.
        let count = counted();
        assert_eq!(found("planned").await?, Vec::<String>::new());
        let of_planned = count();
        assert_eq!(found("plonked").await?, Vec::<String>::new());
        assert_eq!(of_planned, count());

        // Its time comes, and nothing has run.
        app.travel_to(now + 1.hour());
        assert_eq!(found("planned").await?, ["A planned garden"]);
        // Written past the model, as nobody hears of it: what is asked is what the entry is now.
        for values in [
            db::values! { status: "draft" },
            db::values! { status: "Publish" },
            db::values! { published_at: now + 2.hours() },
            db::values! { public_slug: None::<String> },
        ] {
            let was = stored(planned.id).await?.expect("it is there");
            set(planned.id, values).await?;
            assert!(rows().await?.contains(&planned.id));
            assert_eq!(found("planned").await?, Vec::<String>::new());
            assert_eq!(of(search_for("garden")).await?.1, 3);
            set(
                planned.id,
                db::values! { status: "publish", published_at: was.published_at, public_slug: was.public_slug },
            )
            .await?;
            assert_eq!(found("planned").await?, ["A planned garden"]);
        }

        Ok(())
    })
    .await
}

#[laravel::test]
async fn an_entry_under_one_that_is_not_public_is_found_once_that_one_is() -> laravel::Result<()> {
    with_a_search("content_search_under", [nested_docs()], async |_, eve| {
        let top = under(doc(), eve, "Top", None).await?;
        let middle = under(doc(), eve, "Middle", Some(top.id)).await?;
        under(doc(), eve, "Garden", Some(middle.id)).await?;
        let of_it = async || {
            let page = search_for("garden").page(1).await?.expect("a page");
            let keys = search_for("garden").keys().await?;
            assert_eq!((page.total, page.entries.len()), (keys.total, keys.ids.len()));

            Ok::<_, laravel::Error>(page.entries.into_iter().map(|found| found.path).collect::<Vec<_>>())
        };
        assert_eq!(of_it().await?, ["top/middle/garden"]);
        for above in [top.id, middle.id] {
            for values in [
                db::values! { status: "draft" },
                db::values! { status: "trash" },
                db::values! { published_at: moment(NOW) + 1.hour() },
            ] {
                set(above, values).await?;
                assert_eq!(of_it().await?, Vec::<String>::new());
                set(above, db::values! { status: "publish", published_at: moment(NOW) }).await?;
                assert_eq!(of_it().await?, ["top/middle/garden"]);
            }
        }
        // What moves is found where it is now.
        set(top.id, db::values! { slug: "start", public_slug: "start" }).await?;
        assert_eq!(of_it().await?, ["start/middle/garden"]);
        // A page is on the site whatever is above it.
        let team = plant(Kind::Page, eve, "Team", Status::Draft, moment(NOW)).await?;
        under(Kind::Page, eve, "Office", Some(team.id)).await?;
        assert_eq!(found("office").await?, ["Office"]);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn only_the_types_that_are_searched_now_are_looked_in() -> laravel::Result<()> {
    let parts = || ContentType::new("parts", "Parts").searchable(false);
    with_a_search("content_search_types", [docs(), parts()], async |app, eve| {
        for kind in [Kind::Post, Kind::Page, doc(), Kind::own("parts")] {
            under(kind, eve, &format!("The garden of {}", kind.name()), None).await?;
        }
        assert_eq!(of(search_for("garden")).await?.1, 3);
        for (kind, titles) in [
            (Kind::Post, vec!["The garden of post"]),
            (Kind::Page, vec!["The garden of page"]),
            (doc(), vec!["The garden of docs"]),
            (Kind::own("parts"), vec![]),
            (Kind::own("gone"), vec![]),
        ] {
            assert_eq!(of(search_for("garden").kind(kind)).await?.0, titles, "{}", kind.name());
            assert_eq!(search_for("garden").kind(kind).keys().await?.ids.len(), titles.len());
        }

        let of_two = search_for("garden").kind(doc()).kind(Kind::Page);
        assert_eq!(of(of_two).await?.0, ["The garden of docs", "The garden of page"]);
        let one_of_them = search_for("garden").kind(Kind::own("gone")).kind(Kind::Page);
        assert_eq!(of(one_of_them).await?.1, 1);

        // A program gives an entry a type that isn't searched, and takes it back.
        let mut garden = titled("The garden of docs").await?;
        update!(garden {
            kind: Kind::own("parts")
        })
        .await?;
        assert_eq!(of(search_for("garden")).await?.1, 2);
        for kind in [doc(), Kind::own("parts")] {
            assert_eq!(of(search_for("garden docs").kind(kind)).await?.1, 0);
        }
        update!(garden { kind: doc() }).await?;
        assert_eq!(of(search_for("garden docs").kind(doc())).await?.1, 1);

        // The same table with a site that leaves a type out, or doesn't have it any more.
        for (content, left) in [
            (content(Search::new().without(Kind::Page), [docs()]), 2),
            (content(Search::new(), [docs().searchable(false)]), 2),
            (content(Search::new(), []), 2),
            (content(Search::new().without(Kind::Post).without(Kind::Page), []), 0),
        ] {
            let other = another_host(app, content, |app| app);
            other
                .scope(async || {
                    other.travel_to(moment(NOW));
                    assert_eq!(of(search_for("garden")).await?.1, left);
                    assert_eq!(rows().await?.len(), 3);

                    Ok::<_, laravel::Error>(())
                })
                .await?;
        }

        Ok(())
    })
    .await
}

#[laravel::test]
async fn every_word_has_to_be_there_and_the_title_counts_the_most() -> laravel::Result<()> {
    with_a_search("content_search_words", [], async |_, eve| {
        post(eve, "Roses in water", "<p>Nothing of note</p>").await?;
        post(eve, "Water", "<p>The roses stand in it</p>").await?;
        post(eve, "Often", "<p>roses water, roses water, roses water</p>").await?;
        post(eve, "Once", "<p>Water the rose<b>s</b></p>").await?;
        post(eve, "One of them", "<p>Water the tulips</p>").await?;
        post(eve, "Newest", "<p>Caf\u{e9}: roses and water</p>").await?;
        let all = ["Roses in water", "Water", "Often", "Newest", "Once"];
        for typed in [
            "roses water",
            "WATER Roses",
            "  roses\twater  ",
            "roses, water!",
            "water rose",
            "r\u{f3}ses w\u{e4}ter",
        ] {
            assert_eq!(found(typed).await?, all, "{typed}");
        }
        assert_eq!(found("water tul").await?, ["One of them"]);
        assert_eq!(found("tul water").await?, Vec::<String>::new());
        assert_eq!(found("roses tulips").await?, Vec::<String>::new());
        assert_eq!(found("cafe").await?, ["Newest"]);
        // Where one is enough, those with all of them come first.
        let (any, total) = of(search_for("tulips rose").any_word()).await?;
        assert_eq!((any.len(), total), (6, 6));
        assert_eq!(any[0], "Roses in water");
        // Nothing has the word as it was typed.
        assert_eq!(found("waters").await?.len(), 6);
        assert_eq!(found("tulipss").await?, ["One of them"]);

        Ok(())
    })
    .await
}

/// A name of a program is found whole, by each of its words, and by how a part of it goes on.
#[laravel::test]
async fn names_are_found_whole_and_by_their_parts() -> laravel::Result<()> {
    with_a_search("content_search_names", [], async |_, eve| {
        let body = "<p>Call <code>Admin::menu</code> and look into <code>content_menu_items</code>, or run it with \
                    <code>--no-restart</code>. <code>$wpdb</code>, an <code>HttpClient</code>, an <code>XMLHttpRequest</code> and \
                    <code>user.name@host</code> on PostgreSQL 17.2.</p>";
        post(eve, "Names", body).await?;
        post(eve, "Apart", "<p>The admin of a menu has content, and items of it.</p>").await?;
        for (typed, finds) in [
            ("Admin::menu", vec!["Names", "Apart"]),
            ("admin menu", vec!["Apart", "Names"]),
            ("adminmenu", vec!["Names"]),
            ("menu", vec!["Apart", "Names"]),
            ("content_menu_items", vec!["Names", "Apart"]),
            ("menu_items", vec!["Apart", "Names"]),
            ("items", vec!["Apart", "Names"]),
            ("--no-restart", vec!["Names"]),
            ("restart", vec!["Names"]),
            ("rest", vec!["Names"]),
            ("$wpdb", vec!["Names"]),
            ("wpdb", vec!["Names"]),
            ("HttpClient", vec!["Names"]),
            ("http client", vec!["Names"]),
            ("client", vec!["Names"]),
            ("httpcli", vec!["Names"]),
            ("request", vec!["Names"]),
            ("user.name@host", vec!["Names"]),
            ("name@host", vec!["Names"]),
            ("PostgreSQL 17", vec!["Names"]),
            ("17.2", vec!["Names"]),
            // The end of a word is no part of it.
            ("start", vec![]),
            ("lient", vec![]),
        ] {
            assert_eq!(found(typed).await?, finds, "{typed}");
        }

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_language_without_spaces_finds_what_it_says() -> laravel::Result<()> {
    with_a_search("content_search_rows", [], async |_, eve| {
        post(eve, "東京の天気", "<p>今日は晴れです。</p>").await?;
        post(eve, "京都", "<p>お寺がたくさんあります。</p>").await?;
        post(eve, "อากาศ", "<p>วันนี้อากาศดี</p>").await?;
        post(eve, "Київ", "<p>Сьогодні сонячно \u{1F31E}</p>").await?;
        post(eve, "שלום", "<p>שָׁלוֹם עולם</p>").await?;
        for (typed, finds) in [
            ("東京", vec!["東京の天気"]),
            ("天気", vec!["東京の天気"]),
            ("東京の天気", vec!["東京の天気"]),
            ("京", vec!["京都", "東京の天気"]),
            ("今日 東京", vec!["東京の天気"]),
            ("大阪", vec![]),
            ("อากาศ", vec!["อากาศ"]),
            ("КИЇВ", vec!["Київ"]),
            ("сьог", vec!["Київ"]),
            ("שלום", vec!["שלום"]),
            ("\u{1F31E}", vec![]),
        ] {
            assert_eq!(found(typed).await?, finds, "{typed}");
        }

        Ok(())
    })
    .await
}

#[laravel::query]
struct Looking {
    s: Option<String>,
    page: Option<u64>,
}

/// `GET /find?s=…`
async fn find(Query(looking): Query<Looking>) -> laravel::Result<View> {
    let search = search_for(looking.s.as_deref().unwrap_or_default()).kind(Kind::Post);
    let text = search.text().to_owned();
    let Some(found) = search.page(looking.page.unwrap_or(1)).await? else {
        laravel::abort!(404);
    };

    Ok(view("host::find", data! { text => text, found => found }))
}

/// An application without a theme shows what is found on a page of its own.
#[laravel::test]
async fn a_page_of_the_applications_own_shows_what_is_found() -> laravel::Result<()> {
    with_any_host(
        "content_search_own_page",
        content(Search::new(), [docs()]),
        |app| {
            app.with_services(|app| {
                app.views().namespace("host", laravel::embed!("tests/views"));
            })
            .with_routing(|routing, _| {
                routing.web(|route| {
                    route.get("/find", find);
                });
            })
        },
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let water = post(&eve, "Water and light", "<p>The roses stand in <b>water</b></p>").await?;
            under(doc(), &eve, "Water", None).await?;
            let slug = water.public_slug.expect("it is public");
            let page = app.get("/find?s=%22Water%22").await;
            page.assert_ok();
            for there in [
                "value=\"&quot;Water&quot;\"",
                "<h1>1 found</h1>",
                &format!("<h2><a href=\"/blog/{slug}\">Water and light</a></h2>"),
                "<p>The roses stand in <mark>water</mark></p>",
            ] {
                assert!(page.text().contains(there), "{there} in {}", page.text());
            }
            assert!(app.get("/find").await.text().contains("<h1>0 found</h1>"));
            app.get("/find?s=water&page=2").await.assert_not_found();

            Ok(())
        },
    )
    .await
}

/// What a search asks the database, however much there is and however much of it is found.
#[laravel::test]
async fn a_search_runs_a_fixed_number_of_statements() -> laravel::Result<()> {
    with_a_search("content_search_statements", [nested_docs()], async |_, eve| {
        let count = counted();
        // PostgreSQL is told how long each may take, in a transaction that begins and is undone.
        let told = if driver() == "postgres" { 3 } else { 0 };
        for many in [1, 9] {
            for number in 0..many {
                let above = under(doc(), eve, &format!("Garden {many}{number}"), None).await?.id;
                under(doc(), eve, &format!("Water {many}{number}"), Some(above)).await?;
                post(eve, &format!("Roses {many}{number}"), "<p>Water</p>").await?;
            }
            for (search, runs) in [
                // The keys and how many, and the texts of those that are shown.
                (search_for("water").kind(Kind::Post), 2),
                // And where they stand.
                (search_for("water"), 3),
                // Nothing has the word. One that is too short has no ending to do without.
                (search_for("iris"), 1),
                (search_for("tulipsss"), 3),
            ] {
                count();
                let page = search.clone().page(1).await?;
                assert_eq!(count(), runs + told, "{search:?} finds {page:?}");
            }
            count();
            search_for("water").keys().await?;
            assert_eq!(count(), 1 + told);
        }

        Ok(())
    })
    .await
}

/// Nothing that somebody types is a word of a database's own.
#[laravel::test]
async fn signs_mean_nothing() -> laravel::Result<()> {
    with_a_search("content_search_signs", [], async |_, eve| {
        post(eve, "Water garden", "<p>The roses, 100% of them</p>").await?;
        for typed in [
            "water' & 'garden",
            "\"water\" -garden",
            "+water +garden",
            "water:garden",
            "water* garden*",
            "(water) | !garden",
            "water <-> garden",
            "water\\ garden\\",
            "^water ~garden",
            "{water} @garden",
            "water%garden_",
            "water; garden --",
            "water\u{0}garden",
            "water /* garden */",
            "'':*water'' ''garden",
            "title:water garden",
            "water \u{ff07}garden\u{2019}",
            "zzwater garden",
            "water =garden",
        ] {
            let expected: &[&str] = if typed.contains("title") || typed.contains("zz") {
                &[]
            } else {
                &["Water garden"]
            };
            assert_eq!(found(typed).await?, expected, "{typed:?}");
        }
        let count = counted();
        for nothing in [
            "",
            "   ",
            "*",
            "\"\"",
            "' or 1=1".split_at(1).0,
            "-+*&|!():<>@^{}%_\\;'\"",
            "\u{0}\u{1b}\u{200b}",
        ] {
            assert_eq!(found(nothing).await?, Vec::<String>::new());
        }
        assert_eq!(count(), 0, "nothing was asked for");
        // The words that databases have for their own are words.
        post(eve, "A near miss", "<p>Not this and that, or the www of it</p>").await?;
        for typed in [
            "NEAR(a miss)",
            "NOT this",
            "this AND that",
            "OR",
            "the",
            "www",
            "a",
            "it",
        ] {
            assert!(found(typed).await?.contains(&"A near miss".to_owned()), "{typed}");
        }

        Ok(())
    })
    .await
}

#[laravel::test]
async fn each_entry_is_on_one_page_of_ten_at_most() -> laravel::Result<()> {
    with_a_search("content_search_pages", [], async |_, eve| {
        let mut ids = Vec::new();
        // All at the same time: the key has the last word.
        for number in 0..23 {
            ids.push(under(Kind::Post, eve, &format!("Post {number}"), None).await?.id);
        }
        ids.reverse();
        let mut seen = Vec::new();
        for (number, many) in [(1, 10), (2, 10), (3, 3)] {
            let page = search_for("post").page(number).await?.expect("a page");
            assert_eq!((page.total, page.page, page.last_page), (23, number, 3));
            assert_eq!(page.entries.len(), many);
            seen.extend(page.entries.into_iter().map(|found| found.entry.id));
        }
        assert_eq!(seen, ids);
        assert!(search_for("post").page(4).await?.is_none());
        let keys = search_for("post").keys().await?;
        assert_eq!((keys.ids, keys.total), (ids, 23));

        // Two on a page: of twelve pages ten are there.
        let two = || search_for("post").per_page(2);
        let last = two().page(10).await?.expect("the tenth");
        assert_eq!((last.total, last.last_page, last.entries.len()), (23, 10, 2));
        // No number of a page that there can't be costs a statement.
        let count = counted();
        for number in [0, 11, u64::MAX] {
            assert!(two().page(number).await?.is_none());
        }
        assert_eq!(count(), 0);
        assert_eq!(
            search_for("post")
                .per_page(1_000)
                .page(1)
                .await?
                .expect("a page")
                .entries
                .len(),
            20
        );
        // Nothing found has one page.
        let none = search_for("nothing").page(1).await?.expect("a page");
        assert_eq!(
            (none.total, none.page, none.last_page, none.entries.len()),
            (0, 1, 1, 0)
        );
        assert!(search_for("nothing").page(2).await?.is_none());
        assert!(search_for("").page(2).await?.is_none());

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_result_shows_the_words_where_they_stand() -> laravel::Result<()> {
    with_a_search("content_search_pieces", [], async |_, eve| {
        let far = "<p>lorem ipsum dolor</p>".repeat(200);
        let body = format!("{far}<h2>How to water</h2><p>Give the <i>roses</i> &lt;some&gt; w<b>ate</b>r.</p>{far}");
        let roses = post(eve, "Roses", &body).await?;
        let mut tulips = under(Kind::Post, eve, "Tulips <b>", None).await?;
        update!(tulips {
            excerpt: "Of bulbs & <em>water</em>",
            body: "<p>In spring</p>"
        })
        .await?;
        let first = async |typed: &str| {
            let page = search_for(typed).page(1).await?.expect("a page");

            Ok::<_, laravel::Error>(page.entries.into_iter().next().expect("an entry").piece)
        };

        let piece = first("roses water").await?;
        assert!(
            piece
                .marked
                .contains("How to <mark>water</mark> · Give the <mark>roses</mark> &lt;some&gt; <mark>water</mark>."),
            "{}",
            piece.marked
        );
        assert!(
            piece.text.contains("How to water · Give the roses <some> water."),
            "{}",
            piece.text
        );
        let heading = piece.heading.expect("a heading");
        assert_eq!((&*heading.id, &*heading.text), ("how-to-water", "How to water"));
        // Of an excerpt, where the text has none of them, and how it begins where the title alone does.
        assert_eq!(
            first("bulbs").await?.marked,
            "Of <mark>bulbs</mark> &amp; &lt;em&gt;water&lt;/em&gt;"
        );
        assert_eq!(
            first("tulips").await?.marked,
            "Of bulbs &amp; &lt;em&gt;water&lt;/em&gt;"
        );
        assert_eq!(first("spring").await?.marked, "In <mark>spring</mark>");
        assert!(first("roses").await?.marked.contains("<mark>roses</mark>"));
        // Found by what is left of the word, and marked by that.
        assert!(first("rosess").await?.marked.contains("<mark>roses</mark>"));

        // For a page that reads the entries itself.
        let keys = search_for("water").keys().await?;
        assert_eq!(keys.ids.len(), 2);
        assert!(keys.ids.contains(&roses.id));
        assert!(keys.piece_of(&body).marked.contains("<mark>water</mark>"));
        assert_eq!(keys.piece_of("<p>nothing</p>").marked, "nothing");
        assert_eq!(keys.marked("Water & <b>"), "<mark>Water</mark> &amp; &lt;b&gt;");

        Ok(())
    })
    .await
}

/// What a search sets for itself on PostgreSQL.
async fn settings() -> laravel::Result<Vec<String>> {
    if driver() != "postgres" {
        return Ok(Vec::new());
    }
    let asks = "select name || setting from pg_settings \
                where name in ('statement_timeout', 'enable_seqscan', 'jit', 'plan_cache_mode') order by name";
    let set: Vec<(String,)> = db::default_connection()?.query(asks).select_as().await?;

    Ok(set.into_iter().map(|(set,)| set).collect())
}

/// What one change has written and not kept is found by nobody else. Within it, it is found where the database's index has it.
#[laravel::test]
async fn a_search_within_a_change_leaves_the_change_as_it_is() -> laravel::Result<()> {
    with_a_search("content_search_within", [], async |_, eve| {
        post(eve, "Kept", "<p>rose</p>").await?;
        let before = settings().await?;
        let ended: laravel::Result<()> = db::transaction(async |_| {
            post(eve, "Undone", "<p>rose</p>").await?;
            let within = found("rose").await?;
            if matches!(&*driver(), "sqlite" | "postgres") {
                assert_eq!(within, ["Undone", "Kept"]);
            } else {
                assert_eq!(within, ["Kept"]);
            }
            assert_eq!(settings().await?, before, "the rest of the change has its own");
            // The change goes on, and writes as it did before.
            post(eve, "Undone as well", "<p>tulip</p>").await?;
            assert_eq!(having_word("rose").await?.len(), 2);

            Err(laravel::Error::msg("undone"))
        })
        .await;
        assert_eq!(ended.expect_err("it was undone").to_string(), "undone");
        assert_eq!(found("rose").await?, ["Kept"]);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn without_a_search_whoever_writes_the_call_is_told() {
    let app = create();
    app.scope(async || {
        let error = search_for("water").page(1).await.expect_err("there is none");
        assert!(error.to_string().contains(".search(Search::new())"), "{error}");
        assert!(search_for("water").keys().await.is_err());
        assert_eq!(search_for("  Water \n garden ").text(), "Water garden");
    })
    .await;
}

/// The entries of a page are read after they were found. One that was taken back between the two isn't shown.
#[laravel::test]
async fn an_entry_that_is_taken_back_meanwhile_is_not_shown() -> laravel::Result<()> {
    with_a_search("content_search_meanwhile", [], async |app, eve| {
        let secret = post(eve, "Secret", "<p>rose</p>").await?.id;
        post(eve, "Public", "<p>rose</p>").await?;
        let other = another_host(app, content(Search::new(), []), |app| app);
        let once = Once::new();
        db::listen(move |query| {
            if !query.sql.contains("count(*) over ()") {
                return;
            }
            once.call_once(|| {
                // Somebody else's change, while this search waits for its next statement.
                let changes = other.scope(async || set(secret, db::values! { status: "draft" }).await);
                std::thread::scope(|threads| {
                    threads.spawn(|| {
                        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();

                        runtime.expect("a runtime").block_on(changes).expect("it was changed");
                    });
                });
            });
        });
        let page = search_for("rose").page(1).await?.expect("a page");
        let titles: Vec<String> = page.entries.into_iter().map(|found| found.entry.title).collect();
        assert_eq!((titles, page.total), (vec!["Public".to_owned()], 2));
        assert_eq!(found("rose").await?, ["Public"]);

        Ok(())
    })
    .await
}

/// What somebody looked for is theirs: it is handed to the database beside the statement, and no log has it.
#[laravel::test]
async fn nobody_is_told_what_was_looked_for() -> laravel::Result<()> {
    with_a_search("content_search_quiet", [], async |_, eve| {
        post(eve, "Zebra", "<p>zebra</p>").await?;
        let statements: Arc<Mutex<Vec<String>>> = Arc::default();
        let heard = Arc::clone(&statements);
        db::listen(move |query| heard.lock().unwrap().push(format!("{query:?}")));
        keep_the_log();
        logged();
        assert_eq!(found("zebra zebr").await?, ["Zebra"]);
        assert_eq!(found("zebras").await?, ["Zebra"]);
        let (statements, logged) = (statements.lock().unwrap().join("\n"), logged().join("\n"));
        assert!(statements.contains("content_search"), "{statements}");
        for said in [statements, logged] {
            assert!(!said.to_lowercase().contains("zebr"), "{said}");
        }

        Ok(())
    })
    .await
}

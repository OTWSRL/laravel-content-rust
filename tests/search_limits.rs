//! One who searches costs the others little: a few searches at a time, each with its time, and the pages have their connections.

mod common;

use std::time::{Duration, Instant};

use common::searching::{InTheWay, content};
use common::server::with_any_host;
use common::types::under;
use common::*;
use laravel::db;
use laravel::http::StatusCode;
use laravel::task;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Search, SearchIsBusy, search_for};
use tokio::time::sleep;

const SAID: &str = "There are too many searches at the moment. Try again in a moment.";

/// Runs `test` with a site that has a search, one post about a garden, and up to `connections` to a database of its own.
async fn with_connections(
    name: &str,
    connections: &str,
    test: impl AsyncFn(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    with_any_host(
        name,
        content(Search::new(), []),
        |app| {
            app.with_env("DB_MAX_CONNECTIONS", connections)
                .with_routing(|routing, _| {
                    routing.web(|route| {
                        route.get("/find", find);
                    });
                })
        },
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            under(Kind::Post, &eve, "Garden", None).await?;
            assert_eq!(total().await?, 1);

            test(app).await
        },
    )
    .await
}

async fn find() -> laravel::Result<String> {
    Ok(format!(
        "{} found",
        search_for("garden").page(1).await?.expect("a page").total
    ))
}

async fn total() -> laravel::Result<u64> {
    Ok(search_for("garden").keys().await?.total)
}

/// How many statements about the search are on their way at the server.
async fn on_their_way() -> laravel::Result<i64> {
    let asks = match &*driver() {
        "sqlite" => return Ok(0),
        "postgres" => {
            "select count(*) from pg_stat_activity where datname = current_database() and state = 'active' \
             and query like '%content_search%' and query not like '%pg_stat_activity%'"
        }
        _ => {
            "select count(*) from information_schema.processlist where db = database() and info like '%content_search%' \
             and info not like '%processlist%'"
        }
    };
    let many: Option<(i64,)> = db::default_connection()?.query(asks).select_one_as().await?;

    Ok(many.map_or(0, |(many,)| many))
}

/// The database ends a statement that takes too long, and has nothing left of it: neither the statement nor its limit.
#[laravel::test]
async fn the_database_ends_what_takes_too_long() -> laravel::Result<()> {
    with_connections("content_search_too_long", "3", async |app| {
        let limit = async || {
            let asks = match &*driver() {
                "sqlite" => return Ok(String::new()),
                "postgres" => "select current_setting('statement_timeout') || current_setting('enable_seqscan')",
                "mysql" => "select cast(@@session.max_execution_time as char)",
                _ => "select cast(@@session.max_statement_time as char)",
            };
            let limit: Option<(String,)> = db::default_connection()?.query(asks).select_one_as().await?;

            Ok::<_, laravel::Error>(limit.expect("a setting").0)
        };
        let before = limit().await?;
        let in_the_way = InTheWay::of_every_search().await?;
        let began = Instant::now();
        let error = total().await.expect_err("nobody can answer that");
        let took = began.elapsed();
        assert!(error.is::<SearchIsBusy>(), "{error:?}");
        assert!((2_900..4_500).contains(&took.as_millis()), "{took:?}");
        assert_eq!(on_their_way().await?, 0);

        // To whoever passes it on, it is an answer.
        let answer = app.get("/find").header("accept", "application/json").await;
        answer.assert_status(StatusCode::TOO_MANY_REQUESTS);
        answer.assert_header("retry-after", "5");
        answer.assert_json_path("message", SAID);

        in_the_way.goes_away().await?;
        for _ in 0..6 {
            assert_eq!(limit().await?, before);
            assert_eq!(total().await?, 1);
        }
        app.get("/find").await.assert_see("1 found");

        Ok(())
    })
    .await
}

/// Four look at a time, sixty-four wait for a moment, and whoever comes after those is told at once. Pages are read meanwhile.
#[laravel::test]
async fn only_a_few_search_at_a_time() -> laravel::Result<()> {
    with_connections("content_search_at_once", "10", async |_| {
        let in_the_way = InTheWay::of_every_search().await?;
        let searches: Vec<_> = (0..73)
            .map(|_| {
                task::spawn(async {
                    let began = Instant::now();
                    let error = total().await.expect_err("nobody can answer that");
                    assert!(error.is::<SearchIsBusy>(), "{error:?}");

                    began.elapsed()
                })
            })
            .collect();
        sleep(Duration::from_millis(700)).await;
        let began = Instant::now();
        for _ in 0..20 {
            assert_eq!(Account::query().count().await?, 1);
        }
        assert!(began.elapsed() < Duration::from_millis(1_000), "{:?}", began.elapsed());
        if driver() != "sqlite" {
            assert_eq!(on_their_way().await?, 4);
        }
        let mut took = Vec::new();
        for search in searches {
            took.push(search.await?.as_millis());
        }
        took.sort_unstable();
        let (at_once, waited) = took.split_at(5);
        let (waited, looked) = waited.split_at(64);
        assert!(at_once.iter().all(|took| *took < 600), "{took:?}");
        assert!(waited.iter().all(|took| (1_900..2_900).contains(took)), "{took:?}");
        assert!(looked.iter().all(|took| (2_900..5_200).contains(took)), "{took:?}");

        in_the_way.goes_away().await?;
        assert_eq!(total().await?, 1);

        Ok(())
    })
    .await
}

/// Somebody who doesn't wait for the answer has their place until the database is through with it. Given to the next, it would
/// have as many statements on their way there as people come and go.
#[laravel::test]
async fn a_place_is_free_again_when_the_database_is_through() -> laravel::Result<()> {
    with_connections("content_search_gone_again", "3", async |_| {
        let in_the_way = InTheWay::of_every_search().await?;
        let left = tokio::time::timeout(Duration::from_millis(300), total()).await;
        assert!(left.is_err(), "it was waited for");
        if driver() != "sqlite" {
            assert_eq!(on_their_way().await?, 1);
        }
        // There is one place for three connections.
        let began = Instant::now();
        let error = total().await.expect_err("the place is taken");
        assert!(error.is::<SearchIsBusy>(), "{error:?}");
        assert!(
            (1_900..2_600).contains(&began.elapsed().as_millis()),
            "{:?}",
            began.elapsed()
        );

        in_the_way.goes_away().await?;
        assert_eq!(total().await?, 1);

        Ok(())
    })
    .await
}

/// With one connection there is one search at a time, and with two a page has the other.
#[laravel::test]
async fn a_small_application_searches_too() -> laravel::Result<()> {
    for connections in ["1", "2"] {
        with_connections("content_search_small", connections, async |_| {
            let searches: Vec<_> = (0..12).map(|_| task::spawn(async { total().await })).collect();
            for _ in 0..12 {
                assert_eq!(Account::query().count().await?, 1);
            }
            for search in searches {
                assert_eq!(search.await??, 1);
            }

            Ok(())
        })
        .await?;
    }

    Ok(())
}

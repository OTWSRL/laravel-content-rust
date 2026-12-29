//! Settings → Reading, and a site to see from what it does.

use std::time::{Duration, Instant};

use laravel::foundation::{Application, ApplicationBuilder};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::view::Html;
use otwdesign_content::discourages_search_engines;

use super::page;

pub const SCREEN: &str = "/admin/settings/reading";
pub const TICK: &str = "content:search-engines";
pub const DISCOURAGED: [&str; 1] = ["noindex, nofollow"];
pub const NOTHING: [&str; 0] = [];

/// What an answer tells search engines.
pub fn told(answer: &TestResponse) -> Vec<String> {
    answer
        .headers()
        .get_all("x-robots-tag")
        .iter()
        .map(|said| said.to_str().expect("a header in letters").to_owned())
        .collect()
}

/// Ticks the box, or takes the tick off, as the screen does it.
pub async fn tick(app: &Application, session: &TestResponse, on: bool) -> TestResponse {
    let screen = page(app, session, SCREEN).await;
    let seen = screen["options"]["seen"].as_str().expect("the form's mark").to_owned();

    app.put(SCREEN)
        .with_cookies_from(session)
        .form([
            ("seen", seen.as_str()),
            ("values[discourage_search_engines]", if on { "1" } else { "" }),
        ])
        .await
}

/// A site with one page, which reads nothing, and one that asks whether search engines are discouraged.
pub fn with_a_page(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_routing(|routing, _| {
        routing.web(|route| {
            route.get("/front/page", async || Html::raw("<h1>Front</h1>".to_owned()));
            route.get("/front/asks", async || -> laravel::Result<String> {
                Ok(discourages_search_engines().await?.to_string())
            });
        });
    })
}

/// Waits until the pages of `app` say `what`: a look that a visit began ends when it ends.
pub async fn follows(app: &Application, what: &[&str]) {
    let begun = Instant::now();
    while told(&app.get("/front/page").await) != what {
        assert!(begun.elapsed() < Duration::from_secs(4), "it never said {what:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

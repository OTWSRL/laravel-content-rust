//! The page that a theme draws of what a visitor looks for: for them alone, kept by nobody, and never a page of its own to a
//! search engine.

mod common;

use common::menus::{entry, front, link, stored};
use common::searching::{InTheWay, asked_of_the_table, content, drop_it, post};
use common::server::with_any_host;
use common::site::{as_visitors_see_it, begun, html, line, probe, said, set as choose};
use common::types::{doc, nested_docs, set, under};
use common::*;
use laravel::db::{self, values};
use laravel::http::middleware::Throttle;
use laravel::http::{Next, StatusCode, middleware};
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::view::view;
use otwdesign_content::{ContentType, Kind, Search, Status, Theme, in_theme, redraw_pages};

/// Runs `test` with a site that `theme` draws, with `search` and `types`, and a database of its own: MySQL finds by its index
/// only what is kept for good.
async fn with_a_site(
    name: &str,
    (theme, search): (Theme, Search),
    types: impl IntoIterator<Item = ContentType>,
    test: impl AsyncFn(&Application, &Account) -> laravel::Result<()>,
) -> laravel::Result<()> {
    with_any_host(
        name,
        content(search, types).theme(theme),
        as_visitors_see_it,
        async |app| {
            let ada = account_as("Ada", "administrator").await?;

            test(app, &ada).await
        },
    )
    .await
}

/// The titles of what a page lists, one after the other.
fn listed(page: &str) -> Vec<&str> {
    said(page, "listed")
        .into_iter()
        .map(|listed| listed.split(" > ").next().unwrap_or_default())
        .collect()
}

#[track_caller]
fn is_for_one(answer: &TestResponse) {
    answer.assert_header("cache-control", "private, no-store");
    answer.assert_header_missing("etag");
}

#[laravel::test]
async fn what_was_found_stands_on_a_page_of_the_theme() -> laravel::Result<()> {
    with_a_site(
        "content_site_search",
        (probe(), Search::new()),
        // The second has no address, so nobody could open what is found of it.
        [nested_docs().singular("Doc"), ContentType::new("notes", "Notes")],
        async |app, ada| {
            under(Kind::own("notes"), ada, "Warm water, noted", None).await?;
            post(
                ada,
                "A bath",
                "<p>The water of <b>a</b> bath is warm &amp; \"deep\".</p>",
            )
            .await?;
            let above = under(doc(), ada, "Care", None).await?.id;
            under(doc(), ada, "Warm water", Some(above)).await?;
            let draft = post(ada, "Warm water, not said yet", "").await?.id;
            set(draft, values! { status: "draft" }).await?;

            let answer = app.get("/search?s=warm+water").await;
            answer.assert_ok();
            is_for_one(&answer);
            let page = answer.text();
            assert_eq!(
                line(&page, "here"),
                "search | Search results for \u{201c}warm water\u{201d} | /search?s=warm%20water"
            );
            assert_eq!(line(&page, "search"), "/search | warm water |  | false");
            assert_eq!(listed(&page), ["Warm water", "A bath"]);
            assert!(
                page.contains("| The <mark>water</mark> of a bath is <mark>warm</mark> &amp; &quot;deep&quot;. |"),
                "{page}"
            );
            assert!(page.contains("Warm water > /docs/care/warm-water |"), "{page}");
            assert_eq!(line(&page, "types"), "[Doc][Post]");
            assert!(line(&page, "pagination").starts_with("1 of 1, 2 in all |"), "{page}");
            assert!(page.contains("<body class=\"search\">"), "{page}");
            assert!(
                page.contains("<title>Search results for \u{201c}warm water\u{201d} "),
                "{page}"
            );
            // Nobody is led here by a search engine, and no address says that it is the one to keep.
            assert!(
                page.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"),
                "{page}"
            );
            assert!(
                !page.contains("rel=\"canonical\"") && !page.contains("og:url"),
                "{page}"
            );

            // One type alone, and one that there isn't.
            for (kind, says, found) in [
                ("docs", "docs", vec!["Warm water"]),
                ("post", "post", vec!["A bath"]),
                ("", "", vec!["Warm water", "A bath"]),
                ("nothing", "", vec![]),
                ("notes", "", vec![]),
                ("Docs", "", vec![]),
            ] {
                let page = html(app, &format!("/search?s=warm+water&type={kind}")).await;
                assert_eq!(listed(&page), found, "{kind}");
                assert_eq!(line(&page, "search"), format!("/search | warm water | {says} | false"));
            }
            let page = html(app, "/search?s=warm+water&type=docs").await;
            assert!(
                line(&page, "here").ends_with("| /search?s=warm%20water&amp;type=docs"),
                "{page}"
            );
            let page = html(app, "/search?s=nothing+like+it").await;
            assert!(listed(&page).is_empty());
            assert!(line(&page, "pagination").starts_with("1 of 1, 0 in all |"), "{page}");

            Ok(())
        },
    )
    .await
}

/// The page with the form is a page as any other.
#[laravel::test]
async fn the_page_is_there_before_anybody_looks_for_anything() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_form",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            post(ada, "A bath", "<p>Warm.</p>").await?;
            let asked = asked_of_the_table();
            for path in [
                "/search",
                "/search?s=",
                "/search?s=+%20",
                "/search?type=post",
                "/search?page=1",
            ] {
                let answer = app.get(path).await;
                answer.assert_ok();
                answer.assert_header("cache-control", "public, no-cache");
                let page = answer.text();
                assert_eq!(line(&page, "here"), "search | Search | /search", "{path}");
                assert_eq!(line(&page, "search"), "/search |  |  | false");
                assert!(listed(&page).is_empty() && page.contains("noindex"), "{page}");
            }
            for path in ["/search?page=2", "/search?page=0", "/search?page=x"] {
                app.get(path).await.assert_not_found();
            }
            assert!(asked().is_empty());

            // In another spelling it is led to its own, with what was looked for.
            for (path, to) in [
                ("/Search?s=Warm", "/search?s=Warm"),
                ("/search/?s=warm&page=2", "/search?s=warm&page=2"),
                ("/SEARCH/", "/search"),
            ] {
                let answer = app.get(path).await;
                answer.assert_status(StatusCode::MOVED_PERMANENTLY);
                answer.assert_header("location", to);
            }

            Ok(())
        },
    )
    .await
}

#[laravel::test]
async fn what_was_found_goes_on_for_ten_pages_at_most() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_pages",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            for number in 0..23 {
                post(ada, &format!("Bath {number}"), "").await?;
            }
            let session = enter(app, "Ada").await;
            choose(
                app,
                &session,
                "/admin/settings/reading",
                &[("front", "posts"), ("posts_per_page", "2")],
            )
            .await
            .assert_found();
            let mut seen = Vec::new();
            let mut next = "/search?s=bath&type=post".to_owned();
            for number in 1..=10 {
                let page = html(app, &next).await;
                let pages = line(&page, "pagination").to_owned();
                assert!(pages.starts_with(&format!("{number} of 10, 23 in all |")), "{pages}");
                seen.extend(listed(&page).into_iter().map(str::to_owned));
                pages
                    .split(" | ")
                    .nth(2)
                    .unwrap_or_default()
                    .trim()
                    .replace("&amp;", "&")
                    .clone_into(&mut next);
                if number == 1 {
                    assert_eq!(next, "/search?s=bath&type=post&page=2");
                }
            }
            assert_eq!(next, "", "the last page leads to no further one");
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), 20);

            let asked = asked_of_the_table();
            for page in ["11", "12", "999999999999999999999", "0", "-1", "x"] {
                app.get(&*format!("/search?s=bath&page={page}"))
                    .await
                    .assert_not_found();
            }
            assert!(asked().is_empty(), "an address that no search has costs no search");
            // One that this search doesn't have is nothing either.
            let beyond = app.get("/search?s=bath+22&page=2").await;
            beyond.assert_not_found();
            is_for_one(&beyond);

            Ok(())
        },
    )
    .await
}

/// Whatever somebody types is a text on the page: in its title, in the form, in its addresses.
#[laravel::test]
async fn what_was_typed_is_a_text_wherever_it_stands() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_typed",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            post(
                ada,
                "A bath",
                "<p>An alert: warm &lt;script&gt;alert(1)&lt;/script&gt; water.</p>",
            )
            .await?;
            for typed in [
                "%22%3E%3Cscript%3Ealert(1)%3C%2Fscript%3E",
                "%27%22%3E%3Cimg+src%3Dx+onerror%3Dalert(1)%3E",
                "alert%0D%0ASet-Cookie%3A+a%3Db",
                "%7B%7B+site.title+%7D%7D+alert",
                "%00alert%FF",
                "alert%E2%80%AE%3C%2Ftitle%3E%3Cscript%3E",
            ] {
                let answer = app.get(&*format!("/search?s={typed}")).await;
                answer.assert_ok();
                answer.assert_header_missing("set-cookie");
                let page = answer.text();
                for never in ["<script>", "<img src=x", "\"><", "</title><"] {
                    assert!(!page.contains(never), "{typed}: {page}");
                }
            }
            let page = html(app, "/search?s=%7B%7B+site.title+%7D%7D+alert").await;
            assert!(line(&page, "search").contains("| {{ site.title }} alert |"), "{page}");
            let page = html(app, "/search?s=script").await;
            assert!(page.contains("warm &lt;<mark>script</mark>&gt;alert(1)"), "{page}");

            // Of what is longer than any question, the beginning is looked for, and shown.
            let page = html(app, &format!("/search?s={}", "a".repeat(5_000))).await;
            assert!(
                line(&page, "search").contains(&format!("| {} |", "a".repeat(120))),
                "{page}"
            );

            Ok(())
        },
    )
    .await
}

/// A page that everybody is sent is kept for a while. What was found is asked for each time, and nobody finds in the answers
/// of others what they looked for.
#[laravel::test]
async fn nothing_of_a_search_is_kept() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_kept",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            let bath = post(ada, "A bath", "<p>Warm.</p>").await?.id;
            let page = html(app, "/search?s=warm").await;
            assert_eq!(listed(&page), ["A bath"]);
            let asked = asked_of_the_table();
            assert_eq!(listed(&html(app, "/search?s=warm").await), ["A bath"]);
            assert_eq!(asked().len(), 1, "it is looked for again");
            // By a query that tells nobody of it.
            db::table("content_entries")
                .filter(db::col("id").eq(bath))
                .update(values! { status: "draft" })
                .await?;
            assert!(listed(&html(app, "/search?s=warm").await).is_empty());
            assert_eq!(line(&html(app, "/search").await, "search"), "/search |  |  | false");
            assert_eq!(line(&html(app, "/").await, "search"), "/search |  |  | false");

            // Nobody is told that what they have is still right.
            let again = app.get("/search?s=warm").header("if-none-match", "*").await;
            again.assert_ok();
            is_for_one(&again);

            Ok(())
        },
    )
    .await
}

/// A program saves outside of a transaction, and the search can't write its words: the entry is saved by then, so the page that was kept
/// of it is no more.
#[laravel::test]
async fn what_the_search_fails_at_is_on_no_kept_page() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_fails",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            let mut tea = post(ada, "Tea", "<p>Come in</p>").await?;
            assert!(html(app, "/blog/tea").await.contains("Come in"));
            drop_it().await?;

            assert!(
                update!(tea {
                    body: "<p>We are closed</p>"
                })
                .await
                .is_err()
            );
            assert!(html(app, "/blog/tea").await.contains("We are closed"));
            assert!(update!(tea { status: Status::Draft }).await.is_err());
            app.get("/blog/tea").await.assert_status(404);

            Ok(())
        },
    )
    .await
}

/// Where others look for too much, a visitor is told so on a page of the theme, and every other page is there as ever.
#[laravel::test]
async fn too_many_searches_are_said_on_a_page_of_the_theme() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_busy",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            let bath = post(ada, "A bath", "<p>Warm.</p>").await?;
            let at = format!("/blog/{}", bath.public_slug.clone().unwrap_or_default());
            html(app, &at).await;
            html(app, "/search?s=warm").await;
            let in_the_way = InTheWay::of_every_search().await?;
            let (busy, other) = tokio::join!(async { app.get("/search?s=warm&type=post").await }, async {
                app.get(&*at).await
            });
            other.assert_ok();
            busy.assert_status(StatusCode::TOO_MANY_REQUESTS);
            busy.assert_header("retry-after", "5");
            is_for_one(&busy);
            let page = busy.text();
            assert_eq!(
                line(&page, "here"),
                "search | Too many searches at the moment. Try again in a moment. | /search?s=warm&amp;type=post"
            );
            assert_eq!(line(&page, "search"), "/search | warm | post | true");
            assert!(listed(&page).is_empty() && page.contains("noindex"), "{page}");

            in_the_way.goes_away().await?;
            assert_eq!(listed(&html(app, "/search?s=warm&type=post").await), ["A bath"]);

            Ok(())
        },
    )
    .await
}

/// Who may edit what was found has an Edit link at it, and nothing is looked for twice for that.
#[laravel::test]
async fn an_editor_has_edit_links_at_what_was_found() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_editor",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            let bath = post(ada, "A bath", "<p>Warm.</p>").await?.id;
            let edit = format!("| edit /admin/posts/{bath}/edit");
            let session = enter(app, "Ada").await;
            let asked = asked_of_the_table();
            let seen = visit(app, &session, "/search?s=warm").await;
            seen.assert_ok();
            is_for_one(&seen);
            assert!(seen.text().contains(&edit), "{}", seen.text());
            assert!(seen.text().contains("<mark>Warm</mark>"), "{}", seen.text());
            assert_eq!(asked().len(), 1);
            // Somebody who is signed in and may not edit it is shown what everybody is, and that is theirs alone as well.
            account_as("Bob", "author").await?;
            let session = enter(app, "Bob").await;
            let seen = visit(app, &session, "/search?s=warm").await;
            is_for_one(&seen);
            assert!(!seen.text().contains("/admin/posts"), "{}", seen.text());
            let page = html(app, "/search?s=warm").await;
            assert!(!page.contains("/admin/"), "{page}");

            Ok(())
        },
    )
    .await
}

/// A site says where its search is. It comes before a page of that name, and before nothing else.
#[laravel::test]
async fn the_search_is_where_the_site_says() -> laravel::Result<()> {
    let search = Search::new().at("/find").without(Kind::Page);
    with_a_site("content_site_search_at", (probe(), search), [], async |app, ada| {
        for name in ["Find", "Search"] {
            under(Kind::Page, ada, name, None).await?;
        }
        let page = html(app, "/find?s=find").await;
        assert!(line(&page, "here").starts_with("search |"), "{page}");
        assert!(listed(&page).is_empty(), "pages are left out: {page}");
        let page = html(app, "/search?s=find").await;
        assert!(line(&page, "here").starts_with("entry | Search |"), "{page}");
        assert_eq!(line(&page, "search"), "/find |  |  | false");

        Ok(())
    })
    .await
}

/// Files come first: whoever asks for a folder of `public` is sent to its name with a `/` behind it, and what they look for goes
/// along.
#[laravel::test]
async fn a_folder_of_its_name_in_public_keeps_nobody_from_the_search() -> laravel::Result<()> {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("search-in-front");
    std::fs::create_dir_all(folder.join("public/search")).unwrap();
    with_any_host(
        "content_site_search_folder",
        content(Search::new(), []).theme(probe()),
        |app| as_visitors_see_it(app).with_env("APP_BASE_PATH", folder.to_str().unwrap()),
        async |app| {
            let page = app.get("/search?s=warm").follow_redirects().await;
            page.assert_ok();
            assert_eq!(line(&page.text(), "search"), "/search | warm |  | false");

            Ok(())
        },
    )
    .await
}

/// `GET /search`
async fn own(request: Request) -> laravel::Result<Response> {
    in_theme(request, "Ours", view("theme::index.html", ())).await
}

/// An application that answers at the address of the search itself has the words in the form of the theme all the same.
#[laravel::test]
async fn a_page_of_the_applications_own_knows_what_was_looked_for() -> laravel::Result<()> {
    with_any_host(
        "content_site_search_own",
        content(Search::new(), [nested_docs()]).theme(probe()),
        |app| {
            as_visitors_see_it(app).with_routing(|routing, _| {
                routing.web(|route| {
                    route.get("/search", own);
                    route.get("/other", own);
                });
            })
        },
        async |app| {
            let page = html(app, "/search?s=warm+%3Cb%3E&type=docs&page=99").await;
            assert!(line(&page, "here").starts_with("own | Ours |"), "{page}");
            assert_eq!(line(&page, "search"), "/search | warm &lt;b&gt; | docs | false");
            for path in ["/search", "/other?s=warm"] {
                let page = html(app, path).await;
                assert_eq!(line(&page, "search"), "/search |  |  | false", "{path}");
            }

            Ok(())
        },
    )
    .await
}

/// A theme needs no template for it: what draws a list draws this one.
#[laravel::test]
async fn a_theme_without_a_template_for_it_draws_it_as_a_list() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_begun",
        (begun(), Search::new()),
        [],
        async |app, ada| {
            post(ada, "A bath", "<p>Warm.</p>").await?;
            let page = html(app, "/search?s=warm").await;
            assert!(page.contains("Search results for \u{201c}warm\u{201d}</h1>"), "{page}");
            assert!(page.contains("A bath</a>"), "{page}");

            Ok(())
        },
    )
    .await
}

/// The menus stand there as on every page, and an item that leads to the search is the page that is shown, whatever was looked for.
#[laravel::test]
async fn the_menus_stand_on_the_page_of_a_search() -> laravel::Result<()> {
    with_a_site(
        "content_site_search_menus",
        (probe(), Search::new()),
        [],
        async |app, ada| {
            let water = post(ada, "Warm water", "").await?.id;
            stored(
                "Main",
                &["top"],
                &[front(), entry(water), link("Look for it", "/search")],
            )
            .await?;
            redraw_pages().await?;

            for path in ["/search", "/search?s=water", "/search?s=water&type=post"] {
                assert_eq!(
                    line(&html(app, path).await, "whole top"),
                    "[Home > /][Warm water > /blog/warm-water][Look for it > /search current active]",
                    "{path}"
                );
            }

            Ok(())
        },
    )
    .await
}

/// So many searches a minute each visitor has, on a site that says so.
#[middleware]
async fn few_searches(request: Request, next: Next) -> laravel::Result<Response> {
    if request.path() != "/search" {
        return Ok(next.run(request).await);
    }

    Throttle::per_minute(2).bucket("searches").handle(request, next).await
}

/// The places are everybody's. A site that gives each visitor so many searches does it in front of everything, where the pages of
/// the theme are behind it too.
#[laravel::test]
async fn a_site_gives_each_visitor_so_many_searches() -> laravel::Result<()> {
    with_any_host(
        "content_site_search_each",
        content(Search::new(), []).theme(probe()),
        |app| {
            as_visitors_see_it(app).with_middleware(|middleware, _| {
                middleware.append(few_searches);
            })
        },
        async |app| {
            for _ in 0..2 {
                html(app, "/search?s=warm").await;
            }
            let refused = app.get("/search?s=other").await;
            refused.assert_status(StatusCode::TOO_MANY_REQUESTS);
            assert!(!refused.text().contains("<body class=\"search\">"));
            for _ in 0..3 {
                html(app, "/").await;
            }

            Ok(())
        },
    )
    .await
}

/// Where nobody has switched it on, nothing is at its address, and a theme is told that there is none.
#[laravel::test]
async fn a_site_without_a_search_has_no_page_for_it() -> laravel::Result<()> {
    with_any_host(
        "content_site_search_none",
        otwdesign_content::service_provider().theme(probe()),
        as_visitors_see_it,
        async |app| {
            app.get("/search?s=warm").await.assert_not_found();
            let page = html(app, "/").await;
            assert!(said(&page, "search").is_empty(), "{page}");

            Ok(())
        },
    )
    .await
}

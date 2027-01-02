//! A page of the application's own in the frame of the site's theme: `in_theme`.

use laravel::foundation::ApplicationBuilder;
use laravel::head::{self, Head};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::view::{Html, view};
use otwdesign_content::{Kind, PageKind, Place, RegistersContent, ShownPage, Status, in_theme};

mod common;

use common::site::{Statements, begun, drawn_by, html, line, set};
use common::{bare, enter, moment, people, plant};

const THEN: &str = "2026-12-01T10:00:00Z";

/// `GET /contact`: a form, which is another for every visitor.
async fn contact(request: Request) -> laravel::Result<Response> {
    head::merge(Head::new().description("Write to us."));

    in_theme(
        request,
        "Contact",
        view(
            "host::contact",
            data! { topics => ["Orders", "<Other>"], theme => "of the host" },
        ),
    )
    .await
}

/// `POST /contact`: the same page with what it says of a mistake.
async fn sent(request: Request) -> laravel::Result<Response> {
    let page = in_theme(
        request,
        "Write <again>",
        view("host::contact", data! { topics => ["Orders"], theme => "" }),
    )
    .await?;

    Ok(page.with_status(StatusCode::UNPROCESSABLE_ENTITY))
}

/// `GET /misspelled`: what is wrong with a page, in words.
async fn misspelled(request: Request) -> laravel::Result<String> {
    Ok(
        match in_theme(request, "Misspelled", view("host::misspelled", ())).await {
            Ok(_) => "nothing is wrong".to_owned(),
            Err(wrong) => format!("{wrong:#}"),
        },
    )
}

/// A host with pages of its own.
fn with_pages(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_services(|app| {
        app.views().namespace("host", laravel::embed!("tests/views"));
    })
    .with_routing(|routing, _| {
        routing.web(|route| {
            route.get("/contact", contact);
            route.post("/contact", sent);
            route.get("/misspelled", misspelled);
        });
    })
}

fn create() -> Application {
    with_pages(drawn_by(begun())).create()
}

#[laravel::test(app = create)]
async fn a_page_of_the_applications_own_stands_in_the_frame_of_the_theme(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    plant(Kind::Post, &people.author, "A draft", Status::Draft, moment(THEN)).await?;

    let page = html(&app, "/contact?from=mail").await;
    assert!(page.contains("<title>Contact \u{2013} Laravel</title>"), "{page}");
    assert!(page.contains("<h1>Contact</h1>"), "{page}");
    assert!(page.contains("<body class=\"own\">"), "{page}");
    assert!(
        page.contains("<a class=\"title\" href=\"/\">Laravel</a>"),
        "the frame: {page}"
    );
    assert_eq!(line(&page, "here"), "own | /contact | own");
    assert_eq!(line(&page, "site"), "Laravel | /");
    assert_eq!(line(&page, "latest"), "Hello");
    // What the page has of its own under a name that the theme has too is its own.
    assert_eq!(line(&page, "theme"), "of the host");
    assert_eq!(line(&page, "topics"), "Orders | &lt;Other&gt;");
    // What the handler said of it is in the head, and nothing is made up beside it.
    assert!(
        page.contains("<meta name=\"description\" content=\"Write to us.\">"),
        "{page}"
    );
    assert!(
        !page.contains("rel=\"canonical\"") && !page.contains("og:url"),
        "{page}"
    );
    assert!(page.contains("--accent:#2f6f4f"), "{page}");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_form_in_it_belongs_to_whoever_asked(app: Application) -> laravel::Result<()> {
    people().await?;
    let token = |page: &str| {
        let begins = page.find("name=\"_token\" value=\"").expect("a token") + 21;

        page[begins..].split('"').next().expect("its end").to_owned()
    };
    let (first, second) = (app.get("/contact").await, app.get("/contact").await);
    assert_ne!(
        token(&first.text()),
        token(&second.text()),
        "nobody is given the page of another"
    );
    assert!(first.header("etag").is_none(), "{:?}", first.header("etag"));

    // What is sent comes back in the same frame, as what the handler says it is.
    let again = app
        .post("/contact")
        .form(&[("_token", token(&first.text()))])
        .with_cookies_from(&first)
        .await;
    assert_eq!(again.status(), 422);
    assert!(
        again.text().contains("<h1>Write &lt;again&gt;</h1>"),
        "{}",
        again.text()
    );
    assert!(
        again
            .text()
            .contains("<title>Write &lt;again&gt; \u{2013} Laravel</title>"),
        "{}",
        again.text()
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn it_asks_whether_something_changed_and_what_it_prints(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    html(&app, "/contact").await;

    // The latest posts are known since the page before, and nothing has changed since.
    let statements = Statements::listen();
    html(&app, "/contact").await;
    let asked = statements.take();
    assert_eq!(asked.len(), 1, "{asked:#?}");
    assert!(asked[0].contains("content_changes"), "{asked:#?}");

    plant(Kind::Post, &people.author, "And another", Status::Publish, moment(THEN)).await?;
    assert_eq!(line(&html(&app, "/contact").await, "latest"), "And another | Hello");

    Ok(())
}

#[laravel::test(app = create)]
async fn what_is_wrong_in_it_is_said_with_its_place(app: Application) -> laravel::Result<()> {
    let said = html(&app, "/misspelled").await;
    assert!(said.contains("misspelled.html:3"), "{said}");
    assert!(said.contains("`site` has no `titel`. It has: "), "{said}");

    Ok(())
}

/// A package with something for the head and the foot of a page, and one that shows each visitor their own.
fn with_packages() -> Application {
    with_pages(drawn_by(begun()))
        .with_services(|app| {
            let mut content = app.content();
            content.place(Place::Foot, async |page: ShownPage| {
                let is_own = page.kind() == PageKind::Own;
                Ok(Html::raw(format!("foot: {} {} {is_own}\n", page.url(), page.title())))
            });
            content.place_for_each_visit(Place::Head, async |_, request| {
                let from = if request.uri().query() == Some("from=mail") {
                    "mail"
                } else {
                    "nowhere"
                };
                Ok(Html::raw(format!("<meta name=\"from\" content=\"{from}\">")))
            });
            content.place(Place::AfterEntry, async |_| Ok(Html::raw("after an entry".to_owned())));
        })
        .create()
}

#[laravel::test(app = with_packages)]
async fn packages_put_their_part_on_it_too(app: Application) -> laravel::Result<()> {
    let page = html(&app, "/contact?from=mail").await;
    assert!(page.contains("foot: /contact Contact true"), "{page}");
    assert!(page.contains("<meta name=\"from\" content=\"mail\">"), "{page}");
    assert!(!page.contains("after an entry"), "{page}");
    assert!(
        html(&app, "/contact")
            .await
            .contains("<meta name=\"from\" content=\"nowhere\">")
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn a_site_that_search_engines_leave_out_leaves_it_out_too(app: Application) -> laravel::Result<()> {
    people().await?;
    assert!(!html(&app, "/contact").await.contains("noindex"));
    let session = enter(&app, "Ada").await;
    let chosen = [
        ("front", "posts"),
        ("posts_per_page", "10"),
        ("discourage_search_engines", "1"),
    ];
    let screen = "/admin/settings/reading";
    set(&app, &session, screen, &chosen).await.assert_redirect_to(screen);
    assert!(html(&app, "/contact").await.contains("noindex"));

    Ok(())
}

/// The host while somebody works on it: every file is read again for each page.
fn at_work() -> Application {
    with_pages(drawn_by(begun())).with_env("APP_DEBUG", "true").create()
}

#[laravel::test(app = at_work)]
async fn it_is_drawn_while_somebody_works_on_the_theme(app: Application) -> laravel::Result<()> {
    assert_eq!(line(&html(&app, "/contact").await, "here"), "own | /contact | own");

    Ok(())
}

fn without_a_theme() -> Application {
    with_pages(bare()).create()
}

#[laravel::test(app = without_a_theme)]
async fn a_site_without_a_theme_is_told_what_it_lacks(app: Application) -> laravel::Result<()> {
    let said = html(&app, "/misspelled").await;
    assert!(said.starts_with("`in_theme` needs a site with a theme"), "{said}");

    Ok(())
}

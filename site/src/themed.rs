//! The same host with a theme in front of its content: it has no route and no template for posts, pages and docs. What draws them
//! is the folder `site/themes/aurora`.
//!
//! `./e2e/serve.sh themed` starts it with accounts and something to read.

use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::view::view;
use laravel::{Application, model};
use otwdesign_admin::RegistersAdmin;
use otwdesign_content::{Kind, Search, in_theme, kept_like_a_page, theme, tree_of};

use crate::app::migrations;
use crate::docs::DocsServiceProvider;
use crate::models::Account;
use crate::pictures::{self, Pictures};
use crate::reader::ReaderServiceProvider;
use crate::seo::SeoServiceProvider;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_auth(|auth, _| {
            auth.session::<model::Users<Account>>();
        })
        .with_providers(|providers| {
            providers.add(otwdesign_admin::service_provider::<Account>());
            providers.add(
                otwdesign_content::service_provider::<Account>()
                    .theme(theme!("themes/aurora"))
                    .search(Search::new()),
            );
            // Two other packages, which know nothing of each other and nothing of the theme. Both put something on its pages.
            providers.add(SeoServiceProvider);
            providers.add(ReaderServiceProvider);
            // And one with types of content of its own. Here the theme draws them, so it needs no route.
            providers.add(DocsServiceProvider);
        })
        .with_services(|app| {
            // This application is a member of the package's workspace, so the lock file is one up.
            app.admin().packages(otwdesign_admin::packages!("../Cargo.lock"));
            app.admin().resource(Pictures).icon("media").order(10);
            app.admin().library("pictures");
            app.views().namespace("site", laravel::embed!("resources/views"));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/contact", contact);
                route.post("/contact", sent);
                route.get("/pictures/{name}", pictures::drawing);
            });
            // In no group: whoever asks for it needs no session.
            routing.routes(|route| {
                route.get("/pages.json", pages);
            });
        })
}

/// `GET /contact`: a form of the host's own in the frame of the theme.
async fn contact(request: Request) -> laravel::Result<Response> {
    in_theme(request, "Contact", view("site::contact", data! { problem => "" })).await
}

/// `GET /pages.json`: the site's pages by their titles and addresses, for an app on a phone.
async fn pages(request: Request) -> laravel::Result<Response> {
    kept_like_a_page(&request, "application/json", || async {
        let pages = tree_of(Kind::Page).await?;
        let listed: Vec<_> = pages
            .iter()
            .map(|page| serde_json::json!({ "title": page.title, "url": laravel::url::to(&format!("/{}", page.path)) }))
            .collect();

        Ok(Some(serde_json::to_string(&listed)?))
    })
    .await
}

#[laravel::input]
struct Message {
    message: Option<String>,
}

/// `POST /contact`: thanks for a message, and the form once more for one that says nothing. This example sends it to nobody.
async fn sent(request: Request) -> laravel::Result<Response> {
    let Message { message } = request.parse()?;
    if message.is_none_or(|message| message.trim().is_empty()) {
        let again = view("site::contact", data! { problem => "Write a few words first." });

        return Ok(in_theme(request, "Contact", again)
            .await?
            .with_status(StatusCode::UNPROCESSABLE_ENTITY));
    }

    in_theme(request, "Thank you", view("site::thanks", ())).await
}

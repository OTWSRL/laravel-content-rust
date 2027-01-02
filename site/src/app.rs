use laravel::foundation::ApplicationBuilder;
use laravel::{Application, model};
use otwdesign_admin::RegistersAdmin;
use otwdesign_content::{ContentConfig, Kind, RegistersContent};

use crate::docs::{self, DocsServiceProvider};
use crate::models::Account;
use crate::pages;
use crate::pictures::{self, Pictures};
use crate::seo::SeoServiceProvider;

laravel::db::migrations!(pub(crate) fn migrations = "database/migrations");

/// Where a post is seen, and a page: under those above it.
pub const POST: &str = "/blog/{slug}";
pub const PAGE: &str = "/{path}";
pub const CATEGORY: &str = "/category/{slug}";
pub const TAG: &str = "/tag/{slug}";

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_auth(|auth, _| {
            auth.session::<model::Users<Account>>();
        })
        .with_providers(|providers| {
            providers.add(otwdesign_admin::service_provider::<Account>());
            // The admin's preview of a post or a page is the site's own page of it.
            providers.add(
                otwdesign_content::service_provider::<Account>()
                    .previews(Kind::Post, pages::show_post)
                    .previews(Kind::Page, pages::show_page),
            );
            // Another package, with a box on the form of a post and a column on their list.
            providers.add(SeoServiceProvider);
            // And one with types of content of its own, which brings them itself.
            providers.add(DocsServiceProvider);
        })
        // Where the site shows each thing: what the admin links to, and a menu. It is the routes below again.
        .with_config(|config, _| {
            let content = config.section_mut::<ContentConfig>();
            content.post_address = Some(POST.to_owned());
            content.page_address = Some(PAGE.to_owned());
            content.category_address = Some(CATEGORY.to_owned());
            content.tag_address = Some(TAG.to_owned());
        })
        .with_services(|app| {
            // Where the pages show a menu that somebody has put together under Appearance → Menus.
            app.content()
                .menu_place("top", "Top of each page")
                .menu_place("foot", "Foot of each page");
            // This application is a member of the package's workspace, so the lock file is one up.
            app.admin().packages(otwdesign_admin::packages!("../Cargo.lock"));
            app.admin().resource(Pictures).icon("media").order(10);
            app.admin().library("pictures");
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/", pages::home);
                route.get(POST, pages::post);
                route.get("/docs/{*path}", docs::show);
                route.get(CATEGORY, pages::category);
                route.get(TAG, pages::tag);
                route.get("/pictures/{name}", pictures::drawing);
                // What is none of these and no file is a page, or nothing. A route for it would come before the files:
                // the admin's style sheet is one.
                route.fallback(pages::page);
            });
        })
}

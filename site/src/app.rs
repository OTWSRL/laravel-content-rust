use laravel::foundation::ApplicationBuilder;
use laravel::{Application, model};
use otwdesign_admin::RegistersAdmin;

use crate::models::Account;
use crate::pages;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_auth(|auth, _| {
            auth.session::<model::Users<Account>>();
        })
        .with_providers(|providers| {
            providers.add(otwdesign_admin::service_provider::<Account>());
            providers.add(otwdesign_content::service_provider::<Account>());
        })
        .with_services(|app| {
            // This application is a member of the package's workspace, so the lock file is one up.
            app.admin().packages(otwdesign_admin::packages!("../Cargo.lock"));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/", pages::home);
                route.get("/blog/{slug}", pages::post);
                route.get("/category/{slug}", pages::category);
                route.get("/tag/{slug}", pages::tag);
            });
        })
}

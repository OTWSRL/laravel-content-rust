//! Posts and Pages for the WordPress-style admin panel for Laravel Rust.
//!
//! Add the provider beside the admin's own in `src/app.rs`, naming the application's user type:
//!
//! ```ignore
//! .with_providers(|providers| {
//!     providers.add(otwdesign_admin::service_provider::<User>());
//!     providers.add(otwdesign_content::service_provider::<User>());
//! })
//! ```
//!
//! The admin then has a Posts screen and a Pages screen. This package registers no page of the
//! site's own: the application reads what is published through [`published`] and
//! [`find_published`], and shows it however it likes.

mod actor;
mod bulk;
pub mod capability;
mod config;
mod cut;
mod entry;
mod filing;
mod form;
mod history;
mod prune;
mod reading;
mod rules;
mod screen;
mod slug;
mod suggest;
mod term;
mod terms;
mod unfiled;
mod when;

use std::marker::PhantomData;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::{Providers, ServiceProvider};
use otwdesign_admin::{AdminUser, RegistersAdmin};

pub use config::ContentConfig;
pub use entry::{Entry, Kind, Published, Status, TABLE, find_published, published};
pub use reading::{Filed, Term, TermLink, categories, filed, find_term, post_counts, tags};
pub use screen::Entries;
pub use term::TermKind;
pub use terms::Terms;

laravel::db::migrations!(fn migrations = "database/migrations");

/// The package's service provider, for an application whose users are `U`.
pub struct ContentServiceProvider<U>(PhantomData<fn() -> U>);

impl<U> std::fmt::Debug for ContentServiceProvider<U> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ContentServiceProvider").finish()
    }
}

/// The package's service provider, for an application whose users are `U`: the same type the
/// admin's provider is given.
#[must_use]
pub const fn service_provider<U: AdminUser>() -> ContentServiceProvider<U> {
    ContentServiceProvider(PhantomData)
}

impl<U: AdminUser> ServiceProvider for ContentServiceProvider<U> {
    /// Slugs are made by Spatie's sluggable package, and categories and tags are kept by its tags
    /// package. Their providers come along, and each runs once even when the application adds it
    /// too. The admin's provider does not come along: the application adds it itself, with the
    /// middleware it wants on the admin.
    fn providers(&self, providers: &mut Providers) {
        providers.add(spatie_sluggable::service_provider());
        providers.add(spatie_tags::service_provider());
    }

    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let admin = app.admin();
        capability::register(admin);
        admin.resource(Entries::<U>::posts()).icon("post").order(5);
        // What stands under Posts in WordPress's own menu.
        let edit_posts = Kind::Post.capabilities().edit;
        admin.menu("All Posts", "posts").under("posts").capability(edit_posts);
        admin
            .menu("Add Post", "posts/new")
            .under("posts")
            .capability(edit_posts);
        admin.resource(Terms::<U>::categories()).under("posts");
        admin.resource(Terms::<U>::tags()).under("posts");
        // The names the Tags box suggests.
        admin.routes(|route| {
            route.get(&format!("/{}", form::SUGGESTED), suggest::names);
        });
        admin.resource(Entries::<U>::pages()).icon("page").order(20);
        app.migrations().add(migrations());
        app.commands().add::<cut::CutBodies>();
        app.commands().add::<unfiled::FilePosts>();
        app.commands().add::<prune::PruneRevisions>();
        app.instance(unfiled::Rounds::default());
        app.instance(prune::Waiting::default());
        // An application that deletes an entry through the model takes its tags with it. The
        // admin's own deletion takes them itself.
        spatie_tags::listen::<Entry>(app.events());
        app.events()
            .listen_at_dispatch(filing::tag_made)
            .listen_at_dispatch(filing::tag_changed)
            .listen_at_dispatch(history::goes_with::<U>);
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let timezone = &app.config().section::<ContentConfig>().timezone;
        if when::Zone::named(timezone).is_none() {
            return Err(laravel::Error::msg(format!(
                "CONTENT_TIMEZONE is `{timezone}`, which is no time zone's name. Name one from the time zone \
                 database, such as `Europe/Rome`, or leave it unset for UTC."
            )));
        }

        let locale = &app.config().section::<ContentConfig>().locale;
        if !term::speakable(locale) {
            return Err(laravel::Error::msg(format!(
                "CONTENT_LOCALE is `{locale}`, which can't be the language of a name. Name one in letters, digits, `-` \
                 and `_`, such as `it` or `pt-BR`, or leave it unset for `en`."
            )));
        }

        let revisions = &app.config().section::<ContentConfig>().revisions;
        if prune::Limit::named(revisions).is_none() {
            return Err(laravel::Error::msg(format!(
                "CONTENT_REVISIONS is `{revisions}`, which doesn't say how many earlier versions of a post or a page \
                 are kept. Write a number such as `10`, `none` or `all`, or leave it unset for 25."
            )));
        }

        Ok(())
    }
}

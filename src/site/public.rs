//! What a theme adds to the application: [`ContentServiceProvider::theme`](crate::ContentServiceProvider::theme).
//!
//! An application that names no theme refers to nothing in here, so none of the public side is in its program.

use std::borrow::Cow;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;

use laravel::config::config;
use laravel::container::{Container, Registrar};
use laravel::cookie::EncryptCookies;
use laravel::session::StartSession;
use laravel::view::minijinja::Environment;
use otwdesign_admin::{AdminConfig, AdminUser, RegistersAdmin as _, SiteAddress};

use crate::actor::names;
use crate::capability::EDIT_THEME_OPTIONS;
use crate::config::ContentConfig;
use crate::entry::Kind;
use crate::on_each;
use crate::on_site::Page;
use crate::registry::{RegistersContent as _, Registry};

use super::address::{Addresses, usual};
use super::appearance::Appearance;
use super::assets::Assets;
use super::draw::THEME;
use super::engine::Engine;
use super::mark::content_changed;
use super::reading::Reading;
use super::serve::{self, Answers};
use super::shelf::Shelf;
use super::template_box::TemplateBox;
use super::theme::Theme;
use super::visitor::hand_back;

type Starting<'a> = Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>>;

/// The public side, as the package's provider holds it.
pub(crate) trait Public: Send + Sync {
    /// Registers it. The scripts of a text run on the site, as in WordPress, where `scripts` says so.
    fn register(&self, app: &mut Registrar, scripts: bool);

    /// Where entries of `kind` are on a site that says nothing of it, and what draws the preview of one.
    fn of(&self, kind: Kind) -> (Option<SiteAddress>, Page);

    /// Looks whether the site can be shown, as the application starts.
    fn boot<'a>(&'a self, app: &'a Container) -> Starting<'a>;
}

/// The public side of an application whose users are `U`.
pub(crate) struct Site<U> {
    theme: Theme,
    user: PhantomData<fn() -> U>,
}

impl<U> Site<U> {
    pub(crate) const fn of(theme: Theme) -> Self {
        Self {
            theme,
            user: PhantomData,
        }
    }
}

impl<U: AdminUser> Public for Site<U> {
    fn register(&self, app: &mut Registrar, scripts: bool) {
        app.content().registry().site.themed = true;
        let admin = app.admin();
        admin.settings(Reading).under("settings").order(20);
        // As in WordPress it is nobody's but an administrator's.
        admin.capability(EDIT_THEME_OPTIONS, "Change what the site looks like");
        admin.settings(Appearance).under("appearance");
        admin.extend(Kind::Page.screen(), TemplateBox);
        // Inside the change, so that no page is kept that doesn't have it.
        app.events().listen_at_dispatch(content_changed);
        app.views().namespace(THEME, self.theme.embedded());
        app.views().minijinja(names_within_the_theme);
        let theme = self.theme.clone();
        app.singleton(move |container: Container| {
            let theme = theme.clone();

            async move { engine::<U>(&container, theme, scripts).await }
        });
        on_each::register::<Shelf>(app);
        app.routing().routes(|route| {
            route
                .fallback(hand_back::<U>)
                .middleware(Answers::<U>::default())
                .middleware(EncryptCookies::default())
                .middleware(StartSession);
        });
    }

    fn of(&self, kind: Kind) -> (Option<SiteAddress>, Page) {
        (usual(kind), Page::of(serve::preview))
    }

    fn boot<'a>(&'a self, app: &'a Container) -> Starting<'a> {
        Box::pin(async move { app.resolve::<Engine>().await.map(|_| ()) })
    }
}

/// Lets a template of the theme name another as the theme's folder has it: `{% extends "layout.html" %}`.
fn names_within_the_theme(environment: &mut Environment<'static>) {
    environment.set_path_join_callback(|name, from| {
        let in_the_theme = from.strip_prefix(THEME).is_some_and(|rest| rest.starts_with("::"));
        if in_the_theme && !name.contains("::") {
            Cow::Owned(format!("{THEME}::{name}"))
        } else {
            Cow::Borrowed(name)
        }
    });
}

async fn engine<U: AdminUser>(app: &Container, theme: Theme, scripts: bool) -> laravel::Result<Engine> {
    let application = &app.config().app;
    let files = theme.files(application.debug);
    if let Some(problem) = theme.problem(&files) {
        return Err(laravel::Error::msg(problem));
    }
    let registry = app.resolve::<Registry>().await?;
    let added: Vec<(Kind, String)> = registry
        .added()
        .iter()
        .filter_map(|of| Some((of.kind, of.address.as_deref()?.to_owned())))
        .collect();
    let addresses = Addresses::new(app.config().section::<ContentConfig>(), &added, &application.url)
        .map_err(laravel::Error::msg)?;
    let types = registry
        .types()
        .iter()
        .filter(|of| addresses.shows(of.kind))
        .cloned()
        .collect();

    Ok(Engine {
        assets: Assets::of(files.clone()),
        theme,
        files,
        addresses,
        types,
        names: Arc::new(|ids| Box::pin(async move { names::<U>(&ids).await })),
        places: registry.site.places.clone(),
        admin: app.config().section::<AdminConfig>().clone(),
        session: app.config().session.cookie.clone(),
        scripts,
        name: config().app.name.clone(),
    })
}

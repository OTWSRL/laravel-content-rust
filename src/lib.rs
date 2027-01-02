//! The content of a site, for the WordPress-style admin panel for Laravel Rust: posts, pages, and types of one's own.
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
//! The admin then has a Posts screen and a Pages screen, and one for each [`ContentType`] that the application or a package adds
//! through [`app.content()`](RegistersContent). What is published gets to visitors in one of two ways. A
//! [theme](ContentServiceProvider::theme) draws the site: its posts and pages, lists, a feed and a sitemap. Or the application
//! reads what is published through [`published`], [`find_published`] and [`find_by_path`], and shows it however it likes. Without
//! a theme this package registers no page of the site's own.

mod actor;
mod author;
mod belongings;
mod brief;
mod bulk;
pub mod capability;
mod changes;
mod check;
mod config;
mod cut;
mod dashboard;
mod edit_link;
mod entry;
mod few;
mod filing;
mod form;
mod handed_up;
mod hidden;
mod history;
mod kind;
mod mending;
mod menus;
mod neighbours;
mod old_addresses;
mod on_each;
mod on_site;
mod path;
mod prune;
mod reading;
mod registry;
mod rules;
mod screen;
mod search;
mod search_engines;
mod settings;
mod site;
mod slug;
mod suggest;
mod term;
mod terms;
mod texts;
mod unfiled;
mod when;

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::{Providers, ServiceProvider};
use laravel::http::{IntoMiddleware, MiddlewareGroup};
use laravel::prelude::IntoResponse;
use otwdesign_admin::{Admin, AdminUser, Invalid, RegistersAdmin, SiteAddress, begin_again};

use check::Check;
use on_site::{Page, Site};
use registry::{Registry, Type};
use site::{CheckTheme, MakeTheme, Public, Site as PublicSide};

pub use brief::Brief;
pub use changes::{About, Change, ContentChanged};
pub use check::Unsaved;
pub use config::ContentConfig;
pub use edit_link::edit_link;
pub use entry::{Entry, Kind, Published, Status, TABLE, find_published, published};
pub use filing::listen;
pub use history::keep_version;
pub use kind::OwnKind;
pub use menus::{Menu, MenuItem, NewMenu, NewMenuItem, menu};
pub use neighbours::Neighbours;
pub use path::{
    EntryLink, Found, FoundPage, PageInTree, find_by_path, find_page, links_to, page_tree, path_of, paths_of, tree_of,
};
pub use reading::{Filed, Term, TermLink, categories, filed, filed_by_key, find_term, post_counts, tags};
pub use registry::{Content, ContentType, RegistersContent};
pub use screen::Entries;
pub use search::{
    Matches, Piece, PieceHeading, Search, SearchFor, SearchIsBusy, SearchResult, SearchResults, search_for,
};
pub use search_engines::{DiscourageSearchEngines, discourages_search_engines};
pub use site::{
    Heading, PageKind, Part, Place, ShownPage, Theme, ThemeMistakes, choose_front_page, headings, in_theme,
    kept_like_a_page, redraw_pages, remembered,
};
pub use term::TermKind;
pub use terms::Terms;

laravel::db::migrations!(fn migrations = "database/migrations");

/// The package's service provider, for an application whose users are `U`.
pub struct ContentServiceProvider<U> {
    types: Vec<ContentType>,
    pages: BTreeMap<Kind, Page>,
    behind: Option<MiddlewareGroup>,
    public: Option<Arc<dyn Public>>,
    /// Whether the scripts of a text run on the pages of the theme.
    scripts: bool,
    search: Option<Search>,
    checks: BTreeMap<Kind, Check>,
    user: PhantomData<fn() -> U>,
}

impl<U> std::fmt::Debug for ContentServiceProvider<U> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ContentServiceProvider").finish()
    }
}

/// The package's service provider, for an application whose users are `U`: the same type the
/// admin's provider is given.
#[must_use]
pub const fn service_provider<U: AdminUser>() -> ContentServiceProvider<U> {
    ContentServiceProvider {
        types: Vec::new(),
        pages: BTreeMap::new(),
        behind: None,
        public: None,
        scripts: true,
        search: None,
        checks: BTreeMap::new(),
        user: PhantomData,
    }
}

impl<U: AdminUser> ContentServiceProvider<U> {
    /// Adds a type of content, as [`Content::content_type`] does it from anywhere else.
    ///
    /// ```ignore
    /// providers.add(otwdesign_content::service_provider::<User>().content_type(ContentType::new("docs", "Docs")));
    /// ```
    #[must_use]
    pub fn content_type(mut self, content_type: ContentType) -> Self {
        self.types.push(content_type);
        self
    }

    /// Hands over the function the site's page draws a post or a page with, and the entry's form and its row on
    /// the list have a Preview: the site's own page, with what is typed in it, for whoever may edit the entry and
    /// for nobody else.
    ///
    /// Take the page apart where it has found its entry. What the public reaches is the first part, and it stays
    /// as it is:
    ///
    /// ```ignore
    /// // GET /blog/{slug}
    /// pub async fn post(Params(slug): Params<String>) -> laravel::Result<Html> {
    ///     let Some(post) = find_published(Kind::Post, &slug).await? else {
    ///         laravel::abort!(404);
    ///     };
    ///     show(post).await
    /// }
    ///
    /// pub async fn show(post: Entry) -> laravel::Result<Html> {
    ///     // …
    /// }
    /// ```
    ///
    /// ```ignore
    /// providers.add(otwdesign_content::service_provider::<User>().previews(Kind::Post, pages::show));
    /// ```
    ///
    /// The entry may be a draft, and may have no title, no slug and no date to come. Its title, body and excerpt
    /// are what the person typed, judged as a save judges them; the rest is as it was last saved. Print them as
    /// the page always does. An entry can't be saved while its preview is drawn: that is an error.
    ///
    /// There are no previews until the address of such entries is set (`CONTENT_POST_ADDRESS`,
    /// `CONTENT_PAGE_ADDRESS`), and none where it is on another host than the admin.
    ///
    /// A site with a [`theme`](Self::theme) has its previews from the theme. It hands something over here for the entries that
    /// it has a route of its own for, and draws itself.
    #[must_use]
    pub fn previews<F, Drawn, Answer>(mut self, kind: Kind, page: F) -> Self
    where
        F: Fn(Entry) -> Drawn + Send + Sync + 'static,
        Drawn: Future<Output = laravel::Result<Answer>> + Send + 'static,
        Answer: IntoResponse,
    {
        self.pages.insert(kind, Page::of(page));
        self
    }

    /// What the site's pages are drawn behind, when that is anything a page can't do without: the middleware
    /// that draws its Inertia pages, its content security policy, its language. A preview is drawn behind it
    /// too. Give it nothing that keeps an answer to give it out again: a preview is one person's.
    #[must_use]
    pub fn previews_behind(mut self, middleware: impl IntoMiddleware) -> Self {
        self.behind = Some(middleware.into_group());
        self
    }

    /// Has `theme` draw the site: its posts and pages, its lists, categories and tags, and the page for an address where nothing
    /// is. It answers wherever the application has no route of its own and no file.
    ///
    /// ```ignore
    /// providers.add(otwdesign_content::service_provider::<User>().theme(otwdesign_content::theme!("themes/aurora")));
    /// ```
    ///
    /// Posts are at `/blog/{slug}` then and pages at `/{path}`, unless `CONTENT_POST_ADDRESS` and `CONTENT_PAGE_ADDRESS` say
    /// another, and both have a View link and a Preview in the admin. A route for `/` and a fallback that the application has
    /// come first: take out those that the theme is to answer.
    #[must_use]
    pub fn theme(mut self, theme: Theme) -> Self {
        self.public = Some(Arc::new(PublicSide::<U>::of(theme)));
        self
    }

    /// Takes the scripts out of what somebody wrote before the theme prints it: scripts, handlers such as `onclick`, and frames
    /// of other sites, whoever wrote them. Without this they run on the site's pages, as in WordPress. Only who has the
    /// capability `unfiltered_html` can store any; see the admin's README.
    ///
    /// It is for the pages of a [`theme`](Self::theme), and an application that names none is told so as it starts: its own pages
    /// print what they are given. What is stored stays as it is.
    #[must_use]
    pub const fn without_scripts(mut self) -> Self {
        self.scripts = false;
        self
    }

    /// Has visitors find what is published by its words.
    ///
    /// ```ignore
    /// providers.add(otwdesign_content::service_provider::<User>().search(Search::new()));
    /// ```
    ///
    /// Run `migrate` after this: the words are kept in a table of their own, which an application without a search doesn't have. Each
    /// save of an entry writes them, in the same change. Those of the entries that are there already are written by
    /// `content:search`.
    #[must_use]
    pub fn search(mut self, search: Search) -> Self {
        self.search = Some(search.switched_on());
        self
    }

    /// Hands over the function that says whether an entry of `kind` may be saved, for posts and for pages:
    ///
    /// ```ignore
    /// providers.add(otwdesign_content::service_provider::<User>().checks(Kind::Post, links::lead_somewhere));
    /// ```
    ///
    /// [`ContentType::checks`] says all there is to know of it. For a type that was added it comes before what was handed over there,
    /// so an application has the last word on a type of another package's.
    #[must_use]
    pub fn checks<F, Answer>(mut self, kind: Kind, check: F) -> Self
    where
        F: Fn(Unsaved) -> Answer + Send + Sync + 'static,
        Answer: Future<Output = laravel::Result<Result<(), Invalid>>> + Send + 'static,
    {
        self.checks.insert(kind, Check::of(check));
        self
    }

    /// What the site says of its entries of `kind`. An address that is none is refused by [`boot`](Self::boot).
    fn site(&self, kind: Kind, settings: &ContentConfig) -> Site {
        let (usual, page) = self.public.as_ref().map(|public| public.of(kind)).unzip();

        Site {
            // What is said and is none isn't made good by the theme's own: the start ends with it.
            address: settings.seen_at(kind).unwrap_or_default().or_else(|| usual.flatten()),
            page: self.pages.get(&kind).cloned().or(page),
            behind: self.behind.clone(),
        }
    }

    /// Has a type that was added get its capabilities, its screen and its place in the menu, whenever it is added.
    fn give_screens(&self, app: &mut Registrar) {
        let (pages, behind, public) = (self.pages.clone(), self.behind.clone(), self.public.clone());
        let checks = self.checks.clone();

        app.content().give_screens(Arc::new(move |app, added: &Type| {
            let site = Site {
                // One that is none was refused as the type was added.
                address: added
                    .address
                    .as_deref()
                    .and_then(|address| SiteAddress::new(address).ok()),
                // Where a theme draws the page, it draws the preview too, unless the application says that it does so itself.
                page: pages
                    .get(&added.kind)
                    .cloned()
                    .or_else(|| public.as_ref().map(|public| public.of(added.kind).1))
                    .or_else(|| added.page.clone()),
                behind: behind.clone(),
            };
            app.content().registry().is_seen_at(added.kind, site.address.clone());
            let admin = app.admin();
            capability::register_those_of(added, admin);
            let check = checks.get(&added.kind).or(added.check.as_ref()).cloned();
            admin
                .resource(Entries::<U>::of(added.clone()).seen(site).checked_by(check))
                .icon(&*added.icon)
                .order(added.order);
            if added.read_only {
                return;
            }
            // As under Posts. The admin puts "All Docs" above it by itself.
            let list = added.kind.screen();
            admin
                .menu(format!("Add {}", added.singular), format!("{list}/new"))
                .under(list)
                .capability(added.kind.capabilities().edit);
        }));
    }
}

/// What is in the way of a type's list in the admin: a page that something else has at its address, which would be shown in its
/// place. A list or a page that the admin knows of itself is refused by the admin.
fn in_the_way(registry: &Registry, admin: &Admin) -> Option<String> {
    let items = admin.menu_items();

    registry.added().iter().find_map(|added| {
        let (key, label) = (added.kind.screen(), &added.label);
        let its = items.iter().filter(|item| item.path == key && item.under.is_none());
        let other = its.map(|item| &item.label).find(|other| *other != label)?;

        Some(format!(
            "the type of content `{label}` has its list at `{key}` in the admin, where the menu item `{other}` leads too: \
             give the type another key, or that page another path"
        ))
    })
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
        let mut content = app.content();
        // It is there from here on, whether a type is added or not.
        content.registry();
        for content_type in &self.types {
            content.content_type(content_type.clone());
        }
        let settings = app.config().section::<ContentConfig>();
        let [posts, pages] = [Kind::Post, Kind::Page].map(|kind| self.site(kind, settings));
        for (kind, site) in [(Kind::Post, &posts), (Kind::Page, &pages)] {
            app.content().registry().is_seen_at(kind, site.address.clone());
        }
        let activity = dashboard::Activity {
            seen_at: posts.address.clone(),
        };
        let [check_posts, check_pages] = [Kind::Post, Kind::Page].map(|kind| self.checks.get(&kind).cloned());
        let posts = Entries::<U>::posts().seen(posts).checked_by(check_posts);
        let pages = Entries::<U>::pages().seen(pages).checked_by(check_pages);
        let admin = app.admin();
        capability::register(admin);
        admin.resource(posts).icon("post").order(5);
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
        admin.resource(pages).icon("page").order(20);
        self.give_screens(app);
        app.content().give_menus(menus::register::<U>);
        let admin = app.admin();
        // Who gets the entries of a user who is deleted.
        admin.belongings(belongings::Written);
        admin.texts(texts::Written);
        admin.dashboard(dashboard::AtAGlance).dashboard(activity);
        // Where WordPress has it among its settings.
        match &self.public {
            Some(public) => public.register(app, self.scripts),
            None => {
                admin.settings(settings::Reading).under("settings").order(20);
            }
        }
        app.migrations().add(migrations());
        // Behind the site: a program that saves outside of a transaction has saved where the search fails, and whoever is behind it isn't
        // told any more. The pages are drawn anew by then.
        if let Some(search) = &self.search {
            search.register(app);
        }
        app.commands().add::<cut::CutBodies>();
        app.commands().add::<unfiled::FilePosts>();
        app.commands().add::<prune::PruneRevisions>();
        on_each::register::<unfiled::Rounds>(app);
        on_each::register::<unfiled::Notes>(app);
        on_each::register::<unfiled::Said>(app);
        app.commands().add::<mending::MendTags>();
        // Whoever makes a theme has the site's sources. A program for a server goes without the files of a new one.
        if cfg!(debug_assertions) {
            app.commands().add::<MakeTheme>().add::<CheckTheme>();
        }
        on_each::register::<mending::Said>(app);
        on_each::register::<filing::Pause>(app);
        on_each::register::<prune::Waiting>(app);
        search_engines::register(app);
        // An application that deletes an entry through the model takes its tags with it.
        app.events()
            .listen_at_dispatch(filing::entry_deleted)
            .listen(filing::entry_is_gone)
            .listen_at_dispatch(history::goes_with::<U>)
            .listen(history::goes_with::<U>);
        // Behind those: whoever hears of it finds what the entry had gone too.
        changes::listen(app.events());
        filing::listen::<spatie_tags::Tag>(app.events());
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let timezone = &app.config().section::<ContentConfig>().timezone;
        if !timezone.is_empty() && when::Zone::named(timezone).is_none() {
            return Err(laravel::Error::msg(format!(
                "CONTENT_TIMEZONE is `{timezone}`, which is no time zone's name. Name one from the time zone \
                 database, such as `Europe/Rome`, or leave it unset for the site's, which ADMIN_TIMEZONE names."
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
                "CONTENT_REVISIONS is `{revisions}`, which doesn't say how many earlier versions of an entry are \
                 kept. Write a number such as `10`, `none` or `all`, or leave it unset for 25."
            )));
        }

        // Whoever wrote that line counts on it.
        if !self.scripts && self.public.is_none() {
            return Err(laravel::Error::msg(
                "`.without_scripts()` takes the scripts out of the pages that a theme draws, and this application names no theme. \
                 Name one with `.theme(..)` beside it, or take the line away. A page of your own prints a text as it is stored: \
                 to have it without scripts, print `otwdesign_admin::filter_html(&entry.body)`.",
            ));
        }

        for kind in [Kind::Post, Kind::Page] {
            let settings = app.config().section::<ContentConfig>();
            let address = settings.seen_at(kind).map_err(laravel::Error::msg)?;
            if let Some((setting, _)) = settings.address(kind)
                && self.pages.contains_key(&kind)
                && address.is_none()
            {
                tracing::warn!(
                    "Content: the site's {} was handed over for previews, and there are none until {setting} says where \
                     it is",
                    kind.name(),
                );
            }
        }

        let registry = app.resolve::<Registry>().await?;
        if let Some(problem) = registry.problem() {
            return Err(laravel::Error::msg(problem.to_owned()));
        }
        if let Some(problem) = in_the_way(&registry, &*app.resolve::<Admin>().await?) {
            return Err(laravel::Error::msg(problem));
        }
        let handed_over = [
            (
                "a page of the site was handed over for previews",
                self.pages.keys().collect::<Vec<_>>(),
            ),
            ("a check before a save was handed over", self.checks.keys().collect()),
        ];
        for (what, kinds) in handed_over {
            for kind in kinds.into_iter().filter(|kind| registry.of(**kind).is_none()) {
                tracing::warn!(
                    "Content: {what} of `{}`, and no type of content has that key",
                    kind.name()
                );
            }
        }
        if let Some(public) = &self.public {
            public.boot(app).await?;
        } else if registry.menus.are_shown() {
            app.resolve::<menus::AsSaid>().await?;
        }

        Ok(())
    }
}

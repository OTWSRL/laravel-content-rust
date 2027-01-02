//! The types of content an application has: posts and pages, and those that it or a package adds while it starts.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use laravel::container::Registrar;
use laravel::prelude::*;
use otwdesign_admin::{Invalid, SiteAddress};

use crate::check::{Check, Unsaved};
use crate::entry::Entry;
use crate::kind::{A_KEY, Kind, is_key};
use crate::menus;
use crate::on_site::{Page, in_the_log};
use crate::search::Search;
use crate::site;

/// A type of content beside posts and pages: documents, products, events. What makes one is its key and what its entries
/// are called; everything else can be left out.
///
/// ```ignore
/// app.content().content_type(
///     ContentType::new("docs", "Docs").singular("Doc").icon("book").nested().at("/docs/{path}"),
/// );
/// ```
#[derive(Clone)]
pub struct ContentType {
    pub(crate) key: &'static str,
    /// What the entries are called at the head of a list: "Docs".
    pub(crate) label: Cow<'static, str>,
    /// What one is called at the beginning of a sentence: "Doc".
    pub(crate) singular: Cow<'static, str>,
    /// What one and what several are called within a sentence: "doc" and "docs".
    pub(crate) nouns: [Cow<'static, str>; 2],
    pub(crate) icon: Cow<'static, str>,
    pub(crate) order: i32,
    pub(crate) nested: bool,
    /// Where the site shows an entry, for a type that was added. Where posts and pages are, `ContentConfig` says.
    pub(crate) address: Option<Cow<'static, str>>,
    /// What the site's page draws one with, for a type that was added. What was handed to the provider comes before it.
    pub(crate) page: Option<Page>,
    /// Whether a program writes the entries, and nobody in the admin: see [`read_only`](Self::read_only).
    pub(crate) read_only: bool,
    /// What says whether an entry may be saved, for a type that was added. What was handed to the provider comes before it.
    pub(crate) check: Option<Check>,
    /// Whether the search for visitors finds its entries: see [`searchable`](Self::searchable).
    pub(crate) searchable: bool,
}

static POSTS: ContentType = ContentType {
    key: "post",
    label: Cow::Borrowed("Posts"),
    singular: Cow::Borrowed("Post"),
    nouns: [Cow::Borrowed("post"), Cow::Borrowed("posts")],
    icon: Cow::Borrowed("post"),
    order: 5,
    nested: false,
    address: None,
    page: None,
    read_only: false,
    check: None,
    searchable: true,
};

static PAGES: ContentType = ContentType {
    key: "page",
    label: Cow::Borrowed("Pages"),
    singular: Cow::Borrowed("Page"),
    nouns: [Cow::Borrowed("page"), Cow::Borrowed("pages")],
    icon: Cow::Borrowed("page"),
    order: 20,
    nested: true,
    address: None,
    page: None,
    read_only: false,
    check: None,
    searchable: true,
};

impl fmt::Debug for ContentType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContentType")
            .field("key", &self.key)
            .field("label", &self.label)
            .field("nested", &self.nested)
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

/// `label` as it stands within a sentence: "code reference" for "Code Reference". A word with a capital further in, such as
/// "FAQ", is written so wherever it stands, and a letter by itself may be a name.
fn in_a_sentence(label: &str) -> String {
    let words = label.split(' ').map(|word| {
        let mut letters = word.chars();
        let begins_large = letters.next().is_some_and(char::is_uppercase);
        let rest = letters.as_str();

        if begins_large && !rest.is_empty() && !rest.chars().any(char::is_uppercase) {
            word.to_lowercase()
        } else {
            word.to_owned()
        }
    });

    words.collect::<Vec<_>>().join(" ")
}

impl ContentType {
    /// A type with the key `key`, such as `docs`, whose entries the admin calls `label`: "Docs".
    ///
    /// The key is a small letter, then small letters, digits and `_`, 20 characters at most. It is the type's name in the
    /// table, the address of its screens (`{admin}/docs`), the name by which another package's
    /// [`Extension`](otwdesign_admin::Extension) finds those, and a part of its capabilities' names (`edit_docs`). So it
    /// stays as it is once there are entries.
    ///
    /// The application doesn't start with a key that is none, with one that two types have, or with `post`, `page`,
    /// `posts` or `pages`.
    #[must_use]
    pub fn new(key: &'static str, label: impl Into<Cow<'static, str>>) -> Self {
        let label = label.into();
        let noun = in_a_sentence(&label);

        Self {
            key,
            singular: label.clone(),
            label,
            nouns: [noun.clone().into(), noun.into()],
            icon: Cow::Borrowed("post"),
            order: 25,
            nested: false,
            address: None,
            page: None,
            read_only: false,
            check: None,
            searchable: true,
        }
    }

    /// What one entry is called: "Doc", for "Add Doc" and "Doc published.". Without it one is called as many are.
    ///
    /// Write both labels as a heading has them. Within a sentence the admin writes them small, "1 doc in the Trash", and
    /// leaves a word as it is that has a capital further in, such as "FAQ".
    #[must_use]
    pub fn singular(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.singular = label.into();
        self.nouns[0] = in_a_sentence(&self.singular).into();
        self
    }

    /// The icon in the menu, by its name in the admin's icon set, such as `book`. Without it the type has the one that
    /// posts have.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<Cow<'static, str>>) -> Self {
        self.icon = icon.into();
        self
    }

    /// Where the type stands in the menu: lower numbers come first, and equal ones in the order they were added. Posts
    /// have 5 and pages 20; a type that says nothing has 25.
    #[must_use]
    pub const fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// Entries stand under each other, as pages do, and one is found by the slugs of those above it and its own:
    /// `guides/install`. Two entries under different ones may have the same slug.
    #[must_use]
    pub const fn nested(mut self) -> Self {
        self.nested = true;
        self
    }

    /// Where the site shows an entry: a path such as `/docs/{slug}`, or a whole address where the site is on another host
    /// than the admin. A [nested](Self::nested) type writes `{path}` in place of `{slug}`.
    ///
    /// The application doesn't start with an address that is none. Without one the type has no page on the site, and
    /// nothing in the admin links there.
    #[must_use]
    pub fn at(mut self, address: impl Into<Cow<'static, str>>) -> Self {
        self.address = Some(address.into());
        self
    }

    /// Hands over the function the site's page draws an entry of this type with, for the Preview on its form and on its row
    /// of the list. It is what [`previews`](crate::ContentServiceProvider::previews) is for posts and pages, which says all
    /// there is to know of it; what is handed over there for this type comes before it.
    ///
    /// On a site with a [theme](crate::ContentServiceProvider::theme) the theme draws that page, and so its preview: this is for
    /// the sites without one.
    #[must_use]
    pub fn previews<F, Drawn, Answer>(mut self, page: F) -> Self
    where
        F: Fn(Entry) -> Drawn + Send + Sync + 'static,
        Drawn: Future<Output = laravel::Result<Answer>> + Send + 'static,
        Answer: IntoResponse,
    {
        self.page = Some(Page::of(page));
        self
    }

    /// Hands over the function that says whether an entry may be saved, each time somebody saves or adds one in the admin. What it
    /// refuses isn't saved, and the person is told why with everything they typed still there: at the field it is about, or above
    /// the form ([`Invalid::form`]).
    ///
    /// ```ignore
    /// ContentType::new("docs", "Docs").checks(async |doc: Unsaved| {
    ///     Ok(match links::first_that_leads_nowhere(&doc.body).await? {
    ///         Some(link) => Err(Invalid::field("body", format!("The link to {link} leads nowhere."))),
    ///         None => Ok(()),
    ///     })
    /// })
    /// ```
    ///
    /// A field is named by its key: `title`, `slug`, `body`, `excerpt`, `status`, `published_at`, and for a nested type `parent`.
    ///
    /// **It is asked before anything is held,** once for each save. So it may read what it likes and take its time, within that of
    /// the request, and nobody waits for it but whoever is saving. What it read can have changed by the time the entry is stored: a
    /// rule that has to hold in that moment belongs to the database, or to a listener inside the change
    /// ([`ContentChanged`](crate::ContentChanged)).
    ///
    /// **It is asked about what somebody sends in the form,** an earlier version that is put back among it. Nobody asks it about what
    /// is kept while they type, about the actions of the list, or about what a program writes. Where it fails nothing is saved
    /// either, and the log says why.
    #[must_use]
    pub fn checks<F, Answer>(mut self, check: F) -> Self
    where
        F: Fn(Unsaved) -> Answer + Send + Sync + 'static,
        Answer: Future<Output = laravel::Result<Result<(), Invalid>>> + Send + 'static,
    {
        self.check = Some(Check::of(check));
        self
    }

    /// The entries are written by a program and by nobody in the admin: a reference that is made from the source, texts that are
    /// kept in files. They are listed there and opened as those of any type are, and nothing changes one: there is no "Add" and no
    /// Trash, and the form shows each field as it is. What other packages have on that form, a note or a picture to go with the
    /// text, is saved there still, and told of as a change of the entry ([`ContentChanged`](crate::ContentChanged)).
    ///
    /// The program writes through the model ([`create!`](laravel::model::create), [`update!`](laravel::model::update),
    /// `entry.delete()`), which sees to an entry's address, to the one it had before and to the event.
    ///
    /// Two things that are about something else still write to such an entry. Whoever deletes a user can give what that user wrote
    /// to somebody else, and a file that is given another address has it written anew in every text it stands in.
    #[must_use]
    pub const fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Whether visitors find the entries by their words, on a site that has a [search](crate::Search). Without this they do.
    ///
    /// `searchable(false)` is for what is public and stands on no page of its own: the questions of a list, the texts of a footer.
    /// Nothing of such a type is kept for the search, and whoever asks for it alone finds nothing. For posts and pages
    /// [`Search::without`](crate::Search::without) says the same.
    #[must_use]
    pub const fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    /// What is wrong with what was said, in words for the developer.
    fn problem(&self) -> Option<String> {
        let (key, label) = (self.key, &self.label);
        if !is_key(key) {
            return Some(format!(
                "the type of content `{label}` has the key `{}`, and a key is {A_KEY}",
                key.escape_debug()
            ));
        }
        if label.trim().is_empty() || self.singular.trim().is_empty() {
            return Some(format!(
                "the type of content `{key}` has nothing to be called by: give `ContentType::new` a label such as `Docs`, \
                 and `singular` one such as `Doc`"
            ));
        }
        if ["post", "page", "posts", "pages"].contains(&key) {
            return Some(format!(
                "the type of content `{label}` has the key `{key}`, which is the key or the address of the package's own \
                 posts or pages: give it another"
            ));
        }
        let address = self.address.as_deref()?;
        let takes_a_path = match SiteAddress::new(address) {
            Ok(address) => address.takes_a_path(),
            Err(why) => {
                return Some(format!(
                    "the type of content `{key}` says that an entry is shown at {}, which {why}",
                    in_the_log(address)
                ));
            }
        };
        match (self.nested, takes_a_path) {
            (true, false) => Some(format!(
                "the type of content `{key}` says that an entry is shown at `{address}`, and two of its entries may have \
                 the same slug, each under another one: write `{{path}}` in place of `{{slug}}`"
            )),
            (false, true) => Some(format!(
                "the type of content `{key}` says that an entry is shown at `{address}`, and its entries stand under \
                 none: write `{{slug}}` in place of `{{path}}`, or call `nested()` if they do"
            )),
            _ => None,
        }
    }
}

/// One of the types an application has, to be handed along: what was said of it, and the kind of its entries.
#[derive(Debug, Clone)]
pub(crate) struct Type {
    pub(crate) kind: Kind,
    said: Said,
}

#[derive(Debug, Clone)]
enum Said {
    Here(&'static ContentType),
    Elsewhere(Arc<ContentType>),
}

impl Type {
    /// Posts, which every application has.
    pub(crate) const fn posts() -> Self {
        Self {
            kind: Kind::Post,
            said: Said::Here(&POSTS),
        }
    }

    /// Pages, which every application has.
    pub(crate) const fn pages() -> Self {
        Self {
            kind: Kind::Page,
            said: Said::Here(&PAGES),
        }
    }

    /// Whether an entry's address has its place in it, all the way up: that of a nested type that was added. A page stands under
    /// others too, and is found by its slug alone.
    pub(crate) fn is_placed(&self) -> bool {
        self.nested && matches!(self.kind, Kind::Own(_))
    }
}

impl Deref for Type {
    type Target = ContentType;

    fn deref(&self) -> &ContentType {
        match &self.said {
            Said::Here(said) => said,
            Said::Elsewhere(said) => said,
        }
    }
}

/// The types of content this application has, in the order they were added, posts and pages first.
///
/// It is the application's own: it is in its container, and another application in the same process has another one.
pub(crate) struct Registry {
    types: Vec<Type>,
    /// What is wrong with what was added and isn't here, in words for the developer.
    problems: Vec<String>,
    /// Where visitors find the entries of each type that has an address.
    seen_at: BTreeMap<Kind, SiteAddress>,
    /// What gives an added type its screens, once this package's provider has run: it alone knows the application's users.
    screens: Option<Screens>,
    /// What was said of the pages that a theme draws.
    pub(crate) site: site::Said,
    /// What was said of the menus.
    pub(crate) menus: menus::Said,
    /// What was said of the search, where there is one.
    pub(crate) search: Option<Search>,
}

/// Registers the screens of a type with the admin, and what goes with them.
pub(crate) type Screens = Arc<dyn Fn(&mut Registrar, &Type) + Send + Sync>;

impl fmt::Debug for Registry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Registry")
            .field("types", &self.types)
            .finish_non_exhaustive()
    }
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            types: vec![Type::posts(), Type::pages()],
            problems: Vec::new(),
            seen_at: BTreeMap::new(),
            screens: None,
            site: site::Said::default(),
            menus: menus::Said::default(),
            search: None,
        }
    }
}

impl Registry {
    /// Every type there is, posts and pages first.
    pub(crate) fn types(&self) -> &[Type] {
        &self.types
    }

    /// The types that were added to posts and pages.
    pub(crate) fn added(&self) -> &[Type] {
        &self.types[2..]
    }

    /// The type whose entries are of `kind`: `None` where the application has none such.
    pub(crate) fn of(&self, kind: Kind) -> Option<&Type> {
        self.types().iter().find(|one| one.kind == kind)
    }

    /// The types whose entries the search finds: none where there is no search.
    pub(crate) fn searched(&self) -> impl Iterator<Item = Kind> {
        let search = self.search.as_ref();
        let is_searched = move |one: &&Type| one.searchable && search.is_some_and(|search| search.looks_in(one.kind));

        self.types.iter().filter(is_searched).map(|one| one.kind)
    }

    /// What stops the application's start.
    pub(crate) fn problem(&self) -> Option<&str> {
        self.problems.first().map(String::as_str)
    }

    /// Notes what stops the application's start.
    pub(crate) fn is_wrong(&mut self, problem: String) {
        self.problems.push(problem);
    }

    /// Keeps where visitors find the entries of `kind`.
    pub(crate) fn is_seen_at(&mut self, kind: Kind, address: Option<SiteAddress>) {
        self.seen_at.extend(address.map(|address| (kind, address)));
    }

    /// The types whose entries have one address for the same slug, `kind` among them: a page and a document that are both at
    /// `/{path}` can't both be `/about`. Posts and pages alone are left as they are, as in WordPress: nobody holds them apart.
    pub(crate) fn at_one_address(&self, kind: Kind) -> Vec<Kind> {
        let at = |kind: Kind| self.seen_at.get(&kind).and_then(|address| address.of("a"));
        let here = at(kind);
        let all: Vec<Kind> = self
            .types
            .iter()
            .map(|one| one.kind)
            .filter(|other| *other == kind || (here.is_some() && at(*other) == here))
            .collect();

        if all.iter().any(|kind| matches!(kind, Kind::Own(_))) {
            all
        } else {
            vec![kind]
        }
    }

    /// Adds `said`, or notes what is wrong with it.
    pub(crate) fn add(&mut self, said: ContentType) -> Option<Type> {
        let problem = said.problem().or_else(|| {
            let earlier = self.types().iter().find(|one| one.key == said.key)?;

            Some(format!(
                "two types of content have the key `{}`: `{}` and `{}`",
                said.key, earlier.label, said.label
            ))
        });
        if let Some(problem) = problem {
            self.problems.push(problem);
            return None;
        }
        let added = Type {
            kind: Kind::own(said.key),
            said: Said::Elsewhere(Arc::new(said)),
        };
        self.types.push(added.clone());

        Some(added)
    }
}

/// What an application and other packages add to this package while they start. Reach it with [`RegistersContent::content`]
/// inside a provider's `register` or the application's `with_services`.
pub struct Content<'a> {
    app: &'a mut Registrar,
}

impl fmt::Debug for Content<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Content").finish_non_exhaustive()
    }
}

impl Content<'_> {
    /// Adds a type of content. It makes no difference whether that is before this package's provider has run or after.
    ///
    /// The type gets what posts and pages have: a menu, a list, a form, earlier versions, the Trash, the boxes and columns of
    /// other packages, and seven capabilities of its own ([`Kind::capabilities`]), which `admin:install` gives to the
    /// Administrator and the Editor.
    pub fn content_type(&mut self, content_type: ContentType) -> &mut Self {
        let registry = self.registry();
        let (added, screens) = (registry.add(content_type), registry.screens.clone());
        if let (Some(added), Some(screens)) = (added, screens) {
            screens(self.app, &added);
        }
        self
    }

    /// Has `screens` run for every type that was added, and for each that still will be.
    pub(crate) fn give_screens(&mut self, screens: Screens) {
        let registry = self.registry();
        registry.screens = Some(Arc::clone(&screens));
        for added in registry.added().to_vec() {
            screens(self.app, &added);
        }
    }

    /// The registry of the application that is starting. Once it has started, its container has it:
    /// `laravel::resolve::<Registry>()`.
    pub(crate) fn registry(&mut self) -> &mut Registry {
        self.app.builder()
    }

    pub(crate) fn app(&mut self) -> &mut Registrar {
        self.app
    }
}

/// Gives a [`Registrar`] what this package takes from an application and from other packages.
pub trait RegistersContent {
    /// What this package takes: see [`Content`].
    fn content(&mut self) -> Content<'_>;
}

impl RegistersContent for Registrar {
    fn content(&mut self) -> Content<'_> {
        Content { app: self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(added: impl IntoIterator<Item = ContentType>) -> Registry {
        let mut registry = Registry::default();
        for content_type in added {
            registry.add(content_type);
        }
        registry
    }

    #[test]
    fn an_application_has_posts_and_pages_before_it_adds_anything() {
        let registry = Registry::default();
        let kinds: Vec<Kind> = registry.types().iter().map(|one| one.kind).collect();

        assert_eq!(kinds, [Kind::Post, Kind::Page]);
        assert!(registry.types().iter().all(|one| one.key == one.kind.name()));
        assert_eq!(registry.problem(), None);
        assert_eq!(registry.of(Kind::Page).unwrap().label, "Pages");
        assert!(registry.of(Kind::own("docs")).is_none());
    }

    #[test]
    fn two_applications_in_one_process_say_a_type_each_their_own_way() {
        let one = with([ContentType::new("docs", "Docs").nested().at("/docs/{path}")]);
        let other = with([ContentType::new("docs", "Papers").at("/papers/{slug}")]);
        let docs = Kind::own("docs");

        assert_eq!((one.problem(), other.problem()), (None, None));
        assert_eq!(
            (&*one.of(docs).unwrap().label, &*other.of(docs).unwrap().label),
            ("Docs", "Papers")
        );
        assert!(one.of(docs).unwrap().nested && !other.of(docs).unwrap().nested);
    }

    #[test]
    fn what_is_wrong_with_a_type_is_said_with_what_to_write() {
        let docs = || ContentType::new("docs", "Docs");
        for (added, said) in [
            (ContentType::new("Docs", "Docs"), "has the key `Docs`, and a key is"),
            (
                ContentType::new("my-docs", "Docs"),
                "has the key `my-docs`, and a key is",
            ),
            (ContentType::new("", "Docs"), "has the key ``, and a key is"),
            (ContentType::new("do'cs\n", "Docs"), "has the key `do\\'cs\\n`"),
            (
                ContentType::new("abcdefghijklmnopqrstu", "Docs"),
                "20 characters at most",
            ),
            (ContentType::new("docs", " "), "has nothing to be called by"),
            (docs().singular(""), "has nothing to be called by"),
            (ContentType::new("post", "Docs"), "give it another"),
            (ContentType::new("pages", "Docs"), "give it another"),
            (docs().at("/docs"), "has no `{slug}` in it"),
            (docs().at("docs/{slug}"), "is no address"),
            (
                docs().at("https://me:only-mine@example.test/{slug}"),
                "at an address with an `@` in it, which has a user",
            ),
            (docs().at("/docs/{path}"), "call `nested()` if they do"),
            (
                docs().nested().at("/docs/{slug}"),
                "write `{path}` in place of `{slug}`",
            ),
        ] {
            let registry = with([added.clone()]);
            let problem = registry.problem().unwrap_or_default();
            assert!(problem.contains(said), "{added:?}: {problem}");
            // Nobody meets a type that is at fault.
            assert_eq!(registry.types().len(), 2, "{added:?}");
        }
        for right in [
            docs(),
            docs().at("/docs/{slug}"),
            docs().at("/{slug}"),
            docs().nested(),
            docs().nested().at("/{path}"),
            docs().nested().at("https://docs.example.com/{path}"),
        ] {
            let registry = with([right.clone()]);
            assert_eq!((registry.problem(), registry.types().len()), (None, 3), "{right:?}");
        }
    }

    #[test]
    fn what_is_searched_is_what_every_side_lets_be_searched() {
        let mut registry = with([
            ContentType::new("docs", "Docs"),
            ContentType::new("parts", "Parts").searchable(false),
        ]);
        let searched = |registry: &Registry| registry.searched().map(Kind::name).collect::<Vec<_>>();
        assert!(searched(&registry).is_empty(), "no search was switched on");

        registry.search = Some(Search::new());
        assert_eq!(searched(&registry), ["post", "page", "docs"]);
        // Also a type that is added later than the search.
        registry.add(ContentType::new("events", "Events"));
        registry.search = Some(Search::new().without(Kind::Page).without(Kind::own("docs")));
        assert_eq!(searched(&registry), ["post", "events"]);
    }

    #[test]
    fn a_label_is_written_small_within_a_sentence_and_a_name_stays_a_name() {
        for (label, said) in [
            ("Docs", "docs"),
            ("Code Reference", "code reference"),
            ("FAQ", "FAQ"),
            ("FAQs", "FAQs"),
            ("API Reference", "API reference"),
            ("iPhone Cases", "iPhone cases"),
            ("Vitamin C", "vitamin C"),
            ("\u{00c9}v\u{00e9}nements", "\u{00e9}v\u{00e9}nements"),
            (
                "\u{05de}\u{05e1}\u{05de}\u{05db}\u{05d9}\u{05dd}",
                "\u{05de}\u{05e1}\u{05de}\u{05db}\u{05d9}\u{05dd}",
            ),
            ("", ""),
        ] {
            assert_eq!(in_a_sentence(label), said);
        }
        let docs = ContentType::new("docs", "Docs");
        assert_eq!(
            (&*docs.singular, docs.nouns.clone()),
            ("Docs", ["docs".into(), "docs".into()])
        );
        let docs = docs.singular("Doc");
        assert_eq!(
            (&*docs.singular, docs.nouns.clone()),
            ("Doc", ["doc".into(), "docs".into()])
        );
        // What is said of posts and pages outright is what would be said of them.
        for ours in [&POSTS, &PAGES] {
            let said = ContentType::new(ours.key, ours.label.clone()).singular(ours.singular.clone());
            assert_eq!(said.nouns, ours.nouns);
        }
    }

    #[test]
    fn two_types_with_one_key_are_told_apart_by_their_labels() {
        let registry = with([
            ContentType::new("docs", "Docs"),
            ContentType::new("events", "Events"),
            ContentType::new("docs", "Handbook"),
        ]);

        assert_eq!(
            registry.problem(),
            Some("two types of content have the key `docs`: `Docs` and `Handbook`")
        );
    }
}

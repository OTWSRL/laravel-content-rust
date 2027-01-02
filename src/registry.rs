//! The types of content an application has: posts and pages, and those that it or a package adds while it starts.

use std::borrow::Cow;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use laravel::container::Registrar;
use otwdesign_admin::SiteAddress;

use crate::kind::{A_KEY, Kind, is_key};
use crate::on_site::in_the_log;

/// A type of content beside posts and pages: documents, products, events. What makes one is its key and what its entries
/// are called; everything else can be left out.
///
/// ```ignore
/// app.content().content_type(
///     ContentType::new("docs", "Docs").singular("Doc").icon("book").nested().at("/docs/{path}"),
/// );
/// ```
#[derive(Debug, Clone)]
pub struct ContentType {
    pub(crate) key: &'static str,
    pub(crate) label: Cow<'static, str>,
    pub(crate) singular: Option<Cow<'static, str>>,
    pub(crate) icon: Cow<'static, str>,
    pub(crate) order: i32,
    pub(crate) nested: bool,
    /// Where the site shows an entry, for a type that was added. Where posts and pages are, `ContentConfig` says.
    pub(crate) address: Option<Cow<'static, str>>,
}

static POSTS: ContentType = ContentType {
    key: "post",
    label: Cow::Borrowed("Posts"),
    singular: Some(Cow::Borrowed("Post")),
    icon: Cow::Borrowed("post"),
    order: 5,
    nested: false,
    address: None,
};

static PAGES: ContentType = ContentType {
    key: "page",
    label: Cow::Borrowed("Pages"),
    singular: Some(Cow::Borrowed("Page")),
    icon: Cow::Borrowed("page"),
    order: 20,
    nested: true,
    address: None,
};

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
        Self {
            key,
            label: label.into(),
            singular: None,
            icon: Cow::Borrowed("post"),
            order: 25,
            nested: false,
            address: None,
        }
    }

    /// What one entry is called: "Doc", for "Add Doc" and "Doc published.". Without it one is called as many are.
    #[must_use]
    pub fn singular(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.singular = Some(label.into());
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

    /// What is wrong with what was said, in words for the developer.
    fn problem(&self) -> Option<String> {
        let (key, label) = (self.key, &self.label);
        if !is_key(key) {
            return Some(format!(
                "the type of content `{label}` has the key `{}`, and a key is {A_KEY}",
                key.escape_debug()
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
#[derive(Debug)]
pub(crate) struct Registry {
    types: Vec<Type>,
    /// What is wrong with the types that were added and aren't among these, in words for the developer.
    problems: Vec<String>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            types: vec![Type::posts(), Type::pages()],
            problems: Vec::new(),
        }
    }
}

impl Registry {
    /// Every type there is, posts and pages first.
    pub(crate) fn types(&self) -> &[Type] {
        &self.types
    }

    /// The type whose entries are of `kind`: `None` where the application has none such.
    pub(crate) fn of(&self, kind: Kind) -> Option<&Type> {
        self.types().iter().find(|one| one.kind == kind)
    }

    /// What stops the application's start.
    pub(crate) fn problem(&self) -> Option<&str> {
        self.problems.first().map(String::as_str)
    }

    /// Adds `said`, or notes what is wrong with it.
    fn add(&mut self, said: ContentType) {
        let problem = said.problem().or_else(|| {
            let earlier = self.types().iter().find(|one| one.key == said.key)?;

            Some(format!(
                "two types of content have the key `{}`: `{}` and `{}`",
                said.key, earlier.label, said.label
            ))
        });
        match problem {
            Some(problem) => self.problems.push(problem),
            None => self.types.push(Type {
                kind: Kind::own(said.key),
                said: Said::Elsewhere(Arc::new(said)),
            }),
        }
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
    pub fn content_type(&mut self, content_type: ContentType) -> &mut Self {
        self.registry().add(content_type);
        self
    }

    /// The registry of the application that is starting. Once it has started, its container has it:
    /// `laravel::resolve::<Registry>()`.
    pub(crate) fn registry(&mut self) -> &mut Registry {
        self.app.builder()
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

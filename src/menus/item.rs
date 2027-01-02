//! An item of a menu: what it leads to, and what the site shows of it.

use std::collections::BTreeMap;

use crate::entry::Kind;
use crate::form;
use crate::site::{Addresses, At, FRONT};
use crate::term::TermKind;

/// What an item leads to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Leads {
    /// An entry, by its key: a page, a post, or one of a type that was added.
    Entry(i64),
    /// A category or a tag, by its key.
    Term(i64),
    /// The front page.
    Front,
    /// The page with the latest posts.
    Posts,
    /// The list of all entries of a type, by the type's key.
    List(String),
    /// An address that somebody typed. Without one the item is a word for what stands below it.
    Link(String),
}

impl Leads {
    /// What a row of the table says an item leads to. `None` for one that this version doesn't know.
    pub(crate) fn stored(
        name: &str,
        target: Option<i64>,
        of_type: Option<String>,
        address: Option<String>,
    ) -> Option<Self> {
        Some(match name {
            "entry" => Self::Entry(target?),
            "term" => Self::Term(target?),
            "front" => Self::Front,
            "posts" => Self::Posts,
            "list" => Self::List(of_type?),
            "link" => Self::Link(address.unwrap_or_default()),
            _ => return None,
        })
    }

    /// Its name in the table, and in what the screen sends.
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Entry(_) => "entry",
            Self::Term(_) => "term",
            Self::Front => "front",
            Self::Posts => "posts",
            Self::List(_) => "list",
            Self::Link(_) => "link",
        }
    }

    /// The key of the entry, the category or the tag that it leads to.
    pub(crate) const fn target(&self) -> Option<i64> {
        match self {
            Self::Entry(id) | Self::Term(id) => Some(*id),
            Self::Front | Self::Posts | Self::List(_) | Self::Link(_) => None,
        }
    }
}

/// An item that is on the site, as all its pages have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) title: String,
    /// Empty for a word that leads nowhere itself.
    pub(crate) url: String,
    pub(crate) new_tab: bool,
    /// How many items stand above it.
    pub(crate) level: usize,
    /// Where on this site its address is.
    pub(crate) at: At,
    /// Whether it leads to a category: that one is open too where one below it is shown.
    pub(crate) is_a_category: bool,
}

/// The items of each menu that is shown somewhere, by the name of its place. A place that nobody has made a menu for isn't
/// among them, and one whose menu has nothing on the site is, without an item.
pub(crate) type Menus = BTreeMap<String, Vec<Item>>;

/// What an item can lead to on this site, and where that is.
#[derive(Debug)]
pub(crate) struct Ways {
    pub(crate) addresses: Addresses,
    /// What a link to the front page is called.
    pub(crate) home: String,
    /// The page that is the front page, where one was chosen.
    pub(crate) front: Option<i64>,
    /// What the page with the latest posts is called, and where it is.
    pub(crate) posts: Option<(String, String)>,
    /// What stands for a title that nobody has typed.
    pub(crate) untitled: String,
    /// The types with a page that lists their entries: what each is called, and where it is.
    pub(crate) lists: Vec<(Kind, String, String)>,
}

impl Ways {
    /// The address of an entry that is on the site at `path`. `None` where its type has no page.
    pub(crate) fn entry(&self, kind: Kind, id: i64, path: &str) -> Option<String> {
        if self.front == Some(id) {
            return Some(FRONT.to_owned());
        }

        self.addresses.entry(kind, path)
    }

    pub(crate) fn term(&self, kind: TermKind, slug: &str) -> Option<String> {
        self.addresses.term(kind, slug)
    }

    /// The list of all entries of the type with the key `key`: what it is called, and where it is.
    pub(crate) fn list(&self, key: &str) -> Option<(String, String)> {
        let (_, label, url) = self.lists.iter().find(|(kind, ..)| kind.name() == key)?;

        Some((label.clone(), url.clone()))
    }

    /// `title`, or what stands for one that says nothing.
    pub(crate) fn titled(&self, title: &str) -> String {
        if title.chars().any(form::written) {
            title.to_owned()
        } else {
            self.untitled.clone()
        }
    }
}

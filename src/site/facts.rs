//! What is the same for every page of the site at one moment: what was chosen for it, its language and its clock, and what was
//! read for one page and is on others too.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use laravel::time::Timestamp;
use otwdesign_admin::Attachment;

use crate::entry::Kind;
use crate::menus::{Menus, Ways};
use crate::reading::Term;
use crate::when::Zone;

use super::address::FRONT;
use super::definition::Definition;
use super::engine::Engine;
use super::numbers::Numbers;
use super::page::Listing;
use super::shelf::Lasting;
use super::source::{Latest, Source};
use super::tree::Tree;
use super::words::Words;

/// How many posts a page of a list shows until somebody says otherwise, as in WordPress.
pub(crate) const PER_PAGE: u64 = 10;

/// What was chosen for the site, under Settings > Reading and Appearance > Theme.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    /// The page that is the front page. Without one it has the latest posts.
    pub(crate) front_page: Option<i64>,
    /// The page that has the latest posts, where the front page is another.
    pub(crate) posts_page: Option<i64>,
    pub(crate) per_page: u64,
    /// What the site is called. The application's name, where nobody has chosen one.
    pub(crate) title: Option<String>,
    pub(crate) tagline: String,
    pub(crate) logo: Option<i64>,
    pub(crate) icon: Option<i64>,
    /// What was chosen for the settings of a theme, each by its name.
    pub(crate) theme: BTreeMap<String, String>,
    /// Whether search engines are discouraged.
    pub(crate) discouraged: bool,
    /// Whether a menu was made for any place. Without one nothing more is asked about them.
    pub(crate) has_menus: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            front_page: None,
            posts_page: None,
            per_page: PER_PAGE,
            title: None,
            tagline: String::new(),
            logo: None,
            icon: None,
            theme: BTreeMap::new(),
            discouraged: false,
            has_menus: false,
        }
    }
}

impl Settings {
    /// The pictures that were chosen for the site, and for a setting of its theme.
    fn pictures(&self) -> Vec<i64> {
        // What was chosen for a setting of another kind may be a number too, and is the key of no picture of a page then, or
        // of one that is remembered for nothing.
        let for_the_theme = self.theme.values().filter_map(|chosen| chosen.parse().ok());

        self.logo.into_iter().chain(self.icon).chain(for_the_theme).collect()
    }
}

/// A page that was chosen for the front or for the posts, and that is on the site now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub(crate) id: i64,
    pub(crate) title: String,
    /// The path it is found at as a page of its own.
    pub(crate) path: String,
}

/// The site at one moment.
pub(crate) struct Facts {
    pub(crate) engine: Arc<Engine>,
    /// Where everything else is asked for that a page shows.
    pub(crate) source: Arc<dyn Source>,
    pub(crate) settings: Settings,
    pub(crate) front: Option<Chosen>,
    pub(crate) posts: Option<Chosen>,
    pub(crate) definition: Arc<Definition>,
    pub(crate) words: Arc<Words>,
    pub(crate) locale: String,
    pub(crate) zone: Zone,
    pub(crate) now: Timestamp,
    /// How many changes the site had seen before any of this was read.
    pub(crate) mark: i64,
    /// When the next planned entry is public, or when this is old.
    pub(crate) until: Timestamp,
    pub(crate) read: Read,
    /// How many entries each list has. Where pages are kept, these are beside them, for every language.
    pub(crate) numbers: Arc<Numbers>,
}

impl Lasting for Arc<Facts> {
    fn mark(&self) -> i64 {
        self.mark
    }

    fn until(&self) -> Timestamp {
        self.until
    }
}

impl std::fmt::Debug for Facts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Facts")
            .field("mark", &self.mark)
            .finish_non_exhaustive()
    }
}

/// What was read for one page, for the others that show it too: the menus, the tree, the latest posts beside each text.
#[derive(Debug, Default)]
pub(crate) struct Read {
    menus: Known<(), Arc<Menus>>,
    trees: Known<Kind, Arc<Tree>>,
    lists: Known<Latest, Arc<Vec<Listing>>>,
    categories: Known<(), Arc<Vec<(Term, usize)>>>,
    tags: Known<u64, Arc<Vec<Term>>>,
    authors: Known<i64, Option<String>>,
    /// The pictures that were chosen for the site itself. Those of its entries are on a page or two each.
    pictures: Known<i64, Option<Arc<Attachment>>>,
}

/// How many of one sort are remembered. A site has a few menus, lists and authors, and one with more reads the others again.
const MOST: usize = 256;

#[derive(Debug)]
struct Known<K, V>(Mutex<BTreeMap<K, V>>);

impl<K, V> Default for Known<K, V> {
    fn default() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }
}

impl<K: Ord, V: Clone> Known<K, V> {
    fn get(&self, key: &K) -> Option<V> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned()
    }

    fn learn(&self, key: K, value: V) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() < MOST {
            known.insert(key, value);
        }
    }
}

impl<K: Ord + Clone, V: Clone> Known<K, Option<V>> {
    /// What is known of `keys`, and those nothing is known of.
    fn of(&self, keys: Vec<K>) -> (BTreeMap<K, V>, Vec<K>) {
        let mut all = BTreeMap::new();
        let mut unknown = Vec::new();
        for key in keys {
            match self.get(&key) {
                Some(value) => all.extend(value.map(|value| (key, value))),
                None => unknown.push(key),
            }
        }

        (all, unknown)
    }

    /// Remembers what was read for each of `keys`, also that there is nothing.
    fn learn_of(&self, keys: impl IntoIterator<Item = K>, read: &BTreeMap<K, V>) {
        for key in keys {
            let value = read.get(&key).cloned();
            self.learn(key, value);
        }
    }
}

impl Facts {
    /// The names of the users `ids`. Whoever is gone has none.
    pub(crate) async fn authors(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, String>> {
        let (mut all, unknown) = self.read.authors.of(ids);
        if !unknown.is_empty() {
            let read = self.source.authors(unknown.clone()).await?;
            self.read.authors.learn_of(unknown, &read);
            all.extend(read);
        }

        Ok(all)
    }

    /// The files of the library with these ids that visitors may see.
    pub(crate) async fn pictures(&self, ids: Vec<i64>) -> laravel::Result<BTreeMap<i64, Arc<Attachment>>> {
        let (mut all, unknown) = self.read.pictures.of(ids);
        if !unknown.is_empty() {
            let chosen = self.settings.pictures();
            let read = self.source.pictures(unknown.clone()).await?;
            self.read
                .pictures
                .learn_of(unknown.into_iter().filter(|id| chosen.contains(id)), &read);
            all.extend(read);
        }

        Ok(all)
    }

    /// All public entries of `kind` as they stand under each other. One that nobody has given a title has what stands for it.
    pub(crate) async fn tree(&self, kind: Kind) -> laravel::Result<Arc<Tree>> {
        match self.read.trees.get(&kind) {
            Some(tree) => Ok(tree),
            None => self.tree_as_it_is(kind).await,
        }
    }

    /// The same as it is now, whatever was known of it, for the other pages too.
    pub(crate) async fn tree_as_it_is(&self, kind: Kind) -> laravel::Result<Arc<Tree>> {
        let mut tree = self.source.tree(self, kind).await?;
        tree.fill_in_titles(|title| self.titled(title));
        let tree = Arc::new(tree);
        self.read.trees.learn(kind, Arc::clone(&tree));

        Ok(tree)
    }

    /// What `latest(..)` gives a template.
    pub(crate) async fn latest(&self, latest: &Latest) -> laravel::Result<Arc<Vec<Listing>>> {
        if let Some(list) = self.read.lists.get(latest) {
            return Ok(list);
        }
        let list = Arc::new(self.source.latest(self, latest).await?);
        self.read.lists.learn(latest.clone(), Arc::clone(&list));

        Ok(list)
    }

    /// The menus that the pages show, by their places.
    pub(crate) async fn menus(&self) -> laravel::Result<Arc<Menus>> {
        if let Some(menus) = self.read.menus.get(&()) {
            return Ok(menus);
        }
        let menus = Arc::new(self.source.menus(self).await?);
        self.read.menus.learn((), Arc::clone(&menus));

        Ok(menus)
    }

    /// The place of the theme that has the first pages of the site until somebody puts a menu there.
    pub(crate) fn first_place(&self) -> Option<&str> {
        self.definition.menus.iter().next().map(|(name, _)| name)
    }

    /// The names of all places that a menu is shown at: the theme's, and those that the application's code has named.
    pub(crate) fn menu_places(&self) -> Vec<String> {
        let of_the_theme = self.definition.menus.iter().map(|(name, _)| name);
        let others = self.engine.menu_places.iter().map(String::as_str);
        let mut places: Vec<String> = Vec::new();
        for place in of_the_theme.chain(others) {
            if !places.iter().any(|there| there == place) {
                places.push(place.to_owned());
            }
        }

        places
    }

    /// What an item of a menu can lead to on this site.
    pub(crate) fn ways(&self) -> Ways {
        let addresses = &self.engine.addresses;
        let posts = match (&self.front, &self.posts) {
            (Some(_), Some(posts)) => self.titled(&posts.title),
            _ => self.words.text("Latest posts").into_owned(),
        };
        let lists = self.engine.types.iter();

        Ways {
            addresses: addresses.clone(),
            home: self.words.text("Home").into_owned(),
            front: self.front.as_ref().map(|front| front.id),
            posts: self.posts_url().map(|url| (posts, url)),
            untitled: self.titled(""),
            lists: lists
                .filter_map(|of| Some((of.kind, of.label.to_string(), addresses.list(of.kind)?.to_owned())))
                .collect(),
        }
    }

    /// Every category that has posts, each behind the one it is under.
    pub(crate) async fn categories(&self) -> laravel::Result<Arc<Vec<(Term, usize)>>> {
        if let Some(categories) = self.read.categories.get(&()) {
            return Ok(categories);
        }
        let categories = Arc::new(self.source.categories().await?);
        self.read.categories.learn((), Arc::clone(&categories));

        Ok(categories)
    }

    /// The `most` tags that the most posts have.
    pub(crate) async fn tags(&self, most: u64) -> laravel::Result<Arc<Vec<Term>>> {
        if let Some(tags) = self.read.tags.get(&most) {
            return Ok(tags);
        }
        let tags = Arc::new(self.source.tags(most).await?);
        self.read.tags.learn(most, Arc::clone(&tags));

        Ok(tags)
    }

    /// Where the latest posts are, when they have a page.
    pub(crate) fn posts_url(&self) -> Option<String> {
        match (&self.front, &self.posts) {
            (None, _) => Some(FRONT.to_owned()),
            (Some(_), Some(posts)) => self.engine.addresses.entry(Kind::Page, &posts.path),
            (Some(_), None) => None,
        }
    }

    /// The address of the entry `id` of `kind` that is found by `name`, its slug or its path. Empty where it has none: a
    /// draft that is looked at, a type without pages.
    pub(crate) fn url_of(&self, kind: Kind, id: i64, name: &str) -> String {
        if self.front.as_ref().is_some_and(|front| front.id == id) {
            return FRONT.to_owned();
        }

        self.engine.addresses.entry(kind, name).unwrap_or_default()
    }

    /// What the site is called.
    pub(crate) fn title(&self) -> &str {
        self.settings.title.as_deref().unwrap_or(&self.engine.name)
    }

    /// `title`, or what stands for one that is empty.
    pub(crate) fn titled(&self, title: &str) -> String {
        if title.trim().is_empty() {
            self.words.text("(no title)").into_owned()
        } else {
            title.to_owned()
        }
    }

    /// Whether the entries of `kind` stand under each other.
    pub(crate) fn stands_under_others(&self, kind: Kind) -> bool {
        self.engine.types.iter().any(|of| of.kind == kind && of.nested)
    }
}

//! A page while it is drawn.
//!
//! **Ask, load, draw again.** What a template is given knows what it was read with. Where a template prints something that
//! costs a question to the database (the author, the pictures, the neighbours), it is noted that it was asked for, and the
//! page goes on with nothing in its place. Then everything that was noted is read at once, a question for each sort of thing
//! and not for each entry, and the page is drawn again, until nothing is missing. So what a theme doesn't print is never
//! read, and no theme has to say beforehand what it prints.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use laravel::time::Timestamp;
use laravel::view::minijinja::value::Value;
use otwdesign_admin::Attachment;

use crate::brief::Brief;
use crate::entry::Kind;
use crate::menus::{Here, MenuItem, Menus, as_shown, begins_of};
use crate::reading::Term;
use crate::term::TermKind;

use super::address::{At, FRONT};
use super::answers::Answers;
use super::callable::Said;
use super::facts::Facts;
use super::given::{self, Side};
use super::html::{self, Body};
use super::page::{Listing, Page, What};
use super::picture::Picture;
use super::places::{self, Place, ShownPage};
use super::record::{Record, given, nothing};
use super::searching;
use super::source::Latest;
use super::tree::{Node, Tree};

/// The text of an entry as a template prints it, and its headings.
#[derive(Debug, Clone)]
pub(crate) struct Text {
    pub(crate) html: Value,
    pub(crate) headings: Value,
}

impl Text {
    fn of(html: &str) -> Self {
        let Body { html, headings } = Body::of(html);
        let headings = headings.into_iter().map(|heading| {
            Record::of(
                "a heading",
                heading.text.clone(),
                [
                    ("level", heading.level.into()),
                    ("id", heading.id.into()),
                    ("text", heading.text.into()),
                ],
            )
        });

        Self {
            html: Value::from_safe_string(html),
            headings: headings.collect(),
        }
    }
}

/// What is filed under what, and who wrote it, for an entry.
#[derive(Debug, Clone, Default)]
pub(crate) struct Filing {
    pub(crate) categories: Vec<(i64, String, String)>,
    pub(crate) tags: Vec<(i64, String, String)>,
}

/// What was read for this page so far.
#[derive(Debug, Default)]
struct Known {
    authors: Answers<i64, Option<String>>,
    filing: Answers<i64, Arc<Filing>>,
    descriptions: Answers<i64, String>,
    pictures: Answers<i64, Option<Arc<Attachment>>>,
    bodies: Answers<i64, Text>,
    summaries: Answers<i64, String>,
    beside: Answers<i64, [Option<Listing>; 2]>,
    trees: Answers<Kind, Arc<Tree>>,
    lists: Answers<Latest, Arc<Vec<Listing>>>,
    categories: Answers<(), Arc<Vec<(Term, usize)>>>,
    tags: Answers<u64, Arc<Vec<Term>>>,
    menus: Answers<(), Arc<Menus>>,
    parts: Answers<Place, places::Drawn>,
}

impl Known {
    fn is_waiting(&self) -> bool {
        self.authors.is_waiting()
            || self.filing.is_waiting()
            || self.descriptions.is_waiting()
            || self.pictures.is_waiting()
            || self.bodies.is_waiting()
            || self.summaries.is_waiting()
            || self.beside.is_waiting()
            || self.trees.is_waiting()
            || self.lists.is_waiting()
            || self.categories.is_waiting()
            || self.tags.is_waiting()
            || self.menus.is_waiting()
            || self.parts.is_waiting()
    }
}

/// For whom a page is drawn.
#[derive(Debug, Clone)]
pub(crate) enum Viewer {
    /// The page is the same for everybody, and is kept.
    Everybody,
    /// It is for somebody who may edit some of its entries, and it is given to nobody else: the address of the form of each.
    Editor(BTreeMap<i64, String>),
    /// It is a preview, for whoever is writing its entry.
    Writer,
}

/// One page that is being drawn.
pub(crate) struct Drawing {
    pub(crate) facts: Arc<Facts>,
    pub(crate) page: Page,
    viewer: Viewer,
    known: Mutex<Known>,
    /// The text of the entry that is shown.
    text: OnceLock<Text>,
    /// The entries whose Edit link the template asked for.
    editable: Mutex<BTreeMap<i64, Brief>>,
    /// Whether the framework was told what the theme says of the page in its head.
    pub(crate) head_said: OnceLock<()>,
    /// The head of the page, once everything in it is known.
    pub(crate) head: OnceLock<Result<String, String>>,
    /// The page as other packages are told of it.
    shown: OnceLock<ShownPage>,
    /// What is wrong in a template, where the engine has no words for it.
    pub(crate) said: Said,
}

impl std::fmt::Debug for Drawing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Drawing")
            .field("url", &self.page.url)
            .finish_non_exhaustive()
    }
}

/// As many entries as a template brings to a page by itself, at most.
pub(crate) const MOST: u64 = 50;

impl Drawing {
    pub(crate) fn new(facts: Arc<Facts>, page: Page, viewer: Viewer) -> Arc<Self> {
        Arc::new(Self {
            facts,
            page,
            viewer,
            known: Mutex::default(),
            text: OnceLock::new(),
            editable: Mutex::default(),
            head_said: OnceLock::new(),
            head: OnceLock::new(),
            shown: OnceLock::new(),
            said: Said::default(),
        })
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads what was asked for since the last time, and says whether that was anything.
    pub(crate) async fn load(&self) -> laravel::Result<bool> {
        /// What was asked of one sort of things, read and kept.
        macro_rules! answer {
            ($asked:ident, $sort:ident, $read:expr, $answer:expr) => {{
                let keys = self.known().$sort.asked();
                if !keys.is_empty() {
                    $asked = true;
                    let read = $read(keys.clone()).await?;
                    self.known().$sort.learn(keys, |key| $answer(&read, key));
                }
            }};
        }

        let mut asked = false;
        let (facts, source) = (&*self.facts, &self.facts.source);
        answer!(
            asked,
            authors,
            |ids| facts.authors(ids),
            |read: &BTreeMap<i64, String>, id| read.get(id).cloned()
        );
        answer!(
            asked,
            filing,
            |ids| source.filing(ids),
            |read: &BTreeMap<i64, Arc<Filing>>, id| read.get(id).cloned().unwrap_or_default()
        );
        answer!(
            asked,
            descriptions,
            |ids| source.descriptions(ids),
            |read: &BTreeMap<i64, String>, id| read.get(id).cloned().unwrap_or_default()
        );
        answer!(
            asked,
            pictures,
            |ids| facts.pictures(ids),
            |read: &BTreeMap<i64, Arc<Attachment>>, id| read.get(id).cloned()
        );
        answer!(
            asked,
            bodies,
            |ids| source.bodies(ids),
            |read: &BTreeMap<i64, String>, id| self.printed(read.get(id).map(String::as_str).unwrap_or_default())
        );
        answer!(
            asked,
            summaries,
            |ids| source.summaries(ids),
            |read: &BTreeMap<i64, String>, id| read.get(id).cloned().unwrap_or_default()
        );
        // Each of these is a question of its own, and a page asks for one or two.
        for kind in self.take(|known| known.trees.asked(), &mut asked) {
            let tree = facts.tree(kind).await?;
            self.known().trees.learn(vec![kind], |_| Arc::clone(&tree));
        }
        for id in self.take(|known| known.beside.asked(), &mut asked) {
            let beside = match &self.page.entry {
                Some(shown) => source.beside(facts, shown).await?,
                None => [None, None],
            };
            self.known().beside.learn(vec![id], |_| beside.clone());
        }
        for latest in self.take(|known| known.lists.asked(), &mut asked) {
            let list = facts.latest(&latest).await?;
            self.known().lists.learn(vec![latest], |_| Arc::clone(&list));
        }
        for nothing_more in self.take(|known| known.categories.asked(), &mut asked) {
            let categories = facts.categories().await?;
            self.known()
                .categories
                .learn(vec![nothing_more], |()| Arc::clone(&categories));
        }
        for most in self.take(|known| known.tags.asked(), &mut asked) {
            let tags = facts.tags(most).await?;
            self.known().tags.learn(vec![most], |_| Arc::clone(&tags));
        }
        for nothing_more in self.take(|known| known.menus.asked(), &mut asked) {
            let menus = facts.menus().await?;
            self.known().menus.learn(vec![nothing_more], |()| Arc::clone(&menus));
        }
        for place in self.take(|known| known.parts.asked(), &mut asked) {
            let parts = places::parts(&facts.engine.places, place, self.shown()).await;
            self.known().parts.learn(vec![place], |_| parts.clone());
        }

        Ok(asked)
    }

    fn take<K>(&self, asked: impl FnOnce(&mut Known) -> Vec<K>, any: &mut bool) -> Vec<K> {
        let keys = asked(&mut self.known());
        *any |= !keys.is_empty();

        keys
    }

    /// The page as other packages are told of it.
    pub(crate) fn shown(&self) -> &ShownPage {
        self.shown
            .get_or_init(|| ShownPage::of(self.page.clone(), self.title(), matches!(self.viewer, Viewer::Writer)))
    }

    /// What other packages put at `place` of this page.
    pub(crate) fn parts(&self, place: Place) -> String {
        let is_of_an_entry = matches!(place, Place::BeforeEntry | Place::AfterEntry);
        if is_of_an_entry && self.page.entry.is_none() || !places::has(&self.facts.engine.places, place) {
            return String::new();
        }

        self.known().parts.to(&place).unwrap_or_default().html
    }

    /// When the page isn't right any more by itself.
    pub(crate) fn until(&self) -> Timestamp {
        let known = self.known();
        let parts = known.parts.all().filter_map(|part| part.until);

        parts.chain(self.page.until).fold(self.facts.until, Ord::min)
    }

    // What is said of the site and of the page itself.

    pub(crate) fn site_title(&self) -> &str {
        self.facts.title()
    }

    /// The heading of the page.
    pub(crate) fn title(&self) -> String {
        if let Some(title) = &self.page.title {
            return self.titled(title);
        }

        match &self.page.what {
            What::Archive(of) => of.label.to_string(),
            What::Search => searching::title(&self.facts.words, self.page.sought.as_deref()),
            What::Nothing => self.facts.words.text("Page not found").into_owned(),
            What::Front | What::Posts | What::Entry | What::Term | What::Own => {
                self.facts.words.text("Latest posts").into_owned()
            }
        }
    }

    /// `title`, or what stands for one that is empty.
    pub(crate) fn titled(&self, title: &str) -> String {
        self.facts.titled(title)
    }

    pub(crate) fn url_of_term(&self, kind: TermKind, slug: &str) -> String {
        self.facts.engine.addresses.term(kind, slug).unwrap_or_default()
    }

    /// What stands above the page, from the top down: each with its title and its address.
    pub(crate) fn above(&self) -> Vec<(String, String)> {
        let mut above = Vec::new();
        let the_posts = || {
            let posts = self.facts.posts.as_ref().filter(|_| self.facts.front.is_some())?;

            Some((self.titled(&posts.title), self.facts.posts_url()?))
        };
        match (&self.page.what, &self.page.entry, &self.page.term) {
            (What::Entry, Some(entry), _) => {
                let kind = entry.brief.kind;
                if kind == Kind::Post {
                    above.extend(the_posts());
                } else {
                    above.extend(self.list_above(kind));
                }
                if self.facts.stands_under_others(kind) {
                    let tree = self.tree(kind);
                    above.extend(
                        tree.above(entry.brief.id)
                            .into_iter()
                            .map(|node| (node.title.clone(), node.url.clone())),
                    );
                }
            }
            (What::Term, _, Some(term)) => {
                above.extend(the_posts());
                above.extend(self.categories_above(term));
            }
            _ => {}
        }

        above
    }

    /// What one entry of `kind` is called, such as "Doc", in the language of the site.
    pub(crate) fn type_title(&self, kind: Kind) -> String {
        let types = &self.facts.engine.types;
        let singular = types.iter().find(|of| of.kind == kind).map(|of| &*of.singular);

        self.facts.words.text(singular.unwrap_or_default()).into_owned()
    }

    /// The list that entries of `kind` stand under, where the site has one.
    fn list_above(&self, kind: Kind) -> Option<(String, String)> {
        let (kind, list) = self.facts.engine.addresses.list_above(kind)?;
        let of = self.facts.engine.types.iter().find(|of| of.kind == kind)?;

        Some((of.label.to_string(), list.to_owned()))
    }

    fn categories_above(&self, term: &Term) -> Vec<(String, String)> {
        let mut above = Vec::new();
        let mut parent = term.parent_id;
        if parent.is_none() {
            return above;
        }
        let categories = self.known().categories.to(&()).unwrap_or_default();
        while let Some((category, _)) = categories.iter().find(|(category, _)| Some(category.id) == parent) {
            above.push((category.name.clone(), self.url_of_term(category.kind, &category.slug)));
            parent = category.parent_id;
            if above.len() > categories.len() {
                break;
            }
        }
        above.reverse();

        above
    }

    // What is asked of entries.

    /// The tree of `kind`, or an empty one while it isn't read.
    pub(crate) fn tree(&self, kind: Kind) -> Arc<Tree> {
        self.known().trees.to(&kind).unwrap_or_default()
    }

    /// `here.tree`.
    pub(crate) fn tree_here(&self) -> Value {
        let (kind, shown) = match (&self.page.what, &self.page.entry) {
            (_, Some(entry)) => (entry.brief.kind, Some(entry.brief.id)),
            (What::Archive(of), _) => (of.kind, None),
            _ => return Vec::<Value>::new().into(),
        };
        if !self.facts.stands_under_others(kind) {
            return Vec::<Value>::new().into();
        }

        self.tree(kind).whole(shown)
    }

    pub(crate) fn children(&self, entry: &Brief) -> Value {
        if !self.facts.stands_under_others(entry.kind) {
            return Vec::<Value>::new().into();
        }

        self.tree(entry.kind).children(entry.id, None)
    }

    /// The entry on one side of the one that is shown.
    pub(crate) fn beside(self: &Arc<Self>, entry: &Brief, side: Side) -> Value {
        if self.facts.stands_under_others(entry.kind) {
            let tree = self.tree(entry.kind);
            let [before, behind] = tree.beside(entry.id);
            let beside = if side == Side::Before { before } else { behind };

            return beside.map_or_else(nothing, a_node);
        }
        let Some([before, behind]) = self.known().beside.to(&entry.id) else {
            return nothing();
        };
        let beside = if side == Side::Before { before } else { behind };

        beside.map_or_else(nothing, |Listing { brief, url }| {
            given::Entry::of(self, brief, url, false)
        })
    }

    /// The text of the entry `id`. That of the page's own was read with it.
    pub(crate) fn body(&self, id: i64) -> Option<Text> {
        match self.page.entry.as_ref().filter(|entry| entry.brief.id == id) {
            Some(entry) => Some(self.text.get_or_init(|| self.printed(&entry.body)).clone()),
            None => self.known().bodies.to(&id),
        }
    }

    /// `html`, which somebody wrote, as the site prints it.
    fn printed(&self, html: &str) -> Text {
        Text::of(&self.facts.engine.allowed(html))
    }

    pub(crate) fn headings(&self, id: i64) -> Value {
        self.body(id)
            .map_or_else(|| Vec::<Value>::new().into(), |text| text.headings)
    }

    /// What `entry` is about: the excerpt that was typed for it, or the first words of its text.
    pub(crate) fn summary(&self, entry: &Brief) -> String {
        if given::has_an_excerpt(entry) {
            return entry.excerpt.clone();
        }
        if let Some(shown) = self.page.entry.as_ref().filter(|shown| shown.brief.id == entry.id) {
            return html::first_words(&shown.body).unwrap_or_default();
        }

        self.known().summaries.to(&entry.id).unwrap_or_default()
    }

    /// What a list shows of `entry`: what it is about, and where it was looked for, the piece around the words.
    pub(crate) fn excerpt(&self, entry: &Brief) -> Value {
        let sought = self.page.sought.as_ref();

        match sought.and_then(|sought| sought.pieces.get(&entry.id)) {
            Some(piece) => Value::from_safe_string(piece.clone()),
            None => self.summary(entry).into(),
        }
    }

    /// The picture with this id in the site's library.
    pub(crate) fn picture(&self, id: Option<i64>) -> Value {
        Picture::of(id.and_then(|id| self.known().pictures.to(&id)).flatten())
    }

    /// The file of the picture, for the head of the page.
    pub(crate) fn file(&self, id: Option<i64>) -> Option<Arc<Attachment>> {
        id.and_then(|id| self.known().pictures.to(&id)).flatten()
    }

    pub(crate) fn author(&self, id: i64) -> Option<String> {
        self.known().authors.to(&id).flatten()
    }

    pub(crate) fn description(&self, term: i64) -> String {
        self.known().descriptions.to(&term).unwrap_or_default()
    }

    /// The categories or the tags of `entry`. Only posts have any.
    pub(crate) fn terms_of(self: &Arc<Self>, entry: &Brief, kind: TermKind) -> Value {
        if entry.kind != Kind::Post {
            return Vec::<Value>::new().into();
        }
        let filing = self.known().filing.to(&entry.id).unwrap_or_default();
        let filed = match kind {
            TermKind::Category => &filing.categories,
            TermKind::Tag => &filing.tags,
        };

        filed
            .iter()
            .map(|(id, name, slug)| {
                given(given::Filed {
                    drawing: Arc::clone(self),
                    id: *id,
                    kind,
                    name: name.clone(),
                    slug: slug.clone(),
                    description: None,
                    children: None,
                })
            })
            .collect()
    }

    /// The form of `entry` in the admin, for whoever may open it. On a page for everybody it is noted that the template has a
    /// place for it, and the place is empty.
    pub(crate) fn edit_url(&self, entry: &Brief) -> Option<String> {
        match &self.viewer {
            Viewer::Editor(forms) => forms.get(&entry.id).cloned(),
            Viewer::Writer => None,
            Viewer::Everybody => {
                self.editable
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .entry(entry.id)
                    .or_insert_with(|| entry.clone());

                None
            }
        }
    }

    /// Whether the page is waiting for something that was asked for, and will be drawn once more.
    pub(crate) fn is_waiting(&self) -> bool {
        self.known().is_waiting()
    }

    /// The entries for which the template has a place for an Edit link.
    pub(crate) fn editable(&self) -> Vec<Brief> {
        self.editable
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    // What a template brings to a page by itself.

    /// The items of the menu at `place`.
    pub(crate) fn menu(&self, place: &str) -> Vec<MenuItem> {
        // Nothing is asked for a place that has nothing.
        if !self.facts.settings.has_menus && self.facts.first_place() != Some(place) {
            return Vec::new();
        }
        // Where they aren't read yet the page is drawn again with them.
        let Some(menus) = self.known().menus.to(&()) else {
            return Vec::new();
        };
        let Some(items) = menus.get(place) else {
            return Vec::new();
        };
        let has_categories = items.iter().any(|item| item.is_a_category);

        as_shown(items, &self.here(has_categories))
    }

    /// The page as the items of a menu are held against it. Which categories stand above the one that is shown is asked
    /// where a menu `has_categories`.
    fn here(&self, has_categories: bool) -> Here {
        let addresses = &self.facts.engine.addresses;
        let path_of = |address: &str| match addresses.at(address) {
            At::Path(path) => Some(path),
            At::Whole(_) | At::Elsewhere => None,
        };
        // A further page of a list is the list.
        let address = self.page.url.split('?').next().unwrap_or_default();
        let path = path_of(address);
        let posts = || self.facts.posts_url().and_then(|posts| path_of(&posts));
        let (mut above, mut categories) = (Vec::new(), Vec::new());
        match (&self.page.what, &self.page.entry, &self.page.term) {
            (What::Entry, Some(entry), _) if entry.brief.kind == Kind::Post => above.extend(posts()),
            (What::Entry, Some(entry), _) => {
                let kind = entry.brief.kind;
                above.extend(addresses.list_above(kind).and_then(|(_, list)| path_of(list)));
                // Its own address says what it stands under, unless that names it alone: then the tree is asked.
                match addresses.above(kind, path.as_deref().unwrap_or_default()) {
                    Some(of_it) => above.extend(of_it),
                    None if self.facts.stands_under_others(kind) => {
                        let tree = self.tree(kind);
                        above.extend(tree.above(entry.brief.id).iter().filter_map(|node| path_of(&node.url)));
                    }
                    None => {}
                }
            }
            (What::Term, _, Some(term)) => {
                above.extend(posts());
                if has_categories {
                    let of_it = self.categories_above(term);
                    categories.extend(of_it.iter().filter_map(|(_, address)| path_of(address)));
                }
            }
            (What::Own, ..) => above.extend(path.iter().flat_map(|path| begins_of(path))),
            _ => {}
        }
        // Everything is under the front page, and nobody wants to see it marked on each.
        above.retain(|path| path != FRONT);

        Here {
            path,
            address: self.page.url.clone(),
            above,
            categories,
        }
    }

    pub(crate) fn latest(self: &Arc<Self>, latest: &Latest) -> Value {
        let list = self.known().lists.to(latest).unwrap_or_default();

        self.entries(&list)
    }

    pub(crate) fn entries(self: &Arc<Self>, list: &[Listing]) -> Value {
        list.iter()
            .map(|Listing { brief, url }| given::Entry::of(self, brief.clone(), url.clone(), false))
            .collect()
    }

    /// All categories that have posts, each with those below it.
    pub(crate) fn categories(self: &Arc<Self>) -> Value {
        let categories = self.known().categories.to(&()).unwrap_or_default();

        self.branches(&categories)
    }

    fn branches(self: &Arc<Self>, categories: &[(Term, usize)]) -> Value {
        let mut all = Vec::new();
        let mut rest = categories;
        while let Some(((term, depth), behind)) = rest.split_first() {
            let below = behind
                .iter()
                .position(|(_, next)| next <= depth)
                .unwrap_or(behind.len());
            let children = Some(self.branches(&behind[..below]));
            all.push(given(given::Filed {
                children,
                ..given::Filed::of(self, term)
            }));
            rest = &behind[below..];
        }

        all.into_iter().collect()
    }

    pub(crate) fn tags(self: &Arc<Self>, most: u64) -> Value {
        let tags = self.known().tags.to(&most).unwrap_or_default();

        tags.iter().map(|tag| given(given::Filed::of(self, tag))).collect()
    }
}

/// An entry of a tree, for a link to it.
fn a_node(node: &Node) -> Value {
    Record::of(
        "what is beside an entry",
        node.title.as_str(),
        [("title", node.title.as_str().into()), ("url", node.url.as_str().into())],
    )
}

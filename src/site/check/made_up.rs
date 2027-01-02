//! A site that nobody has. What is on it is what every real one has sooner or later: a title with a `<` in it and none at
//! all, a picture that is higher than it is wide, an author who is gone, a text from right to left.
//!
//! A theme is drawn with it, and no database is asked anything.

use std::collections::BTreeMap;
use std::sync::Arc;

use laravel::time::{Timestamp, ToSpan};
use otwdesign_admin::Attachment;

use crate::brief::Brief;
use crate::entry::Kind;
use crate::menus::{FIRST_PAGES, Item, Menus};
use crate::reading::Term;
use crate::registry::Type;
use crate::term::TermKind;

use super::super::address::FRONT;
use super::super::drawing::Filing;
use super::super::facts::Facts;
use super::super::html::first_words;
use super::super::page::{Listing, Shown};
use super::super::record::escaped;
use super::super::source::{Latest, Reading, Source};
use super::super::tree::{Node, Tree};

/// What is in every text that somebody could have typed: the tag of an element that no page has. Where a page has the element
/// all the same, the text was printed as HTML.
#[derive(Debug)]
pub(super) struct Mark {
    /// The element's name.
    pub(super) element: &'static str,
    /// The part that a template prints the text with.
    pub(super) part: &'static str,
    /// What a message calls the text.
    pub(super) called: &'static str,
}

const fn mark(element: &'static str, part: &'static str, called: &'static str) -> Mark {
    Mark { element, part, called }
}

pub(super) const MARKS: [Mark; 12] = [
    mark("x-title", "title", "the title of an entry"),
    mark("x-excerpt", "excerpt", "the excerpt of an entry"),
    mark("x-author", "author", "the name of an author"),
    mark("x-term", "name", "the name of a category or a tag"),
    mark("x-about", "description", "what a category or a tag says of itself"),
    mark("x-heading", "text", "a heading of a text"),
    mark("x-picture", "alt", "the `alt` of a picture"),
    mark("x-site", "title", "the title of the site"),
    mark("x-tagline", "tagline", "the tagline of the site"),
    mark("x-setting", "theme", "what somebody typed for a setting"),
    mark("x-menu", "title", "the words of an item of a menu"),
    mark("x-search", "text", "what somebody looks for"),
];

/// What an item of a menu is called that has no address: a word for what stands below it.
pub(super) const A_WORD: &str = "Fish & \u{201c}chips\u{201d} <x-menu>";

/// The element that the text of the page's own entry begins with. It is there where the text is, and as HTML.
pub(super) const BODY: &str = "x-body";

/// A text with one of each that the editor writes.
const EVERYTHING: &str = include_str!("everything.html");

/// What an entry has in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Has {
    Everything,
    Nothing,
    TooMuch,
    FromTheRight,
    FewWords,
}

impl Has {
    /// What is said of it behind "a post".
    pub(super) const fn in_words(self) -> &'static str {
        match self {
            Self::Everything => " that has everything",
            Self::Nothing => " with no title, no text and no picture",
            Self::TooMuch => " with a very long title and twelve categories",
            Self::FromTheRight => " written from right to left",
            Self::FewWords => " with a few words",
        }
    }
}

/// The first entries of a type that stand under no other, the latest first.
const FLAT: [Has; 5] = [
    Has::FewWords,
    Has::Everything,
    Has::Nothing,
    Has::TooMuch,
    Has::FromTheRight,
];

/// The first ones of a type whose entries stand under each other, as one reads them, each with how many stand above it.
const NESTED: [(Has, usize); 6] = [
    (Has::Everything, 0),
    (Has::FewWords, 1),
    (Has::TooMuch, 2),
    (Has::Nothing, 3),
    (Has::FromTheRight, 0),
    (Has::FewWords, 1),
];

/// How many entries of each type there are: as many as fill two pages of a list and begin a third.
pub(super) const MANY: usize = 21;

/// An entry that is made up.
#[derive(Debug, Clone)]
pub(super) struct Made {
    pub(super) has: Has,
    pub(super) brief: Brief,
    body: String,
    /// Its slug, behind those of the entries above it.
    path: String,
    level: usize,
    /// How many categories it is in, and how many tags it has.
    terms: usize,
}

impl Made {
    pub(super) fn listed(&self, facts: &Facts) -> Listing {
        Listing {
            url: facts.url_of(self.brief.kind, self.brief.id, &self.path),
            brief: self.brief.clone(),
        }
    }

    /// The piece of its text that a search shows, as HTML. One that was found by its title alone may have no text.
    pub(super) fn found(&self) -> String {
        match first_words(&self.body) {
            Some(words) if !words.is_empty() => format!("<mark>Warm</mark> {}", escaped(&words)),
            _ => String::new(),
        }
    }

    /// The entry as the page's own.
    pub(super) fn shown(&self) -> Arc<Shown> {
        let body = if self.body.is_empty() {
            String::new()
        } else {
            format!("<{BODY}></{BODY}>{}", self.body)
        };

        Arc::new(Shown {
            brief: self.brief.clone(),
            body,
            stored: None,
        })
    }

    /// The same entry under another slug.
    pub(super) fn called(mut self, slug: &str) -> Self {
        slug.clone_into(&mut self.brief.public_slug);
        slug.clone_into(&mut self.path);
        self
    }

    /// Where it is found as a page of its own.
    pub(super) fn path(&self) -> &str {
        &self.path
    }
}

#[derive(Debug, Default)]
pub(super) struct MadeUp {
    entries: BTreeMap<Kind, Vec<Made>>,
    /// The types whose entries stand under each other.
    nested: Vec<Kind>,
    categories: Vec<(Term, usize)>,
    tags: Vec<Term>,
}

impl MadeUp {
    /// A site with `many` entries of each of `types`, which were published one after the other until `now`.
    pub(super) fn of(types: &[Type], many: usize, now: Timestamp) -> Self {
        let mut made = Self::default();
        for (nth, of) in (1..).zip(types) {
            let first = nth * 1_000;
            let entries = if of.nested {
                made.nested.push(of.kind);
                nested(of.kind, first, many, now)
            } else {
                (first..)
                    .zip(0..many)
                    .map(|(id, place)| {
                        let has = FLAT.get(place).copied().unwrap_or(Has::FewWords);

                        an_entry(of.kind, id, has, now)
                    })
                    .collect()
            };
            made.entries.insert(of.kind, entries);
        }
        // A template is told of those that have posts.
        if many > 0 {
            made.categories = (0..12).map(category).collect();
            made.tags = (0..12).map(tag).collect();
        }

        made
    }

    /// The entries of `kind`, in the order of their list.
    pub(super) fn of_kind(&self, kind: Kind) -> &[Made] {
        self.entries.get(&kind).map_or(&[], Vec::as_slice)
    }

    fn found(&self, ids: &[i64]) -> impl Iterator<Item = &Made> {
        self.entries
            .values()
            .flatten()
            .filter(move |made| ids.contains(&made.brief.id))
    }

    /// What somebody has put together: pages on three levels, a word without an address on two of them, a category, and a link
    /// to another site in a new tab.
    fn a_menu(&self, facts: &Facts) -> Vec<Item> {
        let item = |level, title: &str, url| an_item(facts, level, title, url);
        let ways = facts.ways();
        let mut menu = vec![item(0, &ways.home, FRONT.to_owned())];
        for (level, has) in [
            (0, Has::Everything),
            (1, Has::TooMuch),
            (2, Has::FromTheRight),
            (1, Has::Nothing),
        ] {
            let page = self.of_kind(Kind::Page).iter().find(|made| made.has == has);
            menu.extend(page.map(|page| item(level, &ways.titled(&page.brief.title), page.listed(facts).url)));
        }
        menu.extend([
            item(0, A_WORD, String::new()),
            item(1, "Elsewhere", ELSEWHERE.to_owned()),
            item(1, A_WORD, String::new()),
            item(2, "Further below", "/further".to_owned()),
        ]);
        let category = self.categories.first().map(|(term, _)| term);
        menu.extend(category.and_then(|term| {
            Some(Item {
                is_a_category: true,
                ..item(0, &term.name, ways.term(term.kind, &term.slug)?)
            })
        }));

        menu
    }

    /// What a site has at the first place of its theme until somebody puts a menu there.
    fn first_pages(&self, facts: &Facts) -> Vec<Item> {
        let ways = facts.ways();

        self.of_kind(Kind::Page)
            .iter()
            .filter(|page| page.level == 0)
            .take(FIRST_PAGES.into())
            .map(|page| an_item(facts, 0, &ways.titled(&page.brief.title), page.listed(facts).url))
            .collect()
    }

    fn as_a_tree(&self, facts: &Facts, kind: Kind) -> Tree {
        self.of_kind(kind)
            .iter()
            .map(|made| Node {
                id: made.brief.id,
                title: made.brief.title.clone(),
                url: made.listed(facts).url,
                updated_at: Some(made.brief.updated_at),
                level: made.level,
            })
            .collect()
    }
}

/// Another site, which an item of a menu leads to in a new tab.
const ELSEWHERE: &str = "https://www.example.org/?one=1&two=2";

fn an_item(facts: &Facts, level: usize, title: &str, url: String) -> Item {
    Item {
        title: title.to_owned(),
        new_tab: url == ELSEWHERE,
        level,
        at: facts.engine.addresses.at(&url),
        url,
        is_a_category: false,
    }
}

/// The category at `place` among all of them, and how many it is under.
pub(super) fn category(place: usize) -> (Term, usize) {
    let id = 1 + i64::try_from(place).unwrap_or_default();
    let (name, about, level) = match place {
        0 => ("Fish & \u{201c}chips\u{201d} <x-term>", "What's <x-about> & new", 0),
        1 => ("Below it", "", 1),
        2 => ("Further below", "", 2),
        _ => ("Another", "", 0),
    };
    let above = (level > 0).then_some(id - 1);

    (a_term(id, TermKind::Category, name, about, above), level)
}

/// The tag at `place` among all of them.
pub(super) fn tag(place: usize) -> Term {
    let id = 101 + i64::try_from(place).unwrap_or_default();
    let (name, about) = match place {
        0 => ("R&D <x-term>", "All <x-about> of it"),
        _ => ("Another", ""),
    };

    a_term(id, TermKind::Tag, name, about, None)
}

fn a_term(id: i64, kind: TermKind, name: &str, about: &str, parent_id: Option<i64>) -> Term {
    Term {
        id,
        kind,
        name: name.to_owned(),
        slug: format!("term-{id}"),
        description: about.to_owned(),
        parent_id,
    }
}

/// `many` entries of `kind` that stand under each other, with ids from `first` on.
fn nested(kind: Kind, first: i64, many: usize, now: Timestamp) -> Vec<Made> {
    let mut entries: Vec<Made> = Vec::new();
    for (id, place) in (first..).zip(0..many) {
        let (has, level) = NESTED.get(place).copied().unwrap_or((Has::FewWords, 0));
        let mut made = an_entry(kind, id, has, now);
        if let Some(above) = entries.iter().rev().find(|before| before.level < level) {
            made.path = format!("{}/{}", above.path, made.path);
            made.brief.parent_id = Some(above.brief.id);
        }
        made.level = level;
        entries.push(made);
    }

    entries
}

fn an_entry(kind: Kind, id: i64, has: Has, now: Timestamp) -> Made {
    let (title, excerpt, body) = match has {
        Has::Everything => (
            "Fish & \u{201c}chips\u{201d} <x-title> it's 5 > 4".to_owned(),
            "What's in it <x-excerpt> & what isn't.",
            EVERYTHING.to_owned(),
        ),
        Has::Nothing => (String::new(), "", String::new()),
        Has::TooMuch => (
            "Donaudampfschifffahrtsgesellschaftskapit\u{e4}nsm\u{fc}tze".repeat(4),
            "",
            format!("<p>{}</p>", "word ".repeat(400)),
        ),
        Has::FromTheRight => (
            format!("{FROM_THE_RIGHT} \u{1f30d}"),
            "",
            format!("<h2>{FROM_THE_RIGHT}</h2><p dir=\"rtl\">{FROM_THE_RIGHT}</p>"),
        ),
        Has::FewWords => (format!("Entry {id}"), "", "<p>A few words.</p>".to_owned()),
    };
    let (author_id, featured_media, terms) = match has {
        Has::Everything => (1, Some(1), 2),
        // Whoever wrote it is gone.
        Has::Nothing => (9, None, 0),
        Has::TooMuch => (2, Some(2), 12),
        Has::FromTheRight => (1, Some(3), 1),
        Has::FewWords => (2, None, 0),
    };
    // A day between each and the next.
    let days_ago = id.rem_euclid(1_000);
    let published_at = now.saturating_sub((24 * days_ago + 1).hours()).unwrap_or(now);
    let slug = format!("entry-{id}");

    Made {
        has,
        brief: Brief {
            id,
            kind,
            title,
            public_slug: slug.clone(),
            excerpt: excerpt.to_owned(),
            author_id,
            parent_id: None,
            menu_order: 0,
            featured_media,
            published_at,
            updated_at: now,
        },
        body,
        path: slug,
        level: 0,
        terms,
    }
}

/// "Hello, world" in Arabic.
const FROM_THE_RIGHT: &str = "\u{645}\u{631}\u{62d}\u{628}\u{627} \u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645}";

/// The picture that stands for a logo, an icon and the picture of a setting. It has every size.
pub(super) const LOGO: i64 = 4;

/// The pictures of the library: with every size, high and without any, a drawing whose size nobody knows, and the logo.
fn picture(id: i64) -> Option<Attachment> {
    let file = |name: &str, mime: &str| Attachment::new(format!("/media/{id}/{name}"), name, mime);

    Some(match id {
        1 | LOGO => file("boat.jpg", "image/jpeg")
            .picture(1_500, 1_000)
            .alt("A \"red\" boat <x-picture>")
            .size("thumbnail", "Thumbnail", "/media/1/boat-150.jpg", 150, 150)
            .size("medium", "Medium", "/media/1/boat-300.jpg", 300, 200)
            .size("large", "Large", "/media/1/boat-1024.jpg", 1_024, 683),
        2 => file("tower.png", "image/png").picture(300, 2_400),
        3 => {
            let mut drawing = file("drawing.svg", "image/svg+xml");
            drawing.picture = true;

            drawing
        }
        _ => return None,
    })
}

/// What is there at once.
fn ready<'a, T: Send + 'a>(what: T) -> Reading<'a, T> {
    Box::pin(std::future::ready(Ok(what)))
}

/// What is of each of `all`, by the id it has.
fn by_id<'a, T: Send + 'a>(all: impl Iterator<Item = (i64, T)>) -> Reading<'a, BTreeMap<i64, T>> {
    ready(all.collect())
}

/// As many of a list as `most` says.
fn up_to(most: u64) -> usize {
    usize::try_from(most).unwrap_or(usize::MAX)
}

impl Source for MadeUp {
    fn authors(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        let people = [(1, "Zo\u{eb} <x-author> O'Brien"), (2, "Ada")].into_iter();

        by_id(
            people
                .filter(|(id, _)| ids.contains(id))
                .map(|(id, name)| (id, name.to_owned())),
        )
    }

    fn filing(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, Arc<Filing>>> {
        let link = |term: &Term| (term.id, term.name.clone(), term.slug.clone());

        by_id(self.found(&ids).map(|made| {
            let filing = Filing {
                categories: self
                    .categories
                    .iter()
                    .take(made.terms)
                    .map(|(term, _)| link(term))
                    .collect(),
                tags: self.tags.iter().take(made.terms).map(link).collect(),
            };

            (made.brief.id, Arc::new(filing))
        }))
    }

    fn descriptions(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        let all = self.categories.iter().map(|(term, _)| term).chain(&self.tags);

        by_id(
            all.filter(|term| ids.contains(&term.id))
                .map(|term| (term.id, term.description.clone())),
        )
    }

    fn pictures(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, Arc<Attachment>>> {
        by_id(ids.into_iter().filter_map(|id| Some((id, Arc::new(picture(id)?)))))
    }

    fn bodies(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        by_id(self.found(&ids).map(|made| (made.brief.id, made.body.clone())))
    }

    fn summaries(&self, ids: Vec<i64>) -> Reading<'_, BTreeMap<i64, String>> {
        by_id(
            self.found(&ids)
                .map(|made| (made.brief.id, first_words(&made.body).unwrap_or_default())),
        )
    }

    fn beside<'a>(&'a self, facts: &'a Facts, shown: &'a Shown) -> Reading<'a, [Option<Listing>; 2]> {
        let all = self.of_kind(shown.brief.kind);
        let beside = match all.iter().position(|made| made.brief.id == shown.brief.id) {
            // The latest stands first.
            Some(place) => [
                all.get(place + 1),
                place.checked_sub(1).and_then(|newer| all.get(newer)),
            ],
            None => [None, None],
        };

        ready(beside.map(|made| made.map(|made| made.listed(facts))))
    }

    fn tree<'a>(&'a self, facts: &'a Facts, kind: Kind) -> Reading<'a, Tree> {
        ready(self.as_a_tree(facts, kind))
    }

    /// Whatever category or tag is asked for, it has posts here: a theme can't know which ones a site has.
    fn latest<'a>(&'a self, facts: &'a Facts, latest: &'a Latest) -> Reading<'a, Vec<Listing>> {
        let (all, most) = (self.of_kind(latest.kind), up_to(latest.most));
        if !self.nested.contains(&latest.kind) {
            return ready(all.iter().take(most).map(|made| made.listed(facts)).collect());
        }
        let tree = self.as_a_tree(facts, latest.kind);
        let found: Vec<i64> = tree.right_below(latest.parent).take(most).map(|node| node.id).collect();

        ready(self.found(&found).map(|made| made.listed(facts)).collect())
    }

    fn categories(&self) -> Reading<'_, Vec<(Term, usize)>> {
        ready(self.categories.clone())
    }

    fn tags(&self, most: u64) -> Reading<'_, Vec<Term>> {
        ready(self.tags.iter().take(up_to(most)).cloned().collect())
    }

    /// Each place has the same one.
    fn menus<'a>(&'a self, facts: &'a Facts) -> Reading<'a, Menus> {
        if !facts.settings.has_menus {
            let first = facts.first_place();

            return ready(
                first
                    .map(|place| (place.to_owned(), self.first_pages(facts)))
                    .into_iter()
                    .collect(),
            );
        }
        let menu = self.a_menu(facts);

        ready(
            facts
                .menu_places()
                .into_iter()
                .map(|place| (place, menu.clone()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// What the buttons of the editor write, as the admin's README lists it under "Tables, code samples and notes": what a
    /// style sheet calls each, and what it begins with in a text.
    const BLOCKS: [(&str, &str); 9] = [
        ("table", "<table>"),
        ("th", "<th scope=\"col\">"),
        ("td", "<td>"),
        ("pre", "<pre><code class=\"language-"),
        ("figure.code", "<figure class=\"code\">"),
        ("figure.code figcaption", "<figcaption>"),
        (".note", "<aside class=\"note\">"),
        (".note.is-tip", "<aside class=\"note is-tip\">"),
        (".note.is-warning", "<aside class=\"note is-warning\">"),
    ];

    /// What the admin's README says that a theme has to draw. The admin lies beside this repository: see `Cargo.toml`.
    fn named_by_the_admin() -> Vec<String> {
        let readme = concat!(env!("CARGO_MANIFEST_DIR"), "/../laravel-admin-rust/README.md");
        let readme = std::fs::read_to_string(readme).unwrap();
        let (_, list) = readme.split_once("\nA theme has these to draw: ").expect("its list");
        let (list, _) = list.split_once(". ").expect("the end of the sentence");

        list.split('`').skip(1).step_by(2).map(str::to_owned).collect()
    }

    /// What the rules of a style sheet are for.
    fn named(styles: &str) -> BTreeSet<String> {
        let rules: String = styles
            .split("/*")
            .map(|piece| piece.split_once("*/").map_or(piece, |(_, behind)| behind))
            .collect();

        rules
            .split('}')
            .filter_map(|rule| rule.split_once('{'))
            .flat_map(|(names, _)| names.split(','))
            .map(|name| name.trim().to_owned())
            .collect()
    }

    #[test]
    fn every_block_of_the_editor_is_in_the_made_up_text_and_in_the_styles_of_a_new_theme() {
        let named = named(include_str!("../../../stubs/theme/assets/theme.css"));
        for (name, begins) in BLOCKS {
            assert!(EVERYTHING.contains(begins), "the made-up text has no {begins}");
            assert!(named.contains(name), "a new theme has no rule for `{name}`");
        }
        let of_the_admin = named_by_the_admin();
        assert_eq!(of_the_admin.len(), 8, "{of_the_admin:?}");
        for name in of_the_admin {
            let is_here = BLOCKS.iter().any(|(there, _)| {
                name.strip_prefix(there)
                    .is_some_and(|rest| matches!(rest, "" | " code"))
            });
            assert!(
                is_here,
                "the admin's editor writes `{name}`, and the list above lacks it"
            );
        }
    }
}

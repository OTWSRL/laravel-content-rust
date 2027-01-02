//! What a page of the site shows: an entry, a list, or that there is nothing.

use std::sync::Arc;

use laravel::time::Timestamp;

use crate::brief::Brief;
use crate::entry::{Entry, Kind};
use crate::reading::Term;
use crate::registry::Type;
use crate::term::TermKind;

use super::searching::Sought;

/// One page of the site, before it is drawn.
#[derive(Debug, Clone)]
pub(crate) struct Page {
    pub(crate) what: What,
    /// Its address. That of a further page of a list names its number too.
    pub(crate) url: String,
    /// The heading, where the page has one by itself: the title of its entry, the name of its category.
    pub(crate) title: Option<String>,
    pub(crate) entry: Option<Arc<Shown>>,
    /// The template that was chosen for its entry, where the theme has it.
    pub(crate) template: Option<String>,
    pub(crate) term: Option<Term>,
    pub(crate) list: Option<Listed>,
    /// When what is said here isn't right any more by itself, where that is before the rest of the site is read again: the entries of
    /// its list were counted for another page.
    pub(crate) until: Option<Timestamp>,
    /// What was looked for, on the page of the search.
    pub(crate) sought: Option<Arc<Sought>>,
}

/// Which of the site's pages one is.
#[derive(Debug, Clone)]
pub(crate) enum What {
    /// The front page: the latest posts, or the entry that was chosen for it.
    Front,
    /// The latest posts, where the front page is another.
    Posts,
    Entry,
    /// All entries of a type.
    Archive(Type),
    Term,
    /// What a search found, or its form.
    Search,
    /// An address where nothing is.
    Nothing,
    /// A page of the application's own, in the theme's frame.
    Own,
}

/// The entry that a page shows.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    pub(crate) brief: Brief,
    pub(crate) body: String,
    /// The entry as the database has it. One that is made up, to see how a theme draws it, is in none.
    pub(crate) stored: Option<Entry>,
}

impl From<Entry> for Shown {
    fn from(entry: Entry) -> Self {
        Self {
            brief: Brief {
                id: entry.id,
                kind: entry.kind,
                title: entry.title.clone(),
                // A preview is of an entry that no visitor finds yet.
                public_slug: entry.public_slug.clone().unwrap_or_else(|| entry.slug.clone()),
                excerpt: entry.excerpt.clone(),
                author_id: entry.author_id,
                parent_id: entry.parent_id,
                menu_order: entry.menu_order,
                featured_media: entry.featured_media,
                published_at: entry.published_at,
                updated_at: entry.updated_at,
            },
            body: entry.body.clone(),
            stored: Some(entry),
        }
    }
}

/// An entry of a list and where it is found.
#[derive(Debug, Clone)]
pub(crate) struct Listing {
    pub(crate) brief: Brief,
    pub(crate) url: String,
}

/// A page of a list: its entries, and where it is among the others.
#[derive(Debug, Clone, Default)]
pub(crate) struct Listed {
    pub(crate) entries: Vec<Listing>,
    /// Its number. The first one is 1.
    pub(crate) number: u64,
    /// The number of the last page. A list without an entry has one page too.
    pub(crate) last: u64,
    /// How many entries the list has in all.
    pub(crate) total: u64,
}

/// Each name by which a page can find a template, the best first, without `.html`.
type Templates = Vec<String>;

impl Page {
    /// An address where nothing is. It is the same page for each.
    pub(crate) fn nothing() -> Self {
        Self::of(What::Nothing, String::new())
    }

    pub(crate) fn of(what: What, url: String) -> Self {
        Self {
            what,
            url,
            title: None,
            entry: None,
            template: None,
            term: None,
            list: None,
            until: None,
            sought: None,
        }
    }

    /// `here.kind`.
    pub(crate) fn kind(&self) -> &'static str {
        match (&self.what, &self.term) {
            (What::Front, _) => "home",
            (What::Posts, _) => "posts",
            (What::Entry, _) => "entry",
            (What::Archive(_), _) => "archive",
            (What::Term, Some(term)) if term.kind == TermKind::Tag => "tag",
            (What::Term, _) => "category",
            (What::Search, _) => "search",
            (What::Nothing, _) => "404",
            (What::Own, _) => "own",
        }
    }

    /// The classes of `<body>`, for a style sheet: which page it is, and then what it shows.
    ///
    /// Whatever the site has given a name to (a type, an entry, a category, a template) stands behind a word of its own. So no
    /// site can have a class here that a theme uses for something else: a type called `menu` is `type-menu`.
    pub(crate) fn classes(&self) -> String {
        let mut classes = vec![if matches!(self.what, What::Nothing) {
            // A class can't begin with a digit in a style sheet.
            "error-404".to_owned()
        } else {
            self.kind().to_owned()
        }];
        let mut add = |sort: &str, name: &str| {
            // Whatever stored a slug with a space in it, it is one class. A draft may have none yet.
            let name = name.split_whitespace().collect::<Vec<_>>().join("-");
            if !name.is_empty() {
                classes.push(format!("{sort}-{name}"));
            }
        };
        if let Some(entry) = &self.entry {
            add("type", entry.brief.kind.name());
            add("slug", last_part(&entry.brief.public_slug));
        }
        if let Some(template) = &self.template {
            let name = template.rsplit('/').next().unwrap_or(template);
            add("template", name.strip_suffix(".html").unwrap_or(name));
        }
        match (&self.what, &self.term) {
            (What::Archive(of), _) => add("type", of.kind.name()),
            (What::Term, Some(term)) => add(self.kind(), &term.slug),
            _ => {}
        }
        if self.list.as_ref().is_some_and(|list| list.number > 1) {
            classes.push("paged".to_owned());
        }

        classes.join(" ")
    }

    /// The names of the templates for this page, the best first. The last of them is in every theme.
    pub(crate) fn templates(&self) -> Templates {
        let mut names = Vec::new();
        let mut add = |name: &str| names.push(name.to_owned());
        match (&self.what, &self.entry) {
            (What::Front, None) => ["front-page", "home"].iter().for_each(|name| add(name)),
            (What::Posts, _) => add("home"),
            (What::Front | What::Entry, Some(entry)) => {
                if matches!(self.what, What::Front) {
                    add("front-page");
                }
                if let Some(template) = &self.template {
                    add(template.strip_suffix(".html").unwrap_or(template));
                }
                let (kind, slug) = (entry.brief.kind.name(), last_part(&entry.brief.public_slug));
                if entry.brief.kind == Kind::Page {
                    add(&format!("page-{slug}"));
                    add("page");
                } else {
                    add(&format!("single-{kind}-{slug}"));
                    add(&format!("single-{kind}"));
                    add("single");
                }
                add("singular");
            }
            (What::Archive(of), _) => {
                add(&format!("archive-{}", of.kind.name()));
                add("archive");
            }
            (What::Term, _) => {
                if let Some(term) = &self.term {
                    add(&format!("{}-{}", self.kind(), term.slug));
                }
                add(self.kind());
                add("archive");
            }
            (What::Search, _) => add("search"),
            (What::Nothing, _) => add("404"),
            (What::Entry | What::Own, _) => {}
        }
        add("index");

        names
    }
}

/// The slug itself, of one that is kept with what the entry stands under before it.
pub(crate) fn last_part(slug: &str) -> &str {
    slug.rsplit('/').next().unwrap_or(slug)
}

/// A page to link to by its number, or the gap of those that are left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Page(u64),
    Gap,
}

impl Listed {
    /// How many pages a list of `total` entries has, where each shows `each`. Every list has one.
    pub(crate) const fn pages(total: u64, each: u64) -> u64 {
        let pages = total.div_ceil(if each == 0 { 1 } else { each });

        if pages == 0 { 1 } else { pages }
    }

    /// The pages to link to from here: the first, the last, and two on each side. Where a gap would stand for a single page,
    /// that page is there itself.
    pub(crate) fn steps(&self) -> Vec<Step> {
        let near = self.number.saturating_sub(2).max(1)..=self.number.saturating_add(2).min(self.last);
        let mut numbers: Vec<u64> = std::iter::once(1)
            .chain(near)
            .chain(std::iter::once(self.last))
            .collect();
        numbers.dedup();
        let mut steps = Vec::new();
        let mut before = 0;
        for number in numbers {
            match number - before {
                0 => continue,
                1 => {}
                2 => steps.push(Step::Page(number - 1)),
                _ => steps.push(Step::Gap),
            }
            steps.push(Step::Page(number));
            before = number;
        }

        steps
    }
}

#[cfg(test)]
mod tests {
    use laravel::time::Timestamp;

    use super::*;

    fn entry(kind: Kind, slug: &str) -> Arc<Shown> {
        let at = Timestamp::UNIX_EPOCH;
        let brief = Brief {
            id: 7,
            kind,
            title: "Hello".to_owned(),
            public_slug: slug.to_owned(),
            excerpt: String::new(),
            author_id: 1,
            parent_id: None,
            menu_order: 0,
            featured_media: None,
            published_at: at,
            updated_at: at,
        };

        Arc::new(Shown {
            brief,
            body: String::new(),
            stored: None,
        })
    }

    fn of(what: What, entry: Option<Arc<Shown>>) -> Page {
        Page {
            entry,
            ..Page::of(what, "/".to_owned())
        }
    }

    fn term(kind: TermKind, slug: &str) -> Page {
        let term = Term {
            id: 3,
            kind,
            name: "News".to_owned(),
            slug: slug.to_owned(),
            description: String::new(),
            parent_id: None,
        };

        Page {
            term: Some(term),
            ..Page::of(What::Term, "/category/news".to_owned())
        }
    }

    #[test]
    fn a_page_takes_the_first_template_that_is_there_as_wordpress_does() {
        let docs = Kind::own("docs");
        let wide = Page {
            template: Some("layouts/wide.html".to_owned()),
            ..of(What::Entry, Some(entry(Kind::Page, "about")))
        };
        for (page, kind, templates, classes) in [
            (of(What::Front, None), "home", "front-page home index", "home"),
            (of(What::Posts, None), "posts", "home index", "posts"),
            (
                of(What::Front, Some(entry(Kind::Page, "welcome"))),
                "home",
                "front-page page-welcome page singular index",
                "home type-page slug-welcome",
            ),
            (
                of(What::Entry, Some(entry(Kind::Post, "hello"))),
                "entry",
                "single-post-hello single-post single singular index",
                "entry type-post slug-hello",
            ),
            (
                wide,
                "entry",
                "layouts/wide page-about page singular index",
                "entry type-page slug-about template-wide",
            ),
            (
                of(What::Entry, Some(entry(docs, "12/install"))),
                "entry",
                "single-docs-install single-docs single singular index",
                "entry type-docs slug-install",
            ),
            (
                term(TermKind::Category, "news"),
                "category",
                "category-news category archive index",
                "category category-news",
            ),
            (
                term(TermKind::Tag, "rust"),
                "tag",
                "tag-rust tag archive index",
                "tag tag-rust",
            ),
            (Page::nothing(), "404", "404 index", "error-404"),
            (of(What::Own, None), "own", "index", "own"),
        ] {
            assert_eq!(page.kind(), kind);
            assert_eq!(page.templates().join(" "), templates, "{kind}");
            assert_eq!(page.classes(), classes, "{kind}");
        }
    }

    #[test]
    fn a_further_page_of_a_list_and_an_odd_slug_say_so_in_one_class_each() {
        let second = Page {
            list: Some(Listed {
                number: 2,
                last: 3,
                ..Listed::default()
            }),
            ..term(TermKind::Category, "news")
        };
        assert_eq!(second.classes(), "category category-news paged");
        assert_eq!(
            of(What::Entry, Some(entry(Kind::Post, "a b"))).classes(),
            "entry type-post slug-a-b"
        );
    }

    #[test]
    fn no_name_that_a_site_gives_is_a_class_by_itself() {
        let fixed = [
            "archive",
            "category",
            "entry",
            "error-404",
            "home",
            "own",
            "paged",
            "posts",
            "search",
            "tag",
        ];
        for name in ["search", "bar", "entry_list", "text"] {
            let kind = Kind::own(name);
            let chosen = Page {
                template: Some(format!("{name}.html")),
                ..of(What::Entry, Some(entry(kind, name)))
            };
            for page in [chosen, term(TermKind::Category, name), term(TermKind::Tag, name)] {
                for class in page.classes().split(' ') {
                    let has_a_word_before_it = ["type-", "slug-", "category-", "tag-", "template-"]
                        .iter()
                        .any(|word| class.starts_with(word));
                    assert!(has_a_word_before_it || fixed.contains(&class), "{name}: {class}");
                }
            }
        }
    }

    #[test]
    fn a_list_links_to_the_pages_near_by_and_to_both_ends() {
        let steps = |number, last| {
            let listed = Listed {
                number,
                last,
                ..Listed::default()
            };
            let steps = listed.steps().into_iter().map(|step| match step {
                Step::Page(number) => number.to_string(),
                Step::Gap => "-".to_owned(),
            });
            steps.collect::<Vec<_>>().join(" ")
        };

        assert_eq!(steps(1, 1), "1");
        assert_eq!(steps(1, 2), "1 2");
        assert_eq!(steps(1, 9), "1 2 3 - 9");
        assert_eq!(steps(4, 9), "1 2 3 4 5 6 - 9");
        assert_eq!(steps(5, 9), "1 2 3 4 5 6 7 8 9");
        assert_eq!(steps(6, 11), "1 - 4 5 6 7 8 - 11");
        assert_eq!(steps(9, 9), "1 - 7 8 9");
    }

    #[test]
    fn a_list_has_a_page_for_each_that_it_shows_at_once() {
        for (total, each, pages) in [
            (0, 10, 1),
            (1, 10, 1),
            (10, 10, 1),
            (11, 10, 2),
            (20_000, 10, 2_000),
            (5, 0, 5),
        ] {
            assert_eq!(Listed::pages(total, each), pages, "{total} by {each}");
        }
    }
}

//! A menu as one page shows it: its items, each with those below it, and which of them lead to the page that is shown or to
//! one it is under.

use serde::Serialize;

use crate::site::At;

use super::item::Item;
use super::outline::nested;

/// An item of a menu, with those below it: what [`menu`](crate::menu) gives.
///
/// Everything in it is text, to escape in a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct MenuItem {
    /// What it is called. It is never empty.
    pub title: String,
    /// The address it leads to. Empty for a word that leads nowhere itself and stands above others: print that one without a
    /// link.
    pub url: String,
    /// Whether it opens in a new tab.
    pub new_tab: bool,
    /// Whether it leads to the very page that is shown.
    pub current: bool,
    /// Whether it leads to the page that is shown or to one that page is under, or whether an item below it does.
    pub active: bool,
    /// The items below it.
    pub children: Vec<MenuItem>,
}

/// The page that is shown, as the items of a menu are held against it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Here {
    /// Its path, as it reads. `None` for a page that is at no address.
    pub(crate) path: Option<String>,
    /// Its address as the site writes it, with what stands behind a `?`.
    pub(crate) address: String,
    /// The paths of the pages it is under.
    pub(crate) above: Vec<String>,
    /// The paths of the categories it is under, where it is the page of a category.
    pub(crate) categories: Vec<String>,
}

impl Here {
    /// Whether `item` leads to this page.
    fn is(&self, item: &Item) -> bool {
        match &item.at {
            At::Path(path) => self.path.as_ref() == Some(path),
            At::Whole(address) => *address == self.address,
            At::Elsewhere => false,
        }
    }

    /// Whether `item` leads to a page this one is under.
    fn is_under(&self, item: &Item) -> bool {
        let At::Path(path) = &item.at else {
            return false;
        };

        self.above.contains(path) || item.is_a_category && self.categories.contains(path)
    }
}

/// For each of `items` whether it leads to the page that is shown, and whether that page is open below it: see
/// [`MenuItem::active`].
fn marks(items: &[Item], here: &Here) -> Vec<(bool, bool)> {
    let deepest = items.iter().map(|item| item.level).max().unwrap_or(0);
    // Whether anything on a level is active, of what stands between here and the next item that is as high.
    let mut below = vec![false; deepest + 2];
    let mut marks: Vec<(bool, bool)> = items
        .iter()
        .rev()
        .map(|item| {
            let current = here.is(item);
            let active = current || here.is_under(item) || below[item.level + 1];
            below[item.level + 1..].fill(false);
            below[item.level] |= active;

            (current, active)
        })
        .collect();
    marks.reverse();

    marks
}

/// `items` as the page at `here` shows them.
pub(crate) fn as_shown(items: &[Item], here: &Here) -> Vec<MenuItem> {
    let marked: Vec<(&Item, (bool, bool))> = items.iter().zip(marks(items, here)).collect();

    nested(
        &marked,
        &|(item, _)| item.level,
        &mut |(item, (current, active)), children| MenuItem {
            title: item.title.clone(),
            url: item.url.clone(),
            new_tab: item.new_tab,
            current: *current,
            active: *active,
            children,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, level: usize, at: At) -> Item {
        Item {
            title: title.to_owned(),
            url: match &at {
                At::Path(path) | At::Whole(path) => path.clone(),
                At::Elsewhere => "https://elsewhere.example".to_owned(),
            },
            new_tab: false,
            level,
            at,
            is_a_category: false,
        }
    }

    fn path(title: &str, level: usize, path: &str) -> Item {
        item(title, level, At::Path(path.to_owned()))
    }

    /// The items as `title`, `title*` for one that is active and `title!` for the one that is current, each with those below
    /// it in brackets.
    fn said(items: &[MenuItem]) -> String {
        let said: Vec<String> = items
            .iter()
            .map(|item| {
                let mark = match (item.current, item.active) {
                    (true, true) => "!",
                    (false, true) => "*",
                    (false, false) => "",
                    (true, false) => "?",
                };
                let below = said(&item.children);

                if below.is_empty() {
                    format!("{}{mark}", item.title)
                } else {
                    format!("{}{mark}[{below}]", item.title)
                }
            })
            .collect();

        said.join(" ")
    }

    fn here(path: &str, above: &[&str]) -> Here {
        Here {
            path: Some(path.to_owned()),
            address: path.to_owned(),
            above: above.iter().map(|path| (*path).to_owned()).collect(),
            categories: Vec::new(),
        }
    }

    #[test]
    fn an_item_is_marked_where_it_leads_to_the_page_or_to_one_above_it_or_has_one_below_it_that_does() {
        let items = [
            path("Home", 0, "/"),
            path("Docs", 0, "/docs"),
            path("Guides", 1, "/docs/guides"),
            path("Install", 2, "/docs/guides/install"),
            path("Use", 2, "/docs/use"),
            path("About", 0, "/about"),
            path("Team", 1, "/people"),
            path("Again", 0, "/people"),
        ];
        for (here, shown) in [
            (here("/", &[]), "Home! Docs[Guides[Install Use]] About[Team] Again"),
            (
                here("/docs/guides/install", &["/docs", "/docs/guides"]),
                "Home Docs*[Guides*[Install! Use]] About[Team] Again",
            ),
            (
                here("/docs/guides/further", &["/docs", "/docs/guides"]),
                "Home Docs*[Guides*[Install Use]] About[Team] Again",
            ),
            // Where it stands in the menu counts too, and an item that leads there is marked wherever it stands.
            (
                here("/people", &[]),
                "Home Docs[Guides[Install Use]] About*[Team!] Again!",
            ),
            (
                here("/docs/use", &[]),
                "Home Docs*[Guides*[Install Use!]] About[Team] Again",
            ),
            (
                here("/elsewhere", &[]),
                "Home Docs[Guides[Install Use]] About[Team] Again",
            ),
        ] {
            assert_eq!(said(&as_shown(&items, &here)), shown, "{here:?}");
        }
        assert_eq!(said(&as_shown(&[], &here("/", &[]))), "");
        // A page that is at no address, such as the one that says so.
        assert_eq!(
            said(&as_shown(&items, &Here::default())),
            "Home Docs[Guides[Install Use]] About[Team] Again"
        );
    }

    #[test]
    fn an_address_with_a_question_in_it_is_this_page_where_all_of_it_is_the_same() {
        let items = [
            path("Blog", 0, "/blog"),
            item("Second", 0, At::Whole("/blog?page=2".to_owned())),
            item("Elsewhere", 0, At::Elsewhere),
        ];
        let second = Here {
            address: "/blog?page=2".to_owned(),
            ..here("/blog", &[])
        };

        assert_eq!(said(&as_shown(&items, &second)), "Blog! Second! Elsewhere");
        assert_eq!(said(&as_shown(&items, &here("/blog", &[]))), "Blog! Second Elsewhere");
    }

    #[test]
    fn a_category_is_open_where_one_below_it_is_shown_and_a_link_to_the_same_address_is_not() {
        let category = Item {
            is_a_category: true,
            ..path("News", 0, "/category/news")
        };
        let items = [category, path("Typed", 0, "/category/news")];
        let below = Here {
            categories: vec!["/category/news".to_owned()],
            ..here("/category/local", &[])
        };

        assert_eq!(said(&as_shown(&items, &below)), "News* Typed");
        assert_eq!(said(&as_shown(&items, &here("/category/news", &[]))), "News! Typed!");
    }
}

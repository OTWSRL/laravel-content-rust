//! A menu as code asks for it: what a site without a theme shows its menus with, and a page of the application's own.

use std::pin::Pin;
use std::sync::Arc;

use laravel::container::Container;
use laravel::lang;

use crate::registry::Registry;
use crate::site::{Addresses, plain};

use super::item::Ways;
use super::marks::{Here, MenuItem, as_shown};
use super::places;
use super::read::at_the_places;

/// A menu that is asked for: what [`menu`] returns. Await it, and it is the items at its top, each with those below it.
#[derive(Debug, Clone)]
#[must_use = "nothing is asked for until it is awaited"]
pub struct Menu {
    place: String,
    at: Option<String>,
}

/// The menu that somebody has put together for the place `place`, as the site shows it now: what an item leads to has the title
/// and the address that it has now, and what isn't on the site isn't there.
///
/// ```no_run
/// use laravel::prelude::*;
/// use otwdesign_content::{MenuItem, menu};
///
/// async fn header(request: &Request) -> laravel::Result<Vec<MenuItem>> {
///     // What leads to this page is marked. `menu("top").await` marks nothing.
///     menu("top").at(request.path()).await
/// }
/// ```
///
/// The place is one that the application has named ([`Content::menu_place`](crate::Content::menu_place)) or its theme has. Until
/// somebody has made a menu for it there are no items; the first place of a theme has the first ten pages that stand under no
/// other. The templates of a theme have `menus` in place of this.
///
/// On a site without a theme it is one statement, and a second one where an entry in the menu stands under another. On one with a
/// theme the menus are kept with its pages, and it is one small statement that asks whether anything has changed.
pub fn menu(place: impl Into<String>) -> Menu {
    Menu {
        place: place.into(),
        at: None,
    }
}

impl Menu {
    /// Marks the items that lead to the page at `address`, such as `/about/team`, and those it is under: see
    /// [`MenuItem::current`] and [`MenuItem::active`]. A page is under those whose path its own begins with, as `/about` here.
    pub fn at(mut self, address: impl Into<String>) -> Self {
        self.at = Some(address.into());
        self
    }

    async fn items(self) -> laravel::Result<Vec<MenuItem>> {
        let registry = laravel::resolve::<Registry>().await?;
        let places = places::all(&registry).await?;
        if !places.iter().any(|place| place.name == self.place) {
            return Err(laravel::Error::msg(no_place(&self.place)));
        }
        let menus = match &registry.menus.theme {
            Some(theme) => theme.menus().await?,
            None => Arc::new(at_the_places(vec![self.place.clone()], &ways(&registry).await?).await?),
        };
        let here = self.at.as_deref().map(by_its_address).unwrap_or_default();

        Ok(menus
            .get(&self.place)
            .map(|items| as_shown(items, &here))
            .unwrap_or_default())
    }
}

impl IntoFuture for Menu {
    type Output = laravel::Result<Vec<MenuItem>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.items())
    }
}

/// What whoever wrote `place` in a program is told: it is none.
pub(super) fn no_place(place: &str) -> String {
    format!(
        "`{}` is no place for a menu on this site. Name it where the application starts: \
         `app.content().menu_place(\"top\", \"At the top\")`, or in the `theme.json` of its theme.",
        place.escape_debug()
    )
}

/// The page at `address`, of which nothing is known but that.
fn by_its_address(address: &str) -> Here {
    let path = address.split('?').next().unwrap_or_default();
    let path = plain(path);

    Here {
        above: path.as_deref().map(begins_of).unwrap_or_default(),
        path,
        address: address.to_owned(),
        categories: Vec::new(),
    }
}

/// The paths that `path` begins with, from the top down: `/docs` and `/docs/guides` for `/docs/guides/install`. Everything is
/// under the front page, and nobody wants to see that one marked on each.
pub(crate) fn begins_of(path: &str) -> Vec<String> {
    let ends = path.match_indices('/').map(|(end, _)| end);

    ends.filter(|end| *end > 0).map(|end| path[..end].to_owned()).collect()
}

/// Where things are on a site that draws its pages itself: its entries, categories and tags, as far as it has said so.
pub(crate) struct AsSaid(Addresses);

impl AsSaid {
    /// # Errors
    ///
    /// What is wrong with a setting, for the start.
    pub(crate) async fn of(app: &Container) -> laravel::Result<Self> {
        let registry = app.resolve::<Registry>().await?;

        Addresses::as_said(app.config(), &registry)
            .map(Self)
            .map_err(laravel::Error::msg)
    }
}

/// What an item of a menu can lead to on this site.
pub(crate) async fn ways(registry: &Registry) -> laravel::Result<Ways> {
    if let Some(theme) = &registry.menus.theme {
        return theme.ways().await;
    }

    Ok(Ways {
        addresses: laravel::resolve::<AsSaid>().await?.0.clone(),
        home: lang::get!("Home"),
        front: None,
        // Nothing says that such a site has a page with the latest posts, or one with all entries of a type.
        posts: None,
        lists: Vec::new(),
        untitled: lang::get!("(no title)"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_under_those_whose_path_its_own_begins_with() {
        for (address, path, above) in [
            (
                "/docs/guides/install",
                Some("/docs/guides/install"),
                &["/docs", "/docs/guides"][..],
            ),
            ("/docs/guides/?page=2", Some("/docs/guides"), &["/docs"]),
            ("/caf%C3%A9/a%20b", Some("/caf\u{e9}/a b"), &["/caf\u{e9}"]),
            ("/about", Some("/about"), &[]),
            ("/", Some("/"), &[]),
            ("", Some("/"), &[]),
            ("/a/../b", None, &[]),
        ] {
            let here = by_its_address(address);
            assert_eq!(here.path.as_deref(), path, "{address}");
            assert_eq!(here.above, above, "{address}");
            assert_eq!(here.address, address);
        }
    }
}

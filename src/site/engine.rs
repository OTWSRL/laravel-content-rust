//! What the public side is made of: the theme, where everything is, and what the site and its packages have said. It is made
//! once, as the application starts.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;

use crate::entry::Kind;
use crate::registry::Type;

use super::address::Addresses;
use super::assets::Assets;
use super::html::without_scripts;
use super::places::Placed;
use super::theme::{Files, Theme};

type Finding<T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send>>;

/// Finds the names of the application's users by their keys.
pub(crate) type Names = Arc<dyn Fn(Vec<i64>) -> Finding<BTreeMap<i64, String>> + Send + Sync>;

pub(crate) struct Engine {
    pub(crate) theme: Theme,
    pub(crate) files: Files,
    pub(crate) assets: Assets,
    pub(crate) addresses: Addresses,
    /// The types of content that have pages on the site.
    pub(crate) types: Vec<Type>,
    pub(crate) names: Names,
    /// What other packages put at the places of its pages.
    pub(crate) places: Vec<Placed>,
    /// The places for menus that the application's code has named, beside those of the theme.
    pub(crate) menu_places: Vec<String>,
    /// What the cookie is called that a browser with a session has.
    pub(crate) session: String,
    /// Whether the scripts of a text run, as in WordPress.
    pub(crate) scripts: bool,
    /// What the site is called until somebody has given it a title.
    pub(crate) name: String,
}

impl Engine {
    /// `html`, which somebody wrote, as the site shows it: with its scripts, or without.
    pub(crate) fn allowed<'a>(&self, html: &'a str) -> Cow<'a, str> {
        if self.scripts {
            Cow::Borrowed(html)
        } else {
            Cow::Owned(without_scripts(html))
        }
    }

    /// The types with a page that lists their entries: what each is called, and where that page is.
    pub(crate) fn lists(&self) -> Vec<(Kind, String, String)> {
        let lists = self
            .types
            .iter()
            .filter_map(|of| Some((of.kind, of.label.to_string(), self.addresses.list(of.kind)?.to_owned())));

        lists.collect()
    }
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Engine")
            .field("theme", &self.theme)
            .finish_non_exhaustive()
    }
}

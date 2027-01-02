//! The places that menus are shown at: those of the site's theme, and those that the application's code has named.

use std::borrow::Cow;
use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use laravel::container::Registrar;
use laravel::db::{self, Condition, col};

use crate::entry::Kind;
use crate::kind::is_a_plain_name;
use crate::registry::{Content, Registry};

use super::item::{Menus, Ways};
use super::stored::PLACES;

/// The most characters the name of a place has: the table holds no more.
const LONGEST: usize = 40;

/// How many pages the first place of a theme has until somebody puts a menu there: about as many as are read in one line.
pub(crate) const FIRST_PAGES: u8 = 10;

/// What the name of a place is, for whoever wrote one that is none.
pub(crate) const A_NAME: &str = "a small letter, then small letters, digits and `_`, 40 characters at most";

/// Whether `name` can be the name of a place.
pub(crate) fn is_a_name(name: &str) -> bool {
    is_a_plain_name(name, LONGEST)
}

/// A place that shows a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// What code, a theme and the table call it.
    pub(crate) name: String,
    /// What people call it.
    pub(crate) label: String,
    /// Whether it has the first pages of the site until somebody puts a menu there, as the first place of a theme does.
    pub(crate) begins_with_pages: bool,
}

type Found<'a, T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send + 'a>>;

/// What the theme of a site knows of its menus. A site without one has none of this in its program.
pub(crate) trait OfTheTheme: Send + Sync {
    /// The places that the theme has.
    fn places(&self) -> Found<'_, Vec<Place>>;

    /// The types with a page that lists their entries. Nothing is asked of the database for it.
    fn lists(&self) -> Found<'_, Vec<Kind>>;

    /// What an item can lead to on this site.
    fn ways(&self) -> Found<'_, Ways>;

    /// The menus as the pages of the site have them now.
    fn menus(&self) -> Found<'_, Arc<Menus>>;
}

/// Registers what the menus need: their screen, its right, what hears of a deletion.
type Register = Box<dyn FnOnce(&mut Registrar) + Send + Sync>;

/// What was said of the menus while the application starts.
#[derive(Default)]
pub(crate) struct Said {
    /// The places that code has named, in that order.
    named: Vec<(&'static str, Cow<'static, str>)>,
    pub(crate) theme: Option<Arc<dyn OfTheTheme>>,
    /// Whether something shows menus. An application that doesn't has nothing of them in its admin.
    are_shown: bool,
    register: Option<Register>,
}

impl fmt::Debug for Said {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Said")
            .field("named", &self.named)
            .field("are_shown", &self.are_shown)
            .finish_non_exhaustive()
    }
}

impl Said {
    /// The names of the places that code has named.
    pub(crate) fn names(&self) -> Vec<String> {
        self.named.iter().map(|(name, _)| (*name).to_owned()).collect()
    }

    pub(crate) const fn are_shown(&self) -> bool {
        self.are_shown
    }

    /// Adds a place, or says what is wrong with it.
    pub(crate) fn name(&mut self, name: &'static str, label: Cow<'static, str>) -> Result<(), String> {
        if !is_a_name(name) {
            return Err(format!(
                "the place for a menu `{label}` has the name `{}`, and a name is {A_NAME}",
                name.escape_debug()
            ));
        }
        if label.trim().is_empty() {
            return Err(format!(
                "the place for a menu `{name}` has nothing to be called by: give `menu_place` a label such as `At the top`"
            ));
        }
        if let Some((_, earlier)) = self.named.iter().find(|(there, _)| *there == name) {
            return Err(format!(
                "two places for a menu have the name `{name}`: `{earlier}` and `{label}`"
            ));
        }
        self.named.push((name, label));

        Ok(())
    }
}

impl Content<'_> {
    /// Names a place where the site shows a menu, and says what people call it. Somebody puts the menu together in the admin,
    /// under Appearance → Menus, and the site shows it with [`menu`](crate::menu).
    ///
    /// ```ignore
    /// app.content().menu_place("top", "At the top").menu_place("foot", "At the foot");
    /// ```
    ///
    /// It is for a site that draws its pages itself, and for a package that shows a menu of its own. A theme names its places in
    /// its `theme.json`, and needs nothing of this. Where both name one place it is the same, and is called as the theme calls
    /// it.
    ///
    /// The name is a small letter, then small letters, digits and `_`, 40 characters at most. What menu was chosen for the place
    /// is kept under it, so it stays as it is. The application doesn't start with a name that is none or that is there twice.
    pub fn menu_place(&mut self, name: &'static str, label: impl Into<Cow<'static, str>>) -> &mut Self {
        let registry = self.registry();
        if let Err(problem) = registry.menus.name(name, label.into()) {
            registry.is_wrong(problem);
            return self;
        }
        self.show_menus();
        self
    }

    /// Something shows menus, so the admin gets what belongs to them.
    pub(crate) fn show_menus(&mut self) {
        let menus = &mut self.registry().menus;
        menus.are_shown = true;
        if let Some(register) = menus.register.take() {
            register(self.app());
        }
    }

    /// Has `register` run once as soon as something shows menus. This package's provider alone knows the application's users.
    pub(crate) fn give_menus(&mut self, register: impl FnOnce(&mut Registrar) + Send + Sync + 'static) {
        let menus = &mut self.registry().menus;
        if menus.are_shown {
            register(self.app());
        } else {
            menus.register = Some(Box::new(register));
        }
    }
}

/// Every place of this site: those of its theme, and behind them those that code has named.
pub(crate) async fn all(registry: &Registry) -> laravel::Result<Vec<Place>> {
    let mut places = match &registry.menus.theme {
        Some(theme) => theme.places().await?,
        None => Vec::new(),
    };
    for (name, label) in &registry.menus.named {
        if !places.iter().any(|there| there.name == *name) {
            places.push(Place {
                name: (*name).to_owned(),
                label: label.clone().into_owned(),
                begins_with_pages: false,
            });
        }
    }

    Ok(places)
}

/// Whether a menu was made for any place, as a part of a statement that asks something else.
pub(crate) fn some_place_has_one() -> Condition {
    db::exists(
        db::table(PLACES)
            .filter(col("menu_id").is_not_null())
            .select([col("place")]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(places: &[(&'static str, &'static str)]) -> Result<Vec<String>, String> {
        let mut said = Said::default();
        for (name, label) in places {
            said.name(name, Cow::Borrowed(label))?;
        }

        Ok(said.names())
    }

    #[test]
    fn what_is_wrong_with_a_place_is_said_with_what_to_write() {
        assert_eq!(
            said(&[("top", "At the top"), ("foot_2", "Foot")]).unwrap(),
            ["top", "foot_2"]
        );
        for (places, says) in [
            (
                &[("Top", "At the top")][..],
                "has the name `Top`, and a name is a small letter",
            ),
            (&[("top-bar", "At the top")], "has the name `top-bar`"),
            (&[("to'p\n", "At the top")], "has the name `to\\'p\\n`"),
            (&[("", "At the top")], "has the name ``"),
            (
                &[("abcdefghijklmnopqrstuvwxyzabcdefghijklmno", "At the top")],
                "40 characters at most",
            ),
            (&[("top", " ")], "has nothing to be called by"),
            (
                &[("top", "At the top"), ("top", "In the bar")],
                "two places for a menu have the name `top`: `At the top` and `In the bar`",
            ),
        ] {
            let problem = said(places).unwrap_err();
            assert!(problem.contains(says), "{problem}");
        }
    }
}

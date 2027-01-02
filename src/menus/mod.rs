//! The menus of the site: somebody puts the links together in the admin, and a theme or the application shows each menu at a
//! place that has a name.

mod item;
mod link;
mod marks;
mod menu;
mod outline;
mod places;
mod read;
mod stored;

use laravel::container::Registrar;
use otwdesign_admin::RegistersAdmin as _;

use crate::capability::EDIT_THEME_OPTIONS;

pub use marks::MenuItem;
pub use menu::{Menu, menu};

pub(crate) use item::{Item, Menus, Ways};
pub(crate) use marks::{Here, as_shown};
pub(crate) use menu::{AsSaid, begins_of};
pub(crate) use places::{A_NAME, OfTheTheme, Place, Said, is_a_name, some_place_has_one};
pub(crate) use read::{at_the_places, first_pages};

/// Registers what an application that shows menus has of them.
pub(crate) fn register(app: &mut Registrar) {
    // As in WordPress it is nobody's but an administrator's.
    app.admin()
        .capability(EDIT_THEME_OPTIONS, "Change what the site looks like");
    app.singleton(|app| async move { AsSaid::of(&app).await });
}

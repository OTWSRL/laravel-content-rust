//! The menus of the site: somebody puts the links together in the admin, and a theme or the application shows each menu at a
//! place that has a name.

mod asked;
mod boxes;
mod changes;
mod deleted;
mod eyes;
mod item;
mod link;
mod marks;
mod menu;
mod new;
mod outline;
mod places;
mod read;
mod screen;
mod shown;
mod stored;
mod target;

use laravel::container::Registrar;
use otwdesign_admin::{AdminUser, RegistersAdmin as _};

use crate::capability::EDIT_THEME_OPTIONS;

pub use marks::MenuItem;
pub use menu::{Menu, menu};
pub use new::{NewMenu, NewMenuItem};

pub(crate) use item::{Item, Menus, Ways};
pub(crate) use marks::{Here, as_shown};
pub(crate) use menu::{AsSaid, begins_of};
pub(crate) use places::{A_NAME, FIRST_PAGES, OfTheTheme, Place, Said, is_a_name, some_place_has_one};
pub(crate) use read::{at_the_places, first_pages};

/// Registers what an application that shows menus has of them.
pub(crate) fn register<U: AdminUser>(app: &mut Registrar) {
    app.singleton(|app| async move { AsSaid::of(&app).await });
    // What is deleted for good takes its items with it, in its own change.
    app.events().listen_at_dispatch(deleted::takes_its_items_along);
    app.views().namespace(screen::FILES, laravel::embed!("resources/views"));
    app.routing().assets(screen::FILES, laravel::embed!("resources/menus"));
    let admin = app.admin();
    // As in WordPress it is nobody's but an administrator's.
    admin.capability(EDIT_THEME_OPTIONS, "Change what the site looks like");
    admin
        .menu("Menus", screen::SCREEN)
        .under("appearance")
        .capability(EDIT_THEME_OPTIONS)
        .order(60);
    admin.routes(screen::routes::<U>);
}

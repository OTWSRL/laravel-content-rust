//! The three tables the menus are in.

/// A row for each menu: its name, and how often it was saved.
pub(crate) const MENUS: &str = "content_menus";

/// A row for each place that ever had a menu, with the one it has now.
pub(crate) const PLACES: &str = "content_menu_places";

/// The items of all menus, each at its position in its own.
pub(crate) const ITEMS: &str = "content_menu_items";

//! The public side: a theme draws the site's posts and pages.

mod address;
mod answers;
mod appearance;
mod assets;
mod callable;
mod cause;
mod check;
mod date;
mod definition;
mod draw;
mod drawing;
mod engine;
mod facts;
mod feed;
mod find;
mod functions;
mod given;
mod head;
mod html;
mod in_front;
mod kept;
mod made;
mod make;
mod mark;
mod menus;
mod numbers;
mod own;
mod packed;
mod page;
mod picture;
mod places;
mod public;
mod reading;
mod record;
mod remembered;
mod searching;
mod serve;
mod shelf;
mod sitemap;
mod source;
mod stored;
mod style;
mod template_box;
mod theme;
mod tree;
mod visitor;
mod words;
mod xml;

pub(crate) use address::{Addresses, At, FRONT, plain};
pub(crate) use check::CheckTheme;
pub use check::ThemeMistakes;
pub(crate) use html::{BETWEEN, Plain, Words, heading_up_to, words};
pub use html::{Heading, headings};
pub use made::kept_like_a_page;
pub(crate) use make::MakeTheme;
pub use mark::redraw_pages;
pub use own::in_theme;
pub use places::{PageKind, Part, Place, ShownPage};
pub(crate) use public::{Public, Site};
pub(crate) use record::escaped;
pub use remembered::remembered;
pub(crate) use searching::{Runs, as_it_is_read, looked_for};
pub use stored::choose_front_page;
pub use theme::Theme;

/// What was said of the public side while the application starts.
#[derive(Debug, Default)]
pub(crate) struct Said {
    /// Whether the application has a theme, and so a public side.
    pub(crate) themed: bool,
    /// What other packages put at the places of its pages.
    pub(crate) places: Vec<places::Placed>,
}

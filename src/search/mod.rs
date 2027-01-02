//! The search for visitors: words that somebody types, and the public entries that have them.

mod fill;
mod found;
mod kept;
mod piece;
mod places;
mod question;
mod spelling;
mod statement;
mod table;
mod words;

use laravel::container::Registrar;

use crate::kind::Kind;
use crate::on_each;
use crate::registry::RegistersContent;

pub use found::{Matches, SearchFor, SearchResult, SearchResults, search_for};
pub use piece::{Piece, PieceHeading};
pub use places::SearchIsBusy;

laravel::db::migrations!(fn migrations = "database/search");

/// The search for visitors, switched on with [`search`](crate::ContentServiceProvider::search).
///
/// ```ignore
/// providers.add(otwdesign_content::service_provider::<User>().search(Search::new()));
/// ```
#[derive(Debug, Clone, Default)]
pub struct Search {
    without: Vec<Kind>,
}

impl Search {
    /// A search of all that is public: posts, pages, and the types that were added and don't say
    /// [`searchable(false)`](crate::ContentType::searchable).
    #[must_use]
    pub const fn new() -> Self {
        Self { without: Vec::new() }
    }

    /// Leaves out the entries of `kind`, posts or pages say. Nothing of them is kept for the search, and whoever asks for them
    /// alone finds nothing.
    #[must_use]
    pub fn without(mut self, kind: Kind) -> Self {
        self.without.push(kind);
        self
    }

    /// Whether it finds entries of `kind`, as far as it was told itself.
    pub(crate) fn looks_in(&self, kind: Kind) -> bool {
        !self.without.contains(&kind)
    }

    /// Gives the application its table, has each change of an entry written into it, and gives it the command that fills it.
    pub(crate) fn register(&self, app: &mut Registrar) {
        app.content().registry().search = Some(self.clone());
        app.migrations().add(migrations());
        app.events().listen_at_dispatch(table::content_changed);
        app.commands().add::<fill::FillSearch>();
        on_each::register::<places::Places>(app);
    }
}

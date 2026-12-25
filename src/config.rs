//! The package's settings.

use laravel::config::Section;

/// What the application sets for its content.
#[derive(Debug, Clone, Section)]
pub struct ContentConfig {
    /// The time zone a publish date is typed and shown in, by its name in the time zone
    /// database, such as `Europe/Rome`. Entries are stored with a moment in time, so changing
    /// this later changes how every date reads and moves none.
    #[env("CONTENT_TIMEZONE", default = "UTC")]
    pub timezone: String,
    /// The language the names of categories and tags are stored under, as `en` or `pt-BR`: letters,
    /// digits, `-` and `_`. Spatie's tags keep a name for each language, and this package writes
    /// one. Choose it once: a name written under another language is still shown, and a list is no
    /// longer sorted by it.
    #[env("CONTENT_LOCALE", default = "en")]
    pub locale: String,
    /// How many earlier versions of an entry are kept: a number, `none`, or `all`. An autosave is none
    /// of them.
    #[env("CONTENT_REVISIONS", default = "25")]
    pub revisions: String,
}

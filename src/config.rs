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
}

//! The package's settings.

use laravel::config::Section;

/// What the application sets for its content.
#[derive(Debug, Clone, Section)]
pub struct ContentConfig {
    /// The time zone a publish date is typed and shown in, by its name in the time zone
    /// database, such as `Europe/Rome`. Entries are stored with a moment in time, so changing
    /// this later changes how every date reads and moves none. Empty, as it is unless it is set, it is
    /// the site's, which the admin's `ADMIN_TIMEZONE` names.
    #[env("CONTENT_TIMEZONE", default = "")]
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
    /// Where the site shows a post, with `{slug}` where its slug stands: `/blog/{slug}` where the site is on the
    /// host the admin is on, and a whole address, `https://www.example.com/blog/{slug}`, where it is on another.
    /// The admin then links to it. Until it is set there are no links.
    #[env("CONTENT_POST_ADDRESS")]
    pub post_address: Option<String>,
    /// Where the site shows a page, with `{slug}` where its slug stands, such as `/{slug}`: written as
    /// [`post_address`](Self::post_address) is for a post. Until it is set there are no links. With `{path}` in place
    /// of `{slug}` it is found under the public pages above it, as at `/about/team`: see [`find_page`](crate::find_page).
    #[env("CONTENT_PAGE_ADDRESS")]
    pub page_address: Option<String>,
    /// Where the site lists the posts of a category, with `{slug}` where its slug stands. With a theme it is
    /// `/category/{slug}` unless this says another. A site that draws its lists itself says here where they are, if it
    /// has them: a menu then links to them.
    #[env("CONTENT_CATEGORY_ADDRESS")]
    pub category_address: Option<String>,
    /// Where the site lists the posts with a tag: as [`category_address`](Self::category_address), and `/tag/{slug}`.
    #[env("CONTENT_TAG_ADDRESS")]
    pub tag_address: Option<String>,
}

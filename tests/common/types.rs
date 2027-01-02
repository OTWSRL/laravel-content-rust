//! Types of content as an application or another package adds them.

use super::*;
use otwdesign_content::ContentType;

/// A flat type that the site shows.
pub fn docs() -> ContentType {
    ContentType::new("docs", "Docs")
        .singular("Doc")
        .icon("book")
        .order(26)
        .at("/docs/{slug}")
        .previews(show)
}

/// The kind of [`docs`].
pub fn doc() -> Kind {
    Kind::own("docs")
}

/// The host with `types` beside posts and pages.
pub fn having(types: impl IntoIterator<Item = ContentType>) -> ApplicationBuilder {
    let content = types.into_iter().fold(
        otwdesign_content::service_provider(),
        ContentServiceProvider::content_type,
    );

    host(None, content)
}

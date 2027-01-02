//! Types of content as an application or another package adds them.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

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

/// The same type with its entries under each other.
pub fn nested_docs() -> ContentType {
    docs().nested().at("/docs/{path}")
}

/// The kind of [`docs`] and of [`nested_docs`].
pub fn doc() -> Kind {
    Kind::own("docs")
}

/// A public entry of `kind` that is titled `title` and stands under `parent`, written through the model.
pub async fn under(kind: Kind, author: &Account, title: &str, parent: Option<i64>) -> laravel::Result<Entry> {
    let slug = title.to_lowercase().replace(' ', "-");

    create!(Entry {
        kind: kind,
        title: title,
        slug: slug,
        body: format!("<p>{title}</p>"),
        excerpt: "",
        status: Status::Publish,
        author_id: author.id,
        parent_id: parent,
        published_at: laravel::now().timestamp(),
        month: 0,
    })
    .await
}

/// How many statements ran since the last asking.
pub fn counted() -> impl Fn() -> usize {
    let ran: Arc<AtomicUsize> = Arc::default();
    let seen = Arc::clone(&ran);
    laravel::db::listen(move |_| {
        seen.fetch_add(1, Ordering::Relaxed);
    });

    move || ran.swap(0, Ordering::Relaxed)
}

/// Writes to the row `id` past the model, as something else may.
pub async fn set(id: i64, values: laravel::db::Values) -> laravel::Result<()> {
    laravel::db::table(otwdesign_content::TABLE)
        .filter(Entry::id.eq(id))
        .update(values)
        .await?;

    Ok(())
}

/// The host with `types` beside posts and pages.
pub fn having(types: impl IntoIterator<Item = ContentType>) -> ApplicationBuilder {
    let content = types.into_iter().fold(
        otwdesign_content::service_provider(),
        ContentServiceProvider::content_type,
    );

    host(None, content)
}

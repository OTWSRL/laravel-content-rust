//! The site's own pages, as the README shows them: they read what is published and nothing
//! else, and escape everything they print but the body, which is the HTML it is.
//!
//! The body is clean when it was written through the admin, which cleans what its editor
//! saves. An application that writes entries itself, or imports them, cleans each body first
//! with `otwdesign_admin::clean_html`.

use laravel::prelude::*;
use laravel::view::Html;
use otwdesign_content::{Kind, find_published, published};

/// `value` as text in a page, or inside a quoted attribute.
fn text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// `GET /`: the ten newest posts.
pub async fn home() -> laravel::Result<Html> {
    let posts = published(Kind::Post).limit(10).get().await?;
    let links: String = posts
        .iter()
        // The slug too: it is a slug's plain letters when the admin wrote it, and whatever was
        // stored when something else did.
        .map(|post| {
            format!(
                "<li><a href=\"/blog/{}\">{}</a></li>",
                text(&post.slug),
                text(&post.title)
            )
        })
        .collect();

    Ok(Html::raw(format!("<h1>Blog</h1><ul>{links}</ul>")))
}

/// `GET /blog/{slug}`: one post. A draft, an entry in the Trash and one scheduled for later
/// are not found.
pub async fn post(Params(slug): Params<String>) -> laravel::Result<Html> {
    let Some(post) = find_published(Kind::Post, &slug).await? else {
        laravel::abort!(404);
    };

    Ok(Html::raw(format!("<h1>{}</h1>{}", text(&post.title), post.body)))
}

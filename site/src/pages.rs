//! The site's own pages, as the README shows them: they read what is published and nothing
//! else, and print a title as text and a body as the HTML it is.

use laravel::prelude::*;
use laravel::view::Html;
use otwdesign_content::{Kind, find_published, published};

fn text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `GET /`: the ten newest posts.
pub async fn home() -> laravel::Result<Html> {
    let posts = published(Kind::Post).limit(10).get().await?;
    let links: String = posts
        .iter()
        .map(|post| format!("<li><a href=\"/blog/{}\">{}</a></li>", post.slug, text(&post.title)))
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

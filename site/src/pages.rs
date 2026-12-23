//! The site's own pages, as the README shows them: they read what is published and nothing
//! else, and escape everything they print but the body, which is the HTML it is.
//!
//! The body is printed as it is stored, because whoever wrote it was allowed to write it so. As
//! in WordPress, someone who holds the admin's `unfiltered_html` capability (an administrator and
//! an editor, as installed) is trusted with the site's pages and saves the HTML they write,
//! scripts included; everyone else's body is filtered by the admin before it is stored. An
//! application that writes entries itself, or imports them, filters each body first with
//! `otwdesign_admin::filter_html`, unless it trusts their writer as it trusts an editor.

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

/// `value` as one segment of a path: every byte but a letter, a digit, `-`, `.`, `_` and `~` is
/// written as `%` and its two hexadecimal digits. What comes out needs no other escaping.
fn segment(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// `GET /`: the ten newest posts.
pub async fn home() -> laravel::Result<Html> {
    let posts = published(Kind::Post).limit(10).get().await?;
    let links: String = posts
        .iter()
        // An entry's address is its public slug, which is what `find_published` finds it by. It
        // is the entry's slug when the admin wrote it, and whatever was stored when something
        // else did: so it goes into the address as one segment of a path, whatever it holds.
        .filter_map(|post| Some((post.public_slug.as_deref()?, post)))
        .map(|(address, post)| {
            format!(
                "<li><a href=\"/blog/{}\">{}</a></li>",
                segment(address),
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

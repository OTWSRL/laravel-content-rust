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
use otwdesign_admin::{Library, SiteAddress};
use otwdesign_content::{
    Brief, Entry, Found, FoundPage, Kind, MenuItem, Neighbours, Term, TermKind, TermLink, categories, filed,
    find_by_path, find_page, find_term, post_counts, published, tree_of,
};

use crate::{app, seo};

/// `value` as text in a page, or inside a quoted attribute.
pub(crate) fn text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// `value` as one segment of a path, or as a part of what stands behind the `?`: every byte but a letter, a digit, `-`, `.`, `_` and `~` is
/// written as `%` and its two hexadecimal digits. What comes out needs no other escaping.
pub(crate) fn segment(value: &str) -> String {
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

/// Links to `posts`, in a list. It shows no body, so the pages with a list read none.
///
/// A post's address is its public slug, which is what `find_by_path` finds it by. It is the
/// entry's slug when the admin wrote it, and whatever was stored when something else did: so it
/// goes into the address as one segment of a path, whatever it holds.
fn list(posts: &[Brief]) -> String {
    let links: String = posts
        .iter()
        .map(|post| {
            format!(
                "<li><a href=\"/blog/{}\">{}</a></li>",
                segment(&post.public_slug),
                text(&post.title)
            )
        })
        .collect();

    format!("<ul>{links}</ul>")
}

/// Links to categories or tags, whose pages are at `/{at}/{slug}`, after `said`; nothing when
/// there are none, as for a post that something else wrote.
fn links(said: &str, at: &str, terms: &[TermLink]) -> String {
    if terms.is_empty() {
        return String::new();
    }
    let links: Vec<String> = terms
        .iter()
        .map(|term| format!("<a href=\"/{at}/{}\">{}</a>", segment(&term.slug), text(&term.name)))
        .collect();

    format!("<p>{said} {}</p>", links.join(", "))
}

/// `GET /`: the ten newest posts, and the categories that have any.
pub async fn home() -> laravel::Result<Html> {
    let posts = published(Kind::Post).limit(10).in_brief().await?;
    let categories = categories().await?;
    let ids: Vec<i64> = categories.iter().map(|(category, _)| category.id).collect();
    let counts = post_counts(&ids).await?;
    let categories: String = categories
        .iter()
        .filter_map(|(category, depth)| Some((category, depth, counts.get(&category.id)?)))
        .map(|(category, depth, posts)| {
            format!(
                "<li>{}<a href=\"/category/{}\">{}</a> ({posts})</li>",
                "&mdash; ".repeat(*depth),
                segment(&category.slug),
                text(&category.name)
            )
        })
        .collect();

    let content = format!(
        "{}<h1>Blog</h1>{}<h2>Categories</h2><ul>{categories}</ul>",
        menu(Kind::Page, app::PAGE).await?,
        list(&posts)
    );

    between_menus(Some("/"), content).await
}

/// A page with `content`, and above and below it the menu that somebody has put there. What leads to this page is marked in
/// them, where it is `at` an address: a preview isn't.
async fn between_menus(at: Option<&str>, content: String) -> laravel::Result<Html> {
    let [top, foot] = ["top", "foot"].map(|place| {
        let menu = otwdesign_content::menu(place);

        match at {
            Some(address) => menu.at(address),
            None => menu,
        }
    });

    let (top, foot) = (nav("Top", &top.await?), nav("Foot", &foot.await?));

    Ok(Html::raw(top + &content + &foot))
}

/// The menu of one place. A place without one leaves no mark.
fn nav(name: &str, menu: &[MenuItem]) -> String {
    if menu.is_empty() {
        return String::new();
    }

    format!("<nav aria-label=\"{name}\">{}</nav>", items(menu))
}

/// The items of a menu, each with those below it. One without an address is a heading for them.
fn items(menu: &[MenuItem]) -> String {
    let items: String = menu
        .iter()
        .map(|item| {
            let title = text(&item.title);
            let current = if item.current { " aria-current=\"page\"" } else { "" };
            let new_tab = if item.new_tab { " target=\"_blank\"" } else { "" };
            let shown = match item.url.as_str() {
                "" => format!("<span>{title}</span>"),
                url => format!("<a href=\"{}\"{current}{new_tab}>{title}</a>", text(url)),
            };
            let below = if item.children.is_empty() {
                String::new()
            } else {
                items(&item.children)
            };

            format!("<li>{shown}{below}</li>")
        })
        .collect();

    format!("<ul>{items}</ul>")
}

/// Where an entry is, by its path, when its type is at `at`: the address the admin links to.
pub(crate) fn address(at: &str, path: &str) -> laravel::Result<String> {
    let address = SiteAddress::new(at).map_err(laravel::Error::msg)?;

    address
        .of(path)
        .ok_or_else(|| laravel::Error::msg("a path has no empty part"))
}

/// Links to every entry of `kind`, each under the one it stands under. They are at `at`.
pub(crate) async fn menu(kind: Kind, at: &str) -> laravel::Result<String> {
    let mut menu = String::new();
    let mut open = 0;
    for page in tree_of(kind).await? {
        // One step down opens a list in the item that is still open. Otherwise it is closed, with the lists in it.
        if menu.is_empty() || page.level > open {
            menu.push_str("<ul>");
        } else {
            menu.push_str("</li>");
            menu.push_str(&"</ul></li>".repeat(open - page.level));
        }
        open = page.level;
        menu.push_str(&format!(
            "<li><a href=\"{}\">{}</a>",
            address(at, &page.path)?,
            text(&page.title)
        ));
    }
    if menu.is_empty() {
        return Ok(menu);
    }

    Ok(format!("<nav>{menu}</li>{}</ul></nav>", "</ul></li>".repeat(open)))
}

/// `GET /blog/{slug}`: one post. A draft, an entry in the Trash and one scheduled for later are not found. Whoever comes by an
/// address that a post had before is sent on.
pub async fn post(request: Request) -> laravel::Result<Response> {
    let slug = request.path().strip_prefix("/blog/").unwrap_or_default();
    let Some(Found { entry, path, moved, .. }) = find_by_path(&[Kind::Post], slug).await? else {
        laravel::abort!(404);
    };
    if moved {
        return Ok(Redirect::to(address(app::POST, &path)?).into_response());
    }

    let content = whole_post(&entry).await?;

    Ok(between_menus(Some(request.path()), content).await?.into_response())
}

/// Links to the post before one and to the one after it, whichever there is.
fn beside(neighbours: &Neighbours) -> String {
    let link = |post: &Option<Brief>, rel: &str, said: &str| {
        post.as_ref().map_or_else(String::new, |post| {
            format!(
                "<p>{said}: <a rel=\"{rel}\" href=\"/blog/{}\">{}</a></p>",
                segment(&post.public_slug),
                text(&post.title)
            )
        })
    };

    link(&neighbours.older, "prev", "Older") + &link(&neighbours.newer, "next", "Newer")
}

/// The admin's preview of a post: its page, as a visitor would get it.
pub async fn show_post(post: Entry) -> laravel::Result<Html> {
    between_menus(None, whole_post(&post).await?).await
}

/// A post with what it is filed under and what stands beside it.
async fn whole_post(post: &Entry) -> laravel::Result<String> {
    let filed = filed(std::slice::from_ref(post))
        .await?
        .remove(&post.id)
        .unwrap_or_default();
    let neighbours = published(Kind::Post).next_to(post).await?;

    Ok(format!(
        "{}{}{}{}{}",
        head(post).await?,
        written(post).await?,
        links("In", "category", &filed.categories),
        links("Tagged", "tag", &filed.tags),
        beside(&neighbours)
    ))
}

/// What a search engine is told of `entry`: what somebody wrote for it, or the entry's own title.
pub(crate) async fn head(entry: &Entry) -> laravel::Result<String> {
    let listing = seo::listing(entry.id).await?;
    let (title, description) = listing.as_ref().map_or(("", ""), |it| (&it.title, &it.description));
    let title = if title.is_empty() { &entry.title } else { title };
    let description = if description.is_empty() {
        String::new()
    } else {
        format!("<meta name=\"description\" content=\"{}\">", text(description))
    };

    Ok(format!("<title>{}</title>{description}", text(title)))
}

/// One page, at its path under those above it. Whoever comes by another address of it, an old one say, is sent on.
pub async fn page(request: Request) -> laravel::Result<Response> {
    let Some(FoundPage { page, path, moved }) = find_page(request.path()).await? else {
        laravel::abort!(404);
    };
    if moved {
        return Ok(Redirect::to(address(app::PAGE, &path)?).into_response());
    }

    let content = written(&page).await?;

    Ok(between_menus(Some(request.path()), content).await?.into_response())
}

/// The admin's preview of a page.
pub async fn show_page(page: Entry) -> laravel::Result<Html> {
    between_menus(None, written(&page).await?).await
}

/// What a post's page and a page's own have in common: the title, the picture, the excerpt and the text. Whatever
/// is not there leaves no mark. The picture is asked of the admin's library, whichever package that came with: this
/// site's own is `pictures.rs`.
async fn written(entry: &Entry) -> laravel::Result<String> {
    let pictures = Library::for_visitors(entry.featured_media.as_slice()).await?;
    let picture = entry
        .featured_media
        .and_then(|id| pictures.get(&id))
        .map(|picture| format!("<img src=\"{}\" alt=\"{}\">", text(&picture.url), text(&picture.title)));
    let excerpt = Some(entry.excerpt.trim())
        .filter(|excerpt| !excerpt.is_empty())
        .map(|excerpt| format!("<p><em>{}</em></p>", text(excerpt)));

    Ok(format!(
        "<h1>{}</h1>{}{}{}",
        text(&entry.title),
        picture.unwrap_or_default(),
        excerpt.unwrap_or_default(),
        entry.body
    ))
}

/// `GET /category/{slug}`: the ten newest posts of a category and of those under it.
pub async fn category(Params(slug): Params<String>, request: Request) -> laravel::Result<Html> {
    let Some(category) = find_term(TermKind::Category, &slug).await? else {
        laravel::abort!(404);
    };
    let posts = published(Kind::Post).in_category(&slug).limit(10).in_brief().await?;

    between_menus(Some(request.path()), archive(&category, &posts)).await
}

/// `GET /tag/{slug}`: the ten newest posts with a tag.
pub async fn tag(Params(slug): Params<String>, request: Request) -> laravel::Result<Html> {
    let Some(tag) = find_term(TermKind::Tag, &slug).await? else {
        laravel::abort!(404);
    };
    let posts = published(Kind::Post).tagged(&slug).limit(10).in_brief().await?;

    between_menus(Some(request.path()), archive(&tag, &posts)).await
}

fn archive(term: &Term, posts: &[Brief]) -> String {
    format!(
        "<h1>{}</h1><p>{}</p>{}",
        text(&term.name),
        text(&term.description),
        list(posts)
    )
}

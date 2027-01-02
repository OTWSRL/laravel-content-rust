//! `/feed`: the latest posts, for a reader of feeds. It is RSS 2.0, as WordPress writes it.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::entry::{Entry, Kind, published};
use crate::reading::filed;

use super::address::{FEED, FRONT};
use super::facts::Facts;
use super::html::{first_words, with_whole_addresses};
use super::words::for_html;
use super::xml::{as_it_stands, escaped};

/// How many posts the feed has.
const POSTS: u64 = 10;

/// What an answer with a feed says it is.
pub(crate) const RSS: &str = "application/rss+xml; charset=utf-8";

/// A date as a feed has it: `Tue, 01 Dec 2026 10:00:00 +0000`.
const DATE: &str = "%a, %d %b %Y %H:%M:%S %z";

/// The feed of the site.
pub(crate) async fn feed(facts: &Facts) -> laravel::Result<String> {
    let mut posts = published(Kind::Post).limit(POSTS).get().await?;
    posts.retain(|post| !address_of(facts, post).is_empty());
    let filed = filed(&posts).await?;
    let mut ids: Vec<i64> = posts.iter().map(|post| post.author_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let authors = facts.authors(ids).await?;
    let whole = |address: &str| escaped(&facts.engine.addresses.absolute(address));
    let mut written = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\" \
         xmlns:content=\"http://purl.org/rss/1.0/modules/content/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
         <channel>\n<title>{}</title>\n<link>{}</link>\n<description>{}</description>\n<language>{}</language>\n\
         <atom:link href=\"{}\" rel=\"self\" type=\"application/rss+xml\"/>\n",
        escaped(facts.title()),
        whole(FRONT),
        escaped(&facts.settings.tagline),
        escaped(&for_html(&facts.locale)),
        whole(FEED),
    );
    if let Some(latest) = posts.iter().map(|post| post.updated_at.max(post.published_at)).max() {
        writeln!(
            written,
            "<lastBuildDate>{}</lastBuildDate>",
            facts.zone.local(latest).strftime(DATE)
        )?;
    }
    for post in &posts {
        let filed: Vec<&str> = filed
            .get(&post.id)
            .into_iter()
            .flat_map(|filed| filed.categories.iter().chain(&filed.tags))
            .map(|link| link.name.as_str())
            .collect();
        item(&mut written, facts, post, &authors, &filed)?;
    }
    written.push_str("</channel>\n</rss>\n");

    Ok(written)
}

/// Where `post` is. It is empty for one that no address leads to, which isn't on the site.
fn address_of(facts: &Facts, post: &Entry) -> String {
    facts.url_of(post.kind, post.id, post.public_slug.as_deref().unwrap_or_default())
}

fn item(
    written: &mut String,
    facts: &Facts,
    post: &Entry,
    authors: &BTreeMap<i64, String>,
    filed: &[&str],
) -> std::fmt::Result {
    let addresses = &facts.engine.addresses;
    let address = addresses.absolute(&address_of(facts, post));
    writeln!(
        written,
        "<item>\n<title>{}</title>\n<link>{}</link>",
        escaped(facts.titled(&post.title).as_ref()),
        escaped(&address)
    )?;
    // A reader knows a post by this, also when it has another address one day.
    writeln!(
        written,
        "<guid isPermaLink=\"false\">{}</guid>",
        escaped(&addresses.absolute(&format!("/?post={}", post.id)))
    )?;
    writeln!(
        written,
        "<pubDate>{}</pubDate>",
        facts.zone.local(post.published_at).strftime(DATE)
    )?;
    if let Some(author) = authors.get(&post.author_id) {
        writeln!(written, "<dc:creator>{}</dc:creator>", escaped(author))?;
    }
    for name in filed {
        writeln!(written, "<category>{}</category>", escaped(name))?;
    }
    let body = facts.engine.allowed(&post.body);
    let about = if post.excerpt.trim().is_empty() {
        first_words(&body).unwrap_or_default()
    } else {
        post.excerpt.clone()
    };

    writeln!(
        written,
        "<description>{}</description>\n<content:encoded>{}</content:encoded>\n</item>",
        escaped(&about),
        as_it_stands(&with_whole_addresses(&body, &addresses.absolute("")))
    )
}

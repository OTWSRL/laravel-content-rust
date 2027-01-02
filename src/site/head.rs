//! `{{ head() }}`: all of a page's head but the theme's own files.

use std::sync::Arc;

use laravel::head::{self, Feed, Head, Icon, OgImage, OgType, TwitterCard};
use laravel::view::csp_nonce;
use laravel::view::minijinja::Error;
use laravel::view::minijinja::value::Value;
use otwdesign_admin::Attachment;

use crate::entry::Kind;

use super::address::{FEED, page_of};
use super::definition::Chosen;
use super::drawing::Drawing;
use super::page::What;
use super::picture::no_wider_than;
use super::places::Place;
use super::record::{escaped, html, mistake};
use super::words::fill_in;

/// The widest picture that a shared link is shown with, in pixels. Who shows it makes it smaller.
const SHARED: u32 = 2_000;
/// The widest picture that stands for the site in a browser's tab and on a phone's first screen.
const ICON: u32 = 512;

/// Writes the head of the page, once all it needs is there.
pub(crate) fn head(drawing: &Arc<Drawing>) -> Result<Value, Error> {
    let said = Said::of(drawing);
    if drawing.is_waiting() {
        // The page is drawn once more.
        return Ok(html(""));
    }
    drawing.head_said.get_or_init(|| head::merge(said.head(drawing)));
    // Only now are the packages asked. What one of them says of the page with `head::merge` is said later, and wins.
    let parts = drawing.parts(Place::Head);
    if drawing.is_waiting() {
        return Ok(html(""));
    }
    let written = drawing.head.get_or_init(|| {
        head::render()
            .map(|head| format!("{}{}{}", head.as_str(), colors(drawing), on_a_line(&parts)))
            .map_err(|error| format!("{error:#}"))
    });

    written.as_ref().map(html).map_err(mistake)
}

/// What the head says of the page. Some of it is read from the database when it is asked for.
struct Said {
    title: String,
    description: String,
    picture: Option<Arc<Attachment>>,
    icon: Option<Arc<Attachment>>,
}

impl Said {
    fn of(drawing: &Drawing) -> Self {
        let (page, settings) = (&drawing.page, &drawing.facts.settings);
        let description = match (&page.what, &page.entry, &page.term) {
            (What::Front, None, _) => settings.tagline.clone(),
            (_, Some(entry), _) => drawing.summary(&entry.brief),
            (_, _, Some(term)) => term.description.clone(),
            _ => String::new(),
        };
        let picture = page.entry.as_ref().and_then(|entry| entry.brief.featured_media);

        Self {
            title: title(drawing),
            description: in_one_line(&description),
            picture: drawing.file(picture).filter(|file| file.picture),
            icon: drawing.file(settings.icon).filter(|file| file.picture),
        }
    }

    fn head(&self, drawing: &Drawing) -> Head {
        let (page, facts) = (&drawing.page, &drawing.facts);
        let whole = |address: &str| facts.engine.addresses.absolute(address);
        let mut head = Head::new()
            .exact_title(&self.title)
            .og_site_name(drawing.site_title())
            .feed(Feed::rss(whole(FEED)).title(drawing.site_title()));
        // The handler of a page of the application's own has said before this what else is to be said of it, and it stands.
        if !matches!(page.what, What::Own) {
            head = self.of_the_page(drawing, head);
        }
        if let Some(file) = &self.icon {
            let (url, size) = no_wider_than(file, ICON);
            let mut icon = Icon::new(whole(url));
            if let Some((width, height)) = size {
                icon = icon.sizes(format!("{width}x{height}"));
            }
            head = head.icon(icon).apple_touch_icon(whole(url));
        }
        if facts.settings.discouraged || matches!(page.what, What::Nothing) {
            head = head.hidden_from_robots();
        }

        head
    }

    /// `head` with what is said of a page that the theme draws by itself.
    fn of_the_page(&self, drawing: &Drawing, head: Head) -> Head {
        let (page, facts) = (&drawing.page, &drawing.facts);
        let whole = |address: &str| facts.engine.addresses.absolute(address);
        let heading = if matches!(page.what, What::Front) {
            drawing.site_title().to_owned()
        } else {
            drawing.title()
        };
        let mut head = head.og_title(heading);
        if !self.description.is_empty() {
            head = head.description(&self.description);
        }
        // Nowhere is no address.
        if !matches!(page.what, What::Nothing) {
            head = head.canonical_url(whole(&page.url)).meta("og:url", whole(&page.url));
        }
        head = match page.entry.as_ref().filter(|entry| entry.brief.kind == Kind::Post) {
            Some(post) => {
                let moment = |at| facts.zone.local(at).strftime("%Y-%m-%dT%H:%M:%S%:z").to_string();

                head.og_type(OgType::Article)
                    .meta("article:published_time", moment(post.brief.published_at))
                    .meta("article:modified_time", moment(post.brief.updated_at))
            }
            None => head.og_type(OgType::Website),
        };
        if let Some(file) = &self.picture {
            let (url, size) = no_wider_than(file, SHARED);
            let mut picture = OgImage::new(whole(url));
            if let Some((width, height)) = size {
                picture = picture.size(width, height);
            }
            if !file.alt.is_empty() {
                picture = picture.alt(&file.alt);
            }
            head = head.og_image(picture).twitter_card(TwitterCard::SummaryLargeImage);
        }
        if let Some(list) = &page.list {
            let at = list_of(&page.url);
            if list.number > 1 {
                head = head.prev_page(whole(&page_of(at, list.number - 1)));
            }
            if list.number < list.last {
                head = head.next_page(whole(&page_of(at, list.number + 1)));
            }
        }

        head
    }
}

/// The address of a list without the number of its page.
pub(crate) fn list_of(url: &str) -> &str {
    url.split_once('?').map_or(url, |(list, _)| list)
}

/// What a browser's tab and a search engine call the page, as WordPress has it: the page, then the site.
fn title(drawing: &Drawing) -> String {
    let (site, words) = (drawing.site_title(), &drawing.facts.words);
    let tagline = drawing.facts.settings.tagline.trim();
    let first = match drawing.page.what {
        What::Front if tagline.is_empty() => None,
        What::Front => Some(tagline.to_owned()),
        _ => Some(drawing.title()),
    };
    let number = drawing.page.list.as_ref().map_or(1, |list| list.number);
    let number = (number > 1).then(|| fill_in(&words.text("Page :number"), &[("number", number.to_string())]));
    // The front page is the site itself, and is called so first.
    let parts = if matches!(drawing.page.what, What::Front) {
        [Some(site.to_owned()), first, number]
    } else {
        [first, number, Some(site.to_owned())]
    };

    parts.into_iter().flatten().collect::<Vec<_>>().join(" \u{2013} ")
}

fn on_a_line(parts: &str) -> String {
    if parts.is_empty() {
        String::new()
    } else {
        format!("\n{parts}")
    }
}

fn in_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A variable of CSS for each colour that the theme lets somebody choose: `--accent`.
fn colors(drawing: &Drawing) -> String {
    let facts = &drawing.facts;
    let colors: Vec<String> = facts
        .definition
        .chosen(&facts.settings.theme)
        .into_iter()
        .filter_map(|(name, chosen)| match chosen {
            // A `#` and six digits, whoever chose it: nothing in it ends a style.
            Chosen::Color(color) => Some(format!("--{}:{color}", name.replace('_', "-"))),
            _ => None,
        })
        .collect();
    if colors.is_empty() {
        return String::new();
    }
    let nonce = csp_nonce().map_or_else(String::new, |nonce| format!(" nonce=\"{}\"", escaped(&nonce)));

    format!("\n<style{nonce}>:root{{{}}}</style>", colors.join(";"))
}

//! What is wrong with a page that was drawn: what a browser, a phone, a search engine or another package misses in it, and
//! what of a visitor's or an author's words was taken for HTML.

use std::collections::BTreeSet;

use otwdesign_admin::{HtmlPiece, HtmlTag, read_html};

use super::super::address::{list_of, page_of};
use super::super::html::plain;
use super::super::page::{Page, What};
use super::super::record::escaped;
use super::super::words::{for_html, runs_from_the_right};
use super::made_up::{A_WORD, BODY, MARKS, Mark};
use super::samples::Scene;

/// What the check prints at each of the four places, for its own eyes: an element that no page has.
pub(super) const HEAD: &str = "x-head";
pub(super) const FOOT: &str = "x-foot";
pub(super) const BEFORE: &str = "x-before";
pub(super) const AFTER: &str = "x-after";

/// What is wrong, and whose file it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Problem {
    pub(super) at: At,
    pub(super) says: String,
    /// The tag that it is about, where a page has many of the kind.
    pub(super) tag: Option<String>,
    /// Whether it is worth knowing, and no mistake.
    pub(super) is_a_note: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum At {
    /// The file whose blocks the page's template fills: it has the `<html>` of the page.
    Frame,
    /// The template that was taken for the page.
    Template,
    /// The file that prints this: `entry.body`.
    Printing(&'static str),
    /// The file that calls this function, and there the last place where it does: `head`.
    Calling(&'static str),
    /// The file that prints this part as it is: `{{ entry.title|safe }}`.
    PrintingAsItIs(&'static str),
    /// The file that prints this part into an attribute without quotes: `alt={{ entry.title }}`.
    WithoutQuotes(&'static str),
    /// The file that links an item of a menu without asking whether it has an address.
    LinkingAnItem,
}

/// What of a page is looked at.
#[derive(Debug, Default)]
struct Seen<'a> {
    /// The tag `<html>`.
    html: Option<HtmlTag<'a>>,
    has_a_viewport: bool,
    titles: usize,
    headings: usize,
    /// How often each of the four places is there.
    heads: usize,
    feet: usize,
    /// Where each of these stands among all tags of the page.
    before: Vec<usize>,
    bodies: Vec<usize>,
    after: Vec<usize>,
    /// Whether `head()` stands in `<head>`, and `foot()` in `<body>`.
    head_is_in_place: bool,
    foot_is_in_place: bool,
    /// What every attribute of the page says.
    values: BTreeSet<&'a str>,
    /// The texts that are HTML here, and those that stand in an attribute and end it.
    printed_as_html: Vec<&'static Mark>,
    ends_an_attribute: Vec<&'static Mark>,
    /// The first link or button in which nothing says what it is for.
    without_words: Option<HtmlTag<'a>>,
    /// The first item of a menu that has no address and is a link, and the first other link whose address is empty.
    item_to_nowhere: Option<HtmlTag<'a>>,
    link_to_nowhere: Option<HtmlTag<'a>>,
}

impl<'a> Seen<'a> {
    fn of(html: &'a str) -> Self {
        let mut seen = Self {
            head_is_in_place: true,
            foot_is_in_place: true,
            ..Self::default()
        };
        // In which part of the page a tag stands.
        let (mut in_head, mut in_body) = (false, false);
        // The link or the button that isn't over yet, as long as nothing in it says what it is for.
        let mut silent: Option<HtmlTag<'_>> = None;
        // The link with an empty address that isn't over yet.
        let mut nowhere: Option<HtmlTag<'_>> = None;
        for (place, piece) in read_html(html).enumerate() {
            let tag = match piece {
                HtmlPiece::Start(tag) => tag,
                HtmlPiece::End(name) => {
                    in_head &= !name.eq_ignore_ascii_case("head");
                    in_body &= !name.eq_ignore_ascii_case("body");
                    if let Some(tag) = silent.take_if(|tag| tag.is(name)) {
                        seen.without_words.get_or_insert(tag);
                    }
                    if let Some(tag) = nowhere.take_if(|tag| tag.is(name)) {
                        seen.link_to_nowhere.get_or_insert(tag);
                    }
                    continue;
                }
                HtmlPiece::Text(text) => {
                    silent.take_if(|_| plain(text).chars().any(|letter| !letter.is_whitespace()));
                    if let Some(tag) = nowhere.take_if(|_| plain(text).contains(A_WORD)) {
                        seen.item_to_nowhere.get_or_insert(tag);
                    }
                    continue;
                }
            };
            if says_what_it_is(&tag) {
                silent = None;
            } else if is_pressed(&tag) {
                silent = Some(tag);
            }
            if tag.is("a") {
                nowhere = Some(tag).filter(|tag| tag.attribute("href").is_some_and(|href| href.trim().is_empty()));
            }
            match tag.name().to_ascii_lowercase().as_str() {
                "html" => seen.html = seen.html.or(Some(tag)),
                "head" => in_head = true,
                "body" => (in_head, in_body) = (false, true),
                "title" if in_head => seen.titles += 1,
                "meta" => {
                    seen.has_a_viewport |= tag
                        .attribute("name")
                        .is_some_and(|name| name.eq_ignore_ascii_case("viewport"));
                }
                "h1" => seen.headings += 1,
                HEAD => {
                    seen.heads += 1;
                    seen.head_is_in_place &= in_head;
                }
                FOOT => {
                    seen.feet += 1;
                    seen.foot_is_in_place &= in_body;
                }
                BEFORE => seen.before.push(place),
                BODY => seen.bodies.push(place),
                AFTER => seen.after.push(place),
                other => seen
                    .printed_as_html
                    .extend(MARKS.iter().filter(|mark| mark.element == other)),
            }
            for (name, value) in tag.attributes() {
                seen.values.insert(value);
                let name = name.to_ascii_lowercase();
                seen.ends_an_attribute
                    .extend(MARKS.iter().filter(|mark| name.contains(mark.element)));
            }
        }

        seen
    }
}

/// Whether `tag` is a link or a button for everybody: one that is hidden from who hears the page has another beside it.
fn is_pressed(tag: &HtmlTag<'_>) -> bool {
    (tag.is("a") && tag.attribute("href").is_some() || tag.is("button")) && tag.attribute("aria-hidden") != Some("true")
}

/// Whether `tag` has words for itself or for the link that it stands in: a picture with a text, or the title of a drawing.
fn says_what_it_is(tag: &HtmlTag<'_>) -> bool {
    tag.is("title")
        || ["aria-label", "aria-labelledby", "title", "alt"]
            .iter()
            .any(|name| tag.attribute(name).is_some_and(|words| !words.trim().is_empty()))
}

/// `tag` as a message shows it: with what names it in a template.
fn in_short(tag: &HtmlTag<'_>) -> String {
    let named = ["id", "class", "href"].iter();
    let named = named.filter_map(|name| Some(format!(" {name}=\"{}\"", tag.attribute(name)?)));

    format!("<{}{}>", tag.name(), named.collect::<String>())
}

/// What is wrong with `html`, which a theme drew for `page` of the site `scene` with the template `template`.
pub(super) fn problems(html: &str, page: &Page, scene: &Scene, template: &str) -> Vec<Problem> {
    let seen = Seen::of(html);
    let mut problems = Vec::new();
    let mut add = |at: At, says: &str| {
        problems.push(Problem {
            at,
            says: says.to_owned(),
            tag: None,
            is_a_note: false,
        });
    };

    frame(html, &seen, &scene.facts.locale, &mut add);
    places(&seen, &mut add);
    if page.entry.as_ref().is_some_and(|entry| !entry.body.is_empty()) {
        entry(&seen, template, &mut add);
    }
    list(&seen, page, scene, template, &mut add);
    if matches!(page.what, What::Search) && html.contains("&lt;mark&gt;") {
        add(
            At::Template,
            "a piece of a text that a search found shows its tags: `entry.excerpt` is HTML there, in which each word stands in \
             a `<mark>`. Print it as it is, `{{ entry.excerpt }}`, and leave the cutting to the style sheet",
        );
    }
    for mark in &seen.printed_as_html {
        add(
            At::PrintingAsItIs(mark.part),
            &format!(
                "{} is printed as HTML, and it is a text: whoever typed it can put anything into the page. Leave out `|safe`",
                mark.called
            ),
        );
    }
    for mark in &seen.ends_an_attribute {
        add(
            At::WithoutQuotes(mark.part),
            &format!(
                "{} stands in an attribute and ends it. Put the attribute between quotes, and leave out `|safe`",
                mark.called
            ),
        );
    }
    if let Some(tag) = &seen.without_words {
        problems.push(Problem {
            at: At::Template,
            says: "a link or a button has no words: nobody sees or hears what it is for. Write some into it, give its picture an \
                   `alt`, or give it an `aria-label`. Where it has nothing to show, leave it out"
                .to_owned(),
            tag: Some(in_short(tag)),
            is_a_note: false,
        });
    }
    if let Some(tag) = &seen.item_to_nowhere {
        problems.push(Problem {
            at: At::LinkingAnItem,
            says: "an item of a menu can be a word without an address, for what is below it. Here it becomes a link with an empty \
                   `href`, which loads the same page again. Write `<a {% if item.url %}href=\"{{ item.url }}\"{% endif %}>`"
                .to_owned(),
            tag: Some(in_short(tag)),
            is_a_note: false,
        });
    }
    // A draft has no address yet, and its preview may have a link to it.
    let is_a_preview = page.entry.is_some() && page.url.is_empty();
    if let Some(tag) = seen.link_to_nowhere.filter(|_| !is_a_preview) {
        problems.push(Problem {
            at: At::Template,
            says: "a link has an empty `href`, and loads the same page again. Where there is no address, leave the link out"
                .to_owned(),
            tag: Some(in_short(&tag)),
            is_a_note: false,
        });
    }
    if seen.headings == 0 && !matches!(page.what, What::Own) {
        problems.push(Problem {
            tag: None,
            at: At::Template,
            says: "there is no `<h1>`. Who has a page read aloud goes from heading to heading: write \
                   `<h1>{{ here.title }}</h1>`"
                .to_owned(),
            is_a_note: true,
        });
    }

    problems
}

/// What the frame of every page has.
fn frame(html: &str, seen: &Seen<'_>, locale: &str, add: &mut impl FnMut(At, &str)) {
    const DOCTYPE: &str = "<!doctype html>";
    const TAG: &str = "`<html lang=\"{{ site.language }}\" dir=\"{{ site.direction }}\">`";

    let begins = html.trim_start().get(..DOCTYPE.len()).unwrap_or_default();
    if !begins.eq_ignore_ascii_case(DOCTYPE) {
        add(
            At::Frame,
            "a page begins with `<!doctype html>`. Without it a browser draws it by the rules of very old pages",
        );
    }
    let of_html = |name: &str| seen.html.and_then(|tag| tag.attribute(name));
    if of_html("lang") != Some(&*for_html(locale)) {
        add(
            At::Frame,
            &format!("`<html>` doesn't say which language the site is in. Write {TAG}"),
        );
    } else if runs_from_the_right(locale) && of_html("dir") != Some("rtl") {
        add(
            At::Frame,
            &format!("`<html>` doesn't say that this language is written from right to left. Write {TAG}"),
        );
    }
    if !seen.has_a_viewport {
        add(
            At::Frame,
            "a phone draws the page as wide as on a desk and then makes it small. Write \
             `<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">` into `<head>`",
        );
    }
    if seen.heads > 0 && seen.titles > seen.heads {
        add(
            At::Frame,
            "the page has a second `<title>`. `head()` writes the title, so leave out the other",
        );
    }
}

/// The places that are on every page.
fn places(seen: &Seen<'_>, add: &mut impl FnMut(At, &str)) {
    match (seen.heads, seen.head_is_in_place) {
        (0, _) => add(
            At::Frame,
            "there is no `{{ head() }}`. It writes the title of the page, what a search engine and a shared link are told, and \
             what the packages of the site put there. Write it in front of `</head>`",
        ),
        (1, true) => {}
        (1, false) => add(
            At::Calling("head"),
            "`{{ head() }}` stands outside of `<head>`. Write it in front of `</head>`",
        ),
        _ => add(
            At::Calling("head"),
            "`{{ head() }}` stands there twice. Leave one of them",
        ),
    }
    match (seen.feet, seen.foot_is_in_place) {
        (0, _) => add(
            At::Frame,
            "there is no `{{ foot() }}`. What the packages of the site put at the end of a page has no place without it. \
             Write it in front of `</body>`",
        ),
        (1, true) => {}
        (1, false) => add(
            At::Calling("foot"),
            "`{{ foot() }}` stands outside of `<body>`. Write it in front of `</body>`",
        ),
        _ => add(
            At::Calling("foot"),
            "`{{ foot() }}` stands there twice. Leave one of them",
        ),
    }
}

/// The templates that draw an entry of any kind. One for a single page, or one that was chosen for it, may do without a text.
const FOR_ANY_ENTRY: [&str; 4] = ["single", "page", "singular", "index"];

/// The text of the entry and what stands around it.
fn entry(seen: &Seen<'_>, template: &str, add: &mut impl FnMut(At, &str)) {
    let [body, ..] = seen.bodies[..] else {
        let name = template.strip_suffix(".html").unwrap_or(template);
        let of_a_type = name.strip_prefix("single-").is_some_and(|kind| !kind.contains('-'));
        if FOR_ANY_ENTRY.contains(&name) || of_a_type {
            add(
                At::Template,
                "the text of the entry isn't on its page. Write `{{ entry.body }}` where it belongs",
            );
        }

        return;
    };
    for (name, found, is_in_place, where_to) in [
        (
            "before_entry",
            &seen.before,
            seen.before.iter().all(|place| *place < body),
            "in front of",
        ),
        (
            "after_entry",
            &seen.after,
            seen.after.iter().all(|place| *place > body),
            "behind",
        ),
    ] {
        let write = format!("Write it {where_to} `{{{{ entry.body }}}}`");
        match (found.len(), is_in_place) {
            (0, _) => add(
                At::Printing("entry.body"),
                &format!(
                    "there is no `{{{{ {name}() }}}}`. What the packages of the site put {where_to} the text of an entry has no \
                     place without it. {write}"
                ),
            ),
            (1, true) => {}
            (1, false) => add(
                At::Calling(name),
                &format!("`{{{{ {name}() }}}}` stands at the wrong place. {write}"),
            ),
            _ => add(
                At::Calling(name),
                &format!("`{{{{ {name}() }}}}` stands there twice. Leave one of them"),
            ),
        }
    }
}

/// The entries of a list, and the way to the older ones.
fn list(seen: &Seen<'_>, page: &Page, scene: &Scene, template: &str, add: &mut impl FnMut(At, &str)) {
    // A front page that was made for the site may show whatever it likes.
    let Some(list) = page.list.as_ref().filter(|_| template != "front-page.html") else {
        return;
    };
    let addresses = &scene.facts.engine.addresses;
    // What was looked for stands in an address behind a `&`, which HTML has as `&amp;`.
    let is_written = |address: &str| seen.values.contains(address) || seen.values.contains(escaped(address).as_str());
    let leads_to = |address: &str| is_written(address) || is_written(&addresses.absolute(address));
    if !list.entries.is_empty() && !list.entries.iter().any(|entry| leads_to(&entry.url)) {
        add(
            At::Template,
            "none of the entries of this list can be opened. Go through them with `{% for entry in entries %}`, and link each \
             to `{{ entry.url }}`",
        );
    }
    let address = list_of(&page.url);
    let goes_on = list.number == list.last || leads_to(&page_of(address, list.number + 1));
    // A list of chapters may have all of them, as the tree has.
    if !goes_on && !scene.addresses_listed(page).iter().all(|address| leads_to(address)) {
        add(
            At::Template,
            "nothing leads to the next page of this list, so nobody finds what is further back. Link to `{{ pagination.next }}`",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `looks` says of a page with this HTML.
    fn said(html: &str, looks: impl Fn(&Seen<'_>, &mut dyn FnMut(At, &str))) -> Vec<String> {
        let mut said = Vec::new();
        looks(&Seen::of(html), &mut |_, says| said.push(says.to_owned()));

        said
    }

    #[test]
    fn the_places_of_every_page_are_there_once_and_where_they_belong() {
        let places = |html: &str| said(html, |seen, mut add| places(seen, &mut add));

        for (html, says) in [
            ("<head><x-head></x-head></head><body><x-foot></x-foot></body>", vec![]),
            (
                "<head><x-head></x-head><x-head></x-head></head><body><x-foot></x-foot></body>",
                vec!["`{{ head() }}` stands there twice. Leave one of them"],
            ),
            (
                "<head></head><body><x-head></x-head><x-foot></x-foot></body>",
                vec!["`{{ head() }}` stands outside of `<head>`. Write it in front of `</head>`"],
            ),
            (
                "<head><x-head></x-head></head><body></body><x-foot></x-foot>",
                vec!["`{{ foot() }}` stands outside of `<body>`. Write it in front of `</body>`"],
            ),
            (
                "<head><x-head></x-head></head><body><x-foot></x-foot><x-foot></x-foot></body>",
                vec!["`{{ foot() }}` stands there twice. Leave one of them"],
            ),
        ] {
            assert_eq!(places(html), says, "{html}");
        }
        assert_eq!(places("<head></head><body></body>").len(), 2, "both are missing");
    }

    #[test]
    fn a_link_or_a_button_says_what_it_is_for() {
        let silent = |html: &str| Seen::of(html).without_words.as_ref().map(in_short);

        for html in [
            "<a href=\"/\">Home</a>",
            "<a href=\"/\"><span>\u{2192}</span></a>",
            "<a href=\"/\"><img src=\"/a.png\" alt=\"The logo\"></a>",
            "<a href=\"/\" aria-label=\"Home\"><svg></svg></a>",
            "<button><svg aria-label=\"Menu\"></svg></button>",
            "<button><svg><title>Menu</title></svg></button>",
            "<a href=\"/\" class=\"whole-card\" aria-hidden=\"true\" tabindex=\"-1\"></a>",
            "<a id=\"here\"></a>",
            "<a href=\"/\">never ends",
        ] {
            assert_eq!(silent(html), None, "{html}");
        }
        for (html, shown) in [
            ("<a href=\"/a\"></a>", "<a href=\"/a\">"),
            (
                "<h2><A class=\"card\" href=\"/a\"> \n&nbsp;<span></span></A></h2>",
                "<A class=\"card\" href=\"/a\">",
            ),
            (
                "<a href=\"/a\"><img src=\"/a.png\" alt=\"\"></a><a href=\"/b\"></a>",
                "<a href=\"/a\">",
            ),
            (
                "<button id=\"menu\" aria-label=\" \"><svg></svg></button>",
                "<button id=\"menu\">",
            ),
            ("<a href=\"/a\">A</a> and <a href=\"/b\"></a>", "<a href=\"/b\">"),
        ] {
            assert_eq!(silent(html).as_deref(), Some(shown), "{html}");
        }
    }

    #[test]
    fn a_link_leads_somewhere() {
        let nowhere = |html: &str| {
            let seen = Seen::of(html);

            [seen.item_to_nowhere, seen.link_to_nowhere].map(|tag| tag.as_ref().map(in_short))
        };
        let a_word = "Fish &amp; \u{201c}chips\u{201d} &lt;x-menu&gt;";

        for html in [
            format!("<a>{a_word}</a>"),
            format!("<a href=\"/a\">A</a><span>{a_word}</span>"),
            "<a href=\"#\">To the top</a>".to_owned(),
            "<a id=\"here\"></a><link href=\"\">".to_owned(),
        ] {
            assert_eq!(nowhere(&html), [None, None], "{html}");
        }
        for (html, item, link) in [
            (format!("<a href=\"\">{a_word}</a>"), Some("<a href=\"\">"), None),
            (
                format!("<li><A class=\"item\" href=\" \"><b>{a_word}</b></A><ul></ul></li>"),
                Some("<A class=\"item\" href=\" \">"),
                None,
            ),
            (
                "<a class=\"next\" href>Older posts</a>".to_owned(),
                None,
                Some("<a class=\"next\" href=\"\">"),
            ),
            (
                format!("<a href=\"\">Older posts</a><a href=\"\">{a_word}</a>"),
                Some("<a href=\"\">"),
                Some("<a href=\"\">"),
            ),
        ] {
            assert_eq!(nowhere(&html), [item, link].map(|tag| tag.map(str::to_owned)), "{html}");
        }
    }

    #[test]
    fn what_packages_put_around_a_text_stands_around_it_once() {
        let entry = |html: &str| said(html, |seen, mut add| entry(seen, "single.html", &mut add));

        for (html, says) in [
            (
                "<x-before></x-before><x-body></x-body><p>A</p><x-after></x-after>",
                vec![],
            ),
            (
                "<x-after></x-after><x-body></x-body><x-before></x-before>",
                vec![
                    "`{{ before_entry() }}` stands at the wrong place. Write it in front of `{{ entry.body }}`",
                    "`{{ after_entry() }}` stands at the wrong place. Write it behind `{{ entry.body }}`",
                ],
            ),
            (
                "<x-before></x-before><x-before></x-before><x-body></x-body><x-after></x-after>",
                vec!["`{{ before_entry() }}` stands there twice. Leave one of them"],
            ),
        ] {
            assert_eq!(entry(html), says, "{html}");
        }
    }

    #[test]
    fn a_template_for_one_entry_or_a_chosen_one_may_do_without_the_text() {
        let without_a_text =
            |template: &str| said("<h1>A title</h1>", |seen, mut add| entry(seen, template, &mut add)).len();

        for template in [
            "index.html",
            "single.html",
            "page.html",
            "singular.html",
            "single-docs.html",
        ] {
            assert_eq!(without_a_text(template), 1, "{template}");
        }
        for template in [
            "front-page.html",
            "page-contact.html",
            "single-docs-install.html",
            "contact.html",
        ] {
            assert_eq!(without_a_text(template), 0, "{template}");
        }
    }

    #[test]
    fn a_text_that_is_taken_for_html_is_found_wherever_it_stands() {
        let html = "<h1>Fish <x-title></h1><img alt=Fish & \"chips\" <x-picture>><p title=\"It's &lt;x-tagline&gt;\">&lt;x-site&gt;</p>";
        let seen = Seen::of(html);

        let called = |marks: &[&'static Mark]| marks.iter().map(|mark| mark.element).collect::<Vec<_>>();
        assert_eq!(called(&seen.printed_as_html), ["x-title"]);
        assert_eq!(called(&seen.ends_an_attribute), ["x-picture"]);
    }
}

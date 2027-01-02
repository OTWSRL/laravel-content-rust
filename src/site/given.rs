//! What a template is given by name: `site`, `here`, `menus`, `theme`, `entry`, `entries`, `pagination` and `term`.
//!
//! The handbook's page "Templates and what they are given" says what each of them has. A part that costs a question to the
//! database is asked for by whoever prints it, and by nobody else: see [`Drawing`].

use std::sync::Arc;

use laravel::view::minijinja::value::Value;

use crate::brief::Brief;
use crate::entry::Kind;
use crate::menus::MenuItem;
use crate::reading::Term;
use crate::term::TermKind;

use super::date::Date;
use super::definition::Chosen;
use super::drawing::Drawing;
use super::page::{Step, What, last_part};
use super::record::{Parts, Record, escaped, given, html, nothing, wrong};
use super::tree::item;
use super::words::{for_html, runs_from_the_right};

/// `site`.
pub(crate) struct Site(pub(crate) Arc<Drawing>);

impl Parts for Site {
    fn called(&self) -> &'static str {
        "`site`"
    }

    fn names(&self) -> Vec<&str> {
        vec![
            "title",
            "tagline",
            "logo",
            "url",
            "posts_url",
            "feed_url",
            "language",
            "direction",
            "year",
        ]
    }

    fn part(&self, name: &str) -> Option<Value> {
        let (drawing, facts) = (&self.0, &self.0.facts);

        Some(match name {
            "title" => drawing.site_title().into(),
            "tagline" => facts.settings.tagline.as_str().into(),
            "logo" => drawing.picture(facts.settings.logo),
            "url" => super::address::FRONT.into(),
            "posts_url" => facts.posts_url().map_or_else(nothing, Value::from),
            "feed_url" => super::address::FEED.into(),
            "language" => for_html(&facts.locale).into(),
            "direction" => if runs_from_the_right(&facts.locale) {
                "rtl"
            } else {
                "ltr"
            }
            .into(),
            "year" => facts.zone.local(facts.now).year().into(),
            _ => return None,
        })
    }

    fn printed(&self) -> String {
        self.0.site_title().to_owned()
    }
}

/// `here`.
pub(crate) struct Here(pub(crate) Arc<Drawing>);

impl Parts for Here {
    fn called(&self) -> &'static str {
        "`here`"
    }

    fn names(&self) -> Vec<&str> {
        vec!["kind", "title", "url", "classes", "breadcrumbs", "tree"]
    }

    fn part(&self, name: &str) -> Option<Value> {
        let drawing = &self.0;

        Some(match name {
            "kind" => drawing.page.kind().into(),
            "title" => drawing.title().into(),
            "url" => drawing.page.url.as_str().into(),
            "classes" => drawing.page.classes().into(),
            "breadcrumbs" => drawing
                .above()
                .into_iter()
                .map(|(title, url)| {
                    Record::of(
                        "a breadcrumb",
                        &*title,
                        [("title", title.as_str().into()), ("url", url.into())],
                    )
                })
                .collect(),
            "tree" => drawing.tree_here(),
            _ => return None,
        })
    }

    fn printed(&self) -> String {
        self.0.title()
    }
}

/// `menus`.
pub(crate) struct Menus(pub(crate) Arc<Drawing>);

impl Parts for Menus {
    fn called(&self) -> &'static str {
        "`menus`"
    }

    fn names(&self) -> Vec<&str> {
        self.0.facts.definition.menus.iter().map(|(name, _)| name).collect()
    }

    fn part(&self, name: &str) -> Option<Value> {
        let place = self.names().iter().position(|there| *there == name)?;
        if let Some(items) = self.0.menu(name) {
            return Some(as_items(&items));
        }

        // Until somebody has made a menu for it, the first place has the pages that stand under no other.
        Some(if place == 0 {
            self.0.pages_at_the_top()
        } else {
            Vec::<Value>::new().into()
        })
    }

    fn printed(&self) -> String {
        String::new()
    }
}

/// `theme`: what was chosen for each of its settings.
pub(crate) struct Settings(pub(crate) Arc<Drawing>);

impl Parts for Settings {
    fn called(&self) -> &'static str {
        "`theme`"
    }

    fn names(&self) -> Vec<&str> {
        self.0.facts.definition.settings.iter().map(|(name, _)| name).collect()
    }

    fn part(&self, name: &str) -> Option<Value> {
        let facts = &self.0.facts;
        let (_, setting) = facts.definition.settings.iter().find(|(there, _)| *there == name)?;

        Some(match setting.chosen(facts.settings.theme.get(name)) {
            Chosen::Text(text) | Chosen::Word(text) | Chosen::Color(text) => text.into(),
            Chosen::Lines(text) => html(in_lines(&text)),
            Chosen::Ticked(ticked) => ticked.into(),
            Chosen::Picture(id) => self.0.picture(id),
        })
    }

    fn printed(&self) -> String {
        self.0.facts.engine.theme.name(&self.0.facts.definition)
    }
}

/// `text` as HTML that shows its lines as they were typed.
fn in_lines(text: &str) -> String {
    let lines: Vec<String> = text.trim_end().lines().map(escaped).collect();

    lines.join("<br>\n")
}

/// An entry: the one that the page shows, or one of a list.
pub(crate) struct Entry {
    drawing: Arc<Drawing>,
    brief: Brief,
    url: String,
    /// Whether it is the page's own. Only that one has what is beside it, below it and in its text.
    is_shown: bool,
}

impl Entry {
    pub(crate) fn of(drawing: &Arc<Drawing>, brief: Brief, url: String, is_shown: bool) -> Value {
        given(Self {
            drawing: Arc::clone(drawing),
            brief,
            url,
            is_shown,
        })
    }
}

/// The parts of every entry.
const OF_EACH: [&str; 15] = [
    "author",
    "body",
    "categories",
    "date",
    "edit_url",
    "excerpt",
    "has_excerpt",
    "id",
    "image",
    "slug",
    "tags",
    "title",
    "type",
    "updated",
    "url",
];

/// The parts that only the entry of the page itself has.
const OF_THE_SHOWN: [&str; 4] = ["children", "headings", "next", "previous"];

impl Parts for Entry {
    fn called(&self) -> &'static str {
        if self.is_shown { "`entry`" } else { "an entry of a list" }
    }

    fn names(&self) -> Vec<&str> {
        let more: &[&str] = if self.is_shown { &OF_THE_SHOWN } else { &[] };

        OF_EACH.iter().chain(more).copied().collect()
    }

    fn part(&self, name: &str) -> Option<Value> {
        let (drawing, entry) = (&self.drawing, &self.brief);

        Some(match name {
            "title" => drawing.titled(&entry.title).into(),
            "url" => self.url.as_str().into(),
            "body" => drawing.body(entry.id).map_or_else(|| html(""), |body| body.html),
            "excerpt" => drawing.summary(entry).into(),
            "has_excerpt" => has_an_excerpt(entry).into(),
            "image" => drawing.picture(entry.featured_media),
            "date" => Date::of(drawing.facts.zone.local(entry.published_at), &drawing.facts.words),
            "updated" => Date::of(drawing.facts.zone.local(entry.updated_at), &drawing.facts.words),
            "author" => drawing.author(entry.author_id).map_or_else(nothing, Value::from),
            "categories" => drawing.terms_of(entry, TermKind::Category),
            "tags" => drawing.terms_of(entry, TermKind::Tag),
            "type" => entry.kind.name().into(),
            "slug" => last_part(&entry.public_slug).into(),
            "id" => entry.id.into(),
            "edit_url" => drawing.edit_url(entry).map_or_else(nothing, Value::from),
            "previous" if self.is_shown => drawing.beside(entry, Side::Before),
            "next" if self.is_shown => drawing.beside(entry, Side::Behind),
            "children" if self.is_shown => drawing.children(entry),
            "headings" if self.is_shown => drawing.headings(entry.id),
            _ if OF_THE_SHOWN.contains(&name) => wrong(format!(
                "an entry of a list has no `{name}`. Only `entry` has it, on the page of the entry itself"
            )),
            _ => return None,
        })
    }

    fn printed(&self) -> String {
        self.drawing.titled(&self.brief.title)
    }
}

/// Whether somebody has typed an excerpt for `entry`. Without one its first words stand for it.
pub(crate) fn has_an_excerpt(entry: &Brief) -> bool {
    !entry.excerpt.trim().is_empty()
}

/// Which of the two beside an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Before,
    Behind,
}

/// A category or a tag.
pub(crate) struct Filed {
    pub(crate) drawing: Arc<Drawing>,
    pub(crate) id: i64,
    pub(crate) kind: TermKind,
    pub(crate) name: String,
    pub(crate) slug: String,
    /// What it says about itself, where that was read with it.
    pub(crate) description: Option<String>,
    /// Those below it, where all categories are listed.
    pub(crate) children: Option<Value>,
}

impl Filed {
    pub(crate) fn of(drawing: &Arc<Drawing>, term: &Term) -> Self {
        Self {
            drawing: Arc::clone(drawing),
            id: term.id,
            kind: term.kind,
            name: term.name.clone(),
            slug: term.slug.clone(),
            description: Some(term.description.clone()),
            children: None,
        }
    }
}

impl Parts for Filed {
    fn called(&self) -> &'static str {
        "`term`"
    }

    fn names(&self) -> Vec<&str> {
        let mut names = vec!["name", "url", "description", "slug", "kind"];
        if self.children.is_some() {
            names.push("children");
        }

        names
    }

    fn part(&self, name: &str) -> Option<Value> {
        Some(match name {
            "name" => self.name.as_str().into(),
            "url" => self.drawing.url_of_term(self.kind, &self.slug).into(),
            "description" => match &self.description {
                Some(description) => description.as_str().into(),
                None => self.drawing.description(self.id).into(),
            },
            "slug" => self.slug.as_str().into(),
            "kind" => match self.kind {
                TermKind::Category => "category",
                TermKind::Tag => "tag",
            }
            .into(),
            "children" => return self.children.clone(),
            _ => return None,
        })
    }

    fn printed(&self) -> String {
        self.name.clone()
    }
}

/// `pagination`, for a page that has a list.
pub(crate) fn pagination(drawing: &Drawing, list: &str) -> Value {
    let Some(listed) = &drawing.page.list else {
        return nothing();
    };
    let url = |number: u64| super::address::page_of(list, number);
    let other = |number: Option<u64>| number.map_or_else(nothing, |number| url(number).into());
    let pages: Value = listed
        .steps()
        .into_iter()
        .map(|step| {
            let (number, address, gap) = match step {
                Step::Page(number) => (number.into(), url(number).into(), false),
                Step::Gap => (nothing(), nothing(), true),
            };
            Record::of(
                "a page of a list",
                number.to_string(),
                [
                    ("current", (number == Value::from(listed.number)).into()),
                    ("number", number),
                    ("url", address),
                    ("gap", gap.into()),
                ],
            )
        })
        .collect();

    Record::of(
        "`pagination`",
        listed.number.to_string(),
        [
            ("current", listed.number.into()),
            ("last", listed.last.into()),
            ("total", listed.total.into()),
            (
                "previous",
                other(listed.number.checked_sub(1).filter(|number| *number > 0)),
            ),
            (
                "next",
                other((listed.number < listed.last).then_some(listed.number + 1)),
            ),
            ("pages", pages),
        ],
    )
}

/// The items of a menu that somebody has made, each with those below it.
fn as_items(items: &[MenuItem]) -> Value {
    items
        .iter()
        .map(|of| {
            let marks = (of.current, of.active);

            item(&of.title, &of.url, marks, of.new_tab, as_items(&of.children))
        })
        .collect()
}

/// A page as an item of a menu that leads to it: whether it is the one shown, or stands above it.
pub(crate) fn a_page(drawing: &Drawing, (id, title, url): (i64, &str, &str), above: &[i64]) -> Value {
    let shown = drawing
        .page
        .entry
        .as_ref()
        .filter(|entry| entry.brief.kind == Kind::Page);
    let is_shown = shown.is_some_and(|entry| entry.brief.id == id);
    // The page that was chosen for the posts is the list of them.
    let is_the_posts =
        matches!(drawing.page.what, What::Posts) && drawing.facts.posts.as_ref().is_some_and(|posts| posts.id == id);
    let current = is_shown || is_the_posts;

    item(
        title,
        url,
        (current, current || above.contains(&id)),
        false,
        Vec::<Value>::new().into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_of_several_lines_keeps_them_and_nothing_in_it_is_a_tag() {
        assert_eq!(
            in_lines("12 Mill Lane\nExeter\r\n<b>x</b>\n\n"),
            "12 Mill Lane<br>\nExeter<br>\n&lt;b&gt;x&lt;/b&gt;"
        );
        assert_eq!(in_lines(""), "");
    }
}

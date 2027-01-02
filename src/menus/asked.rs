//! What the screen sends of a menu, read and judged before the database is asked for anything.

use std::collections::BTreeMap;

use laravel::validation::InvalidInput;

use crate::filing::says_something;

use super::item::Leads;
use super::link;
use super::outline::{MOST_ITEMS, MOST_LEVELS, without};

/// The most characters a menu's name has, and what an item is called: the tables hold no more.
const LONGEST: usize = 200;

/// A menu, as the screen sends it, and a program hands it over.
#[laravel::input]
pub(super) struct Sent {
    /// Nothing for a menu that isn't there yet.
    pub(super) id: Option<i64>,
    /// How often the menu had been saved when the page was opened.
    pub(super) version: Option<i64>,
    pub(super) name: Option<String>,
    pub(super) items: Option<Vec<SentItem>>,
    pub(super) places: Option<BTreeMap<String, SentPlace>>,
}

#[laravel::input]
pub(super) struct SentItem {
    pub(super) leads_to: Option<String>,
    pub(super) id: Option<i64>,
    /// The type whose list it leads to, by its key.
    pub(super) of: Option<String>,
    pub(super) address: Option<String>,
    /// What it is called. Nothing where that is the title of what it leads to.
    pub(super) words: Option<String>,
    pub(super) new_tab: Option<bool>,
    /// How many items stand above it.
    pub(super) level: Option<u16>,
}

#[laravel::input]
pub(super) struct SentPlace {
    /// The menu that the page says is shown there.
    pub(super) shown: Option<i64>,
    /// Whether this one is to be.
    pub(super) ticked: Option<bool>,
}

/// A menu as somebody wants it to be.
#[derive(Debug, Clone)]
pub(super) struct Asked {
    /// The menu that is there already. `None` for a new one.
    pub(super) menu: Option<Known>,
    pub(super) name: String,
    pub(super) items: Vec<Wanted>,
    /// The places that are to show this menu or to show it no longer, by their names.
    pub(super) places: BTreeMap<String, Tick>,
}

/// A menu as it was when somebody's page was drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Known {
    pub(super) id: i64,
    /// How often it had been saved.
    pub(super) version: i64,
}

/// An item that somebody wants in a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    /// What it leads to. `None` for something that this version doesn't know.
    pub(super) leads: Option<Leads>,
    pub(super) words: Option<String>,
    pub(super) new_tab: bool,
    pub(super) level: usize,
}

/// A place whose menu somebody wants to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Tick {
    /// The menu that was shown there when the page was drawn.
    pub(super) shown: Option<i64>,
    /// Whether the menu is to be shown there, or to be shown there no longer.
    pub(super) ticked: bool,
}

impl Asked {
    /// # Errors
    ///
    /// What can't be kept so, each in words beside the field it was typed into.
    pub(super) fn of(sent: Sent) -> Result<Self, InvalidInput> {
        let mut wrong = InvalidInput::new();
        let menu = sent.id.map(|id| Known {
            id,
            version: sent.version.unwrap_or_default(),
        });
        let name = in_one_line(&sent.name.unwrap_or_default());
        if !says_something(&name) {
            wrong.add("name", "Give this menu a name.");
        } else if name.chars().count() > LONGEST {
            wrong.add("name", "A name has 200 characters at most.");
        }
        let sent_items = sent.items.unwrap_or_default();
        if sent_items.len() > MOST_ITEMS {
            let more = sent_items.len() - MOST_ITEMS;
            wrong.add(
                "items",
                format!("A menu has {MOST_ITEMS} items at most. Take {more} out and save it again."),
            );
            // What else is wrong with them would be an endless list.
            return Err(wrong);
        }
        let levels: Vec<usize> = sent_items
            .iter()
            .map(|item| item.level.unwrap_or_default().into())
            .collect();
        let items = (0..)
            .zip(sent_items)
            // None is left out, and so an item stands at most one level below the one above it.
            .zip(without(&levels, |_| true))
            .map(|((position, item), level)| Wanted::of(item, position, level, &mut wrong))
            .collect();
        if !wrong.is_empty() {
            return Err(wrong);
        }
        let of_this_menu = |place: &SentPlace| menu.is_some_and(|menu| place.shown == Some(menu.id));
        let places = sent
            .places
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, place)| place.ticked.unwrap_or_default() != of_this_menu(place))
            .map(|(name, place)| {
                let tick = Tick {
                    shown: place.shown,
                    ticked: place.ticked.unwrap_or_default(),
                };

                (name, tick)
            })
            .collect();

        Ok(Self {
            menu,
            name,
            items,
            places,
        })
    }
}

impl Wanted {
    fn of(sent: SentItem, position: usize, level: usize, wrong: &mut InvalidInput) -> Self {
        let mut is_wrong = |field: &str, why: &str| {
            wrong.add(format!("items.{position}.{field}"), why);
        };
        if level >= MOST_LEVELS {
            is_wrong(
                "level",
                "A menu has five levels at most. Move this item up by one level.",
            );
        }
        let words = in_one_line(&sent.words.unwrap_or_default());
        let words = Some(words).filter(|words| says_something(words));
        if words.as_ref().is_some_and(|words| words.chars().count() > LONGEST) {
            is_wrong("words", "What an item is called has 200 characters at most.");
        }
        let mut leads = Leads::stored(&sent.leads_to.unwrap_or_default(), sent.id, sent.of, sent.address);
        if let Some(Leads::Link(address)) = &mut leads {
            match link::kept(address) {
                Ok(kept) => *address = kept,
                Err(why) => is_wrong("address", &why),
            }
            if words.is_none() {
                is_wrong("words", "Type what this item is called.");
            }
        }
        let leads_nowhere = matches!(&leads, Some(Leads::Link(address)) if address.is_empty());

        Self {
            leads,
            words,
            new_tab: sent.new_tab.unwrap_or_default() && !leads_nowhere,
            level,
        }
    }
}

/// `typed` in one line: with a space where a line ends, and without what shows nothing and turns the letters behind it around.
/// A space that holds two words together stays, as in "Qui sommes-nous ?".
fn in_one_line(typed: &str) -> String {
    let mut line = String::with_capacity(typed.len());
    for character in typed.chars() {
        match character {
            ' ' | '\t'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                if !line.ends_with(' ') {
                    line.push(' ');
                }
            }
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | char::REPLACEMENT_CHARACTER => {}
            character if character.is_control() => {}
            character => line.push(character),
        }
    }

    line.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn asked(sent: Value) -> Result<Asked, Value> {
        let sent: Sent = serde_json::from_value(sent).unwrap();

        Asked::of(sent).map_err(|wrong| json!(wrong.errors()))
    }

    fn with(items: Value) -> Result<Vec<Wanted>, Value> {
        asked(json!({ "name": "Main", "items": items })).map(|asked| asked.items)
    }

    #[test]
    fn a_menu_is_read_as_it_was_sent() {
        let asked = asked(json!({
            "id": 7,
            "version": 3,
            "name": "  Main\tmenu ",
            "items": [
                { "leads_to": "entry", "id": 12 },
                { "leads_to": "link", "address": " HTTPS://example.org/a b ", "words": "Out", "new_tab": true, "level": 1 },
                { "leads_to": "link", "words": "More", "new_tab": true },
                { "leads_to": "list", "of": "docs", "words": " \u{200b} " },
                { "leads_to": "elsewhere" },
            ],
            "places": {
                "top": { "ticked": true },
                "foot": { "shown": 7 },
                "side": { "shown": 7, "ticked": true },
                "other": { "shown": 9, "ticked": false },
            },
        }))
        .unwrap();

        assert_eq!(asked.menu, Some(Known { id: 7, version: 3 }));
        assert_eq!(asked.name, "Main menu");
        let item = |leads, words: Option<&str>, new_tab, level| Wanted {
            leads,
            words: words.map(str::to_owned),
            new_tab,
            level,
        };
        assert_eq!(
            asked.items,
            [
                item(Some(Leads::Entry(12)), None, false, 0),
                item(
                    Some(Leads::Link("https://example.org/a%20b".to_owned())),
                    Some("Out"),
                    true,
                    1
                ),
                // What leads nowhere opens nothing.
                item(Some(Leads::Link(String::new())), Some("More"), false, 0),
                item(Some(Leads::List("docs".to_owned())), None, false, 0),
                item(None, None, false, 0),
            ]
        );
        // What stays as it is isn't among them.
        let ticks: Vec<(&str, Tick)> = asked.places.iter().map(|(name, tick)| (&**name, *tick)).collect();
        assert_eq!(
            ticks,
            [
                (
                    "foot",
                    Tick {
                        shown: Some(7),
                        ticked: false
                    }
                ),
                (
                    "top",
                    Tick {
                        shown: None,
                        ticked: true
                    }
                ),
            ]
        );
    }

    #[test]
    fn what_is_wrong_is_said_beside_the_field_it_was_typed_into() {
        let long = "é".repeat(LONGEST);
        for (sent, wrong) in [
            (json!({}), json!({ "name": ["Give this menu a name."] })),
            (
                json!({ "name": "\u{200b} \u{2800}" }),
                json!({ "name": ["Give this menu a name."] }),
            ),
            (
                json!({ "name": format!("{long}é") }),
                json!({ "name": ["A name has 200 characters at most."] }),
            ),
            (
                json!({ "name": "Main", "items": [
                    { "leads_to": "front", "words": format!("{long}é") },
                    { "leads_to": "link", "address": "javascript:alert(1)", "words": "Out" },
                    { "leads_to": "link", "address": "/about" },
                    { "leads_to": "link" },
                ] }),
                json!({
                    "items.0.words": ["What an item is called has 200 characters at most."],
                    "items.1.address": ["An address begins with https://, http://, mailto: or tel:, and one on this site with /, # or ?."],
                    "items.2.words": ["Type what this item is called."],
                    "items.3.words": ["Type what this item is called."],
                }),
            ),
        ] {
            assert_eq!(asked(sent.clone()).unwrap_err(), wrong, "{sent}");
        }
        assert!(asked(json!({ "name": long, "items": [{ "leads_to": "front", "words": long }] })).is_ok());
    }

    #[test]
    fn a_menu_has_two_hundred_items_on_five_levels_at_most() {
        let items = |many: usize| vec![json!({ "leads_to": "link", "words": "a" }); many];
        assert_eq!(with(json!(items(MOST_ITEMS))).unwrap().len(), MOST_ITEMS);
        assert_eq!(
            with(json!(items(MOST_ITEMS + 2))).unwrap_err(),
            json!({ "items": ["A menu has 200 items at most. Take 2 out and save it again."] })
        );

        let at = |levels: &[u16]| {
            let item = |level: &u16| json!({ "leads_to": "front", "level": level });
            with(levels.iter().map(item).collect()).map(|items| items.iter().map(|item| item.level).collect::<Vec<_>>())
        };
        assert_eq!(at(&[0, 1, 2, 3, 4, 0]).unwrap(), [0, 1, 2, 3, 4, 0]);
        // A level that was left out is none.
        assert_eq!(at(&[3, 9, 9, 1]).unwrap(), [0, 1, 1, 0]);
        assert_eq!(
            at(&[0, 1, 2, 3, 4, 5]).unwrap_err(),
            json!({ "items.5.level": ["A menu has five levels at most. Move this item up by one level."] })
        );
    }

    #[test]
    fn what_was_pasted_is_one_line_and_says_what_it_shows() {
        for (typed, line) in [
            ("a\r\n b\u{2028}c", "a b c"),
            ("a\u{0}b\u{7f}", "ab"),
            ("\u{202e}abc\u{202c} \u{2066}d\u{2069}", "abc d"),
            ("Qui sommes-nous\u{a0}?", "Qui sommes-nous\u{a0}?"),
            // A mark that is a part of writing Hebrew stays.
            ("\u{5d0}\u{200f}!", "\u{5d0}\u{200f}!"),
            ("\u{1f468}\u{200d}\u{1f469}", "\u{1f468}\u{200d}\u{1f469}"),
        ] {
            assert_eq!(in_one_line(typed), line, "{typed:?}");
        }
    }
}

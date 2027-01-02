//! What a theme says of itself in its `theme.json`: its name, the places of its menus, its templates for pages and its
//! settings.
//!
//! Whoever writes one knows HTML and may never have read a message of a program. So a mistake is named with its line, and with
//! what can stand there.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// The most characters a name of a menu or of a setting has.
const LONGEST: usize = 40;

/// What a name is, for whoever wrote one that is none.
const A_NAME: &str = "a small letter, then small letters, digits and `_`, 40 characters at most";

/// What a word of a choice is.
const A_WORD: &str = "letters, digits, `-` and `_`, 40 characters at most";

/// All that a `theme.json` says. A theme without one has none of it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default, bound(deserialize = "S: Deserialize<'de>"))]
pub(crate) struct Definition<S = Setting> {
    /// What the theme is called. The name of its folder, where it doesn't say.
    pub(crate) name: Option<String>,
    /// What stands above its settings.
    pub(crate) description: Option<String>,
    /// The places a menu can have, each with what people call it.
    pub(crate) menus: InOrder<Name, String>,
    /// The templates that can be chosen for a page, each with what people call it.
    pub(crate) templates: InOrder<Template, String>,
    /// What can be set for the site.
    pub(crate) settings: InOrder<Name, S>,
}

impl<S> Default for Definition<S> {
    fn default() -> Self {
        Self {
            name: None,
            description: None,
            menus: InOrder::default(),
            templates: InOrder::default(),
            settings: InOrder::default(),
        }
    }
}

/// What stands between two braces, in the order it is written in, and with no name twice.
#[derive(Debug, Clone)]
pub(crate) struct InOrder<K, V>(Vec<(K, V)>);

impl<K, V> Default for InOrder<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: AsRef<str>, V> InOrder<K, V> {
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
        self.0.iter().map(|(name, value)| (name.as_ref(), value))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.iter().any(|(there, _)| there == name)
    }
}

impl<'de, K, V> Deserialize<'de> for InOrder<K, V>
where
    K: Deserialize<'de> + AsRef<str>,
    V: Deserialize<'de>,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reads<K, V>(PhantomData<(K, V)>);

        impl<'de, K, V> Visitor<'de> for Reads<K, V>
        where
            K: Deserialize<'de> + AsRef<str>,
            V: Deserialize<'de>,
        {
            type Value = InOrder<K, V>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("names with what belongs to each, between `{` and `}`")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut read = InOrder::default();
                while let Some(name) = map.next_key::<K>()? {
                    if read.has(name.as_ref()) {
                        return Err(A::Error::custom(format_args!("`{}` stands here twice", name.as_ref())));
                    }
                    let value = map.next_value()?;
                    read.0.push((name, value));
                }

                Ok(read)
            }
        }

        deserializer.deserialize_map(Reads(PhantomData))
    }
}

/// The name of a menu's place or of a setting, by which the templates find it.
#[derive(Debug, Clone)]
pub(crate) struct Name(String);

/// The file name of a template.
#[derive(Debug, Clone)]
pub(crate) struct Template(String);

/// A word that stands for one of several choices.
#[derive(Debug, Clone)]
pub(crate) struct Word(String);

/// A text that `$rule` holds for, or what a right one is.
macro_rules! text_by_a_rule {
    ($type:ident, $rule:expr, $says:expr) => {
        impl AsRef<str> for $type {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let written = String::deserialize(deserializer)?;
                let rule: fn(&str) -> bool = $rule;
                if !rule(&written) {
                    return Err(D::Error::custom(format_args!(
                        "`{}` is {}",
                        written.escape_debug(),
                        $says
                    )));
                }

                Ok(Self(written))
            }
        }
    };
}

text_by_a_rule!(
    Name,
    |written| {
        written.len() <= LONGEST
            && written.starts_with(|first: char| first.is_ascii_lowercase())
            && written
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    },
    format_args!("no name, which is {A_NAME}")
);
text_by_a_rule!(
    Word,
    |written| {
        (1..=LONGEST).contains(&written.len())
            && written
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    },
    format_args!("no word for a choice, which is {A_WORD}. What people read stands on the right")
);
text_by_a_rule!(
    Template,
    |written| written.ends_with(".html") && super::theme::is_plain(written),
    "no template. Write the name of a file of the theme, such as `wide.html`"
);

/// One setting of a theme.
#[derive(Debug, Clone)]
pub(crate) struct Setting {
    pub(crate) label: String,
    pub(crate) help: Option<String>,
    pub(crate) kind: SettingKind,
}

/// What a setting is, each with what it is until somebody has chosen.
#[derive(Debug, Clone)]
pub(crate) enum SettingKind {
    Text(String),
    Textarea(String),
    Select {
        choices: InOrder<Word, String>,
        default: String,
    },
    Checkbox(bool),
    Color(String),
    Image,
}

/// A setting as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    r#type: Type,
    label: String,
    help: Option<String>,
    default: Option<Value>,
    choices: Option<InOrder<Word, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Type {
    Text,
    Textarea,
    Select,
    Checkbox,
    Color,
    Image,
}

impl TryFrom<Written> for Setting {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let Written {
            r#type,
            label,
            help,
            default,
            choices,
        } = written;
        if label.trim().is_empty() {
            return Err("the `label` of this setting is empty. It is what people read beside it".to_owned());
        }
        if choices.is_some() && r#type != Type::Select {
            return Err(format!(
                "only a setting of the type `select` has `choices`, and `{label}` is another"
            ));
        }
        let text = |default: Option<Value>| match default {
            None => Ok(String::new()),
            Some(Value::String(text)) => Ok(text),
            Some(other) => Err(format!(
                "the `default` of `{label}` is {other}, and it is a text: write it between quotes, as in `\"{other}\"`"
            )),
        };
        let kind = match r#type {
            Type::Text => SettingKind::Text(text(default)?),
            Type::Textarea => SettingKind::Textarea(text(default)?),
            Type::Checkbox => SettingKind::Checkbox(match default {
                None => false,
                Some(Value::Bool(ticked)) => ticked,
                Some(other) => {
                    return Err(format!(
                        "the `default` of `{label}` is {other}, and it is a tick: write `true` or `false`, without quotes"
                    ));
                }
            }),
            Type::Color => match text(default)? {
                none if none.is_empty() => {
                    return Err(format!(
                        "the colour `{label}` has no `default`: write one, such as `\"#2f6f4f\"`"
                    ));
                }
                color => SettingKind::Color(a_color(&color).ok_or_else(|| {
                    format!(
                        "the `default` of `{label}` is `{}`, which is no colour. Write a `#` and six digits, such as \
                         `#2f6f4f`",
                        color.escape_debug()
                    )
                })?),
            },
            Type::Image if default.is_some() => {
                return Err(format!(
                    "the picture `{label}` has a `default`, and it can have none: pictures come from the site's library. \
                     Leave the line out, and write what is shown without one in the template"
                ));
            }
            Type::Image => SettingKind::Image,
            Type::Select => {
                let choices = choices.unwrap_or_default();
                let Some((first, _)) = choices.iter().next() else {
                    return Err(format!(
                        "`{label}` has no `choices`, such as `{{ \"left\": \"On the left\" }}`"
                    ));
                };
                let default = match text(default)? {
                    none if none.is_empty() => first.to_owned(),
                    chosen if choices.has(&chosen) => chosen,
                    other => {
                        return Err(format!(
                            "the `default` of `{label}` is `{}`, which isn't one of its choices: {}",
                            other.escape_debug(),
                            listed(choices.iter().map(|(word, _)| word))
                        ));
                    }
                };
                SettingKind::Select { choices, default }
            }
        };

        Ok(Self { label, help, kind })
    }
}

/// `names` as a sentence has them: `` `one`, `two` ``.
pub(crate) fn listed<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let names: Vec<String> = names.into_iter().map(|name| format!("`{name}`")).collect();

    names.join(", ")
}

/// `written` as a colour: a `#` and six digits, in small letters. Nothing else is one, since it goes into a style sheet.
pub(crate) fn a_color(written: &str) -> Option<String> {
    let digits = written.strip_prefix('#')?;

    (digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())).then(|| written.to_ascii_lowercase())
}

/// What a setting is for the site, from what was chosen for it or from the theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Chosen {
    Text(String),
    /// A text whose lines are kept.
    Lines(String),
    Word(String),
    Ticked(bool),
    Color(String),
    /// The id of a picture in the site's library.
    Picture(Option<i64>),
}

impl Setting {
    /// What it is until somebody has chosen, as its field on the settings screen has it.
    pub(crate) fn initial(&self) -> String {
        match &self.kind {
            SettingKind::Text(default) | SettingKind::Textarea(default) | SettingKind::Color(default) => {
                default.clone()
            }
            SettingKind::Select { default, .. } => default.clone(),
            SettingKind::Checkbox(ticked) => if *ticked { "1" } else { "" }.to_owned(),
            SettingKind::Image => String::new(),
        }
    }

    /// `stored`, where it is one of what this setting can be: it may have been chosen for another theme's setting of the name.
    pub(crate) fn fitting(&self, stored: &str) -> Option<String> {
        match &self.kind {
            SettingKind::Text(_) | SettingKind::Textarea(_) => Some(stored.to_owned()),
            SettingKind::Select { choices, .. } => choices.has(stored).then(|| stored.to_owned()),
            SettingKind::Checkbox(_) => ["", "1"].contains(&stored).then(|| stored.to_owned()),
            SettingKind::Color(_) => a_color(stored),
            // None at all is a choice too.
            SettingKind::Image if stored.is_empty() => Some(String::new()),
            SettingKind::Image => stored.parse::<i64>().ok().map(|id| id.to_string()),
        }
    }

    /// What this setting is, where `stored` was chosen for it. What doesn't fit it, such as a choice that is no longer there,
    /// counts as not chosen.
    pub(crate) fn chosen(&self, stored: Option<&String>) -> Chosen {
        let chosen = stored
            .and_then(|stored| self.fitting(stored))
            .unwrap_or_else(|| self.initial());

        match &self.kind {
            SettingKind::Text(_) => Chosen::Text(chosen),
            SettingKind::Textarea(_) => Chosen::Lines(chosen),
            SettingKind::Select { .. } => Chosen::Word(chosen),
            SettingKind::Checkbox(_) => Chosen::Ticked(!chosen.is_empty()),
            SettingKind::Color(_) => Chosen::Color(chosen),
            SettingKind::Image => Chosen::Picture(chosen.parse().ok()),
        }
    }
}

impl Definition {
    /// What `written`, the content of a `theme.json`, says.
    ///
    /// # Errors
    ///
    /// The line of what is wrong, and what can stand there.
    pub(crate) fn read(written: &[u8]) -> Result<Self, Mistake> {
        // What some editors put in front of a file.
        let written = written.strip_prefix(b"\xef\xbb\xbf").unwrap_or(written);
        let Definition::<Written> {
            name,
            description,
            menus,
            templates,
            settings,
        } = serde_json::from_slice(written).map_err(|error| Mistake::of(&error))?;
        let mut judged = InOrder::default();
        for (name, setting) in settings.0 {
            let setting = Setting::try_from(setting).map_err(|says| Mistake {
                line: line_of(&String::from_utf8_lossy(written), name.as_ref()),
                says,
            })?;
            judged.0.push((name, setting));
        }

        Ok(Self {
            name,
            description,
            menus,
            templates,
            settings: judged,
        })
    }

    /// What each setting is for the site, by its name.
    pub(crate) fn chosen(&self, stored: &BTreeMap<String, String>) -> Vec<(&str, Chosen)> {
        self.settings
            .iter()
            .map(|(name, setting)| (name, setting.chosen(stored.get(name))))
            .collect()
    }
}

/// The line on which the setting `name` begins in `written`.
fn line_of(written: &str, name: &str) -> usize {
    // A name and a `:` behind it. In the same words a text has no `:` there.
    let key = |from: usize, key: &str| {
        let quoted = format!("\"{key}\"");
        let places = written[from..].match_indices(&quoted);
        let mut keys = places.filter(|(at, _)| written[from + at + quoted.len()..].trim_start().starts_with(':'));

        keys.next().map(|(at, _)| from + at)
    };
    let settings = key(0, "settings").unwrap_or(0);
    let at = key(settings, name).unwrap_or(settings);

    written[..at].matches('\n').count() + 1
}

/// What is wrong with a `theme.json`, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mistake {
    pub(crate) line: usize,
    pub(crate) says: String,
}

impl Mistake {
    fn of(error: &serde_json::Error) -> Self {
        let whole = error.to_string();
        // The line stands in front, as in every other message about a file of a theme.
        let says = match whole.rsplit_once(" at line ") {
            Some((says, _)) => says.to_owned(),
            None => whole,
        };
        let says = match error.classify() {
            serde_json::error::Category::Syntax | serde_json::error::Category::Eof => {
                format!("{says}. Is there a comma or a quote too many or too few, here or in the line above?")
            }
            _ => says,
        };

        Self {
            line: error.line(),
            says,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mistake(written: &str) -> Mistake {
        Definition::read(written.as_bytes()).expect_err(written)
    }

    #[test]
    fn a_theme_says_what_it_has_in_its_order() {
        let read = Definition::read(
            br##"{
                "name": "Aurora",
                "menus": { "top": "Top of the page", "foot": "Foot" },
                "templates": { "wide.html": "Full width", "parts/plain.html": "Plain" },
                "settings": {
                    "phone": { "type": "text", "label": "Phone" },
                    "address": { "type": "textarea", "label": "Address", "default": "12 Mill Lane\nExeter" },
                    "letters": { "type": "select", "label": "Letters", "choices": { "serif": "As in a book", "2": "Two" } },
                    "show_author": { "type": "checkbox", "label": "Author", "default": true, "help": "Below the title." },
                    "accent": { "type": "color", "label": "Accent", "default": "#7A3B12" },
                    "banner": { "type": "image", "label": "Banner" }
                }
            }"##,
        )
        .unwrap();
        let names = |names: Vec<(&str, Chosen)>| names.into_iter().map(|(name, _)| name.to_owned()).collect::<Vec<_>>();
        let nothing = BTreeMap::new();

        assert_eq!(read.name.as_deref(), Some("Aurora"));
        assert_eq!(
            read.menus.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            ["top", "foot"]
        );
        assert!(read.templates.has("wide.html") && !read.templates.has("narrow.html"));
        assert_eq!(
            names(read.chosen(&nothing)),
            ["phone", "address", "letters", "show_author", "accent", "banner"]
        );
        assert_eq!(
            read.chosen(&nothing)
                .into_iter()
                .map(|(_, chosen)| chosen)
                .collect::<Vec<_>>(),
            [
                Chosen::Text(String::new()),
                Chosen::Lines("12 Mill Lane\nExeter".to_owned()),
                Chosen::Word("serif".to_owned()),
                Chosen::Ticked(true),
                Chosen::Color("#7a3b12".to_owned()),
                Chosen::Picture(None),
            ]
        );
    }

    #[test]
    fn a_theme_that_says_nothing_has_nothing() {
        let read = Definition::read(b"{}").unwrap();

        assert!(read.menus.is_empty() && read.templates.is_empty() && read.settings.is_empty());
        assert!(
            Definition::read("\u{feff}{}".as_bytes()).is_ok(),
            "as some editors write a file"
        );
    }

    #[test]
    fn what_was_chosen_counts_while_it_fits() {
        let read = Definition::read(
            br##"{ "settings": {
                "phone": { "type": "text", "label": "P", "default": "none" },
                "letters": { "type": "select", "label": "L", "choices": { "plain": "P", "serif": "S" } },
                "author": { "type": "checkbox", "label": "A", "default": true },
                "accent": { "type": "color", "label": "C", "default": "#000000" },
                "banner": { "type": "image", "label": "B" }
            } }"##,
        )
        .unwrap();
        let chosen = |phone: &str, letters: &str, author: &str, accent: &str, banner: &str| {
            let stored = [
                ("phone", phone),
                ("letters", letters),
                ("author", author),
                ("accent", accent),
                ("banner", banner),
                ("of_another_theme", "kept"),
            ];
            let stored = stored.map(|(name, value)| (name.to_owned(), value.to_owned())).into();

            read.chosen(&stored)
                .into_iter()
                .map(|(_, chosen)| chosen)
                .collect::<Vec<_>>()
        };

        assert_eq!(
            chosen("", "serif", "", "#FFFFFF", "17"),
            [
                Chosen::Text(String::new()),
                Chosen::Word("serif".to_owned()),
                Chosen::Ticked(false),
                Chosen::Color("#ffffff".to_owned()),
                Chosen::Picture(Some(17)),
            ]
        );
        // A choice that was taken away, a colour that is none, a picture that is no number: as if nobody had chosen.
        assert_eq!(
            chosen("x", "slab", "yes", "red;}body{display:none", "logo.png"),
            [
                Chosen::Text("x".to_owned()),
                Chosen::Word("plain".to_owned()),
                Chosen::Ticked(true),
                Chosen::Color("#000000".to_owned()),
                Chosen::Picture(None),
            ]
        );
    }

    #[test]
    fn a_mistake_is_named_with_its_line_and_what_can_stand_there() {
        for (written, line, says) in [
            (
                "{\n  \"name\": \"A\"\n  \"menus\": {}\n}",
                3,
                "a comma or a quote too many or too few",
            ),
            (
                "{\n  \"nmae\": \"A\"\n}",
                2,
                "unknown field `nmae`, expected one of `name`, `description`, `menus`",
            ),
            (
                "{\n  \"menus\": {\n    \"Top\": \"T\"\n  }\n}",
                3,
                "`Top` is no name, which is a small letter",
            ),
            (
                "{\n  \"menus\": {\n    \"top\": \"T\",\n    \"top\": \"U\"\n  }\n}",
                4,
                "`top` stands here twice",
            ),
            (
                "{\n  \"templates\": {\n    \"wide\": \"Wide\"\n  }\n}",
                3,
                "Write the name of a file of the theme",
            ),
            (
                "{\n  \"templates\": {\n    \"../a.html\": \"A\"\n  }\n}",
                3,
                "Write the name of a file of the theme",
            ),
            ("{\n  \"menus\": []\n}", 2, "expected names with what belongs to each"),
        ] {
            let mistake = mistake(written);
            assert_eq!(mistake.line, line, "{written}: {mistake:?}");
            assert!(mistake.says.contains(says), "{written}: {mistake:?}");
            assert!(!mistake.says.contains("at line"), "the line is said once: {mistake:?}");
        }
    }

    #[test]
    fn a_setting_that_is_wrong_says_what_to_write() {
        for (setting, says) in [
            (r#"{ "label": "A" }"#, "missing field `type`"),
            (r#"{ "type": "text" }"#, "missing field `label`"),
            (
                r#"{ "type": "text", "label": " " }"#,
                "the `label` of this setting is empty",
            ),
            (
                r#"{ "type": "colour", "label": "A" }"#,
                "unknown variant `colour`, expected one of `text`, `textarea`, `select`, `checkbox`, `color`, `image`",
            ),
            (
                r#"{ "type": "text", "label": "A", "default": 7 }"#,
                r#"write it between quotes, as in `"7"`"#,
            ),
            (
                r#"{ "type": "checkbox", "label": "A", "default": "yes" }"#,
                "write `true` or `false`",
            ),
            (r#"{ "type": "color", "label": "A" }"#, "has no `default`"),
            (
                r#"{ "type": "color", "label": "A", "default": "red" }"#,
                "Write a `#` and six digits",
            ),
            (
                r#"{ "type": "image", "label": "A", "default": "a.png" }"#,
                "pictures come from the site's library",
            ),
            (r#"{ "type": "select", "label": "A" }"#, "has no `choices`"),
            (
                r#"{ "type": "select", "label": "A", "choices": { "b": "B", "c": "C" }, "default": "d" }"#,
                "which isn't one of its choices: `b`, `c`",
            ),
            (
                r#"{ "type": "select", "label": "A", "choices": { "on the left": "L" } }"#,
                "is no word for a choice",
            ),
            (
                r#"{ "type": "text", "label": "A", "choices": { "b": "B" } }"#,
                "only a setting of the type `select`",
            ),
            (
                r#"{ "type": "text", "label": "A", "placeholder": "x" }"#,
                "unknown field `placeholder`",
            ),
        ] {
            let mistake = mistake(&format!("{{\n\"settings\": {{\n\"one\": {setting}\n}}\n}}"));
            assert_eq!(mistake.line, 3, "{setting}: {mistake:?}");
            assert!(mistake.says.contains(says), "{setting}: {mistake:?}");
        }
    }
}

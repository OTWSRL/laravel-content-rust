//! The words of a theme in the language of the site.
//!
//! A word is looked up in the application's own translations first, so that a site can say anything its own way, and then in
//! the theme's folder `lang`. What neither has stays as it is written in the template.

use std::borrow::Cow;
use std::collections::HashMap;

use fixed_decimal::Decimal;
use icu_plurals::{PluralCategory, PluralRules};
use serde_json::Value;

use super::theme::Files;

/// The theme's words in the language that is spoken now.
#[derive(Debug, Default)]
pub(crate) struct Words {
    /// From the nearest language to the farthest: Brazilian Portuguese, then Portuguese.
    own: Vec<Spoken>,
}

/// The words of one file, and the language it is in.
#[derive(Debug)]
struct Spoken {
    language: String,
    words: HashMap<String, Value>,
}

impl Words {
    /// The words of `files` in the language `locale`.
    ///
    /// # Errors
    ///
    /// Which file isn't JSON, and where.
    pub(crate) fn of(files: &Files, locale: &str) -> Result<Self, String> {
        let mut own = Vec::new();
        for language in languages(locale) {
            // Both ways of writing one are around: `pt-BR.json`, `pt_BR.json`.
            let names = [language.replace('_', "-"), language.clone()];
            let spelled = if names[0] == names[1] { &names[..1] } else { &names[..] };
            for name in spelled {
                let path = format!("lang/{name}.json");
                if let Some(read) = files.read(&path) {
                    let words = serde_json::from_slice(&read).map_err(|error| {
                        format!("the theme's `{path}`: {error}. It has words on the left and on the right")
                    })?;
                    own.push(Spoken {
                        language: language.clone(),
                        words,
                    });
                }
            }
        }

        Ok(Self { own })
    }

    /// `text` in the language of the site.
    pub(crate) fn text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let said = laravel::lang::get!(text);
        if said != text {
            return Cow::Owned(said);
        }

        self.own
            .iter()
            .find_map(|spoken| match spoken.words.get(text)? {
                Value::String(said) => Some(said.as_str()),
                Value::Object(forms) => forms.get("other")?.as_str(),
                _ => None,
            })
            .filter(|said| !said.is_empty())
            .map_or(Cow::Borrowed(text), |said| Cow::Owned(said.to_owned()))
    }

    /// The form for `count` of `many`, or `one` where it is one. The number stands where the text says `:count`.
    pub(crate) fn counted(&self, count: &str, one: &str, many: &str) -> String {
        let here = |text: &str| text.replace(":count", count);
        let usual = here(if count == "1" { one } else { many });
        let said = laravel::lang::choice!(count, one, many);
        if said != usual {
            return said;
        }

        self.own
            .iter()
            .find_map(|spoken| form(spoken.words.get(many)?, count, &spoken.language))
            .map_or(usual, here)
    }
}

/// `text` with what `values` has for the names in it: `:name` is the value, `:Name` the value with a capital, `:NAME` all in
/// capitals. A name that none of them has stays as it is written. It is how the framework fills in its own translations.
pub(crate) fn fill_in(text: &str, values: &[(&str, String)]) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(':') {
        filled.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest
            .find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')
            .unwrap_or(rest.len());
        let (name, behind) = rest.split_at(end);
        match value(name, values) {
            Some(value) => filled.push_str(&value),
            None => {
                filled.push(':');
                filled.push_str(name);
            }
        }
        rest = behind;
    }
    filled.push_str(rest);

    filled
}

fn value<'a>(name: &str, values: &'a [(&str, String)]) -> Option<Cow<'a, str>> {
    if let Some((_, value)) = values.iter().find(|(known, _)| *known == name) {
        return Some(Cow::Borrowed(value));
    }

    values.iter().find_map(|(known, value)| {
        if name == with_a_capital(known) {
            Some(Cow::Owned(with_a_capital(value)))
        } else if name == known.to_uppercase() {
            Some(Cow::Owned(value.to_uppercase()))
        } else {
            None
        }
    })
}

fn with_a_capital(text: &str) -> String {
    let mut letters = text.chars();

    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// `locale` and the broader languages it belongs to, the nearest first: `zh_Hant_TW`, `zh_Hant`.
///
/// It ends where the letters would be others: who reads Chinese in the script of Taiwan isn't given the one of the mainland.
fn languages(locale: &str) -> Vec<String> {
    // A language is a file's name here, and never a way to another folder.
    if !locale
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Vec::new();
    }
    let parts: Vec<&str> = locale.split(['-', '_']).filter(|part| !part.is_empty()).collect();
    let script = parts
        .iter()
        .position(|part| part.len() == 4)
        .filter(|&at| at > 0 && parts[at] != "Hans");
    let fewest = script.map_or(1, |at| at + 1);
    let mut languages: Vec<String> = (fewest..=parts.len())
        .rev()
        .map(|many| parts[..many].join("_"))
        .collect();
    if let (None, ["zh" | "ZH", "TW" | "HK" | "MO" | "tw" | "hk" | "mo", ..]) = (script, parts.as_slice()) {
        languages.retain(|language| language.contains('_'));
        languages.push("zh_Hant".to_owned());
    }

    languages
}

/// What `said` has for `count` in `language`: a text for every number, or one for each form that the language has.
fn form<'a>(said: &'a Value, count: &str, language: &str) -> Option<&'a str> {
    let forms = match said {
        Value::String(said) => return Some(said).filter(|said| !said.is_empty()).map(String::as_str),
        Value::Object(forms) => forms,
        _ => return None,
    };
    let named = |name: &str| forms.get(name)?.as_str().filter(|said| !said.is_empty());

    named(&format!("={count}"))
        .or_else(|| named(category(count, language)))
        .or_else(|| named("other"))
}

/// The form of the plural that `language` has for `count`, by the name that translators use for it.
fn category(count: &str, language: &str) -> &'static str {
    let rules = language
        .replace('_', "-")
        .parse::<icu_locale_core::Locale>()
        .ok()
        .and_then(|locale| PluralRules::try_new_cardinal(locale.into()).ok());
    let (Some(rules), Ok(count)) = (rules, count.parse::<Decimal>()) else {
        return "other";
    };

    match rules.category_for(&count) {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

/// Whether text in `language` runs from right to left.
pub(crate) fn runs_from_the_right(language: &str) -> bool {
    let mut parts = language.split(['-', '_']);
    let spoken = parts.next().unwrap_or_default().to_ascii_lowercase();
    // A script that is named says more than the language: Azerbaijani is written in two, and Arabic letters run so.
    let script = parts.find(|part| part.len() == 4).map(str::to_ascii_lowercase);
    if let Some(script) = script {
        return ["arab", "hebr", "syrc", "thaa", "nkoo", "adlm", "rohg"].contains(&script.as_str());
    }

    [
        "ar", "arc", "ckb", "dv", "fa", "he", "iw", "ks", "ku", "nqo", "pnb", "ps", "sd", "syr", "ug", "ur", "yi",
    ]
    .contains(&spoken.as_str())
}

/// `locale` as HTML writes a language: `pt-BR`.
pub(crate) fn for_html(locale: &str) -> String {
    locale.replace('_', "-")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_language_has_broader_ones_and_is_no_way_to_another_folder() {
        for (locale, expected) in [
            ("en", vec!["en"]),
            ("pt-BR", vec!["pt_BR", "pt"]),
            // Other letters are no help to who reads these.
            ("zh_Hant_TW", vec!["zh_Hant_TW", "zh_Hant"]),
            ("zh-TW", vec!["zh_TW", "zh_Hant"]),
            ("sr_Latn", vec!["sr_Latn"]),
            ("zh_Hans_CN", vec!["zh_Hans_CN", "zh_Hans", "zh"]),
        ] {
            assert_eq!(languages(locale), expected, "{locale}");
        }
        for none in ["", "../secret", "de/../../x", "de.json"] {
            assert!(languages(none).is_empty(), "{none}");
        }
    }

    #[test]
    fn a_number_takes_the_form_that_its_language_has_for_it() {
        let polish = json!({ "one": ":count wpis", "few": ":count wpisy", "many": ":count wpis\u{f3}w", "other": ":count wpisu" });
        for (count, expected) in [
            ("1", ":count wpis"),
            ("3", ":count wpisy"),
            ("5", ":count wpis\u{f3}w"),
            ("22", ":count wpisy"),
        ] {
            assert_eq!(form(&polish, count, "pl"), Some(expected), "{count}");
        }
        let german = json!({ "=0": "kein Beitrag", "one": "ein Beitrag", "other": ":count Beitr\u{e4}ge" });
        assert_eq!(form(&german, "0", "de"), Some("kein Beitrag"));
        assert_eq!(form(&german, "1", "de_AT"), Some("ein Beitrag"));
        assert_eq!(form(&german, "2", "de"), Some(":count Beitr\u{e4}ge"));
        // One text for every number, a form that isn't translated yet, and what is no text at all.
        assert_eq!(form(&json!("Posts: :count"), "1", "de"), Some("Posts: :count"));
        assert_eq!(form(&json!({ "one": "", "other": "viele" }), "1", "de"), Some("viele"));
        assert_eq!(form(&json!(7), "1", "de"), None);
    }

    #[test]
    fn a_name_in_a_text_is_filled_in_as_the_framework_does_it() {
        let values = [("name", "ada".to_owned()), ("count", "3".to_owned())];
        for (text, expected) in [
            (":count by :name", "3 by ada"),
            (":Name, :NAME.", "Ada, ADA."),
            ("12:30 :other :", "12:30 :other :"),
            (":names", ":names"),
            ("", ""),
        ] {
            assert_eq!(fill_in(text, &values), expected, "{text}");
        }
        // What is filled in isn't read again.
        assert_eq!(
            fill_in(":name", &[("name", ":count".to_owned()), ("count", "3".to_owned())]),
            ":count"
        );
    }

    #[test]
    fn the_languages_that_run_from_the_right_are_known_by_their_script_too() {
        for (language, expected) in [
            ("ar", true),
            ("he-IL", true),
            ("fa_IR", true),
            ("en", false),
            ("de-DE", false),
            ("az-Arab", true),
            ("ku-Latn", false),
            ("", false),
        ] {
            assert_eq!(runs_from_the_right(language), expected, "{language}");
        }
        assert_eq!(for_html("pt_BR"), "pt-BR");
    }
}

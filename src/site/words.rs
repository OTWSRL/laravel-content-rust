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
            let names = [language.replace('_', "-"), language.replace('-', "_")];
            let spelled = if names[0] == names[1] { &names[..1] } else { &names[..] };
            for name in spelled {
                let path = format!("lang/{name}.json");
                if let Some(read) = files.read(&path) {
                    let words = serde_json::from_slice(&read).map_err(|error| {
                        format!("the theme's `{path}`: {error}. It has words on the left and on the right")
                    })?;
                    own.push(Spoken {
                        language: language.to_owned(),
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

/// `locale` and the broader languages it belongs to, the nearest first: `zh_Hant_TW`, `zh_Hant`, `zh`.
fn languages(locale: &str) -> impl Iterator<Item = &str> {
    // A language is a file's name here, and never a way to another folder.
    let locale = if locale
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        locale
    } else {
        ""
    };

    std::iter::successors(Some(locale), |nearer| nearer.rfind(['-', '_']).map(|at| &nearer[..at]))
        .filter(|language| !language.is_empty())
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
        assert_eq!(
            languages("zh_Hant_TW").collect::<Vec<_>>(),
            ["zh_Hant_TW", "zh_Hant", "zh"]
        );
        assert_eq!(languages("pt-BR").collect::<Vec<_>>(), ["pt-BR", "pt"]);
        assert_eq!(languages("en").collect::<Vec<_>>(), ["en"]);
        for none in ["", "../secret", "de/../../x", "de.json"] {
            assert_eq!(languages(none).count(), 0, "{none}");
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

//! A date as a template is given one: printed as the site writes dates, in another form where a template asks for that.

use std::fmt;
use std::sync::Arc;

use laravel::time::ZonedDateTime;
use laravel::view::minijinja::value::{Object, Value};
use laravel::view::minijinja::{Error, State};

use super::record::{mistake, wrong};
use super::words::Words;

/// The form in which the site writes a date, as a word of the theme: another language has it in another order.
pub(crate) const FORM: &str = "%B %-d, %Y";

/// A moment in the site's time zone.
#[derive(Debug)]
pub(crate) struct Date {
    at: ZonedDateTime,
    words: Arc<Words>,
}

impl Date {
    pub(crate) fn of(at: ZonedDateTime, words: &Arc<Words>) -> Value {
        Value::from_object(Self {
            at,
            words: Arc::clone(words),
        })
    }

    /// The date in `form`. What a form can hold is what `strftime` has; the names of months and days are words.
    fn written(&self, form: &str) -> Result<String, String> {
        let mut written = String::new();
        let mut rest = form;
        while let Some(at) = rest.find('%') {
            written.push_str(&rest[..at]);
            rest = &rest[at..];
            // Between the `%` and its letter may stand how the number is filled up.
            let end = rest[1..]
                .find(|letter: char| !matches!(letter, '-' | '_' | '0' | '^' | '#' | ':' | '.' | '1'..='9'))
                .map(|end| 1 + end)
                .and_then(|end| Some(end + rest[end..].chars().next()?.len_utf8()))
                .ok_or_else(|| format!("the form `{form}` of a date ends in a `%`: write `%%` for the sign itself"))?;
            let part = &rest[..end];
            let said = laravel::time::fmt::strtime::format(part, &self.at)
                .map_err(|error| format!("`{part}` in the form `{form}` of a date: {error}"))?;
            match part {
                "%B" | "%b" | "%h" | "%A" | "%a" => written.push_str(&self.words.text(&said)),
                _ => written.push_str(&said),
            }
            rest = &rest[end..];
        }
        written.push_str(rest);

        Ok(written)
    }

    /// As `<time datetime>` has it: `2027-01-02T05:33:00+01:00`.
    fn iso(&self) -> String {
        self.at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
    }
}

/// What is wrong with the form in which `words` have a date written, for `theme:check`.
pub(crate) fn wrong_form(at: ZonedDateTime, words: &Arc<Words>) -> Option<String> {
    let date = Date {
        at,
        words: Arc::clone(words),
    };

    date.written(&words.text(FORM)).err()
}

impl Object for Date {
    fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
        key.as_str().map(|key| match key {
            "iso" => self.iso().into(),
            other => wrong(format!(
                "a date has no `{other}`. It has: iso. For a form of your own write `entry.date(\"%d.%m.%Y\")`"
            )),
        })
    }

    fn is_true(self: &Arc<Self>) -> bool {
        true
    }

    /// `entry.date("%d.%m.%Y")`.
    fn call(self: &Arc<Self>, _: &State<'_, '_>, form: &[Value]) -> Result<Value, Error> {
        match form {
            [form] if form.as_str().is_some() => self
                .written(form.as_str().unwrap_or_default())
                .map(Value::from)
                .map_err(mistake),
            _ => Err(mistake(
                "a date takes the form to write it in, such as `entry.date(\"%d.%m.%Y\")`",
            )),
        }
    }

    fn render(self: &Arc<Self>, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A translation that is no form is the theme's mistake, and no reason to have no page. `theme:check` names it.
        let written = self.written(&self.words.text(FORM)).or_else(|_| self.written(FORM));

        formatter.write_str(&written.unwrap_or_default())
    }
}

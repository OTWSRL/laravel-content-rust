//! Things that a template is given, each with its parts. A part that isn't there is an error that says what there is.
//!
//! The template engine alone takes a name it doesn't know for nothing: `{{ entry.titel }}` would print nothing, and
//! `{% if entry.imgae %}` be a picture that never shows. Whoever writes a theme then looks for the mistake in the page.

use std::fmt;
use std::sync::Arc;

use laravel::view::minijinja::value::{Enumerator, Object, Value};
use laravel::view::minijinja::{Error, ErrorKind};

/// What has parts by name. A part is found when a template asks for it, and not before.
pub(crate) trait Parts: Send + Sync + 'static {
    /// What a message calls it: `` `entry` ``, or "a picture".
    fn called(&self) -> &'static str;

    /// The names of its parts, for a message and for whoever goes through all of them.
    fn names(&self) -> Vec<&str>;

    /// The part `name`, or `None` where there is no such part.
    fn part(&self, name: &str) -> Option<Value>;

    /// What it prints where a template names it alone.
    fn printed(&self) -> String;
}

/// `parts` as a template has them.
pub(crate) fn given(parts: impl Parts) -> Value {
    Value::from_object(Given(parts))
}

struct Given<T>(T);

impl<T: Parts> fmt::Debug for Given<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.called())
    }
}

impl<T: Parts> Object for Given<T> {
    fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
        key.as_str().and_then(|key| self.get_value_by_str(key))
    }

    fn get_value_by_str(self: &Arc<Self>, key: &str) -> Option<Value> {
        let part = self.0.part(key);

        Some(part.unwrap_or_else(|| has_no(self.0.called(), key, self.0.names())))
    }

    fn enumerate(self: &Arc<Self>) -> Enumerator {
        Enumerator::Values(self.0.names().into_iter().map(Value::from).collect())
    }

    fn is_true(self: &Arc<Self>) -> bool {
        true
    }

    fn render(self: &Arc<Self>, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0.printed())
    }
}

/// A thing whose parts are all known beforehand, such as the way to the further pages of a list.
pub(crate) struct Record {
    called: &'static str,
    parts: Vec<(&'static str, Value)>,
    printed: String,
}

impl Record {
    /// One that prints `printed` where a template names it alone.
    pub(crate) fn of(
        called: &'static str,
        printed: impl Into<String>,
        parts: impl IntoIterator<Item = (&'static str, Value)>,
    ) -> Value {
        given(Self {
            called,
            parts: parts.into_iter().collect(),
            printed: printed.into(),
        })
    }
}

impl Parts for Record {
    fn called(&self) -> &'static str {
        self.called
    }

    fn names(&self) -> Vec<&str> {
        self.parts.iter().map(|(name, _)| *name).collect()
    }

    fn part(&self, name: &str) -> Option<Value> {
        self.parts
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value.clone())
    }

    fn printed(&self) -> String {
        self.printed.clone()
    }
}

/// The error that a template ends in where it asks `called` for a part that it doesn't have.
fn has_no(called: &str, asked: &str, mut names: Vec<&str>) -> Value {
    names.sort_unstable();
    let has = if names.is_empty() {
        "There is nothing in it".to_owned()
    } else {
        format!("It has: {}", names.join(", "))
    };

    wrong(format!("{called} has no `{asked}`. {has}"))
}

/// A value that ends the drawing of a template wherever it is used, also in an `if`.
pub(crate) fn wrong(says: impl Into<String>) -> Value {
    Value::from(mistake(says))
}

/// What is wrong in a template, for whoever writes it.
pub(crate) fn mistake(says: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidOperation, says.into())
}

/// Nothing: what a template is given where there is nothing to show. It is no mistake to ask for it.
pub(crate) fn nothing() -> Value {
    Value::from(())
}

/// HTML that is printed as it is.
pub(crate) fn html(html: impl Into<String>) -> Value {
    Value::from_safe_string(html.into())
}

/// `text` with the letters that mean something in HTML written so that they don't, also between quotes.
pub(crate) fn escaped(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => written.push_str("&amp;"),
            '<' => written.push_str("&lt;"),
            '>' => written.push_str("&gt;"),
            '"' => written.push_str("&quot;"),
            '\'' => written.push_str("&#39;"),
            _ => written.push(letter),
        }
    }

    written
}

#[cfg(test)]
mod tests {
    use laravel::view::minijinja::{Environment, context};

    use super::*;

    fn drawn(template: &str) -> Result<String, String> {
        let mut environment = Environment::new();
        environment.add_template("page.html", template).unwrap();
        let parts = [("name", "News & more".into()), ("url", "/category/news".into())];
        let term = Record::of("`term`", "News & more", parts);

        environment
            .get_template("page.html")
            .unwrap()
            .render(context! { term })
            .map_err(|error| format!("{error:#}"))
    }

    #[test]
    fn a_part_that_is_not_there_is_an_error_that_says_what_there_is() {
        assert_eq!(
            drawn("{{ term.name }} {{ term }}{% if term %}!{% endif %}").unwrap(),
            "News &amp; more News &amp; more!"
        );
        for template in [
            "{{ term.nmae }}",
            "{% if term.nmae %}x{% endif %}",
            "{{ term.nmae or 'x' }}",
            "{% for x in term.nmae %}{% endfor %}",
            "{{ term['nmae'] }}",
        ] {
            let said = drawn(template).unwrap_err();
            assert!(
                said.contains("`term` has no `nmae`. It has: name, url"),
                "{template}: {said}"
            );
            assert!(said.contains("page.html:1"), "{template}: {said}");
        }
    }

    #[test]
    fn text_between_quotes_ends_no_attribute() {
        assert_eq!(
            escaped("a\" onload='x' <b>&"),
            "a&quot; onload=&#39;x&#39; &lt;b&gt;&amp;"
        );
    }
}

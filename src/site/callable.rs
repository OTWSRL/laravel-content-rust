//! A function of the templates. It knows how it is written, for whoever writes it otherwise.
//!
//! The template engine alone says "missing argument" of `{{ latest(count=3) }}`, and prints something of its own for
//! `{{ head }}`.

use std::fmt;
use std::sync::{Arc, OnceLock};

use laravel::view::minijinja::value::{Enumerator, Kwargs, Object, Value, ValueKind};
use laravel::view::minijinja::{Error, State};

use super::record::{mistake, wrong};

/// What went wrong in a function.
pub(crate) enum Wrong {
    /// It isn't written like this.
    Written,
    /// Something else, which is said already.
    Told(Error),
}

/// What the engine says where it can't take what was written.
impl From<Error> for Wrong {
    fn from(_: Error) -> Self {
        Self::Written
    }
}

impl Wrong {
    pub(crate) fn told(says: impl Into<String>) -> Self {
        Self::Told(mistake(says))
    }
}

/// What is wrong in a template where the engine draws on: that a function stands there without its brackets.
pub(crate) type Said = Arc<OnceLock<String>>;

/// The function `name`. `written` shows how it is written, and ends a sentence that says so.
pub(crate) fn function(
    name: &'static str,
    written: &'static str,
    said: &Said,
    does: impl Fn(&[Value]) -> Result<Value, Wrong> + Send + Sync + 'static,
) -> (&'static str, Value) {
    let function = Function {
        name,
        written,
        does,
        said: Arc::clone(said),
    };

    (name, Value::from_object(function))
}

struct Function<F> {
    name: &'static str,
    written: &'static str,
    does: F,
    said: Said,
}

impl<F> Function<F> {
    fn without_brackets(&self) -> String {
        format!("`{}` is a function. It is written {}", self.name, self.written)
    }
}

impl<F> fmt::Debug for Function<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the function `{}`", self.name)
    }
}

impl<F: Fn(&[Value]) -> Result<Value, Wrong> + Send + Sync + 'static> Object for Function<F> {
    fn call(self: &Arc<Self>, _: &State<'_, '_>, given: &[Value]) -> Result<Value, Error> {
        (self.does)(given).map_err(|problem| match problem {
            Wrong::Told(error) => error,
            Wrong::Written => mistake(format!(
                "`{}({})` can't be understood. It is written {}",
                self.name,
                as_written(given),
                self.written
            )),
        })
    }

    /// `{{ latest.title }}`.
    fn get_value(self: &Arc<Self>, _: &Value) -> Option<Value> {
        Some(wrong(self.without_brackets()))
    }

    /// `{% for entry in latest %}`.
    fn enumerate(self: &Arc<Self>) -> Enumerator {
        self.said.get_or_init(|| self.without_brackets());

        Enumerator::NonEnumerable
    }

    /// `{{ head }}`. The engine takes no error here.
    fn render(self: &Arc<Self>, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.said.get_or_init(|| self.without_brackets()))
    }
}

/// What stood between the brackets, as somebody would write it again.
fn as_written(given: &[Value]) -> String {
    let mut all = Vec::new();
    for value in given {
        match Kwargs::try_from(value.clone()) {
            Ok(named) if value.is_kwargs() => {
                all.extend(named.args().map(|name| {
                    let value = named.peek::<Value>(name).unwrap_or_default();

                    format!("{name}={}", a_value(&value))
                }));
            }
            _ => all.push(a_value(value)),
        }
    }

    all.join(", ")
}

/// A word, a number or nothing. Of everything else it is enough to know that it stood there.
fn a_value(value: &Value) -> String {
    match value.kind() {
        ValueKind::String | ValueKind::Number | ValueKind::Undefined => format!("{value:?}"),
        ValueKind::Bool => value.is_true().to_string(),
        ValueKind::None => "none".to_owned(),
        _ => "\u{2026}".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use laravel::view::minijinja::Environment;
    use laravel::view::minijinja::value::from_args;

    use super::*;

    fn drawn(template: &str) -> Result<String, String> {
        let said = Said::default();
        let mut environment = Environment::new();
        environment.add_template("page.html", template).unwrap();
        let twice = function("twice", "`twice(3)`, or `twice(3, and=1)`", &said, |given| {
            let (number, named): (i64, Kwargs) = from_args(given)?;
            let and: Option<i64> = named.get("and")?;
            named.assert_all_used()?;
            if number > 9 {
                return Err(Wrong::told("`twice` counts to nine"));
            }

            Ok(Value::from(number * 2 + and.unwrap_or_default()))
        });

        environment
            .get_template("page.html")
            .unwrap()
            .render(Value::from_iter([twice]))
            .map_err(|error| {
                format!(
                    "{}{error}",
                    said.get().map(|said| format!("{said}: ")).unwrap_or_default()
                )
            })
            .and_then(|html| said.get().map_or(Ok(html), |said| Err(said.clone())))
    }

    #[test]
    fn a_function_says_how_it_is_written_where_it_is_written_otherwise() {
        assert_eq!(drawn("{{ twice(3) }} {{ twice(3, and=1) }}").unwrap(), "6 7");
        for (template, expected) in [
            (
                "{{ twice() }}",
                "`twice()` can't be understood. It is written `twice(3)`, or `twice(3, and=1)`",
            ),
            ("{{ twice(number=3) }}", "`twice(number=3)` can't be understood"),
            (
                "{{ twice('three', and=none) }}",
                "`twice(\"three\", and=none)` can't be understood",
            ),
            ("{{ twice(3, 4) }}", "`twice(3, 4)` can't be understood"),
            ("{{ twice(3, to=true) }}", "`twice(3, to=true)` can't be understood"),
            ("{{ twice([1, 2]) }}", "`twice(\u{2026})` can't be understood"),
            ("{{ twice(nowhere) }}", "`twice(undefined)` can't be understood"),
            ("{{ twice(10) }}", "`twice` counts to nine"),
            ("{{ twice.title }}", "`twice` is a function. It is written"),
            (
                "{% for one in twice %}{% endfor %}",
                "`twice` is a function. It is written",
            ),
        ] {
            let said = drawn(template).unwrap_err();
            assert!(said.contains(expected), "{template}: {said}");
            assert!(said.contains("page.html:1"), "{template}: {said}");
        }
        // Here the engine doesn't say where. The function's name is what to look for.
        for template in [
            "{{ twice }}",
            "<p class=\"{{ twice }}\">",
            "{{ twice ~ 'x' }}",
            "{{ twice|upper }}",
        ] {
            let said = drawn(template).unwrap_err();
            assert!(
                said.starts_with("`twice` is a function. It is written `twice(3)`"),
                "{template}: {said}"
            );
        }
    }
}

//! Names that a template asks for and that nobody gives it, also where no page gets to.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, OnceLock};

use laravel::view::minijinja::value::{Object, Value};
use laravel::view::minijinja::{Environment, Error, ErrorKind, State};

use super::super::drawing::Drawing;
use super::super::functions::{functions, names};
use super::Mistake;
use super::folder::Folder;

/// What the template engine has by itself within a loop, a block or a macro.
const OF_THE_ENGINE: [&str; 4] = ["caller", "loop", "self", "super"];

/// What a template of this application has besides what the theme's are given: functions and filters of the framework, and
/// the application's own.
#[derive(Debug)]
pub(super) struct Besides {
    names: BTreeSet<String>,
    /// Those of the filters and tests that the theme uses that there aren't.
    no_filters: BTreeSet<String>,
    no_tests: BTreeSet<String>,
}

/// `head()` as the check has it. The first page that calls it tells what every template has besides.
pub(super) struct Listening {
    pub(super) head: Value,
    pub(super) filters: Arc<BTreeSet<String>>,
    pub(super) tests: Arc<BTreeSet<String>>,
    pub(super) heard: Arc<OnceLock<Besides>>,
}

impl fmt::Debug for Listening {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.head, formatter)
    }
}

impl Object for Listening {
    fn call(self: &Arc<Self>, state: &State<'_, '_>, given: &[Value]) -> Result<Value, Error> {
        self.heard.get_or_init(|| {
            let environment = state.env();
            let without = |names: &BTreeSet<String>, sort: &str| -> BTreeSet<String> {
                let asked = environment.compile_expression(sort);
                let there_is = |name: &String| {
                    asked
                        .as_ref()
                        .ok()
                        .and_then(|asked| {
                            asked
                                .eval(Value::from_iter([("name", Value::from(name.as_str()))]))
                                .ok()
                        })
                        .is_none_or(|there| there.is_true())
                };

                names.iter().filter(|name| !there_is(name)).cloned().collect()
            };

            Besides {
                names: environment.globals().map(|(name, _)| name.to_owned()).collect(),
                no_filters: without(&self.filters, "name is filter"),
                no_tests: without(&self.tests, "name is test"),
            }
        });

        self.head.call(state, given)
    }

    fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
        self.head.get_item(key).ok()
    }

    fn render(self: &Arc<Self>, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.head)
    }
}

/// The first of `names` that `page` has nothing of: a list has no `entry`.
pub(super) fn not_on(page: &Arc<Drawing>, asked: &[&str]) -> Option<&'static str> {
    names(page)
        .into_iter()
        .find(|(name, value)| value.is_none() && asked.contains(name))
        .map(|(name, _)| name)
}

/// The names in the templates of `folder` that there aren't, held against what `pages` have. Nothing is said of a function or
/// of a filter where no page has told what there is `besides`.
pub(super) async fn unknown(
    folder: &Folder,
    pages: &[Arc<Drawing>],
    besides: Option<&Besides>,
) -> laravel::Result<Vec<Mistake>> {
    let environment = Environment::new();
    let given = folder.given_names();
    // A part that is taken in has the names of whoever takes it: what one of them gives `term` isn't what a page has there.
    let gives_another = |name: &str| given.iter().any(|gives| gives.name == name && !gives.is_an_entry);
    let gives = |name: &str| given.iter().any(|gives| gives.name == name);
    let (named_by_others, _) = folder.named_by_others();
    let (names, functions) = names_of(pages);

    let mut found = Vec::new();
    let mut chains: BTreeMap<String, Vec<(String, Option<usize>)>> = BTreeMap::new();
    for (name, template) in &folder.templates {
        let Ok(read) = environment.template_from_named_str(&template.path, template.source()) else {
            continue;
        };
        let asks = template.asks_whether_there_is();
        for chain in read.undeclared_variables(true) {
            let (first, rest) = chain.split_once('.').unwrap_or((&chain, ""));
            let place = (
                template.path.clone(),
                template.line_of(&chain).or_else(|| template.line_of(first)),
            );
            if names.contains(first) {
                if !rest.is_empty() && !(named_by_others.contains(name) && gives_another(first)) {
                    chains.entry(chain).or_default().push(place);
                }
                continue;
            }
            let is_known = functions.contains(first)
                || OF_THE_ENGINE.contains(&first)
                || asks.contains(first)
                || gives(first)
                || besides.is_none_or(|besides| besides.names.contains(first));
            if !is_known {
                found.push(Mistake::in_file(
                    &place.0,
                    place.1,
                    there_is_no(first, template.is_called(first), (&names, &functions)),
                ));
            }
        }
        for name in functions.iter().filter(|name| !gives(name)) {
            if let Some(line) = template.line_without_brackets(name) {
                chains
                    .entry(format!("{name}.brackets"))
                    .or_default()
                    .push((template.path.clone(), Some(line)));
            }
        }
        if let Some(besides) = besides {
            for (sort, used, missing) in [
                ("filter", template.filters(), &besides.no_filters),
                ("test", template.tests(), &besides.no_tests),
            ] {
                for word in used.iter().filter(|word| missing.contains(&*word.says)) {
                    let says = format!("there is no {sort} `{}`", word.says);
                    found.push(Mistake::in_file(&template.path, Some(word.line), says));
                }
            }
        }
    }
    for (chain, says) in evaluated(&environment, pages, chains.keys()).await? {
        let places = chains.get(&chain).into_iter().flatten();
        found.extend(places.map(|(file, line)| Mistake::in_file(file, *line, says.clone())));
    }

    Ok(found)
}

/// The names and the functions that every template is given.
fn names_of(pages: &[Arc<Drawing>]) -> (BTreeSet<&'static str>, BTreeSet<&'static str>) {
    let first = pages.first();
    let all = |given: fn(&Arc<Drawing>) -> Vec<(&'static str, Value)>| {
        first.map_or_else(BTreeSet::new, |page| {
            given(page).into_iter().map(|(name, _)| name).collect()
        })
    };

    (all(names), all(functions))
}

fn there_is_no(name: &str, is_called: bool, (names, functions): (&BTreeSet<&str>, &BTreeSet<&str>)) -> String {
    let listed = |all: &BTreeSet<&str>| all.iter().copied().collect::<Vec<_>>().join(", ");

    if is_called {
        format!("there is no function `{name}`. A theme has: {}", listed(functions))
    } else {
        format!(
            "nobody gives this template a `{name}`. Every template has: {}. Others are what `set`, `for` and `with` name",
            listed(names)
        )
    }
}

/// What goes wrong where one of `pages` is asked for each of `chains`, such as `entry.titel`.
async fn evaluated<'a>(
    environment: &Environment<'_>,
    pages: &[Arc<Drawing>],
    chains: impl Iterator<Item = &'a String> + Clone,
) -> laravel::Result<BTreeMap<String, String>> {
    let mut wrong = BTreeMap::new();
    for page in pages {
        // What an entry has is read when it is asked for, and is there the next time.
        let said = loop {
            let given: Value = names(page).into_iter().chain(functions(page)).collect();
            let mut said = BTreeMap::new();
            for chain in chains.clone() {
                let value = environment
                    .compile_expression(chain)
                    .and_then(|expression| expression.eval(given.clone()));
                // A part of what this page doesn't have is no mistake: another page has it.
                let wrong = value.err().filter(|error| error.kind() == ErrorKind::InvalidOperation);
                if let Some(says) = wrong.as_ref().and_then(Error::detail) {
                    said.insert(chain.clone(), says.to_owned());
                }
            }
            if !page.load().await? {
                break said;
            }
        };
        wrong.extend(said);
    }

    Ok(wrong)
}

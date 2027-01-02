//! The functions of a theme's templates, and the values they are drawn with.

use std::sync::Arc;

use laravel::view::View;
use laravel::view::minijinja::value::{Kwargs, Rest, Value};
use laravel::view::minijinja::{Error, State};

use crate::entry::Kind;

use super::drawing::{Drawing, MOST};
use super::given::{self, pagination};
use super::head::{head, list_of};
use super::picture::image;
use super::places::Place;
use super::record::{given, mistake, nothing};
use super::source::Latest;
use super::words::fill_in;

/// How many tags `tags()` gives, as many as WordPress's cloud of them has.
const TAGS: u64 = 45;

/// What belongs to one visitor, which a page that is kept for everybody can't have in it.
const OF_ONE_VISITOR: [&str; 6] = ["session", "csrf_token", "csrf_field", "old", "error", "errors"];

/// `view` with all that a template of the theme is given to draw `drawing`.
pub(crate) fn with_everything(view: View, drawing: &Arc<Drawing>) -> View {
    let mut view = view.with_value("image", Value::from_function(image));
    for (name, value) in names(drawing).into_iter().chain(functions(drawing)) {
        view = view.with_value(name, value);
    }

    view
}

/// `view`, in which nothing is of one visitor: what the framework has for that says why it isn't there.
pub(crate) fn for_everybody(mut view: View) -> View {
    for name in OF_ONE_VISITOR {
        let refusal = move |_: Rest<Value>| -> Result<Value, Error> {
            Err(mistake(format!(
                "`{name}` is of one visitor, and a page of the theme is the same for everybody: it is drawn once and kept. \
                 Put what belongs to one visitor on a page of the site's own, or fetch it with a script"
            )))
        };
        view = view.with_value(name, Value::from_function(refusal));
    }

    view
}

/// What the framework has for an address, which begins with where the request asked for the site.
const MAKE_ADDRESSES: [&str; 4] = ["url", "route", "vendor_asset", "vite"];

/// `view`, in which every address of the site begins with `own`, where the site is, and not with `other`, where this request
/// asked for it: the page is for those too who ask elsewhere.
pub(crate) fn at_its_own_address(mut view: View, other: &str, own: &str) -> View {
    for name in MAKE_ADDRESSES {
        let (other, own) = (other.to_owned(), own.to_owned());
        let made = move |state: &State<'_, '_>, given: Rest<Value>| -> Result<Value, Error> {
            let all = state.env().globals();
            let (_, function) = all
                .into_iter()
                .find(|(there, _)| *there == name)
                .ok_or_else(|| mistake(format!("there is no function `{name}`")))?;
            let said = function.call(state, &given)?;

            Ok(match said.as_str() {
                Some(text) if text.contains(&other) => {
                    let text = text.replace(&other, &own);
                    if said.is_safe() {
                        Value::from_safe_string(text)
                    } else {
                        text.into()
                    }
                }
                _ => said,
            })
        };
        view = view.with_value(name, Value::from_function(made));
    }

    view
}

/// The names that every template is given.
fn names(drawing: &Arc<Drawing>) -> Vec<(&'static str, Value)> {
    let here = || Arc::clone(drawing);
    let page = &drawing.page;
    let entry = page.entry.as_ref().map_or_else(nothing, |entry| {
        given::Entry::of(drawing, entry.brief.clone(), page.url.clone(), true)
    });
    let entries = page.list.as_ref().map_or(&[][..], |list| &list.entries);

    vec![
        ("site", given(given::Site(here()))),
        ("here", given(given::Here(here()))),
        ("menus", given(given::Menus(here()))),
        ("theme", given(given::Settings(here()))),
        ("entry", entry),
        ("entries", drawing.entries(entries)),
        ("pagination", pagination(drawing, list_of(&page.url))),
        (
            "term",
            page.term
                .as_ref()
                .map_or_else(nothing, |term| given(given::Filed::of(drawing, term))),
        ),
        // The site has no search yet.
        ("search", nothing()),
    ]
}

/// The functions that know which page is drawn.
fn functions(drawing: &Arc<Drawing>) -> Vec<(&'static str, Value)> {
    let here = || Arc::clone(drawing);
    let (for_head, for_latest, for_categories, for_tags) = (here(), here(), here(), here());
    let (for_whole, for_asset, for_words, for_numbers) = (here(), here(), here(), here());

    vec![
        ("head", Value::from_function(move || head(&for_head))),
        ("foot", place(drawing, Place::Foot)),
        ("before_entry", place(drawing, Place::BeforeEntry)),
        ("after_entry", place(drawing, Place::AfterEntry)),
        (
            "latest",
            Value::from_function(move |most: u64, which: Kwargs| latest(&for_latest, most, which)),
        ),
        ("categories", Value::from_function(move || for_categories.categories())),
        (
            "tags",
            Value::from_function(move |most: Option<u64>| for_tags.tags(most.unwrap_or(TAGS))),
        ),
        (
            "absolute",
            Value::from_function(move |address: &str| for_whole.facts.engine.addresses.absolute(address)),
        ),
        (
            "asset",
            Value::from_function(move |path: &str| for_asset.facts.engine.assets.url(path).map_err(mistake)),
        ),
        (
            "__",
            Value::from_function(move |text: &str, values: Kwargs| -> Result<String, Error> {
                Ok(fill_in(&for_words.facts.words.text(text), &given_by_name(&values)?))
            }),
        ),
        (
            "trans_choice",
            Value::from_function(
                move |count: Value, one: &str, many: &str, values: Kwargs| -> Result<String, Error> {
                    if !count.is_number() {
                        return Err(mistake(format!(
                            "`trans_choice` needs a number to count by, not {}",
                            count.kind()
                        )));
                    }
                    let said = for_numbers.facts.words.counted(&count.to_string(), one, many);

                    Ok(fill_in(&said, &given_by_name(&values)?))
                },
            ),
        ),
        (
            "csp_nonce",
            Value::from_function(|| laravel::view::csp_nonce().unwrap_or_default()),
        ),
    ]
}

/// The function that prints what other packages put at `place`.
fn place(drawing: &Arc<Drawing>, place: Place) -> Value {
    let drawing = Arc::clone(drawing);

    Value::from_function(move || Value::from_safe_string(drawing.parts(place)))
}

/// What was given by name, each as it is printed.
fn given_by_name(values: &Kwargs) -> Result<Vec<(&str, String)>, Error> {
    values
        .args()
        .map(|name| {
            let value: Value = values.get(name)?;

            Ok((
                name,
                if value.is_none() {
                    String::new()
                } else {
                    value.to_string()
                },
            ))
        })
        .collect()
}

/// `latest(3, category="news")`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the template engine hands them over by value"
)]
fn latest(drawing: &Arc<Drawing>, most: u64, which: Kwargs) -> Result<Value, Error> {
    let (category, tag): (Option<String>, Option<String>) = (which.get("category")?, which.get("tag")?);
    let kind: Option<&str> = which.get("type")?;
    which.assert_all_used().map_err(|error| {
        mistake(format!(
            "`latest` takes a number, and then `category`, `tag` and `type`: {error}"
        ))
    })?;
    if most > MOST {
        return Err(mistake(format!(
            "`latest({most})` is too many for one page: {MOST} are the most"
        )));
    }
    let kind = match kind {
        None => Kind::Post,
        Some(name) => {
            let known = drawing.facts.engine.types.iter().map(|of| of.kind);
            let known: Vec<Kind> = known
                .filter(|kind| drawing.facts.engine.addresses.shows(*kind))
                .collect();

            *known.iter().find(|kind| kind.name() == name).ok_or_else(|| {
                let names = super::definition::listed(known.iter().map(|kind| kind.name()));
                mistake(format!("the site has no type of content `{name}`. It has: {names}"))
            })?
        }
    };
    if kind != Kind::Post && (category.is_some() || tag.is_some()) {
        return Err(mistake(
            "only posts are in categories and have tags: leave out `category` and `tag`, or `type`",
        ));
    }

    Ok(drawing.latest(&Latest {
        most,
        kind,
        category,
        tag,
    }))
}

//! The functions of a theme's templates, and the values they are drawn with.

use std::sync::Arc;

use laravel::view::View;
use laravel::view::minijinja::value::{Kwargs, Rest, Value, from_args};
use laravel::view::minijinja::{Error, State};

use crate::entry::Kind;

use super::callable::{Wrong, function};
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

/// `view` with all that a template of the theme is given to draw `drawing`. What is in the data of `view` already stays.
pub(crate) fn with_everything(mut view: View, drawing: &Arc<Drawing>) -> View {
    for (name, value) in names(drawing).into_iter().chain(functions(drawing)) {
        if view.data().get(name).is_none() {
            view = view.with_value(name, value);
        }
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
pub(crate) fn names(drawing: &Arc<Drawing>) -> Vec<(&'static str, Value)> {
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
pub(crate) fn functions(drawing: &Arc<Drawing>) -> Vec<(&'static str, Value)> {
    let here = || Arc::clone(drawing);
    let (for_head, for_latest, for_categories, for_tags) = (here(), here(), here(), here());
    let (for_whole, for_asset, for_words, for_numbers) = (here(), here(), here(), here());
    let said = &drawing.said;

    vec![
        function("image", IMAGE, said, |given| {
            let (picture, how): (Value, Kwargs) = from_args(given)?;

            image(&picture, &how)
        }),
        function("head", "`head()`", said, move |given| {
            let () = from_args(given)?;

            head(&for_head).map_err(Wrong::Told)
        }),
        place(drawing, "foot", "`foot()`", Place::Foot),
        place(drawing, "before_entry", "`before_entry()`", Place::BeforeEntry),
        place(drawing, "after_entry", "`after_entry()`", Place::AfterEntry),
        function("latest", LATEST, said, move |given| {
            let (most, which): (u64, Kwargs) = from_args(given)?;

            latest(&for_latest, most, &which)
        }),
        function("categories", "`categories()`", said, move |given| {
            let () = from_args(given)?;

            Ok(for_categories.categories())
        }),
        function(
            "tags",
            "`tags(20)`, or `tags()` for those that are used most",
            said,
            move |given| {
                let (most,): (Option<u64>,) = from_args(given)?;

                Ok(for_tags.tags(most.unwrap_or(TAGS)))
            },
        ),
        function("absolute", "`absolute(entry.url)`", said, move |given| {
            let (address,): (&str,) = from_args(given)?;

            Ok(for_whole.facts.engine.addresses.absolute(address).into())
        }),
        function("asset", "`asset(\"theme.css\")`", said, move |given| {
            let (path,): (&str,) = from_args(given)?;

            for_asset
                .facts
                .engine
                .assets
                .url(path)
                .map(Value::from)
                .map_err(Wrong::told)
        }),
        function("__", WORDS, said, move |given| {
            let (text, values): (&str, Kwargs) = from_args(given)?;

            Ok(fill_in(&for_words.facts.words.text(text), &given_by_name(&values)?).into())
        }),
        function("trans_choice", COUNTED, said, move |given| {
            let (count, one, many, values): (Value, &str, &str, Kwargs) = from_args(given)?;
            if !count.is_number() {
                return Err(Wrong::Written);
            }
            let said = for_numbers.facts.words.counted(&count.to_string(), one, many);

            Ok(fill_in(&said, &given_by_name(&values)?).into())
        }),
        function("csp_nonce", "`csp_nonce()`", said, |given| {
            let () = from_args(given)?;

            Ok(laravel::view::csp_nonce().unwrap_or_default().into())
        }),
    ]
}

const IMAGE: &str = "`image(entry.image)`, and after the picture `sizes`, `class`, `eager` and `alt` by name: \
                     `image(entry.image, class=\"wide\")`";
const LATEST: &str =
    "`latest(3)`, and after the number `category`, `tag` or `type` by name: `latest(3, category=\"news\")`";
const WORDS: &str =
    "`__(\"Older posts\")`, and after the words what is put into them by name: `__(\"By :name\", name=entry.author)`";
const COUNTED: &str = "`trans_choice(pagination.total, \":count post\", \":count posts\")`: the number first";

/// The function `name` that prints what other packages put at `place`.
fn place(drawing: &Arc<Drawing>, name: &'static str, written: &'static str, place: Place) -> (&'static str, Value) {
    let here = Arc::clone(drawing);

    function(name, written, &drawing.said, move |given| {
        let () = from_args(given)?;

        Ok(Value::from_safe_string(here.parts(place)))
    })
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
fn latest(drawing: &Arc<Drawing>, most: u64, which: &Kwargs) -> Result<Value, Wrong> {
    let (category, tag): (Option<String>, Option<String>) = (which.get("category")?, which.get("tag")?);
    let kind: Option<&str> = which.get("type")?;
    which.assert_all_used()?;
    if most > MOST {
        return Err(Wrong::told(format!(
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
                Wrong::told(format!("the site has no type of content `{name}`. It has: {names}"))
            })?
        }
    };
    if kind != Kind::Post && (category.is_some() || tag.is_some()) {
        let why = "only posts are in categories and have tags: leave out `category` and `tag`, or `type`";
        return Err(Wrong::told(why));
    }

    Ok(drawing.latest(&Latest {
        most,
        kind,
        category,
        tag,
    }))
}

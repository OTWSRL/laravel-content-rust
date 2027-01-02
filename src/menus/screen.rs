//! The screen Appearance → Menus: its addresses inside the admin, and what each of them answers.
//!
//! It looks and works as WordPress's. A menu is put together in the browser, by the one script of this package, and is saved as a
//! whole: whoever goes away before that has changed nothing.
//!
//! What is said of a change that was given up, because others were in its way or it took too long, is the admin's to say: the
//! page stays as it stands, with all that was done on it.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db::Transaction;
use laravel::http::StatusCode;
use laravel::prelude::{IntoResponse, Json, Params, Redirect, Request, Response};
use laravel::routing::Router;
use laravel::validation::InvalidInput;
use laravel::view::{data, view};
use otwdesign_admin::{AdminConfig, AdminUser, Framed, Notice, authorize, framed};
use serde::Serialize;
use serde_json::{Value, json};

use crate::actor::{self, Entered};
use crate::capability::EDIT_THEME_OPTIONS;
use crate::entry::Kind;
use crate::form::entry_id;
use crate::registry::{Registry, Type};
use crate::term::TermKind;

use super::asked::{Asked, Sent};
use super::boxes::choices;
use super::changes::{self, Choice, Chosen, Ended, Saved, Site, Taken};
use super::menu::ways;
use super::outline::{MOST_ITEMS, MOST_LEVELS};
use super::places::{self, FIRST_PAGES, Place};
use super::shown::{Item, Menu, at_each_place, every_menu, items_of};
use super::target::{Look, Target};

/// The screen's address inside the admin.
pub(super) const SCREEN: &str = "nav-menus";

/// What the script, the stylesheet and the views of this screen are served and found under.
pub(super) const FILES: &str = "content";

const GONE: &str = "That menu isn't there any more.";

pub(super) fn routes<U: AdminUser>(route: &mut Router) {
    route.get(&format!("/{SCREEN}"), edit);
    route.post(&format!("/{SCREEN}"), save::<U>);
    route.post(&format!("/{SCREEN}/{{menu}}/delete"), delete::<U>);
    route.get(&format!("/{SCREEN}/locations"), locations);
    route.post(&format!("/{SCREEN}/locations"), choose::<U>);
    route.get(&format!("/{SCREEN}/choices"), choices);
}

/// Where the screen is: `/admin/nav-menus`.
fn at() -> String {
    laravel::config().section::<AdminConfig>().url(SCREEN)
}

/// A page of the screen in the admin's frame.
fn page(name: &str, data: impl Serialize) -> laravel::Result<Framed> {
    let html = view(format!("{FILES}::{name}"), data! { page => data }).render()?;

    Ok(framed("Menus", html)
        .style(FILES, "menus.css")
        .script(FILES, "menus.js"))
}

/// The menu that is opened: `?menu=12`, or `?menu=0` for a new one.
#[laravel::query]
struct Opened {
    menu: Option<String>,
    /// The place that a new one is for.
    place: Option<String>,
}

#[derive(Serialize)]
struct Editor {
    at: String,
    menus: Vec<Named>,
    /// The one that is worked on. Nothing for a new one.
    menu: Option<Menu>,
    places: Vec<Ticked>,
    /// Whether the menu is there and no place shows it.
    is_shown_nowhere: bool,
    boxes: Vec<Offers>,
    /// Said above all: the menu that was asked for isn't there.
    gone: Option<&'static str>,
    /// What the script goes by.
    state: String,
}

/// A menu among those to choose from.
#[derive(Serialize)]
struct Named {
    id: i64,
    name: String,
    /// What the list of menus says: the name, and where the menu is shown.
    label: String,
}

/// A place, as the menu that is worked on can be shown there.
#[derive(Serialize)]
struct Ticked {
    name: String,
    label: String,
    is_ticked: bool,
    /// The menu that is shown there now.
    shown: Option<i64>,
    /// What that one is called, where it is another.
    other: Option<String>,
    /// How many of the site's first pages are shown there now, where that is what there is until it has a menu.
    pages: Option<u64>,
}

/// A box beside the menu, with something to add to it.
#[derive(Serialize)]
struct Offers {
    label: String,
    /// What the script asks the server for, such as `of=page`. Nothing where the page has all of it.
    asks: Option<String>,
    /// What the first list is called: the latest, or the most used.
    first: &'static str,
}

/// `GET {admin}/nav-menus`.
async fn edit(request: Request) -> laravel::Result<Framed> {
    authorize(&request, EDIT_THEME_OPTIONS).await?;
    let asked = request.query::<Opened>().await?;
    let look = Look::of(&request).await?;
    let menus = every_menu().await?;
    let (menu, is_gone) = opened(&menus, asked.menu.as_deref());
    let places = places::all(&look.registry).await?;
    let shown = at_each_place().await?;
    let items = match menu {
        Some(menu) => items_of(menu.id, &look).await?,
        None => Vec::new(),
    };
    let names: BTreeMap<i64, &str> = menus.iter().map(|menu| (menu.id, &*menu.name)).collect();
    let places_of_it = places.iter().map(|place| {
        let shown = shown.get(&place.name).copied();
        let is_here = menu.is_some_and(|menu| shown == Some(menu.id));
        let other = shown.filter(|_| !is_here).and_then(|id| names.get(&id));

        Ticked {
            is_ticked: is_here || (menu.is_none() && asked.place.as_deref() == Some(&place.name)),
            ..Ticked::of(place, shown, other.map(|name| (*name).to_owned()))
        }
    });
    let places_of_it: Vec<Ticked> = places_of_it.collect();

    page(
        "menus",
        Editor {
            at: at(),
            is_shown_nowhere: menu.is_some() && !places.is_empty() && !places_of_it.iter().any(|place| place.is_ticked),
            state: state(menu, &items, &look).to_string(),
            menus: menus.iter().map(|menu| named(menu, &places, &shown)).collect(),
            menu: menu.cloned(),
            places: places_of_it,
            boxes: boxes(&look),
            gone: is_gone.then_some(GONE),
        },
    )
}

/// The menu that `asked` names, or the first there is; and whether the one that was asked for isn't there.
fn opened<'a>(menus: &'a [Menu], asked: Option<&str>) -> (Option<&'a Menu>, bool) {
    let Some(asked) = asked else {
        return (menus.first(), false);
    };
    if asked == "0" {
        return (None, false);
    }
    let found = entry_id(asked).and_then(|id| menus.iter().find(|menu| menu.id == id));

    (found.or_else(|| menus.first()), found.is_none())
}

/// The longest name that the list of menus has in full, in characters. WordPress's own number, and so is the next one.
const LONGEST_IN_THE_LIST: usize = 40;
/// The most places that it names behind a menu.
const MOST_PLACES: usize = 3;

fn named(menu: &Menu, places: &[Place], shown: &BTreeMap<String, i64>) -> Named {
    let mut label: String = menu.name.chars().take(LONGEST_IN_THE_LIST).collect();
    if label.len() < menu.name.len() {
        label.push('…');
    }
    let its: Vec<&str> = places
        .iter()
        .filter(|place| shown.get(&place.name) == Some(&menu.id))
        .map(|place| &*place.label)
        .collect();
    if !its.is_empty() {
        let more = if its.len() > MOST_PLACES { ", …" } else { "" };
        let some = &its[..its.len().min(MOST_PLACES)];
        label = format!("{label} ({}{more})", some.join(", "));
    }

    Named {
        id: menu.id,
        name: menu.name.clone(),
        label,
    }
}

/// What the script goes by.
fn state(menu: Option<&Menu>, items: &[Item], look: &Look) -> Value {
    json!({
        "menu": menu.map(|menu| json!({ "id": menu.id, "version": menu.version })),
        "items": items,
        "site": of_the_site(look),
        "most_items": MOST_ITEMS,
        "most_levels": MOST_LEVELS,
    })
}

/// The pages that the site has by itself.
fn of_the_site(look: &Look) -> Vec<Target> {
    let posts = look.ways.posts.as_ref().map(|_| Target::posts(look));
    let lists = look.ways.lists.iter().map(|(kind, ..)| Target::list(kind.name(), look));

    [Target::front(look)].into_iter().chain(posts).chain(lists).collect()
}

/// The boxes beside the menu: one for each type with pages on the site, for categories and tags where those have any, for the
/// pages that the site has by itself, and for an address that somebody types.
fn boxes(look: &Look) -> Vec<Offers> {
    let of_a_type = |of_type: &Type| Offers {
        label: (*of_type.label).to_owned(),
        asks: Some(format!("of={}", of_type.kind.name())),
        first: "Most Recent",
    };
    let of_terms = |kind: TermKind, label: &str| {
        // Whatever it is called, where it is says whether such a page is there.
        look.ways.term(kind, "a").map(|_| Offers {
            label: label.to_owned(),
            asks: Some(format!("terms={}", kind.noun().0)),
            first: "Most Used",
        })
    };
    let types = look.registry.types().iter();
    let mut types: Vec<&Type> = types
        .filter(|of_type| look.ways.addresses.shows(of_type.kind))
        .collect();
    // Pages come first, as in WordPress: they are what most menus are made of.
    types.sort_by_key(|of_type| of_type.kind != Kind::Page);
    let site = Offers {
        label: if of_the_site(look).len() > 1 {
            "Home and Lists"
        } else {
            "Home"
        }
        .to_owned(),
        asks: None,
        first: "",
    };

    types
        .into_iter()
        .map(of_a_type)
        .chain([site])
        .chain(of_terms(TermKind::Category, "Categories"))
        .chain(of_terms(TermKind::Tag, "Tags"))
        .collect()
}

impl Ticked {
    /// `place`, which has the menu `shown` now, by the name of `other`.
    fn of(place: &Place, shown: Option<i64>, other: Option<String>) -> Self {
        Self {
            name: place.name.clone(),
            label: place.label.clone(),
            is_ticked: shown.is_some(),
            shown,
            other,
            pages: (shown.is_none() && place.begins_with_pages).then_some(FIRST_PAGES),
        }
    }
}

/// What people call each place.
async fn labels(registry: &Registry) -> laravel::Result<BTreeMap<String, String>> {
    let places = places::all(registry).await?.into_iter();

    Ok(places.map(|place| (place.name, place.label)).collect())
}

impl Site {
    async fn of(registry: &Registry) -> laravel::Result<Self> {
        let lists = ways(registry).await?.lists;

        Ok(Self {
            places: places::all(registry)
                .await?
                .into_iter()
                .map(|place| place.name)
                .collect(),
            lists: lists.into_iter().map(|(kind, ..)| kind.name().to_owned()).collect(),
        })
    }
}

/// `POST {admin}/nav-menus`: the script sends a menu as somebody has put it together.
async fn save<U: AdminUser>(request: Request) -> laravel::Result<Response> {
    authorize(&request, EDIT_THEME_OPTIONS).await?;
    let asked = Asked::of(request.parse::<Sent>()?)?;
    let registry = laravel::resolve::<Registry>().await?;
    let site = Site::of(&registry).await?;
    let entered = actor::entered(&request, None).await?;
    let labels = labels(&registry).await?;

    let ended = actor::to_the_end(async move {
        let (who, asked, site, registry) = (&entered, &asked, &site, &*registry);
        let saved = change(who, async |_| {
            Box::pin(changes::save::<U>(who, asked, site, registry)).await
        })
        .await;

        changes::save_told(saved)
    })
    .await;

    Ok(match ended? {
        Ended::Saved(saved) => is_saved(&saved, &request)?,
        Ended::NameTaken => {
            let wrong = InvalidInput::new().with("name", "Another menu has this name. Give this one another.");

            return Err(wrong.into());
        }
        Ended::Stale(version) => in_between(json!({
            "message": "Somebody else saved this menu after you opened it, so yours isn't saved yet.",
            "version": version,
        })),
        Ended::Gone => in_between(json!({
            "message": "Somebody else deleted this menu after you opened it, so yours isn't saved yet.",
            "gone": true,
        })),
        Ended::Taken(taken) => {
            let now: BTreeMap<&str, Option<i64>> = taken
                .iter()
                .map(|taken| (&*taken.place, taken.now.as_ref().map(|(id, _)| *id)))
                .collect();

            in_between(json!({
                "message": format!("{} So yours isn't saved yet.", who_is_there(&taken, &labels)),
                "places": now,
            }))
        }
    })
}

/// Runs `change` for whoever `who` is, and says what became of it.
async fn change<T, F>(who: &Entered, change: F) -> laravel::Result<otwdesign_admin::Made<T>>
where
    F: AsyncFnOnce(&mut Transaction<'_>) -> laravel::Result<T> + Clone,
{
    actor::change(Some(who), change).await
}

/// The answer to a save that something came in between of. The script says what, and can send the menu once more.
fn in_between(what: Value) -> Response {
    Json(what).into_response().with_status(StatusCode::CONFLICT)
}

/// The places that somebody else has chosen a menu for, in a sentence each.
fn who_is_there(taken: &[Taken], labels: &BTreeMap<String, String>) -> String {
    let said: Vec<String> = taken
        .iter()
        .map(|taken| {
            let place = labels.get(&taken.place).unwrap_or(&taken.place);
            match &taken.now {
                Some((_, name)) => {
                    format!("“{place}” shows “{name}” now, which somebody else chose after you opened this page.")
                }
                None => {
                    format!("“{place}” shows no menu any more, which somebody else chose after you opened this page.")
                }
            }
        })
        .collect();

    said.join(" ")
}

/// Where the script goes once the menu is saved, and what is said there.
fn is_saved(saved: &Saved, request: &Request) -> laravel::Result<Response> {
    let what = if saved.is_new { "created" } else { "updated" };
    let mut said = format!("“{}” has been {what}.", saved.name);
    match saved.left_out {
        0 => {}
        1 => said.push_str(" One item was left out: what it led to isn't there any more."),
        many => said.push_str(&format!(
            " {many} items were left out: what they led to isn't there any more."
        )),
    }
    Notice::success(said).on_next_page(request)?;

    Ok(Json(json!({ "to": format!("{}?menu={}", at(), saved.id) })).into_response())
}

/// `POST {admin}/nav-menus/{menu}/delete`.
async fn delete<U: AdminUser>(Params(menu): Params<i64>, request: Request) -> laravel::Result<Redirect> {
    authorize(&request, EDIT_THEME_OPTIONS).await?;
    let entered = actor::entered(&request, None).await?;

    let deleted = actor::to_the_end(async move {
        let who = &entered;

        changes::deletion_told(change(who, async |_| Box::pin(changes::delete::<U>(who, menu)).await).await)
    })
    .await;
    let notice = match deleted? {
        Some(deleted) => Notice::success(format!("“{}” has been deleted.", deleted.name)),
        None => Notice::error(GONE),
    };
    notice.on_next_page(&request)?;

    Ok(Redirect::to(at()))
}

#[derive(Serialize)]
struct Locations {
    at: String,
    menus: Vec<Menu>,
    places: Vec<Ticked>,
}

/// `GET {admin}/nav-menus/locations`: which menu each place shows.
async fn locations(request: Request) -> laravel::Result<Framed> {
    authorize(&request, EDIT_THEME_OPTIONS).await?;
    let registry = laravel::resolve::<Registry>().await?;
    let menus = every_menu().await?;
    let shown = at_each_place().await?;
    let places = places::all(&registry).await?;
    let places = places.iter().map(|place| {
        let shown = shown.get(&place.name).copied();
        let menu = shown.and_then(|id| menus.iter().find(|menu| menu.id == id));

        Ticked::of(place, shown, menu.map(|menu| menu.name.clone()))
    });
    let places = places.collect();

    page(
        "menu-places",
        Locations {
            at: at(),
            menus,
            places,
        },
    )
}

/// The menus that somebody chose, by the place, and those that their page showed there. `0` is none.
#[laravel::input]
struct Chose {
    place: Option<BTreeMap<String, i64>>,
    was: Option<BTreeMap<String, i64>>,
}

/// `POST {admin}/nav-menus/locations`.
async fn choose<U: AdminUser>(request: Request) -> laravel::Result<Redirect> {
    authorize(&request, EDIT_THEME_OPTIONS).await?;
    let Chose { place, was } = request.parse::<Chose>()?;
    let (place, was) = (place.unwrap_or_default(), was.unwrap_or_default());
    let a_menu = |id: &i64| Some(*id).filter(|id| *id != 0);
    let choices: BTreeMap<String, Choice> = place
        .iter()
        .map(|(name, menu)| {
            let choice = Choice {
                menu: a_menu(menu),
                was: was.get(name).and_then(a_menu),
            };

            (name.clone(), choice)
        })
        .collect();
    let registry = laravel::resolve::<Registry>().await?;
    let labels = labels(&registry).await?;
    let places: BTreeSet<String> = labels.keys().cloned().collect();
    let entered = actor::entered(&request, None).await?;

    let chosen = actor::to_the_end(async move {
        let (who, choices, places) = (&entered, &choices, &places);

        changes::choice_told(
            change(who, async |_| {
                Box::pin(changes::choose::<U>(who, choices, places)).await
            })
            .await,
        )
    })
    .await;
    let notice = match chosen? {
        Chosen::Kept { .. } => Notice::success("Menu locations updated."),
        Chosen::Taken(taken) => Notice::error(format!(
            "{} Nothing was changed: choose again.",
            who_is_there(&taken, &labels)
        )),
        Chosen::Gone => Notice::error("A menu that you chose isn't there any more. Nothing was changed: choose again."),
    };
    notice.on_next_page(&request)?;

    Ok(Redirect::to(format!("{}/locations", at())))
}

//! Settings → Reading of a site with a theme: what the front page is, how many posts a list has, and what search engines are asked
//! for.

use std::collections::BTreeMap;

use laravel::db;
use laravel::prelude::Request;
use otwdesign_admin::{
    Field, Group, Invalid, MAX_LOOKUP_OPTIONS, Person, SettingsScreen, Values, When, look_in_turn, searched,
};

use crate::brief::{Brief, in_brief};
use crate::capability::MANAGE_READING;
use crate::entry::{Entry, Kind, TABLE, not_in_the_column, public_now};
use crate::path::paths_of;
use crate::settings::{SLUG, keep_visibility, ticked, visibility};

use super::facts::PER_PAGE;
use super::stored::{Front, MOST_PER_PAGE, front, keep_front};

/// What the front page is: the latest posts, or a page.
const FRONT: &str = "front";
const LATEST_POSTS: &str = "posts";
const A_PAGE: &str = "page";
const HOMEPAGE: &str = "front_page";
const POSTS_PAGE: &str = "posts_page";
const POSTS_PER_PAGE: &str = "posts_per_page";

pub(crate) struct Reading;

impl SettingsScreen for Reading {
    fn slug(&self) -> &str {
        SLUG
    }

    fn label(&self) -> &str {
        "Reading"
    }

    fn capability(&self) -> &str {
        MANAGE_READING
    }

    async fn groups(&self, request: &Request) -> laravel::Result<Vec<Group>> {
        let (front, _) = front().await?;
        let [homepages, posts_pages] = offered(request, &front).await?;
        let is_a_page = || When::is(FRONT, A_PAGE);

        Ok(vec![
            Group::new("Homepage")
                .field(
                    Field::select(
                        FRONT,
                        "Your homepage displays",
                        [(LATEST_POSTS, "Your latest posts"), (A_PAGE, "A page")],
                    )
                    .required()
                    .initial(LATEST_POSTS),
                )
                .field_when(
                    Field::lookup(HOMEPAGE, "Homepage", homepages)
                        .required()
                        .help("While this page isn't published, the latest posts are shown."),
                    is_a_page(),
                )
                .field_when(
                    Field::lookup(POSTS_PAGE, "Posts page", posts_pages)
                        .help("The latest posts are shown at the address of this page, in place of its own text."),
                    is_a_page(),
                ),
            Group::new("Lists").field(
                Field::number(POSTS_PER_PAGE, "Blog pages show at most")
                    .between(1, i64::from(MOST_PER_PAGE))
                    .required()
                    .initial(PER_PAGE.to_string())
                    .help("The number of posts on one page of a list. Older ones are on the pages behind it."),
            ),
            visibility(),
        ])
    }

    /// A page that is on the site now.
    async fn allows_choice(&self, _: &Request, _: &str, value: &str) -> laravel::Result<bool> {
        let Ok(id) = value.parse::<i64>() else {
            return Ok(false);
        };
        let now = laravel::now().timestamp();
        let page = db::table(TABLE)
            .filter(public_now(Kind::Page, now))
            .filter(Entry::id.eq(id));

        Ok(page.count().await? > 0)
    }

    async fn load(&self) -> laravel::Result<Values> {
        let (front, discouraged) = front().await?;
        let displays = if front.page.is_some() { A_PAGE } else { LATEST_POSTS };
        let key = |id: Option<i64>| id.map(|id| id.to_string()).unwrap_or_default();
        let mut values = ticked(discouraged);
        values.extend([
            (FRONT.to_owned(), displays.to_owned()),
            (HOMEPAGE.to_owned(), key(front.page)),
            (POSTS_PAGE.to_owned(), key(front.posts_page)),
            (POSTS_PER_PAGE.to_owned(), front.per_page.to_string()),
        ]);

        Ok(values)
    }

    async fn save(&self, values: Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        let front = chosen(&values);
        if front.page.is_some() && front.page == front.posts_page {
            let taken = "This page is the homepage already. Choose another one, or none.";

            return Ok(Err(Invalid::field(POSTS_PAGE, taken)));
        }
        keep_front(&front).await?;
        keep_visibility(&values).await?;

        Ok(Ok(()))
    }
}

/// What was chosen. Where the homepage has the latest posts, no page is anything else than a page.
fn chosen(values: &Values) -> Front {
    let is_a_page = values.get(FRONT).is_some_and(|front| front == A_PAGE);
    let page = |key: &str| values.get(key).filter(|_| is_a_page).and_then(|id| id.parse().ok());

    Front {
        page: page(HOMEPAGE),
        posts_page: page(POSTS_PAGE),
        per_page: values
            .get(POSTS_PER_PAGE)
            .and_then(|many| many.parse().ok())
            .unwrap_or(PER_PAGE),
    }
}

/// The choices of the two fields for a page: the one that is chosen now first, then those whose titles hold what was typed, or the
/// first ones by their titles.
async fn offered(request: &Request, front: &Front) -> laravel::Result<[Vec<(String, String)>; 2]> {
    let asked = [(HOMEPAGE, front.page), (POSTS_PAGE, front.posts_page)];
    // Both offer the same pages until somebody types something, and so they are read once.
    let first = on_the_site(front.page.into_iter().chain(front.posts_page).collect(), None).await?;
    let mut pages = Vec::new();
    for (field, chosen) in asked {
        pages.push(match searched(request, field) {
            // No index knows what is in a title, so a search is read in its turn.
            Some(typed) => look_in_turn(request, on_the_site(chosen.into_iter().collect(), Some(typed))).await?,
            None => {
                let mut first = first.clone();
                // It keeps the order of the others.
                first.sort_by_key(|page| Some(page.id) != chosen);

                first
            }
        });
    }
    let all: Vec<Brief> = pages.iter().flatten().cloned().collect();
    let paths = paths_of(&all).await?;
    let mut choices = pages.into_iter().map(|pages| choices(pages, &paths));

    Ok([choices.next().unwrap_or_default(), choices.next().unwrap_or_default()])
}

/// The pages that are on the site, as far as a field offers them at once: those that are `chosen` first.
async fn on_the_site(chosen: Vec<i64>, typed: Option<String>) -> laravel::Result<Vec<Brief>> {
    let now = laravel::now().timestamp();
    let mut pages = in_brief(db::table(TABLE)).filter(public_now(Kind::Page, now));
    if let Some(typed) = &typed {
        pages = pages.filter(Entry::title.contains(typed) | Entry::id.is_in(chosen.clone()));
    }
    let pages = pages.in_order_of("id", chosen);
    // A count of choices: it is a hundred.
    let most = u64::try_from(MAX_LOOKUP_OPTIONS).unwrap_or(100);
    let pages = pages
        .order_by(Entry::title.asc())
        .order_by(Entry::id.asc())
        .limit(most)
        .get()
        .await;

    match pages {
        // What was typed is text that the column can't hold: no title has it.
        Err(error) if typed.is_some() && not_in_the_column(&error) => Ok(Vec::new()),
        pages => pages,
    }
}

/// Each of `pages` by its id, with its title. One that stands under another has its address too: a site has more than one page
/// "Contact" then.
fn choices(pages: Vec<Brief>, paths: &BTreeMap<i64, String>) -> Vec<(String, String)> {
    pages
        .into_iter()
        .filter_map(|page| {
            let path = paths.get(&page.id)?;
            let title = if page.title.trim().is_empty() {
                "(no title)"
            } else {
                &page.title
            };
            let name = if page.parent_id.is_some() {
                format!("{title} (/{path})")
            } else {
                title.to_owned()
            };

            Some((page.id.to_string(), name))
        })
        .collect()
}

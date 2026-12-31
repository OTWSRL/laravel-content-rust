//! Where a page is found when its address names the pages above it: `about/team`, for the page `team` under `about`.
//!
//! A path names public pages alone. One that no visitor finds (a draft, one that is planned, one in the Trash) is in
//! nobody's path, and neither is what stands above it: the path begins below. So no path, and no address that
//! [`find_page`] sends somebody on to, says that there is such a page.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use laravel::db::{self, Builder, Driver};
use laravel::time::Timestamp;
use percent_encoding::percent_decode_str;
use serde::Serialize;

use crate::entry::{ALL_BUT_THE_BODY, Entry, Kind, TABLE, driver, find_published, found_by_slug, of_kind, public_now};
use crate::form::MAX_DEPTH;
use crate::term::in_order;

/// A page, and what of it a path is made of.
#[derive(Debug, Clone, db::FromRow)]
pub(crate) struct Step {
    pub(crate) id: i64,
    pub(crate) parent_id: Option<i64>,
    pub(crate) public_slug: String,
}

/// A page that [`find_page`] found.
#[derive(Debug, Clone, Serialize)]
pub struct FoundPage {
    /// The page itself, whole.
    pub page: Entry,
    /// The path it is found at: `about/team`, without a `/` at either end.
    pub path: String,
    /// Whether it was asked for at another path than this one, such as its old one. Send whoever asked on to `path`.
    pub moved: bool,
}

/// A page of [`page_tree`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageInTree {
    /// The page's key.
    pub id: i64,
    /// The title, as plain text.
    pub title: String,
    /// The slug of its own: the last part of `path`.
    pub public_slug: String,
    /// The path the page is found at: `about/team`.
    pub path: String,
    /// How many pages stand above it in its path: 0 for one at the top.
    pub level: usize,
    /// The page it stands under here, or nothing at the top. Its own parent may be another one, that isn't public.
    pub parent_id: Option<i64>,
    /// Its place among its siblings: lower numbers first.
    pub menu_order: i32,
    /// When it was last saved.
    pub updated_at: Timestamp,
}

/// Whether a slug can be a part of a path. The admin gives a page none that can't, and something else may have stored one.
fn is_a_part(slug: &str) -> bool {
    !matches!(slug, "" | "." | "..") && !slug.contains('/')
}

/// The pages from the top down to `page`, by their keys, where `public` has the public ones above it: it begins below the
/// first that isn't among them. One that has no beginning, as only something else can have stored it (a page above itself,
/// or more of them than pages go deep), is of the page alone.
fn line<'a>(page: &'a Step, public: &'a HashMap<i64, Step>) -> Vec<&'a Step> {
    let mut line = vec![page];
    while let Some(above) = line[line.len() - 1].parent_id.and_then(|parent| public.get(&parent))
        && is_a_part(&above.public_slug)
    {
        if line.len() == MAX_DEPTH {
            return vec![page];
        }
        line.push(above);
    }
    line.reverse();

    line
}

/// The path of a line, or `None` where no address leads to its last page.
fn path(line: &[&Step]) -> Option<String> {
    let slugs: Vec<&str> = line.iter().map(|step| step.public_slug.as_str()).collect();

    slugs
        .last()
        .is_some_and(|slug| is_a_part(slug))
        .then(|| slugs.join("/"))
}

/// The public ones among the pages that `first` holds for and the pages above each, `pages` of them at most, the first
/// included: one statement, however many pages.
fn upwards(first: db::Raw, pages: usize, now: Timestamp) -> laravel::Result<Builder> {
    let steps = i64::try_from(pages)?;
    let line = db::raw!(
        "(with recursive line (id, above, step) as (\
             select id, parent_id, 1 from content_entries where {first} \
             union \
             select higher.id, higher.parent_id, line.step + 1 \
             from content_entries higher join line on higher.id = line.above \
             where line.step < {steps}\
         ) select id from line) line"
    );
    // Each is looked up by its key and judged after that. Left to themselves SQLite and PostgreSQL begin with all pages:
    // the one has no better index for the rules, and the other expects them to leave one row of it.
    let by_key = |pages| db::table(pages).filter(Entry::id.is_in(db::table(line.clone()).select(["line.id"])));
    let pages = match driver() {
        Some(Driver::Sqlite) => by_key(db::raw!("content_entries not indexed")),
        Some(Driver::Postgres) => db::table(line).cross_join(db::raw!(
            "lateral (select * from content_entries where id = line.id offset 0) content_entries"
        )),
        _ => by_key(db::raw!("content_entries")),
    };

    Ok(pages.filter(public_now(Kind::Page, now)))
}

/// The public pages above any whose parent is among `parents`, with those parents.
fn above(parents: Vec<i64>, now: Timestamp) -> laravel::Result<Builder> {
    let line = upwards(db::raw!("id in ({...parents})"), MAX_DEPTH, now)?;

    Ok(line.select([
        "content_entries.id",
        "content_entries.parent_id",
        "content_entries.public_slug",
    ]))
}

/// The public page with the slug `slug`, whole, and the public ones above it, without their bodies: nothing shows those,
/// and one may be of 500,000 characters.
fn with_those_above(slug: &str, now: Timestamp) -> laravel::Result<Builder> {
    let its = of_kind(Kind::Page) & Entry::public_slug.eq(slug);
    // One more than `above` reads, for the page itself.
    let line = upwards(db::raw!("{its}"), MAX_DEPTH + 1, now)?;
    let body = db::raw!("case when content_entries.public_slug = {slug} then content_entries.body else '' end");

    Ok(line
        .select(ALL_BUT_THE_BODY.map(|column| format!("{TABLE}.{column}")))
        .add_select([db::expr(body).alias("body")]))
}

/// The paths of public pages, by their keys. It asks nothing where none has a parent, and has none for a page that no
/// address leads to.
pub(crate) async fn paths(pages: &[Step], now: Timestamp) -> laravel::Result<BTreeMap<i64, String>> {
    let parents: BTreeSet<i64> = pages.iter().filter_map(|page| page.parent_id).collect();
    let public: Vec<Step> = if parents.is_empty() {
        Vec::new()
    } else {
        above(parents.into_iter().collect(), now)?.get().await?
    };
    let public: HashMap<i64, Step> = public.into_iter().map(|step| (step.id, step)).collect();

    Ok(pages
        .iter()
        .filter_map(|page| Some((page.id, path(&line(page, &public))?)))
        .collect())
}

/// The path `page` is found at, for a link to it: `about/team`, or its slug alone where it is at the top. `None` for a
/// page that isn't public, and for a post. In a link each part of it is percent-encoded, as
/// [`SiteAddress::of`](otwdesign_admin::SiteAddress::of) does it.
///
/// It asks the database nothing for a page at the top, and one statement for any other. For the paths of many pages
/// ask [`page_tree`].
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn path_of(page: &Entry) -> laravel::Result<Option<String>> {
    let Some(step) = step_of(page) else {
        return Ok(None);
    };

    Ok(paths(&[step], laravel::now().timestamp()).await?.remove(&page.id))
}

/// What a path is made of for `page`, or `None` where it is no public page.
fn step_of(page: &Entry) -> Option<Step> {
    let (Kind::Page, true, Some(slug)) = (page.kind, page.is_public(), &page.public_slug) else {
        return None;
    };

    Some(Step {
        id: page.id,
        parent_id: page.parent_id,
        public_slug: slug.clone(),
    })
}

/// The public page with the slug `slug` and its path, by one statement for a page at the top and by two for any other.
async fn at_the_top(slug: &str) -> laravel::Result<Option<(Entry, String)>> {
    let Some(page) = find_published(Kind::Page, slug).await? else {
        return Ok(None);
    };

    Ok(path_of(&page).await?.map(|path| (page, path)))
}

/// The same by one statement, which costs a page at the top more than its own does.
async fn under_others(slug: &str) -> laravel::Result<Option<(Entry, String)>> {
    let line = with_those_above(slug, laravel::now().timestamp())?;
    let line = found_by_slug(slug, line.get::<Entry>()).await?;
    let public: HashMap<i64, Step> = line.iter().filter_map(step_of).map(|step| (step.id, step)).collect();
    // The spelling it is stored under alone, as `find_published` takes it.
    let Some(page) = line.into_iter().find(|page| page.public_slug.as_deref() == Some(slug)) else {
        return Ok(None);
    };
    let path = public.get(&page.id).and_then(|step| path(&self::line(step, &public)));

    Ok(path.map(|path| (page, path)))
}

/// The page at `path`, and the path it is found at.
///
/// ```ignore
/// /// What no route and no file has: `route.fallback(pages::show)`.
/// pub async fn show(request: Request) -> laravel::Result<Response> {
///     let Some(FoundPage { page, path, moved }) = find_page(request.path()).await? else {
///         laravel::abort!(404);
///     };
///     if moved {
///         return Ok(Redirect::to(address(&path)?).into_response());
///     }
///     // …
/// }
/// ```
///
/// `path` is the one of an address: `/about/team`, percent-encoded or not. A `/` at either end says nothing.
///
/// The page is found by the last part, which no two public pages share, whatever stands before it. So one that was moved
/// under another page is found at its old address too, and is `moved`.
///
/// What stood before it is not judged: whether it named a page that isn't public, or one that never was, the answer is
/// the same.
///
/// It is one statement for a page asked for at its path. One under others that is asked for by its slug alone takes one more.
///
/// # Errors
///
/// Returns the database's error when a query fails.
pub async fn find_page(path: &str) -> laravel::Result<Option<FoundPage>> {
    let asked = path.strip_prefix('/').unwrap_or(path);
    let asked = asked.strip_suffix('/').unwrap_or(asked);
    // Part by part: a `/` that is written `%2F` is one within a part, and no page has such a part.
    let parts: Result<Vec<_>, _> = asked
        .split('/')
        .map(|part| percent_decode_str(part).decode_utf8())
        .collect();
    let Ok(parts) = parts else {
        // Bytes that are no text are in no slug.
        return Ok(None);
    };
    let Some(slug) = parts.last().filter(|slug| is_a_part(slug)) else {
        return Ok(None);
    };
    // Where an address names pages above it, the page is most likely under some.
    let found = if parts.len() == 1 {
        at_the_top(slug).await?
    } else {
        under_others(slug).await?
    };

    Ok(found.map(|(page, path)| FoundPage {
        page,
        moved: !path.split('/').eq(parts.iter().map(|part| part.as_ref())),
        path,
    }))
}

/// Every public page in the order of a menu, each after the one it stands under, with its path: for a menu of the pages, a
/// list of them, or a sitemap.
///
/// ```ignore
/// for page in page_tree().await? {
///     // page.level, page.title, address.of(&page.path)
/// }
/// ```
///
/// Siblings stand by their `menu_order`, and those of one place by their titles, as in WordPress's `wp_list_pages`. A page
/// under one that isn't public is at the top.
///
/// It is one statement and reads no body and no excerpt. It has every page there is: a site with thousands keeps what it
/// makes of them.
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn page_tree() -> laravel::Result<Vec<PageInTree>> {
    #[derive(db::FromRow)]
    struct Read {
        id: i64,
        title: String,
        public_slug: String,
        parent_id: Option<i64>,
        menu_order: i32,
        updated_at: Timestamp,
    }

    let mut pages: Vec<Read> = db::table(TABLE)
        .filter(public_now(Kind::Page, laravel::now().timestamp()))
        .select(["id", "title", "public_slug", "parent_id", "menu_order", "updated_at"])
        .get()
        .await?;
    pages.sort_by_cached_key(|page| (page.menu_order, in_order(&page.title), page.id));
    let public: HashMap<i64, Step> = pages
        .iter()
        .map(|page| {
            let step = Step {
                id: page.id,
                parent_id: page.parent_id,
                public_slug: page.public_slug.clone(),
            };
            (page.id, step)
        })
        .collect();

    // What stands under each. A page's line is its parent's and itself, so every page is reached from the top.
    let mut under: HashMap<Option<i64>, Vec<PageInTree>> = HashMap::new();
    for page in pages {
        let line = line(&public[&page.id], &public);
        let Some(path) = path(&line) else { continue };
        let parent_id = line.len().checked_sub(2).map(|parent| line[parent].id);
        under.entry(parent_id).or_default().push(PageInTree {
            id: page.id,
            level: line.len() - 1,
            title: page.title,
            public_slug: page.public_slug,
            path,
            parent_id,
            menu_order: page.menu_order,
            updated_at: page.updated_at,
        });
    }
    let mut tree = Vec::with_capacity(public.len());
    let mut next = under.remove(&None).unwrap_or_default();
    next.reverse();
    while let Some(page) = next.pop() {
        next.extend(under.remove(&Some(page.id)).unwrap_or_default().into_iter().rev());
        tree.push(page);
    }

    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: i64, parent_id: Option<i64>, public_slug: &str) -> Step {
        Step {
            id,
            parent_id,
            public_slug: public_slug.to_owned(),
        }
    }

    #[test]
    fn a_path_begins_where_the_line_of_public_pages_does_and_is_the_slug_alone_where_none_does() {
        let mut public: HashMap<i64, Step> = [
            step(1, None, "about"),
            step(2, Some(1), "team"),
            // Under a page that isn't among the public ones.
            step(4, Some(3), "hidden-above"),
            step(5, Some(4), "below"),
            // Under itself, and two above each other.
            step(6, Some(6), "itself"),
            step(7, Some(8), "seven"),
            step(8, Some(7), "eight"),
            // Slugs that are no part of a path.
            step(9, None, "a/b"),
            step(10, Some(9), "under-a-slash"),
            step(11, None, ".."),
            step(12, Some(11), "under-dots"),
            step(13, None, ""),
        ]
        .into_iter()
        .map(|step| (step.id, step))
        .collect();
        for (id, expected) in [
            (1, Some("about")),
            (2, Some("about/team")),
            (4, Some("hidden-above")),
            (5, Some("hidden-above/below")),
            (6, Some("itself")),
            (7, Some("seven")),
            (8, Some("eight")),
            (9, None),
            (10, Some("under-a-slash")),
            (11, None),
            (12, Some("under-dots")),
            (13, None),
        ] {
            assert_eq!(path(&line(&public[&id], &public)).as_deref(), expected, "{id}");
        }

        // As deep as pages go, and no further.
        for id in 100..115 {
            public.insert(id, step(id, (id > 100).then(|| id - 1), &format!("p{id}")));
        }
        let deepest = path(&line(&public[&109], &public)).unwrap();
        assert_eq!(deepest, "p100/p101/p102/p103/p104/p105/p106/p107/p108/p109");
        assert_eq!(path(&line(&public[&110], &public)).as_deref(), Some("p110"));
        assert_eq!(path(&line(&public[&114], &public)).as_deref(), Some("p114"));
    }
}

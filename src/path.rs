//! Where an entry that stands under others is found: `about/team`, for the page `team` under `about`.
//!
//! A path names public entries alone. One that no visitor finds (a draft, one that is planned, one in the Trash) is in
//! nobody's path, and no address that somebody is sent on to says that there is such an entry. What becomes of those under
//! it is not the same for every type:
//!
//! - **Pages.** The path begins below it. No two public pages share a slug, so a page is found by its last part wherever it
//!   stands.
//! - **A nested type that was added.** What stands under it isn't on the site either. Two entries may share a slug, each
//!   under another one, so an entry is found from the top down, part by part.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use laravel::db::{self, AssertSqlSafe, Builder, Condition, Driver, IntoExpr};
use laravel::time::Timestamp;
use percent_encoding::percent_decode_str;
use serde::Serialize;

use crate::brief::Brief;
use crate::entry::{
    ALL_BUT_THE_BODY, Entry, Kind, Loose, TABLE, driver, find_published, found_by_slug, is_in_its_place, its_own_part,
    of_kind, public_at, public_now, whole,
};
use crate::form::MAX_DEPTH;
use crate::old_addresses;
use crate::term::in_order;

/// An entry, and what of it a path is made of.
#[derive(Debug, Clone, db::FromRow)]
pub(crate) struct Step {
    pub(crate) id: i64,
    pub(crate) parent_id: Option<i64>,
    /// As the table has it: for an entry of an added type under another one, with that one's key before it.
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

/// An entry that [`find_by_path`] found.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct Found {
    /// The entry itself, whole.
    pub entry: Entry,
    /// The path it is found at: `guides/install`, without a `/` at either end.
    pub path: String,
    /// Whether it was asked for at another path than this one. Send whoever asked on to `path`.
    pub moved: bool,
}

/// A page of [`page_tree`], or an entry of [`tree_of`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageInTree {
    /// Its key.
    pub id: i64,
    /// The title, as plain text.
    pub title: String,
    /// The slug of its own: the last part of `path`.
    pub public_slug: String,
    /// The path it is found at: `about/team`.
    pub path: String,
    /// How many stand above it in its path: 0 for one at the top.
    pub level: usize,
    /// The one it stands under here, or nothing at the top. A page's own parent may be another one, that isn't public.
    pub parent_id: Option<i64>,
    /// Its place among its siblings: lower numbers first.
    pub menu_order: i32,
    /// When it was last saved.
    pub updated_at: Timestamp,
}

/// What a link to an entry takes: see [`links_to`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct EntryLink {
    /// What it is: each type is at an address of its own.
    pub kind: Kind,
    /// The title, as plain text.
    pub title: String,
    /// The path it is found at, or its slug, where its type has nothing under anything.
    pub path: String,
}

/// Whether a slug can be a part of a path. The admin gives an entry none that can't, and something else may have stored one.
pub(crate) fn is_a_part(slug: &str) -> bool {
    !matches!(slug, "" | "." | "..") && !slug.contains('/')
}

/// The entries from the top down to `one`, by their keys, where `public` has the public ones above it: it begins below the
/// first that isn't among them. One that has no beginning, as only something else can have stored it (an entry above itself,
/// or more of them than entries go deep), is of the entry alone.
fn line<'a>(one: &'a Step, public: &'a HashMap<i64, Step>) -> Vec<&'a Step> {
    let mut line = vec![one];
    while let Some(above) = line[line.len() - 1].parent_id.and_then(|parent| public.get(&parent))
        && is_a_part(&above.public_slug)
    {
        if line.len() == MAX_DEPTH {
            return vec![one];
        }
        line.push(above);
    }
    line.reverse();

    line
}

/// The path of a line, or `None` where no address leads to its last entry.
fn path(line: &[&Step]) -> Option<String> {
    let slugs: Vec<&str> = line.iter().map(|step| step.public_slug.as_str()).collect();

    slugs
        .last()
        .is_some_and(|slug| is_a_part(slug))
        .then(|| slugs.join("/"))
}

/// Whether an entry of `kind` whose line this is stands on the site: a page does wherever it is, and an entry of an added
/// type where the line goes up to the top.
fn is_whole(kind: Kind, line: &[&Step]) -> bool {
    !matches!(kind, Kind::Own(_)) || line.first().is_some_and(|top| top.parent_id.is_none())
}

/// `steps` by their keys, each with its own part of the path alone.
fn by_key(kind: Kind, steps: impl IntoIterator<Item = Step>) -> HashMap<i64, Step> {
    steps.into_iter().map(|step| (step.id, its_part(kind, step))).collect()
}

/// `step` with its own part of the path alone. An entry of an added type that something else stored for another place has none: it
/// isn't found at its own.
fn its_part(kind: Kind, step: Step) -> Step {
    if !matches!(kind, Kind::Own(_)) {
        return step;
    }
    let public_slug = if is_in_its_place(kind, step.parent_id, &step.public_slug) {
        its_own_part(kind, &step.public_slug).to_owned()
    } else {
        String::new()
    };

    Step { public_slug, ..step }
}

/// Those that are `public` among the entries that `first` holds for and the ones above each, `steps` of them at most, the
/// first included: one statement, however many entries.
pub(crate) fn upwards(first: db::Raw, steps: usize, public: Condition) -> laravel::Result<Builder> {
    let steps = i64::try_from(steps)?;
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

    Ok(pages.filter(public))
}

/// The public entries of `kind` above any whose parent is among `parents`, with those parents.
fn above(kind: Kind, parents: Vec<i64>, now: Timestamp) -> laravel::Result<Builder> {
    let line = upwards(db::raw!("id in ({...parents})"), MAX_DEPTH, public_now(kind, now))?;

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
    let line = upwards(db::raw!("{its}"), MAX_DEPTH + 1, public_now(Kind::Page, now))?;
    let body = db::raw!("case when content_entries.public_slug = {slug} then content_entries.body else '' end");

    Ok(line
        .select(ALL_BUT_THE_BODY.map(|column| format!("{TABLE}.{column}")))
        .add_select([db::expr(body).alias("body")]))
}

/// The paths of public entries of `kind`, by their keys. It asks nothing where none has a parent, and has none for an entry
/// that no address leads to.
pub(crate) async fn paths(kind: Kind, entries: &[Step], now: Timestamp) -> laravel::Result<BTreeMap<i64, String>> {
    let parents: BTreeSet<i64> = entries.iter().filter_map(|entry| entry.parent_id).collect();
    let public: Vec<Step> = if parents.is_empty() {
        Vec::new()
    } else {
        above(kind, parents.into_iter().collect(), now)?.get().await?
    };
    let public = by_key(kind, public);

    Ok(entries
        .iter()
        .filter_map(|entry| {
            let entry = its_part(kind, entry.clone());
            let line = line(&entry, &public);

            Some((entry.id, is_whole(kind, &line).then(|| path(&line)).flatten()?))
        })
        .collect())
}

/// The path `entry` is found at, for a link to it: `about/team`, or its slug alone where it is at the top. `None` for one
/// that isn't on the site: it isn't public, or, in a nested type, one above it isn't. `None` for a post too, which is found
/// by its slug. In a link each part of it is percent-encoded, as
/// [`SiteAddress::of`](otwdesign_admin::SiteAddress::of) does it.
///
/// It asks the database nothing for an entry at the top, and one statement for any other. For the paths of a list ask
/// [`paths_of`], and for those of every entry [`page_tree`] or [`tree_of`].
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn path_of(entry: &Entry) -> laravel::Result<Option<String>> {
    let Some(step) = step_of(entry) else {
        return Ok(None);
    };

    Ok(paths(entry.kind, &[step], laravel::now().timestamp())
        .await?
        .remove(&entry.id))
}

/// The paths of the entries of a list, by their keys. One that no address leads to is not in the answer, and a post is there
/// with its slug.
///
/// ```ignore
/// let docs = published(Kind::own("docs")).limit(10).in_brief().await?;
/// let paths = paths_of(&docs).await?;
/// ```
///
/// It is one statement for a list of one type, and none where nothing in it stands under anything.
///
/// # Errors
///
/// Returns the database's error when a query fails.
pub async fn paths_of(entries: &[Brief]) -> laravel::Result<BTreeMap<i64, String>> {
    let now = laravel::now().timestamp();
    let mut by_kind: BTreeMap<Kind, Vec<Step>> = BTreeMap::new();
    for entry in entries {
        by_kind.entry(entry.kind).or_default().push(Step {
            id: entry.id,
            // A post is under nothing, whatever its row says.
            parent_id: entry.parent_id.filter(|_| entry.kind != Kind::Post),
            public_slug: entry.public_slug.clone(),
        });
    }
    let mut found = BTreeMap::new();
    for (kind, steps) in by_kind {
        found.append(&mut paths(kind, &steps, now).await?);
    }

    Ok(found)
}

/// What a link to each of the entries with the keys `ids` takes, by its key: for a menu or a list whose entries somebody
/// chose. An entry that isn't on the site now, or isn't there any more, is not in the answer.
///
/// ```ignore
/// let links = links_to(&[12, 7]).await?;
/// if let Some(link) = links.get(&12) {
///     // link.kind, link.title, link.path
/// }
/// ```
///
/// It is one statement, whatever types they are of and wherever they stand.
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn links_to(ids: &[i64]) -> laravel::Result<BTreeMap<i64, EntryLink>> {
    #[derive(db::FromRow)]
    struct Read {
        id: i64,
        parent_id: Option<i64>,
        kind: Loose<String>,
        title: String,
        public_slug: String,
    }

    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let asked: BTreeSet<i64> = ids.iter().copied().collect();
    let keys: Vec<i64> = asked.iter().copied().collect();
    let read: Vec<Read> = upwards(
        db::raw!("id in ({...keys})"),
        MAX_DEPTH + 1,
        public_at(laravel::now().timestamp()),
    )?
    .select([
        "content_entries.id",
        "content_entries.parent_id",
        "content_entries.title",
        "content_entries.public_slug",
    ])
    .add_select([db::col("content_entries.type").alias("kind")])
    .get()
    .await?;
    // An entry stands under those of its own type alone. One of a type that this application doesn't know is nobody's.
    let mut public: BTreeMap<Kind, HashMap<i64, Step>> = BTreeMap::new();
    let mut titles = Vec::new();
    for row in read {
        let Some(kind) = Kind::named(&row.kind.0) else {
            continue;
        };
        let step = Step {
            id: row.id,
            parent_id: row.parent_id.filter(|_| kind != Kind::Post),
            public_slug: row.public_slug,
        };
        public.entry(kind).or_default().insert(row.id, its_part(kind, step));
        if asked.contains(&row.id) {
            titles.push((row.id, kind, row.title));
        }
    }

    Ok(titles
        .into_iter()
        .filter_map(|(id, kind, title)| {
            let public = &public[&kind];
            let line = line(&public[&id], public);
            let path = is_whole(kind, &line).then(|| path(&line)).flatten()?;

            Some((id, EntryLink { kind, title, path }))
        })
        .collect())
}

/// What a path is made of for `entry`, or `None` where it isn't public, and for a post.
fn step_of(entry: &Entry) -> Option<Step> {
    let (Kind::Page | Kind::Own(_), true, Some(slug)) = (entry.kind, entry.is_public(), &entry.public_slug) else {
        return None;
    };

    Some(Step {
        id: entry.id,
        parent_id: entry.parent_id,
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

    Ok(the_page(slug, line))
}

/// The page with the slug `slug` among `line`, which has the public ones above it too, and its path.
fn the_page(slug: &str, line: Vec<Entry>) -> Option<(Entry, String)> {
    let public: HashMap<i64, Step> = line.iter().filter_map(step_of).map(|step| (step.id, step)).collect();
    // The spelling it is stored under alone, as `find_published` takes it.
    let page = line
        .into_iter()
        .find(|page| page.public_slug.as_deref() == Some(slug))?;
    let path = public.get(&page.id).and_then(|step| path(&self::line(step, &public)))?;

    Some((page, path))
}

/// The parts of the path of an address, each as it is stored: `/about/t%C3%A9am/` has two. `None` where no text is in it.
fn parts(path: &str) -> Option<Vec<Cow<'_, str>>> {
    let asked = path.strip_prefix('/').unwrap_or(path);
    let asked = asked.strip_suffix('/').unwrap_or(asked);

    // Part by part: a `/` that is written `%2F` is one within a part, and no entry has such a part. Bytes that are no text
    // are in no slug.
    asked
        .split('/')
        .map(|part| percent_decode_str(part).decode_utf8().ok())
        .collect()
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
/// Where there is none, it is the page that was public under that slug last, which is `moved` too: a page that has another
/// slug by now is found at every address it had.
///
/// It is one statement for a page asked for at its path. One under others that is asked for by its slug alone takes one more,
/// and so does an address that leads nowhere.
///
/// # Errors
///
/// Returns the database's error when a query fails.
pub async fn find_page(path: &str) -> laravel::Result<Option<FoundPage>> {
    let Some(parts) = parts(path) else {
        return Ok(None);
    };

    let found = or_who_had_it(&[Kind::Page], &parts, page_at(&parts).await?).await?;

    Ok(found.map(|found| FoundPage {
        page: found.entry,
        path: found.path,
        moved: found.moved,
    }))
}

/// What was `found` at `parts`, or else where the one of `kinds` is now that was there last.
async fn or_who_had_it(kinds: &[Kind], parts: &[Cow<'_, str>], found: Option<Found>) -> laravel::Result<Option<Found>> {
    match found {
        None => old_addresses::whose_it_was(kinds, parts).await,
        found => Ok(found),
    }
}

/// The public page whose slug is the last of `parts`.
async fn page_at(parts: &[Cow<'_, str>]) -> laravel::Result<Option<Found>> {
    let Some(slug) = parts.last().filter(|slug| is_a_part(slug)) else {
        return Ok(None);
    };
    // Where an address names pages above it, the page is most likely under some.
    let found = if parts.len() == 1 {
        at_the_top(slug).await?
    } else {
        under_others(slug).await?
    };

    Ok(found.map(|(page, path)| Found::of(page, path, parts)))
}

impl Found {
    /// `entry`, which is found at `path` and was asked for at `parts`.
    pub(crate) fn of(entry: Entry, path: String, parts: &[Cow<'_, str>]) -> Self {
        Self {
            entry,
            moved: !path.split('/').eq(parts.iter().map(Cow::as_ref)),
            path,
        }
    }
}

/// The entry at `path` among those of `kinds`, which share one address: several types, or a type and the pages, may all be
/// at `/{path}`.
///
/// ```ignore
/// /// What no route and no file has: `route.fallback(content::show)`.
/// pub async fn show(request: Request) -> laravel::Result<Response> {
///     let shared = [Kind::Page, Kind::own("docs")];
///     let Some(Found { entry, path, moved, .. }) = find_by_path(&shared, request.path()).await? else {
///         laravel::abort!(404);
///     };
///     // …
/// }
/// ```
///
/// `path` is the one of an address: `/guides/install`, percent-encoded or not. A `/` at either end says nothing. Where the
/// type's address has something before it, `/docs/{path}`, hand in what stands in the place of `{path}`.
///
/// An entry of a nested type is found from the top down, each part by its own slug among what stands under the one before.
/// One under an entry that isn't public isn't on the site. A page is found as [`find_page`] finds it, and a post and an entry
/// of a flat type by a slug that stands alone. Where the same path leads to two, the first of `kinds` has it, and one that is
/// `moved` comes after every other.
///
/// Where nothing is found, it is the entry that was public there last, which is `moved` too, whatever has another name or
/// another place since: that entry or one that it stood under. One that isn't on the site now answers as one that never was.
///
/// It is one statement, however many kinds there are and however deep the entry stands. A page under others that is asked for
/// by its slug alone takes one more, and so does an address that leads nowhere.
///
/// # Errors
///
/// Returns the database's error when a query fails.
pub async fn find_by_path(kinds: &[Kind], path: &str) -> laravel::Result<Option<Found>> {
    let Some(parts) = parts(path) else {
        return Ok(None);
    };
    let found = if let [Kind::Page] = kinds {
        page_at(&parts).await?
    } else {
        one_at(kinds, &parts).await?
    };

    or_who_had_it(kinds, &parts, found).await
}

/// The public entry at `parts`, of the first of `kinds` that has one there.
async fn one_at(kinds: &[Kind], parts: &[Cow<'_, str>]) -> laravel::Result<Option<Found>> {
    let now = laravel::now().timestamp();
    let Some(slug) = parts.last() else {
        return Ok(None);
    };
    let mut asked = Vec::new();
    for kind in kinds {
        asked.extend(those_at(*kind, parts, now)?);
    }
    // A NUL is in no slug, and PostgreSQL takes no text with one in it.
    if asked.is_empty() || parts.iter().any(|part| part.contains('\0')) {
        return Ok(None);
    }
    let asked = match asked.len() {
        1 => asked.remove(0),
        _ => db::union_all(asked),
    };
    let mut read = found_by_slug(slug, asked.get::<Entry>()).await?;
    let mut moved = None;
    for kind in kinds {
        let (its, others) = read.into_iter().partition(|entry| entry.kind == *kind);
        read = others;
        let found = if *kind == Kind::Page {
            the_page_of(slug, its, parts).await?
        } else {
            // The database compared it its own way: see `find_published`.
            its.into_iter()
                .find(|entry| its_own_part(*kind, entry.public_slug.as_deref().unwrap_or_default()) == slug)
                .map(|entry| Found {
                    entry,
                    path: parts.join("/"),
                    moved: false,
                })
        };
        match found {
            Some(found) if found.moved => moved = moved.or(Some(found)),
            Some(found) => return Ok(Some(found)),
            None => {}
        }
    }

    Ok(moved)
}

/// The page with the slug `slug` out of what was read for `parts`: with the pages above it, where the address names some,
/// and otherwise alone.
async fn the_page_of(slug: &str, read: Vec<Entry>, parts: &[Cow<'_, str>]) -> laravel::Result<Option<Found>> {
    let found = if parts.len() > 1 {
        the_page(slug, read)
    } else {
        match read.into_iter().find(|page| page.public_slug.as_deref() == Some(slug)) {
            Some(page) => path_of(&page).await?.map(|path| (page, path)),
            None => None,
        }
    };

    Ok(found.map(|(page, path)| Found::of(page, path, parts)))
}

/// What [`find_by_path`] reads for entries of `kind` at `parts`, or `None` where there can be none.
fn those_at(kind: Kind, parts: &[Cow<'_, str>], now: Timestamp) -> laravel::Result<Option<Builder>> {
    let Some((slug, above)) = parts.split_last() else {
        return Ok(None);
    };
    // A post stands alone, and an import may have given it a slug with a `/` in it, which its address has as `%2F`. In a slug of
    // the others that would be a place.
    if !is_a_part(slug) && (kind != Kind::Post || slug.is_empty()) {
        return Ok(None);
    }
    let is_it = match (kind, above) {
        (_, []) => Entry::public_slug.eq(&**slug),
        (Kind::Page, _) => return with_those_above(slug, now).map(Some),
        (Kind::Own(_), _) if parts.len() <= MAX_DEPTH && above.iter().all(|slug| is_a_part(slug)) => {
            is_under(the_one_at(kind, above, now), slug)
        }
        _ => return Ok(None),
    };

    Ok(Some(whole(
        db::table(TABLE).filter(public_now(kind, now)).filter(is_it),
    )))
}

/// The key of the public entry of `kind` at `parts`, one at least, found from the top down: a query within a query for each
/// part, which goes by the unique index to one row.
fn the_one_at(kind: Kind, parts: &[Cow<'_, str>], now: Timestamp) -> Option<Builder> {
    parts.iter().fold(None, |above, slug| {
        Some(
            db::table(TABLE)
                .filter(public_now(kind, now))
                .filter(is_under(above, slug))
                .filter(to_the_letter(slug))
                .select(["content_entries.id"]),
        )
    })
}

/// Whether an entry of an added type has the slug `slug` under the one whose key `above` gives, or at the top: by what
/// [`in_its_place`](crate::entry::in_its_place) says. Where `above` gives none, no entry is it.
pub(crate) fn is_under(above: Option<impl IntoExpr>, slug: &str) -> Condition {
    let Some(above) = above.map(IntoExpr::into_expr) else {
        return Entry::public_slug.eq(slug);
    };
    let slug = format!("/{slug}");

    Condition::from(match driver() {
        Some(Driver::MySql | Driver::MariaDb) => db::raw!("content_entries.public_slug = concat({above}, {slug})"),
        Some(Driver::Postgres) => db::raw!("content_entries.public_slug = {above}::text || {slug}::text"),
        _ => db::raw!("content_entries.public_slug = {above} || {slug}"),
    })
}

/// Whether what ends with `slug` in the index ends with it letter for letter. MySQL and MariaDB have found `Guides` for
/// `guides` by then, and an entry that answered at every spelling would have no end of addresses.
pub(crate) fn to_the_letter(slug: &str) -> Option<Condition> {
    if !matches!(driver(), Some(Driver::MySql | Driver::MariaDb)) {
        return None;
    }
    let long = i64::try_from(slug.len()).unwrap_or(i64::MAX);

    Some(Condition::from(db::raw!(
        "right(cast(convert(content_entries.public_slug using utf8mb4) as binary), {long}) = \
         cast(convert({slug} using utf8mb4) as binary)"
    )))
}

/// Whether everything above an entry of `kind` is public at `now`, asked of a row of a statement about such entries. `None`
/// for posts and pages, which are on the site whatever is above them.
///
/// It looks up from the entry, from one to the next by their keys, and stops at the top or at the first that isn't public:
/// so a list of ten asks about ten. Nothing that has no top is on the site, and nothing deeper than entries go.
///
/// Each step asks for the key of the one above. Asked whether there is one (`exists`), PostgreSQL plans every step in two
/// ways, and with it all the steps within it: 512 plans for the last of nine.
pub(crate) fn all_above_are_public(kind: Kind, now: Timestamp) -> Option<Condition> {
    if !matches!(kind, Kind::Own(_)) {
        return None;
    }
    // Each step is a table of its own by its name, and has of the entry no more than the next one asks for. The names are
    // numbers of ours.
    let step = |number: usize| {
        if number == 0 {
            TABLE.to_owned()
        } else {
            format!("above_{number}")
        }
    };
    let parent_of = |number: usize| format!("{}.parent_id", step(number));
    let at_the_top = |number: usize| db::col(parent_of(number)).is_null();

    Some((1..MAX_DEPTH).rev().fold(at_the_top(MAX_DEPTH - 1), |beyond, number| {
        let (key, below) = (format!("{}.id", step(number)), parent_of(number - 1));
        // By its key and judged after that, as in `upwards`.
        let entry = match driver() {
            Some(Driver::Sqlite) => db::raw!("content_entries not indexed"),
            Some(Driver::Postgres) => {
                let is_it = db::raw!(AssertSqlSafe(format!("higher.id = {below}")));
                db::raw!("(select * from content_entries higher where {is_it} offset 0) content_entries")
            }
            _ => db::raw!("content_entries"),
        };
        let public = db::table(entry)
            .filter(public_now(kind, now))
            .select(["content_entries.id", "content_entries.parent_id"]);
        let its = db::table(db::sub(public, step(number)))
            .filter(db::col(key.clone()).eq(db::col(below.clone())) & beyond)
            .select([key]);

        at_the_top(number - 1) | db::col(below).eq(its)
    }))
}

/// A page that stands under no other: its slug is all of its path.
#[derive(Debug, Clone, db::FromRow)]
pub(crate) struct FirstPage {
    pub(crate) id: i64,
    pub(crate) title: String,
    pub(crate) public_slug: String,
}

/// The first `most` of the public pages that stand under no other, in the order of [`page_tree`].
///
/// One under a page that isn't public isn't among them: it stands under another, though no visitor knows.
pub(crate) async fn first_pages(most: u64) -> laravel::Result<Vec<FirstPage>> {
    // As `in_order` has the title. The database's own order would be that of its language, or that of no case at all.
    let title = match driver() {
        Some(Driver::Postgres) => db::raw!("lower(title) collate \"C\""),
        Some(Driver::MySql | Driver::MariaDb) => db::raw!("cast(lower(title) as binary)"),
        _ => db::raw!("lower(title)"),
    };

    db::table(TABLE)
        .filter(public_now(Kind::Page, laravel::now().timestamp()) & Entry::parent_id.is_null())
        .order_by(Entry::menu_order.asc())
        .order_by(db::expr(title).asc())
        .order_by(Entry::id.asc())
        .limit(most)
        .select(["id", "title", "public_slug"])
        .get()
        .await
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
    tree_of(Kind::Page).await
}

/// Every entry of `kind` that is on the site, as [`page_tree`] has the pages: for the contents of a handbook, its "previous"
/// and "next", or a sitemap. What stands under an entry of a nested type that isn't public is left out.
///
/// ```ignore
/// let contents = tree_of(Kind::own("docs")).await?;
/// ```
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn tree_of(kind: Kind) -> laravel::Result<Vec<PageInTree>> {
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
        .filter(public_now(kind, laravel::now().timestamp()))
        .select(["id", "title", "public_slug", "parent_id", "menu_order", "updated_at"])
        .get()
        .await?;
    pages.sort_by_cached_key(|page| (page.menu_order, in_order(&page.title), page.id));
    let public = by_key(
        kind,
        pages.iter().map(|page| Step {
            id: page.id,
            parent_id: page.parent_id,
            public_slug: page.public_slug.clone(),
        }),
    );

    // What stands under each. A page's line is its parent's and itself, so every page is reached from the top.
    let mut under: HashMap<Option<i64>, Vec<PageInTree>> = HashMap::new();
    for page in pages {
        let own = &public[&page.id];
        let line = line(own, &public);
        let Some(path) = is_whole(kind, &line).then(|| path(&line)).flatten() else {
            continue;
        };
        let parent_id = line.len().checked_sub(2).map(|parent| line[parent].id);
        under.entry(parent_id).or_default().push(PageInTree {
            id: page.id,
            level: line.len() - 1,
            title: page.title,
            public_slug: own.public_slug.clone(),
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

//! The add and edit screens of an entry, and the saves behind them.
//!
//! A save reads everything that decides it again, inside its transaction and once it holds the
//! entry's row: who is asking and what they hold now, what the entry is now, and whether it is
//! still what the form showed. What the request carried when it arrived, and what the admin
//! checked before calling in here, decide nothing by themselves.

use std::sync::Arc;

use laravel::db::{self, Builder, Condition, Driver, Transaction};
use laravel::http::Method;
use laravel::model::create;
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{
    AdminUser, Field, Invalid, MAX_LOOKUP_OPTIONS, Person, Values, fingerprint, look_in_turn, say_saved, searched,
    seen, shown,
};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::actor::{self, Actor, Door, Entered};
use crate::author::{self, AUTHOR, AUTHOR_ID, NO_AUTHOR};
use crate::bulk::{held_by_key, rows_held_by_key};
use crate::changes::{self, Change};
use crate::check::{Check, Unsaved};
use crate::entry::{
    Entry, Kind, Loose, Status, TABLE, binned, driver, earliest, in_its_place, is_in_its_place, its_own_part, known_as,
    latest, not_in_the_column, of_kind, shown_to,
};
use crate::filing::{self, Asked, CATEGORIES, Changed, TAG_NAMES};
use crate::hidden::{self, Place};
use crate::history::{self, Written};
use crate::old_addresses::{self, Address};
use crate::on_site::PUBLIC;
use crate::path::{self, Step, is_a_part};
use crate::prune::{self, Limit};
use crate::registry::{Registry, Type};
use crate::rules::{Editing, Sight, Standing, date_after_save};
use crate::slug;
use crate::term::{self, Filed, Label, MAX_NAME, MOST, TermKind, Tree};
use crate::terms;
use crate::when::Zone;

pub(crate) const TITLE: &str = "title";
const SLUG: &str = "slug";
pub(crate) const BODY: &str = "body";
pub(crate) const BODY_LABEL: &str = "Body";
pub(crate) const EXCERPT: &str = "excerpt";
const STATUS: &str = "status";
const DATE: &str = "published_at";
pub(crate) const PARENT: &str = "parent";
const ORDER: &str = "menu_order";
/// WordPress's own name for it, in its REST API.
const FEATURED: &str = "featured_media";
const FEATURED_LABEL: &str = "Featured image";

/// Where the Tags box asks for names: a path inside the admin (`crate::suggest`).
pub(crate) const SUGGESTED: &str = "tags/names";

/// The longest body, in characters of HTML. The column holds as much on every database.
const MAX_BODY: usize = 500_000;

/// How many levels deep pages go: a top page, and nine under it.
pub(crate) const MAX_DEPTH: usize = 10;

/// What stands in the place of a title that says nothing: a draft that was kept while it was typed has none until
/// its writer types one. In WordPress's words.
const NO_TITLE: &str = "(no title)";

/// The title of an entry as a list and a picker name it.
pub(crate) fn called(title: &str) -> &str {
    if title.chars().any(written) { title } else { NO_TITLE }
}

/// The entry an id in an address names, when the id is a key's own spelling: `7`, never ` 7`,
/// `07` or `+7`. Anything else names nothing, so no database is left to read it its own way.
pub(crate) fn entry_id(id: &str) -> Option<i64> {
    let key: i64 = id.parse().ok()?;

    (key > 0 && key.to_string() == id).then_some(key)
}

/// The entry `id`, when it is one of `kind`. A page's id names nothing on the Posts screen.
fn one_entry(kind: Kind, id: i64) -> Condition {
    Entry::id.eq(id) & of_kind(kind)
}

/// An entry as a form reads it. Each column is read loosely: a row that something else wrote,
/// with a date that can't be read or, on SQLite, a value of another kind, is an error on no
/// screen. It is a row this version doesn't know (`known` says so), and its form opens for
/// whoever may edit other people's entries, to be saved as one this version does.
#[derive(db::FromRow)]
pub(crate) struct Stored {
    pub(crate) id: i64,
    pub(crate) title: Loose<String>,
    slug: Loose<String>,
    public_slug: Loose<Option<String>>,
    pub(crate) body: Loose<String>,
    pub(crate) excerpt: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    pub(crate) author_id: Loose<i64>,
    parent_id: Loose<Option<i64>>,
    menu_order: Loose<i32>,
    featured_media: Loose<Option<i64>>,
    published_at: Loose<Option<Timestamp>>,
    pub(crate) created_at: Loose<Option<Timestamp>>,
    pub(crate) updated_at: Loose<Option<Timestamp>>,
    /// Who wrote the title, the body and the excerpt, when, and the mark they had: see [`Written::of`].
    pub(crate) written_by: Loose<Option<i64>>,
    pub(crate) written_at: Loose<Option<Timestamp>>,
    pub(crate) written_mark: Loose<Option<i64>>,
    known: Loose<bool>,
}

impl Stored {
    pub(crate) fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }

    /// The id of the entry's featured image, when the row holds what can be one.
    fn picture(&self) -> Option<i64> {
        self.featured_media.0.filter(|id| *id > 0)
    }

    /// The same as the form sends it: the id, or nothing.
    fn featured(&self) -> String {
        self.picture().map(|id| id.to_string()).unwrap_or_default()
    }

    /// The entry's date, when it has one an entry carries.
    fn date(&self) -> Option<Timestamp> {
        dated(self.published_at.0)
    }

    /// The public slug of an entry that is published, where it has one.
    fn address(&self) -> Option<&str> {
        let published = self.standing().status == Status::Publish;

        self.public_slug
            .0
            .as_deref()
            .filter(|address| published && !address.is_empty())
    }

    /// The public slug that an entry of `kind` keeps which stays published, under `parent`. One of an added type keeps none
    /// that is of another place, or that no visitor can ask for, as something else may have stored it: it is given one.
    fn keeps(&self, kind: Kind, parent: Option<i64>) -> Option<&str> {
        self.address()
            .filter(|address| !matches!(kind, Kind::Own(_)) || is_in_its_place(kind, parent, address))
    }

    /// The name of its own that an entry of an added type goes by in its address, and its slug until it has one.
    fn name(&self, kind: Kind) -> &str {
        match (kind, self.address()) {
            (Kind::Own(_), Some(address)) => its_own_part(kind, address),
            _ => &self.slug.0,
        }
    }

    /// Where a visitor finds an entry of an added type, which may stand under others, or why none does. `None` while the entry
    /// itself isn't public.
    async fn place(&self, kind: Kind) -> laravel::Result<Option<Arc<Place>>> {
        let is_public = self.standing().is_public(laravel::now().timestamp());
        let Some(public_slug) = self.public_slug.0.clone().filter(|_| is_public) else {
            return Ok(None);
        };

        Ok(Some(
            hidden::place_of(kind, self.id, self.parent_id.0, public_slug).await?,
        ))
    }
}

/// `read` when it is a date an entry carries.
fn dated(read: Option<Timestamp>) -> Option<Timestamp> {
    read.filter(|date| (earliest()..=latest()).contains(date))
}

/// The entry `id` of `kind`, as a form reads it.
pub(crate) fn stored(kind: Kind, id: i64) -> Builder {
    db::table(TABLE)
        .filter(one_entry(kind, id))
        .select([
            "id",
            "title",
            "slug",
            "public_slug",
            "body",
            "excerpt",
            "status",
            "trashed_status",
            "author_id",
            "parent_id",
            "menu_order",
            "featured_media",
            "published_at",
            "created_at",
            "updated_at",
            "written_by",
            "written_at",
            "written_mark",
        ])
        .add_select([known_as()])
}

/// The page `id` and the pages `line`, held: one statement, by their keys and in the order of
/// their keys ([`rows_held_by_key`]). The page itself is read whole, as a save reads the entry
/// it holds; of the pages of the line only what says where each stands is read, and neither
/// body nor excerpt, which a page may have half a million characters of.
fn page_and_line(kind: Kind, id: i64, line: &[(i64, Option<i64>)]) -> Builder {
    let mut keys: Vec<i64> = line.iter().map(|(page, _)| *page).collect();
    keys.push(id);

    rows_held_by_key(kind, keys)
        .select([
            "id",
            "title",
            "slug",
            "public_slug",
            "status",
            "trashed_status",
            "author_id",
            "parent_id",
            "menu_order",
            "featured_media",
            "published_at",
            "created_at",
            "updated_at",
            "written_by",
            "written_at",
            "written_mark",
        ])
        .add_select([
            db::raw!("case when id = {id} then body else '' end").alias("body"),
            db::raw!("case when id = {id} then excerpt else '' end").alias("excerpt"),
            known_as(),
        ])
}

/// The entry `id` of `kind`, for someone with `sight`, read once for a request however many
/// parts of a form ask. It is what the form is drawn from, and what a save looks at before it
/// holds anything. A save reads the entry again, behind its lock.
///
/// An entry the person isn't shown is not read at all: the database is asked for it with the
/// rule that hides it, so a hidden entry costs the time a missing one costs, however long its
/// body is. [`open_to`] asks the rule again of the entry in hand.
#[laravel::once]
async fn loaded(kind: Kind, id: i64, sight: Sight) -> laravel::Result<Option<Arc<Stored>>> {
    let mut entry = stored(kind, id);
    if let Some(theirs) = shown_to(sight, laravel::now().timestamp()) {
        entry = entry.filter(theirs);
    }
    let found: Vec<Stored> = entry.get().await?;

    Ok(found.into_iter().next().map(Arc::new))
}

/// Whether an entry that stands as `standing` has an edit screen for `editing`, and may be saved
/// through it: the one answer for the screen, for a save before it holds the entry, and for the
/// save once it does.
///
/// An entry the person isn't shown answers as one that isn't there. One they are shown and may
/// not edit is refused. One in the Trash has no edit screen: it is restored first.
pub(crate) fn open_to(editing: &Editing, standing: &Standing, now: Timestamp) -> laravel::Result<bool> {
    if !editing.sees(standing, now) {
        return Ok(false);
    }
    if !editing.may_edit(standing) {
        laravel::abort!(403);
    }

    Ok(!standing.in_trash())
}

/// One page a parent picker may name, or a move's statement holds: what the rules ask of it,
/// and nothing of its body.
#[derive(db::FromRow)]
struct Choice {
    id: i64,
    title: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
}

impl Choice {
    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }

    /// Whether this is a page `editing` could choose as a parent at all: one they are shown,
    /// that isn't in the Trash.
    fn offered(&self, editing: &Editing, now: Timestamp) -> bool {
        let standing = self.standing();

        !standing.in_trash() && editing.sees(&standing, now)
    }
}

/// What the picker says of a parent the person isn't shown.
fn hidden_parent(of: &Type) -> &'static str {
    match of.kind {
        Kind::Page => "(a page you are not shown)",
        _ => "(one you are not shown)",
    }
}

/// The pages a parent picker may name for one request: the parent the page has now (`under`),
/// when it is a page that is there, and at most a form's worth of the pages someone with
/// `sight` may put the page `moved` under (`None` for a new one), by title, narrowed to the
/// titles that hold `typed` when the picker's search box sent it.
///
/// One statement, and one bounded answer, however many pages there are: no form reads the tree
/// of pages. Read whole, it would be every title of every page in every form: 21 MB a form with
/// a hundred thousand pages, and a few forms asked at once would hold the site up for everyone.
///
/// What is asked of the database is what a person is shown on the list ([`shown_to`]), so a
/// title they aren't shown elsewhere is no choice here and is found by no search. The page's
/// own parent is asked for by its key whoever it belongs to: a page can be under one its
/// author isn't shown, and its form has to show where it is. [`parent_options`] names it.
///
/// A page under the moved page may be among them, and a page with no room under it: the save
/// refuses those. Leaving them out would mean reading what is under the page for every form.
#[laravel::once]
async fn parents_on_offer(
    kind: Kind,
    sight: Sight,
    moved: Option<i64>,
    under: Option<i64>,
    typed: Option<String>,
) -> laravel::Result<Arc<Vec<Choice>>> {
    let offered = !binned();
    let offered = match shown_to(sight, laravel::now().timestamp()) {
        Some(theirs) => offered & theirs,
        None => offered,
    };
    let offered = match moved {
        Some(moved) => offered & Entry::id.ne(moved),
        None => offered,
    };
    let offered = match &typed {
        // The framework escapes `%`, `_` and its escape character: what was typed is text.
        Some(typed) => offered & Entry::title.contains(typed),
        None => offered,
    };
    let pages = choices(kind);
    let pages = match under {
        // Its own parent first, so that it is in the answer whatever else there is.
        Some(under) => pages.filter(Entry::id.eq(under) | offered).in_order_of("id", [under]),
        None => pages.filter(offered),
    };
    // A count of choices: it is a hundred.
    let most = u64::try_from(MAX_LOOKUP_OPTIONS).unwrap_or(100);
    let pages = match pages
        .order_by(Entry::title.asc())
        .order_by(Entry::id.asc())
        .limit(most)
        .get()
        .await
    {
        Ok(pages) => pages,
        // What was typed is text the table's character set can't hold: no title has it, and
        // the search finds nothing.
        Err(error) if typed.is_some() && not_in_the_column(&error) => Vec::new(),
        Err(error) => return Err(error),
    };

    Ok(Arc::new(pages))
}

/// The entries of `kind`, with what a picker asks of one.
fn choices(kind: Kind) -> Builder {
    db::table(TABLE)
        .filter(of_kind(kind))
        .select(["id", "title", "status", "trashed_status", "author_id", "published_at"])
        .add_select([known_as()])
}

/// The parent of an entry that nobody moves here, by itself: there is nothing to choose.
#[laravel::once]
async fn its_parent(kind: Kind, under: Option<i64>) -> laravel::Result<Arc<Vec<Choice>>> {
    let Some(under) = under else {
        return Ok(Arc::default());
    };

    Ok(Arc::new(choices(kind).filter(Entry::id.eq(under)).get().await?))
}

/// The pages that a form's picker offers for this request: those whose titles hold what was typed in its search, which no index
/// answers and which is read in its turn, or the first ones.
async fn parents_offered(
    of: &Type,
    sight: Sight,
    moved: Option<i64>,
    under: Option<i64>,
    request: &Request,
) -> laravel::Result<Arc<Vec<Choice>>> {
    let kind = of.kind;
    if of.read_only {
        return its_parent(kind, under).await;
    }
    let typed = searched(request, PARENT);
    if typed.is_some() {
        return look_in_turn(request, parents_on_offer(kind, sight, moved, under, typed)).await;
    }

    parents_on_offer(kind, sight, moved, under, None).await
}

/// The parent picker's choices: the parent the page has now (`under`) first, then the pages
/// on offer, by title.
///
/// The page's own parent is always among them, so that its form can be saved as it is shown.
/// A page can be under a parent that wouldn't be offered to it: one its author isn't shown (a
/// deleted page's children go to its parent, whoever they belong to), or one in the Trash. Such
/// a parent is offered to that page alone, and one the person isn't shown is offered without
/// its title.
fn parent_options(
    of: &Type,
    pages: &[Choice],
    editing: &Editing,
    now: Timestamp,
    moved: Option<i64>,
    under: Option<i64>,
) -> Vec<(String, String)> {
    let kept = pages.iter().find(|page| Some(page.id) == under).map(|page| {
        let title = if editing.sees(&page.standing(), now) {
            called(&page.title.0).to_owned()
        } else {
            hidden_parent(of).to_owned()
        };

        (page.id.to_string(), title)
    });
    // The rule is asked again of each row in hand: the database was asked it in its own words.
    let others = pages
        .iter()
        .filter(|page| Some(page.id) != under && Some(page.id) != moved && page.offered(editing, now))
        .map(|page| (page.id.to_string(), called(&page.title.0).to_owned()));

    kept.into_iter().chain(others).collect()
}

/// Whether the request asks for a form, and not to save one. Only a form shows the picker's
/// choices. A save is handed the value the person chose, which is checked for what it is
/// ([`line_above`]), not against a page of choices it was sent some time before.
fn asks_for_a_form(request: &Request) -> bool {
    matches!(*request.method(), Method::GET | Method::HEAD)
}

/// Whether `id` is a page that is there, asked once for a request.
#[laravel::once]
async fn page_there(kind: Kind, id: i64) -> laravel::Result<bool> {
    there(kind, id).await
}

/// Whether `id` is an entry of `kind` that is there.
async fn there(kind: Kind, id: i64) -> laravel::Result<bool> {
    Ok(db::table(TABLE).filter(one_entry(kind, id)).count().await? > 0)
}

/// The parent a page's form shows: the page's parent, when that is a page that is there. A
/// parent that isn't there, or isn't a page, is no parent: its page is a top page.
///
/// A form's own request has already asked for the parent, with the picker's choices; a save's
/// asks for it by its key.
async fn shown_parent(of: &Type, request: &Request, sight: Sight, entry: &Stored) -> laravel::Result<Option<i64>> {
    let Some(under) = entry.parent_id.0.filter(|_| of.nested) else {
        return Ok(None);
    };
    let is_there = if asks_for_a_form(request) {
        parents_offered(of, sight, Some(entry.id), Some(under), request)
            .await?
            .iter()
            .any(|page| page.id == under)
    } else {
        page_there(of.kind, under).await?
    };

    Ok(is_there.then_some(under))
}

/// Why a page can't go under another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Misfit {
    /// The parent is the page itself, or is under it.
    Itself,
    /// The page, with what is under it, would reach below the tenth level.
    TooDeep,
}

/// One page of the line above a chosen parent, as the look with nothing held reads it.
#[derive(db::FromRow)]
struct Above {
    id: i64,
    /// The page above this one.
    parent_id: Loose<Option<i64>>,
    /// What the row says it is: a page, by the kind's own spelling, or something else.
    kind: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
    /// How many levels of pages are under the page that is moved.
    below: i64,
}

impl Above {
    /// Whether this is a page `editing` could choose as a parent at all: one they are shown,
    /// that isn't in the Trash.
    fn offered(&self, editing: &Editing, now: Timestamp) -> bool {
        let standing = Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        );

        !standing.in_trash() && editing.sees(&standing, now)
    }
}

// The statement below counts nine levels under a moved page, one join for each: a page with
// nine levels under it already goes under nothing. It is written out for this depth.
const _: () = assert!(MAX_DEPTH == 10);

/// The page `parent` and the pages above it, nearest first, with how many levels of pages are
/// under the page `moved` (none for a new page): everything a move or an add under a parent is
/// judged by, read in one statement that holds nothing and answers with eleven rows at most
/// however many pages there are.
///
/// It is read with nothing held so that a refusal holds nothing, and so that an add holds
/// nothing at all. Were the line held as it is read, before it is asked whether the parent is
/// the person's to choose, someone who names the key of a page they aren't shown would hold the
/// rows of that page's line for the time of each refused request. Whoever is refused here has
/// held nothing but, for a move, their own page.
///
/// The walk up goes from a page to the page its row names, by the key, one level past
/// [`MAX_DEPTH`] at most. Whether a row of the line is a page is read from the row here, by the
/// kind's own spelling: [`line`] ends the line at one that isn't.
///
/// The levels under the moved page are counted with no walk at all: the pages under it, then
/// the pages under those, nine joins from a page to the pages that name it as their parent, in
/// the order they are written. Each step asks for rows by the page they are under and by
/// nothing else, so each goes by the index on the parent, and the work is one look for each
/// page under the moved one and each level. A walk down with a second condition beside the parent
/// has SQLite choose that condition's index: every page of the site is then passed for every
/// page found, and one move of a page with fifty thousand pages under it held the database for
/// fourteen minutes, measured.
///
/// MySQL and MariaDB are told to go by that index, as they are wherever this package names
/// one: they choose by their own estimate, which after many rows were written at once is of a
/// table that is no longer there.
///
/// The count is read here, with nothing held. Another page that is MOVED under the moved one,
/// or under a page below it, holds the line above its new parent, and the moved page is in that
/// line: of the two moves one holds first, and the other then finds its line changed. A page
/// that is ADDED there holds nothing and waits for nobody: added in the same moment as this
/// move, it can come to stand an eleventh level deep. That is left as it is, and said in the
/// README: a line is walked ten steps and no further wherever it is read, whatever is stored.
async fn line_above(parent: i64, moved: Option<i64>) -> laravel::Result<Vec<Above>> {
    let last = i64::try_from(MAX_DEPTH + 1)?;
    let signed = matches!(driver(), Some(Driver::MySql | Driver::MariaDb));
    let line = db::raw!(
        "(with recursive line (id, above, step) as (\
             select id, parent_id, 1 from content_entries where id = {parent} \
             union all \
             select higher.id, higher.parent_id, line.step + 1 \
             from content_entries higher join line on higher.id = line.above \
             where line.step < {last}\
         ) select id as line_id, step as line_step from line) line \
         join content_entries on content_entries.id = line.line_id"
    );
    let below = match moved {
        None if signed => db::raw!("cast(0 as signed)"),
        None => db::raw!("cast(0 as bigint)"),
        Some(moved) => levels_below(moved, signed),
    };

    db::table(line)
        .select([
            "content_entries.id",
            "content_entries.parent_id",
            "status",
            "trashed_status",
            "author_id",
            "published_at",
        ])
        .add_select([
            db::raw!("content_entries.type").alias("kind"),
            known_as(),
            below.alias("below"),
        ])
        .order_by(db::raw!("line.line_step"))
        .get()
        .await
}

/// How many levels of pages are under the page `moved`, as an expression: see [`line_above`]
/// for why it is written as nine joins and what MySQL and MariaDB are told.
fn levels_below(moved: i64, signed: bool) -> db::Raw {
    if signed {
        db::raw!(
            "(select cast(coalesce(max(case \
                 when c9.id is not null then 9 when c8.id is not null then 8 \
                 when c7.id is not null then 7 when c6.id is not null then 6 \
                 when c5.id is not null then 5 when c4.id is not null then 4 \
                 when c3.id is not null then 3 when c2.id is not null then 2 else 1 end), 0) as signed) \
             from content_entries c1 force index (content_entries_parent_id_index) \
             left join content_entries c2 force index (content_entries_parent_id_index) on c2.parent_id = c1.id and c2.id <> {moved} \
             left join content_entries c3 force index (content_entries_parent_id_index) on c3.parent_id = c2.id and c3.id <> {moved} \
             left join content_entries c4 force index (content_entries_parent_id_index) on c4.parent_id = c3.id and c4.id <> {moved} \
             left join content_entries c5 force index (content_entries_parent_id_index) on c5.parent_id = c4.id and c5.id <> {moved} \
             left join content_entries c6 force index (content_entries_parent_id_index) on c6.parent_id = c5.id and c6.id <> {moved} \
             left join content_entries c7 force index (content_entries_parent_id_index) on c7.parent_id = c6.id and c7.id <> {moved} \
             left join content_entries c8 force index (content_entries_parent_id_index) on c8.parent_id = c7.id and c8.id <> {moved} \
             left join content_entries c9 force index (content_entries_parent_id_index) on c9.parent_id = c8.id and c9.id <> {moved} \
             where c1.parent_id = {moved} and c1.id <> {moved})"
        )
    } else {
        db::raw!(
            "(select cast(coalesce(max(case \
                 when c9.id is not null then 9 when c8.id is not null then 8 \
                 when c7.id is not null then 7 when c6.id is not null then 6 \
                 when c5.id is not null then 5 when c4.id is not null then 4 \
                 when c3.id is not null then 3 when c2.id is not null then 2 else 1 end), 0) as bigint) \
             from content_entries c1 \
             left join content_entries c2 on c2.parent_id = c1.id and c2.id <> {moved} \
             left join content_entries c3 on c3.parent_id = c2.id and c3.id <> {moved} \
             left join content_entries c4 on c4.parent_id = c3.id and c4.id <> {moved} \
             left join content_entries c5 on c5.parent_id = c4.id and c5.id <> {moved} \
             left join content_entries c6 on c6.parent_id = c5.id and c6.id <> {moved} \
             left join content_entries c7 on c7.parent_id = c6.id and c7.id <> {moved} \
             left join content_entries c8 on c8.parent_id = c7.id and c8.id <> {moved} \
             left join content_entries c9 on c9.parent_id = c8.id and c9.id <> {moved} \
             where c1.parent_id = {moved} and c1.id <> {moved})"
        )
    }
}

/// How many levels of pages are under the page `moved`, read again once a move holds its
/// rows: one statement.
///
/// The look counted them with nothing held, and between the look and the hold another move may
/// have put a page under the moved one. Whoever does that holds the line above its new parent,
/// and the moved page is in that line: so once this move holds the moved page, no other move
/// can, and what is counted now stands until this move is kept. (A page ADDED there holds
/// nothing: see [`takes_a_new_page`].)
///
/// It is the first plain read of the move's transaction, and comes after the hold. MySQL and
/// MariaDB read every plain statement of a transaction as of its first one: read before the
/// hold, the count would be the one the look already had.
async fn levels_under(moved: i64) -> laravel::Result<usize> {
    let signed = matches!(driver(), Some(Driver::MySql | Driver::MariaDb));
    let below: Option<i64> = db::table(TABLE)
        .filter(Entry::id.eq(moved))
        .select([levels_below(moved, signed).alias("below")])
        .value("below")
        .await?;

    Ok(below.map_or(0, |below| usize::try_from(below).unwrap_or(MAX_DEPTH)))
}

/// The line of pages above and including `parent`, nearest first, as `(page, the page above
/// it)`, out of what the walk read.
///
/// It ends at a top page, at a parent that isn't there or isn't a page of `kind`, at a page it
/// has already passed (rows written by something else can hold a loop), and one level past
/// [`MAX_DEPTH`], which is already more than any page has room under. A `parent` that is no
/// page of the kind has no line.
fn line(kind: Kind, parent: i64, read: &[Above]) -> Vec<(i64, Option<i64>)> {
    let mut line: Vec<(i64, Option<i64>)> = Vec::new();
    let mut next = Some(parent);
    for page in read {
        // The kind by its own spelling, as everywhere: MySQL and MariaDB read `Page` and
        // `page` as one text, and this is read here and not by them.
        if Some(page.id) != next || page.kind.0 != kind.name() || line.iter().any(|(id, _)| *id == page.id) {
            break;
        }
        line.push((page.id, page.parent_id.0));
        next = page.parent_id.0;
    }

    line
}

/// Whether a page that takes `levels` levels, the page `moved` or a new one, can go under the
/// parent whose `line` this is.
fn fits(line: &[(i64, Option<i64>)], moved: Option<i64>, levels: usize) -> Result<(), Misfit> {
    if moved.is_some_and(|moved| line.iter().any(|(id, _)| *id == moved)) {
        return Err(Misfit::Itself);
    }
    if line.len() + levels > MAX_DEPTH {
        return Err(Misfit::TooDeep);
    }

    Ok(())
}

/// Whether the rows of a line, as they are `held`, are the line that was read: each page of it
/// still there, and still under the page it was under.
///
/// Between the look and the hold another change may have moved or deleted a page of the line.
/// What was judged is then no longer the line, and the page is not put there.
fn as_read(line: &[(i64, Option<i64>)], held: &[(i64, Option<i64>)]) -> bool {
    line.iter().all(|page| held.contains(page))
}

fn no_such_parent() -> Invalid {
    Invalid::field(PARENT, "Choose one of the options for Parent.")
}

/// How often a save looks at the line above a parent, before it says that this goes on being moved.
pub(crate) const LOOKS: u32 = 3;

/// What a person is told when their page, or a page above the parent they asked for, went on
/// being moved for as long as their save was tried.
fn moved_meanwhile(of: &Type) -> Invalid {
    let whats = match of.kind {
        Kind::Page => "page, or a page".to_owned(),
        _ => format!("{}, or one", of.nouns[0]),
    };

    Invalid::field(
        PARENT,
        format!("This {whats} above that parent, was moved while this was saved. Nothing was changed: save again."),
    )
}

/// The line above a parent, as the look with nothing held read it, and what was read with it.
struct Looked {
    parent: i64,
    /// `(page, the page above it)`, the parent first. Empty when the parent is no page.
    line: Vec<(i64, Option<i64>)>,
    /// Whether the parent, as it was read, is one `editing` could choose.
    offered: bool,
    /// How many levels the page takes that is to go there: itself and what is under it.
    levels: usize,
}

/// Looks at the line above `parent` for the page `moved` (`None` for a new one), with nothing
/// held: one statement ([`line_above`]).
async fn looked(
    kind: Kind,
    editing: &Editing,
    now: Timestamp,
    moved: Option<i64>,
    parent: i64,
) -> laravel::Result<Looked> {
    let read = line_above(parent, moved).await?;
    let line = line(kind, parent, &read);
    let offered = !line.is_empty() && read.first().is_some_and(|page| page.offered(editing, now));
    // The page itself, and the levels of pages under it.
    let levels = 1 + read
        .first()
        .map_or(0, |page| usize::try_from(page.below).unwrap_or(MAX_DEPTH));

    Ok(Looked {
        parent,
        line,
        offered,
        levels,
    })
}

impl Looked {
    /// Whether the page `moved` (`None` for a new one) may go under this parent, by what the
    /// look read.
    fn takes(&self, of: &Type, moved: Option<i64>) -> Result<(), Invalid> {
        takes(of, &self.line, self.levels, moved, self.offered)
    }
}

/// Whether a page that takes `levels` levels, the page `moved` or a new one, may go under the
/// parent whose `line` this is: the parent is one to choose (`offered`, as whoever asks judges
/// it), and the page fits under it.
///
/// A parent the person isn't shown, one in the Trash, one that isn't there, a post's key, and
/// the page itself or one under it are told apart by nothing: one answer.
fn takes(
    of: &Type,
    line: &[(i64, Option<i64>)],
    levels: usize,
    moved: Option<i64>,
    offered: bool,
) -> Result<(), Invalid> {
    if !offered {
        return Err(no_such_parent());
    }
    match fits(line, moved, levels) {
        Ok(()) => Ok(()),
        Err(Misfit::Itself) => Err(no_such_parent()),
        Err(Misfit::TooDeep) => Err(Invalid::field(
            PARENT,
            format!(
                "{} go {MAX_DEPTH} levels deep at most, and under that parent this {} would go deeper. Choose a parent nearer the top.",
                of.label, of.nouns[0]
            ),
        )),
    }
}

/// Whether `editing` may put a NEW page under the page `parent`: one statement, which reads the
/// line above the parent with nothing held, and nothing more.
///
/// An add holds no row of any page. So it waits for nobody and nobody waits for it: it can't
/// end an editor's move, and no move can end it or make it fail. (An add that holds the line
/// above its parent, walking up or by the keys from the lowest, ended an editor's changes to the
/// pages of that line in a test.) What an add gives up for that is said in the README under "Left as it
/// is": added in the same moment as a move above it, a page can come to stand an eleventh level
/// deep, and added under a page that goes to the Trash or is deleted in that moment, it keeps
/// that parent.
async fn takes_a_new_page(
    of: &Type,
    editing: &Editing,
    now: Timestamp,
    parent: i64,
) -> laravel::Result<Result<(), Invalid>> {
    let looked = looked(of.kind, editing, now, None, parent).await?;

    Ok(looked.takes(of, None))
}

/// What a move holds beside the page it moves: the line above the new parent, as it was read
/// with nothing held and found unchanged once it was held, and the parent's own row as held.
struct Leaning<'a> {
    looked: &'a Looked,
    /// Where the parent stands now that its row is held.
    parent: Standing,
    /// How many levels the moved page takes, counted again behind the hold.
    levels: usize,
}

impl Leaning<'_> {
    /// Asked again: of the parent as it is held, of the person as they are now, and of what is
    /// under the moved page now that it is held.
    fn takes(&self, of: &Type, editing: &Editing, now: Timestamp, moved: i64) -> Result<(), Invalid> {
        let offered = !self.parent.in_trash() && editing.sees(&self.parent, now);

        takes(of, &self.looked.line, self.levels, Some(moved), offered)
    }
}

/// The form's fields for someone who holds `editing`, for an entry that is `current` now
/// (`None` on the add screen). The same fields are built again by the save, for what the form
/// showed: so they depend on nothing but what is given here.
///
/// `categories` are the choices of a post's Categories box. `pictures` says that the person may
/// choose from the admin's library: nobody else's form has the featured image.
///
/// The author is a name here, by which a save goes ([`shown_as`]). A form that is drawn for whoever may give the entry to
/// somebody else has a box in its place.
///
/// `address` is the slug a published entry is found under when that is not its slug, which only
/// something else can have stored: the slug field then says so. It is help, and no part of
/// what a form is held to have shown.
fn form_fields(
    of: &Type,
    editing: &Editing,
    current: Option<&Standing>,
    parents: Vec<(String, String)>,
    categories: Vec<(String, String, usize)>,
    pictures: bool,
    address: Option<&str>,
) -> Vec<Field> {
    let zone = Zone::of_application();
    // An entry that is published for a later time is as good as published, and is called what it is until then.
    let now = laravel::now().timestamp();
    let is_scheduled = current.is_some_and(|entry| entry.is_scheduled(now));
    let is_ahead = current
        .and_then(|entry| entry.published_at)
        .is_some_and(|date| date > now);
    let statuses = editing
        .statuses(current.map(|entry| entry.status))
        .into_iter()
        .map(|status| match status {
            Status::Publish if is_scheduled => (status.name(), "Scheduled"),
            status => (status.name(), status.label()),
        });
    let entry = &*of.nouns[0];
    let date = Field::date_time(DATE, "Publish on")
        .in_zone(zone.zone())
        .side("Publish");
    let zone = zone.zone().iana_name().unwrap_or_default();
    let date = if editing.sets_date() {
        date.help(if is_ahead {
            format!(
                "In the time zone {zone}. Once it is scheduled, the {entry} is published then, by itself. A time that \
                 has passed publishes it at once."
            )
        } else {
            format!(
                "In the time zone {zone}. Left as it is, the {entry} is published when you publish it. A later time \
                 schedules it: it is published then, by itself."
            )
        })
    } else {
        date.disabled()
            .help(format!("Chosen by whoever publishes the {entry}."))
    };
    let mut fields = vec![
        Field::text(TITLE, "Title").required().title(),
        Field::text(SLUG, "Slug")
            .max(slug::longest(of.kind))
            .under_title()
            .help(slug_help(of, address)),
        Field::rich_text(BODY, BODY_LABEL).max(MAX_BODY),
        Field::textarea(EXCERPT, "Excerpt"),
        Field::select(STATUS, "Status", statuses)
            .required()
            .initial(Status::Draft.name())
            .side("Publish")
            .post_status(Status::Draft.name(), Status::Pending.name(), Status::Publish.name()),
        date,
    ];
    if of.nested {
        // WordPress's own box, by its name there.
        let side = format!("{} Attributes", of.singular);
        fields.push(
            Field::lookup(PARENT, "Parent", parents)
                .max(20)
                .side(side.clone())
                .help(parent_help(of)),
        );
        fields.push(
            Field::text(ORDER, "Order")
                .max(11)
                .initial("0")
                .side(side)
                .help(format!("{} with a lower number come first.", of.label)),
        );
    }
    if of.kind == Kind::Post {
        // "+ Add Category", for whoever the Categories screen lets add one: it is sent there.
        fields.push(
            Field::checklist(CATEGORIES, "Categories", categories)
                .side("Categories")
                .adds(TermKind::Category.noun().1, terms::NAME, Some(terms::PARENT))
                .levels(term::MAX_DEPTH),
        );
        fields.push(
            Field::tags(TAG_NAMES, "Tags", SUGGESTED, MOST)
                .max(MAX_NAME)
                .side("Tags"),
        );
    }
    if pictures {
        fields.push(
            // The words of WordPress's own box, and of its block editor for a picture that is set.
            Field::attachment(FEATURED, FEATURED_LABEL)
                .pictures()
                .buttons("Set featured image", "Replace", "Remove featured image")
                .side(FEATURED_LABEL),
        );
    }
    fields.push(Field::text(AUTHOR, "Author").disabled());
    if of.read_only {
        return as_it_is(of, fields);
    }

    fields
}

/// The `fields` of an entry that a program writes: each shows what there is, and the first one says why none of them can be
/// changed. What the others say about filling them in is left out.
fn as_it_is(of: &Type, fields: Vec<Field>) -> Vec<Field> {
    let fields = fields.into_iter().map(|mut field| {
        field.help = None;
        field.optional().disabled()
    });
    let why = format!(
        "This {} is written by a program. It can be read here and not changed.",
        of.nouns[0]
    );

    with_field(fields.collect(), TITLE, |title| title.help(why))
}

/// What stands for the field `key` where a save looks whether its form shows the entry as it is: for the choice of an author
/// their name, which the form of somebody who may not choose one shows, and which every form did before there was a choice.
pub(crate) fn shown_as(key: &str) -> Option<&'static str> {
    (key == AUTHOR_ID).then_some(AUTHOR)
}

/// What the parent picker says under it.
fn parent_help(of: &Type) -> String {
    let [one, several] = &of.nouns;

    match of.kind {
        Kind::Page => {
            "Search for a page by its title. A page can't go under itself, or under a page that is under it.".to_owned()
        }
        _ => format!(
            "Search for one of the {several} by its title. It can't be this {one} itself, or one that is under it."
        ),
    }
}

/// What the slug field says under it.
fn slug_help(of: &Type, address: Option<&str>) -> String {
    let (entry, beside) = (&of.nouns[0], among_which(of));
    let help = format!(
        "The {entry}'s name in its address: lowercase letters, digits and hyphens. Leave it empty to make it from the title. \
         When the {entry} is published and another published {entry}{beside} has the slug, it is given a number."
    );
    let Some(address) = address else {
        return help;
    };
    // Printed as text, and as it is stored: an import wrote it. SQLite keeps text of any length
    // in any column, so what is shown of it is as long as a slug may be, and no longer.
    let shown: String = address.chars().take(slug::MAX).collect();
    let cut = if shown.len() < address.len() { "…" } else { "" };

    format!(
        "{help} This {entry} is published under the slug {shown}{cut}, which something else stored for it. It stays \
         there until this slug is changed."
    )
}

/// Among which others a slug is an entry's own, for the sentences that say so: those of an added type may have it again under
/// another parent.
fn among_which(of: &Type) -> &'static str {
    if of.is_placed() { " under the same parent" } else { "" }
}

/// The slug a published entry is found under, when that is not the slug its form shows.
fn other_address(kind: Kind, entry: &Stored) -> Option<&str> {
    let published = entry.standing().status == Status::Publish;

    entry
        .public_slug
        .0
        .as_deref()
        .map(|public| its_own_part(kind, public))
        .filter(|public| published && *public != entry.slug.0)
}

/// The choices of a post's Categories box: every category, each under its own, and what the post
/// is under that this package has no row for, which something else put it under.
fn category_options(tree: &Tree, filed: &Filed) -> Vec<(String, String, usize)> {
    let others = filed
        .categories
        .iter()
        .filter(|label| tree.get(label.id).is_none())
        .map(|label| (label.id.to_string(), label.name.clone(), 0));
    let own = tree
        .0
        .iter()
        .map(|category| (category.id.to_string(), category.name.clone(), category.depth));

    others.chain(own).collect()
}

/// What the form shows of an entry. `parent` is the parent it shows for a page, and `filed` what
/// a post is filed under.
fn values_of(
    of: &Type,
    entry: &Stored,
    author: Option<&str>,
    zone: &Zone,
    parent: Option<i64>,
    filed: &Filed,
) -> Values {
    let mut values = Values::from([
        (TITLE.to_owned(), entry.title.0.clone()),
        (SLUG.to_owned(), entry.slug.0.clone()),
        (BODY.to_owned(), entry.body.0.clone()),
        (EXCERPT.to_owned(), entry.excerpt.0.clone()),
        // As the rules read it: a row this version doesn't know is shown as a draft.
        (STATUS.to_owned(), entry.standing().status.name().to_owned()),
        // A date that can't be read is shown as none: saved so, the entry is dated now.
        (
            DATE.to_owned(),
            entry.date().map(|date| zone.typed(date)).unwrap_or_default(),
        ),
        (AUTHOR.to_owned(), author.unwrap_or(NO_AUTHOR).to_owned()),
        (FEATURED.to_owned(), entry.featured()),
    ]);
    if of.nested {
        let parent = parent.map(|id| id.to_string()).unwrap_or_default();
        values.insert(PARENT.to_owned(), parent);
        values.insert(ORDER.to_owned(), entry.menu_order.0.to_string());
    }
    if of.kind == Kind::Post {
        values.extend(filing::values_of(filed));
    }

    values
}

/// What the entry `id` is filed under, as its form shows it: nothing is asked of a page.
async fn shown_filing(kind: Kind, id: i64) -> laravel::Result<Filed> {
    match kind {
        Kind::Post => {
            let filed = term::filed_once(id).await?;

            Ok(as_a_save_leaves_it(&filed, term::tree().await?.default_one()))
        }
        Kind::Page | Kind::Own(_) => Ok(Filed::default()),
    }
}

/// A post under no category is given the `default` one by a save that chooses none, and beside everything else by
/// [`crate::unfiled`]. Its form shows it so from the start: one that was opened before the post was given it is
/// still what is so, and can be saved.
fn as_a_save_leaves_it(filed: &Filed, default: Option<i64>) -> Filed {
    let mut filed = filed.clone();
    if filed.categories.is_empty() {
        filed.categories.extend(default.map(|id| Label {
            id,
            name: String::new(),
        }));
    }

    filed
}

async fn author_of<U: AdminUser>(entry: &Stored) -> laravel::Result<Option<String>> {
    Ok(actor::names::<U>(&[entry.author_id.0])
        .await?
        .remove(&entry.author_id.0))
}

/// The fields of the add screen (`id` is `None`) or of an entry's edit screen.
pub(crate) async fn fields<U: AdminUser>(
    of: &Type,
    request: &Request,
    id: Option<&str>,
) -> laravel::Result<Vec<Field>> {
    let (kind, actor) = (of.kind, Actor::of(request)?);
    let editing = actor.editing(kind).await?;
    let entry = match id.and_then(entry_id) {
        Some(id) => loaded(kind, id, editing.sight()).await?,
        None => None,
    };
    // A form is sent the picker's choices. A save is sent none: the value it carries is checked
    // for what it is, inside the change.
    let parents = if of.nested && asks_for_a_form(request) {
        let moved = entry.as_ref().map(|entry| entry.id);
        let under = entry.as_ref().and_then(|entry| entry.parent_id.0);
        let pages = parents_offered(of, editing.sight(), moved, under, request).await?;

        parent_options(of, &pages, &editing, laravel::now().timestamp(), moved, under)
    } else {
        Vec::new()
    };
    // A save is sent the categories too: the admin holds what was ticked to them.
    let categories = if kind == Kind::Post {
        let filed = match &entry {
            Some(entry) => shown_filing(kind, entry.id).await?,
            None => Filed::default(),
        };

        category_options(&*term::tree().await?, &filed)
    } else {
        Vec::new()
    };
    let current = entry.as_ref().map(|entry| entry.standing());
    let address = entry.as_deref().and_then(|entry| other_address(kind, entry));
    let library = actor.library().await?;
    // The add screen says who the author will be: whoever is adding.
    let me = match id {
        None => request.user::<U>().await?.map(|me| me.admin_name()),
        Some(_) => None,
    };
    let author = match &entry {
        _ if !editing.others || of.read_only => None,
        // A save is sent none, and a form that never had the box asks for no author.
        _ if !asks_for_a_form(request) => Some(author::field::<U>(kind, request, None).await?),
        Some(entry) => {
            let name = author::name_of::<U>(entry.author_id.0).await?;
            let name = name.unwrap_or_else(|| NO_AUTHOR.to_owned());

            Some(
                author::field::<U>(kind, request, Some((entry.author_id.0, name)))
                    .await?
                    .required(),
            )
        }
        None => {
            let me = (actor.id, me.clone().unwrap_or_default());
            let field = author::field::<U>(kind, request, Some(me)).await?;

            Some(field.required().initial(actor.id.to_string()))
        }
    };
    // Where nobody chooses an image, the box is for the one that is shown.
    let has_one = entry.as_ref().is_some_and(|entry| !entry.featured().is_empty());
    let mut fields = form_fields(
        of,
        &editing,
        current.as_ref(),
        parents,
        categories,
        library.is_some() && (has_one || !of.read_only),
        address,
    );
    // Only a form that is drawn shows the picture. An entry without one names nothing, and the
    // library isn't asked for that.
    if let (Some(library), Some(entry)) = (&library, &entry)
        && asks_for_a_form(request)
        && let Some(picture) = library.attachment(request, &entry.featured()).await?
    {
        fields = with_field(fields, FEATURED, |field| field.shows(picture));
    }
    fields = with_field(fields, AUTHOR, |field| match author {
        Some(author) => author,
        None if id.is_none() => field.initial(me.unwrap_or_default()),
        None => field,
    });
    // "Status: Published" isn't all of it then.
    if let Some(entry) = entry.as_deref().filter(|_| of.is_placed() && asks_for_a_form(request))
        && let Some(place) = entry.place(kind).await?
        && let Err(why) = &*place
    {
        let why = why.said(&editing, laravel::now().timestamp());
        fields = with_field(fields, STATUS, |field| field.help(format!("Not on the site: {why}.")));
    }

    Ok(fields)
}

/// `fields`, with the one whose key is `key` as `change` makes it.
fn with_field(mut fields: Vec<Field>, key: &str, change: impl FnOnce(Field) -> Field) -> Vec<Field> {
    if let Some(at) = fields.iter().position(|field| field.key == key) {
        let field = change(fields.remove(at));
        fields.insert(at, field);
    }

    fields
}

/// The entry `id`, when it has an edit screen for the person asking: read with nothing held, by what they held when
/// the request arrived, and once for a request however many parts of it ask.
///
/// An entry the person isn't shown answers as one that isn't there. One they are shown and may
/// not edit is refused. One in the Trash has no edit screen: it is restored first.
pub(crate) async fn opened(kind: Kind, request: &Request, id: &str) -> laravel::Result<Option<Arc<Stored>>> {
    let editing = Actor::of(request)?.editing(kind).await?;
    let Some(id) = entry_id(id) else {
        return Ok(None);
    };
    let Some(entry) = loaded(kind, id, editing.sight()).await? else {
        return Ok(None);
    };

    Ok(open_to(&editing, &entry.standing(), laravel::now().timestamp())?.then_some(entry))
}

/// The values of the entry `id`, for its edit screen.
/// With `by_path`, the site's address names the pages above a page.
pub(crate) async fn find<U: AdminUser>(
    of: &Type,
    request: &Request,
    id: &str,
    by_path: bool,
) -> laravel::Result<Option<Values>> {
    let kind = of.kind;
    let Some(entry) = opened(kind, request, id).await? else {
        return Ok(None);
    };
    let editing = Actor::of(request)?.editing(kind).await?;
    let author = author::name_of::<U>(entry.author_id.0).await?;
    let parent = shown_parent(of, request, editing.sight(), &entry).await?;
    let filed = shown_filing(kind, entry.id).await?;

    let mut values = values_of(of, &entry, author.as_deref(), &Zone::of_application(), parent, &filed);
    let now = laravel::now().timestamp();
    if of.is_placed() {
        let found_by = entry.place(kind).await?.and_then(|place| (*place).clone().ok());
        values.extend(found_by.map(|found_by| (PUBLIC.to_owned(), found_by)));
    } else if let Some(public_slug) = entry.public_slug.0.clone().filter(|_| entry.standing().is_public(now)) {
        let found_by = if by_path {
            let (id, parent_id) = (entry.id, entry.parent_id.0);
            let page = Step {
                id,
                parent_id,
                public_slug,
            };
            path::paths(kind, &[page], now).await?.remove(&id)
        } else {
            Some(public_slug)
        };
        values.extend(found_by.map(|found_by| (PUBLIC.to_owned(), found_by)));
    }
    if editing.others {
        values.insert(AUTHOR_ID.to_owned(), entry.author_id.0.to_string());
    }

    Ok(Some(values))
}

/// Whether the person may move the entry `id`, which they have opened, to the Trash: from what the form has read of it.
pub(crate) async fn may_trash(kind: Kind, request: &Request, id: &str) -> laravel::Result<bool> {
    let deleting = Actor::of(request)?.deleting(kind).await?;

    Ok(opened(kind, request, id)
        .await?
        .is_some_and(|entry| deleting.may_delete(&entry.standing())))
}

/// The entry `id` as the site's page draws it for somebody who has opened it, with the words of `values` in it. It is
/// read through the model: a statement of its own, since what a form reads may be nothing the model can hold.
pub(crate) async fn previewed(
    kind: Kind,
    request: &Request,
    id: &str,
    values: &Values,
) -> laravel::Result<Option<Entry>> {
    let Some(stored) = opened(kind, request, id).await? else {
        return Ok(None);
    };
    let mut entry = match Entry::query().filter(one_entry(kind, stored.id)).first().await {
        Ok(Some(entry)) => entry,
        Ok(None) => return Ok(None),
        // Something else wrote it, with a date there isn't, say. Its form opens, and a save makes it one that is read.
        Err(_) if stored.standing().is_odd() => return Ok(None),
        Err(error) => return Err(error),
    };
    // As it is by now, and whose.
    let editing = Actor::of(request)?.editing(kind).await?;
    if !open_to(&editing, &entry.standing(), laravel::now().timestamp())? {
        return Ok(None);
    }
    entry.title = value(values, TITLE).to_owned();
    entry.body = value(values, BODY).to_owned();
    entry.excerpt = value(values, EXCERPT).to_owned();

    Ok(Some(entry))
}

pub(crate) fn value<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map(String::as_str).unwrap_or_default()
}

/// Whether `character` is one Unicode files as a letter, a number, a punctuation mark or a
/// symbol: the four groups of its general categories that are written to be read.
///
/// The others are refused as a title's only content: separators (spaces), marks that go on
/// another character, and control, format, unassigned and private-use characters, which is
/// where the zero-width space and joiners, the soft hyphen and the marks that change the
/// direction of text are filed.
///
/// The rule is Unicode's filing and nothing more. It says nothing of what a font draws:
/// Unicode files a few characters that draw as nothing among the letters and the symbols (the
/// Hangul fillers, the blank Braille pattern), and a title made of those is taken. No list of
/// such characters is kept here.
pub(crate) fn written(character: char) -> bool {
    matches!(
        character.general_category_group(),
        GeneralCategoryGroup::Letter
            | GeneralCategoryGroup::Number
            | GeneralCategoryGroup::Punctuation
            | GeneralCategoryGroup::Symbol
    )
}

/// The title a form sends, when it holds something written. The admin asks for a title that
/// isn't empty; this asks for one that isn't only spaces and characters that say nothing.
fn titled(values: &Values) -> Result<(), Invalid> {
    if value(values, TITLE).chars().any(written) {
        return Ok(());
    }

    Err(Invalid::field(
        TITLE,
        "A title needs at least one letter, digit, punctuation mark or symbol.",
    ))
}

/// The status a form asks for. A form of the admin's sends one of the options it was given,
/// so anything else was made by hand, and is refused.
fn asked_status(values: &Values) -> laravel::Result<Status> {
    match Status::named(value(values, STATUS)) {
        Some(status) => Ok(status),
        None => laravel::abort!(403),
    }
}

/// The date the person chose, when they chose one: they may set the date, and typed another
/// than the form showed them. `stored` is the date the entry has now.
fn chosen_date(
    editing: &Editing,
    zone: &Zone,
    values: &Values,
    stored: Option<Timestamp>,
) -> Result<Option<Timestamp>, Invalid> {
    let typed = value(values, DATE);
    let unchanged = stored.is_some_and(|stored| zone.typed(stored) == typed);
    if !editing.sets_date() || typed.is_empty() || unchanged {
        return Ok(None);
    }

    // A date outside these would make the entry a row this version can't read. The last days
    // of the year 9999 are a date and a time, and name no moment the framework's clock reaches:
    // they are told the same.
    match zone.moment(typed) {
        Some(chosen) if (earliest()..=latest()).contains(&chosen) => Ok(Some(chosen)),
        None if !Zone::is_typed(typed) => Err(Invalid::field(DATE, "Enter a date and a time for Publish on.")),
        _ => Err(Invalid::field(
            DATE,
            "Publish on takes a date from 1 January 1000 to 30 December 9999, as the clock in UTC has it.",
        )),
    }
}

/// The featured image an entry is left with: the one the form asks for, or the `held` one where
/// the form has no such box.
///
/// The admin holds a picture that is new to the entry against its library before it hands a form
/// on. What is asked again here, of the person as they are now, is whether they may choose from
/// that library at all.
async fn featured(
    actor: &Actor,
    values: &Values,
    held: Option<&Stored>,
) -> laravel::Result<Result<Option<i64>, Invalid>> {
    let stored = held.and_then(Stored::picture);
    let Some(asked) = values.get(FEATURED) else {
        return Ok(Ok(stored));
    };
    if *asked == held.map(Stored::featured).unwrap_or_default() {
        return Ok(Ok(stored));
    }
    if actor.library().await?.is_none() {
        laravel::abort!(403);
    }
    if asked.is_empty() {
        return Ok(Ok(None));
    }

    // A library may name its records by anything, and the column holds a number.
    Ok(entry_id(asked).map(Some).ok_or_else(|| {
        Invalid::field(
            FEATURED,
            "This site's library doesn't name its pictures by a number, so none of them can be an entry's featured image.",
        )
    }))
}

/// What the site's own `check` says of an entry that somebody is about to save as `values` say. It is asked once, with nothing
/// held, about what this person may save and a save would take, as far as that is known by now: the change asks all of it again
/// behind its hold, but for this. `entry` is the entry as it was when the request arrived, and `None` for a new one.
async fn checked(
    check: Option<&Check>,
    of: &Type,
    editing: &Editing,
    entry: Option<&Stored>,
    values: &Values,
) -> laravel::Result<Result<(), Invalid>> {
    let Some(check) = check else {
        return Ok(Ok(()));
    };
    let (status, was) = (asked_status(values)?, entry.map(|entry| entry.standing().status));
    if !editing.may_set(was, status) {
        laravel::abort!(403);
    }
    let stored = entry.and_then(Stored::date);
    let chosen = titled(values).and_then(|()| chosen_date(editing, &Zone::of_application(), values, stored));
    let chosen = match chosen {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let is_published = status == Status::Publish;
    let now = laravel::now().timestamp();
    let date = date_after_save(now, stored, chosen, was == Some(Status::Publish), is_published);
    let typed = |key: &str| value(values, key).to_owned();

    check
        .judges(Unsaved {
            id: entry.map(|entry| entry.id),
            kind: of.kind,
            title: typed(TITLE),
            slug: typed(SLUG),
            body: typed(BODY),
            excerpt: typed(EXCERPT),
            parent_id: asked_parent(values).ok().flatten(),
            status,
            published_at: is_published.then_some(date),
            saved_by: editing.me,
        })
        .await
}

/// A few characters no other save has: the time, to the microsecond, in letters and digits.
pub(crate) fn last_resort(now: Timestamp) -> String {
    let mut left = now.as_microsecond().unsigned_abs();
    let mut text = Vec::new();
    while left > 0 {
        // A digit of base 36 is below 36, so it is one of these characters.
        let digit = u8::try_from(left % 36).unwrap_or_default();
        text.push(char::from(if digit < 10 { b'0' + digit } else { b'a' + digit - 10 }));
        left /= 36;
    }

    text.into_iter().rev().collect()
}

/// The two slugs a save writes: the entry's own, and the one the public finds it by, which is
/// nothing unless the entry is to be published or scheduled.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Slugs {
    slug: String,
    public: Option<String>,
}

impl Slugs {
    /// `slug`, of an entry that isn't to be public.
    fn unpublished(slug: String) -> Self {
        Self { slug, public: None }
    }
}

/// The entries that one of `kind` under `parent` shares no public slug with: those of its kind, and, where a type that was added
/// has one address with others, those at the top of each.
///
/// They are asked as the table's unique index asks: on MySQL and MariaDB that takes in a row whose kind is spelled in capitals,
/// and a slug that only such a row has is taken all the same. Between two types no index stands. Two saves at once may then
/// leave two entries at one address, which the site's look-up settles the same way each time.
pub(crate) async fn others(kind: Kind, parent: Option<i64>) -> laravel::Result<Builder> {
    let kinds = match (kind, parent) {
        (Kind::Own(_), Some(_)) => vec![kind],
        _ => laravel::resolve::<Registry>().await?.at_one_address(kind),
    };

    Ok(db::table(TABLE).filter(match &*kinds {
        [kind] => Entry::kind.eq(*kind),
        _ => Entry::kind.is_in(kinds),
    }))
}

/// The slugs the entry is saved under. `public` says that it is to be published or scheduled, and `parent` where it is to stand.
///
/// Only what is public needs an address of its own. A draft, an entry waiting for review and
/// one in the Trash keep the slug their author asked for, whoever else has it, and nothing is
/// asked of the database for them. An entry that is to be public is given the first of its
/// slug's candidates that no other public entry of the kind has: one query says which are
/// taken, however many entries share a title.
///
/// A published entry whose form sends the slug as it is stored stays where it is, slug and
/// address both: nothing is asked and nothing is made again. That holds for a row whose
/// address is not its slug, which an import can store. Mending such an entry's title used to
/// move it to its slug, and left its old address answering nothing.
///
/// An entry of an added type that is moved is another's neighbour from then on: it takes its name along, and a number where that
/// is taken there.
///
/// Two saves at once may still choose the same slug. The table's unique index refuses the
/// second, and [`slug_taken`] says so to the person.
async fn slug_for(
    kind: Kind,
    current: Option<&Stored>,
    parent: Option<i64>,
    values: &Values,
    public: bool,
    now: Timestamp,
) -> laravel::Result<Result<Slugs, Invalid>> {
    let (typed, longest) = (value(values, SLUG), slug::longest(kind));
    let kept = current.filter(|entry| typed == entry.slug.0);
    if let Some(entry) = kept {
        // Left as it is, by an entry that is not to be public: it needs no address.
        if !public && !typed.is_empty() {
            return Ok(Ok(Slugs::unpublished(entry.slug.0.clone())));
        }
        // Left as it is, by an entry that is published and stays so: it stays at its address,
        // when it has one. An address that is empty is none.
        if let Some(address) = entry.keeps(kind, parent) {
            return Ok(Ok(Slugs {
                slug: entry.slug.0.clone(),
                public: Some(address.to_owned()),
            }));
        }
    }
    let mut others = others(kind, parent).await?;
    if let Some(entry) = current {
        others = others.filter(Entry::id.ne(entry.id));
    }
    // One that no address can have is no name for an entry of an added type: it is made anew.
    let has_a_name =
        |name: &&str| !matches!(kind, Kind::Own(_)) || (is_a_part(name) && name.chars().count() <= longest);
    let base = match kept
        .filter(|_| !typed.is_empty())
        .map(|entry| entry.name(kind))
        .filter(has_a_name)
    {
        Some(name) => name.to_owned(),
        // Left empty, a slug is made from the title: on the add screen, where a person emptied
        // the field, and where the stored slug is itself empty, which an import can leave.
        // Kept, such a slug would publish its entry at no address at all.
        None if typed.is_empty() => slug::cut_for(
            kind,
            &slug::made_from(value(values, TITLE), kind.name(), others.clone()).await?,
        ),
        None => {
            let made = slug::made_from(typed, kind.name(), others.clone()).await?;
            // What a person typed is taken whole or not at all.
            if made.len() > longest {
                return Ok(Err(Invalid::field(
                    SLUG,
                    format!("A slug can be at most {longest} characters. Type a shorter one."),
                )));
            }
            made
        }
    };
    if !public {
        return Ok(Ok(Slugs::unpublished(base)));
    }
    let candidates = slug::candidates(&base).map(|slug| in_its_place(kind, parent, &slug));
    let taken = slug::taken(others, candidates).await?;
    let free = slug::first_free(&base, &taken, &last_resort(now));
    if free.len() > longest {
        return Ok(Err(Invalid::field(
            SLUG,
            "Another published entry has that slug, and it is too long to be given a number. Type a shorter one.",
        )));
    }

    Ok(Ok(Slugs {
        public: Some(in_its_place(kind, parent, &free)),
        slug: free,
    }))
}

/// A page's parent and its place among its siblings, as the form asks for them.
///
/// A form that asks for the parent the page has, or for none, is answered from the form and
/// the page's own row: nothing is read of any other page. One that asks for another parent is
/// a move when the page is there already (`leaning`: what [`save`] looked at and holds for it),
/// and for a new page it is judged by one look ([`takes_a_new_page`]).
async fn place(
    of: &Type,
    editing: &Editing,
    current: Option<(&Stored, Option<&Leaning<'_>>)>,
    values: &Values,
    now: Timestamp,
) -> laravel::Result<Result<(Option<i64>, i32), Invalid>> {
    if !of.nested {
        return Ok(Ok((None, 0)));
    }
    let order = match value(values, ORDER) {
        "" => 0,
        typed => match typed.parse::<i32>() {
            Ok(order) => order,
            Err(_) => {
                return Ok(Err(Invalid::field(ORDER, "Order is a whole number, such as 0 or 10.")));
            }
        },
    };
    let stored = current.and_then(|(entry, _)| entry.parent_id.0);
    let parent = match asked_parent(values) {
        Ok(asked) if asked == stored => stored,
        Ok(None) => None,
        Ok(Some(parent)) => {
            let taken = match current {
                None => takes_a_new_page(of, editing, now, parent).await?,
                Some((entry, Some(leaning))) if leaning.looked.parent == parent => {
                    leaning.takes(of, editing, now, entry.id)
                }
                // A move that was not looked at and held for is none this save makes.
                Some(_) => Err(moved_meanwhile(of)),
            };
            if let Err(invalid) = taken {
                return Ok(Err(invalid));
            }
            Some(parent)
        }
        Err(()) => return Ok(Err(no_such_parent())),
    };

    Ok(Ok((parent, order)))
}

/// The parent a form asks for: `Ok(None)` for none, `Err` for what is no page's key.
fn asked_parent(values: &Values) -> Result<Option<i64>, ()> {
    match value(values, PARENT) {
        "" => Ok(None),
        typed => entry_id(typed).map(Some).ok_or(()),
    }
}

/// A change the database refused, as something to tell the person: a message beside the slug
/// when another save took it in the same moment, and one above the form when the database ended
/// the change on every try to let others through. Neither changed anything, and neither is an
/// error of the site's.
fn slug_taken<T>(of: &Type, result: laravel::Result<Result<T, Invalid>>) -> laravel::Result<Result<T, Invalid>> {
    match result {
        Err(error) if db::is_unique_violation(&error) => Ok(Err(Invalid::field(
            SLUG,
            format!(
                "Another published entry{} has that slug. Save again to be given the next one that is free, or type another.",
                among_which(of)
            ),
        ))),
        other => or_not_now(other),
    }
}

/// A change the database ended on every try to let others through, as something to tell the person.
pub(crate) fn or_not_now<T>(result: laravel::Result<Result<T, Invalid>>) -> laravel::Result<Result<T, Invalid>> {
    match result {
        Err(error) => actor::not_now(&error).map_or(Err(error), |said| Ok(Err(Invalid::form(said)))),
        other => other,
    }
}

/// What an entry is added from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum From {
    /// The form its writer sent.
    Form,
    /// What was typed into the form so far, which nobody has sent: a draft that may have no title yet, and that is
    /// given its slug by the save that comes.
    Typing,
}

/// The parent that the form of a new entry asks for, where that is of an added type: what stands under nothing there isn't on
/// the site, and no list says what is missing.
fn an_added_types_parent(of: &Type, values: &Values) -> Option<i64> {
    asked_parent(values).ok().flatten().filter(|_| of.is_placed())
}

/// Holds the row of the one that a new entry of an added type is to stand under, together with others who do the same: nobody
/// deletes it until the entry is kept, and whoever deletes it then finds the new one among those under it. It is the first
/// that is held of any entry, and the only one. What was judged before is judged again behind it.
async fn hold_the_parent(of: &Type, values: &Values) -> laravel::Result<()> {
    if let Some(parent) = an_added_types_parent(of, values) {
        db::table(TABLE)
            .filter(one_entry(of.kind, parent))
            .shared_lock()
            .value::<i64>("id")
            .await?;
    }

    Ok(())
}

/// Adds an entry, inside the transaction `tx`.
async fn add<U: AdminUser>(
    tx: &mut Transaction<'_>,
    of: &Type,
    entered: &Entered,
    values: &Values,
    from: From,
    author: Option<&Person>,
) -> laravel::Result<Result<(Entry, Changed), Invalid>> {
    if let Err(invalid) = author::held(author).await? {
        return Ok(Err(invalid));
    }
    let kind = of.kind;
    hold_the_parent(of, values).await?;
    let actor = actor::now::<U>(entered, kind, Door::Add).await?;
    let editing = actor.editing(kind).await?;
    if !editing.own {
        laravel::abort!(403);
    }
    let author_id = match given_to::<U>(kind, &editing, author).await? {
        Ok(given) => given.unwrap_or(actor.id),
        Err(invalid) => return Ok(Err(invalid)),
    };
    // A new entry holds no body yet: one that came through as "the stored text" is none.
    if !entered.body_stands(&actor, value(values, BODY), None).await? {
        return Ok(Err(Invalid::stale()));
    }
    let asked = asked_status(values)?;
    if !editing.may_set(None, asked) {
        laravel::abort!(403);
    }
    if from == From::Form
        && let Err(invalid) = titled(values)
    {
        return Ok(Err(invalid));
    }
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let chosen = match chosen_date(&editing, &zone, values, None) {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let date = date_after_save(now, None, chosen, false, asked == Status::Publish);
    let (parent_id, menu_order) = match place(of, &editing, None, values, now).await? {
        Ok(place) => place,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let slug = match from {
        From::Typing => String::new(),
        From::Form => match slug_for(kind, None, parent_id, values, asked == Status::Publish, now).await? {
            Ok(slugs) => slugs.slug,
            Err(invalid) => return Ok(Err(invalid)),
        },
    };
    let featured_media = match featured(&actor, values, None).await? {
        Ok(picture) => picture,
        Err(invalid) => return Ok(Err(invalid)),
    };
    // The entry's public slug and its month are set as it is written: see `Hooks for Entry`.
    let asked_of = match Asked::of(values) {
        Ok(asked) => asked,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let entry = changes::told_by_the_door(async {
        create!(Entry {
            kind: kind,
            title: value(values, TITLE),
            slug: slug,
            body: value(values, BODY),
            excerpt: value(values, EXCERPT),
            status: asked,
            // Whoever is signed in, unless they may edit other people's and chose somebody.
            author_id: author_id,
            parent_id: parent_id,
            menu_order: menu_order,
            featured_media: featured_media,
            published_at: date,
            month: zone.month(date),
        })
        .await
    })
    .await?;
    // The body is read back where it was written, whoever wrote it. Where the row holds
    // anything else the add is undone: the error ends the transaction. A table whose engine
    // undoes nothing would keep the row, so it is removed first, by its key.
    if !Entered::body_is_as_written(tx, entry.id, value(values, BODY), None).await? {
        db::table(TABLE).filter(db::col("id").eq(entry.id)).delete().await?;
        return Err(Invalid::not_as_written(BODY, BODY_LABEL).into());
    }
    // Its words are taken for its author's until somebody saves it: see `Written::of`. The column is none of the model's.
    if author_id != actor.id {
        db::table(TABLE)
            .filter(db::col("id").eq(entry.id))
            .update(db::values! { written_by: actor.id })
            .await?;
    }
    let filed = if kind == Kind::Post {
        match Box::pin(filing::file(entry.id, &Filed::default(), &asked_of)).await? {
            Ok(changed) => changed,
            // The entry is written: a refusal is an error, which ends the transaction.
            Err(invalid) => return Err(invalid.into()),
        }
    } else {
        Changed::default()
    };
    entered.boxes.save(entry.id).await?;
    changes::terms_made(&filed.made).await?;
    changes::entries(kind, Change::Added, [entry.id], asked == Status::Publish).await?;

    Ok(Ok((entry, filed)))
}

/// `POST {admin}/posts`: adds an entry and returns its id.
pub(crate) async fn create<U: AdminUser>(
    of: &Type,
    check: Option<&Check>,
    request: &Request,
    values: &Values,
) -> laravel::Result<Result<String, Invalid>> {
    added::<U>(of, check, request, values.clone(), From::Form).await
}

/// `POST {admin}/posts/autosave`: makes a draft of the title, the body and the excerpt somebody typed into the form
/// that adds an entry, and returns its id. It is their own, whatever they may publish.
pub(crate) async fn start<U: AdminUser>(
    of: &Type,
    request: &Request,
    typed: &Values,
) -> laravel::Result<Result<String, Invalid>> {
    let mut values = Values::from([(STATUS.to_owned(), Status::Draft.name().to_owned())]);
    values.extend([TITLE, BODY, EXCERPT].map(|key| (key.to_owned(), value(typed, key).to_owned())));

    added::<U>(of, None, request, values, From::Typing).await
}

/// Whom the entry is given to, inside the change: asked of whoever saves it as they are now, and of the one who gets it. `None`
/// where nobody was chosen, or the author it has.
async fn given_to<U: AdminUser>(
    kind: Kind,
    editing: &Editing,
    author: Option<&Person>,
) -> laravel::Result<Result<Option<i64>, Invalid>> {
    let Some(author) = author else {
        return Ok(Ok(None));
    };
    if !editing.others {
        laravel::abort!(403);
    }

    Ok(author::may_have::<U>(kind, author).await?.map(Some))
}

async fn added<U: AdminUser>(
    of: &Type,
    check: Option<&Check>,
    request: &Request,
    values: Values,
    from: From,
) -> laravel::Result<Result<String, Invalid>> {
    let entered = actor::entered(request, Some(BODY)).await?;
    let author = match author::asked::<U>(&values, entered.actor_id()).await? {
        Ok(author) => author,
        Err(invalid) => return Ok(Err(invalid)),
    };

    let editing = Actor::of(request)?.editing(of.kind).await?;
    // What nobody may choose is refused before anything is held: see `hold_the_parent`.
    if let Some(parent) = an_added_types_parent(of, &values)
        && let Err(invalid) = takes_a_new_page(of, &editing, laravel::now().timestamp(), parent).await?
    {
        return Ok(Err(invalid));
    }
    if let Err(invalid) = checked(check, of, &editing, None, &values).await? {
        return Ok(Err(invalid));
    }

    let its = of.clone();

    actor::to_the_end(async move {
        let added = actor::change(Some(&entered), async |tx| {
            Box::pin(add::<U>(tx, &its, &entered, &values, from, author.as_ref())).await
        })
        .await;
        // Said once the entry is kept, or may be, and by the task that added it.
        let added = added.and_then(|made| {
            made.said(|added, kept| {
                let Ok((entry, filed)) = added else { return };
                filed.told(entered.actor_id(), kept);
                let [put, _] = filed.keys();
                tracing::info!(
                    actor = %entered.actor_id(),
                    entry = %entry.id,
                    kind = its.kind.name(),
                    status = entry.status.name(),
                    author = author.as_ref().map(Person::id),
                    put,
                    kept,
                    "Content: an entry was added"
                );
            })
        });

        slug_taken(&its, added)
    })
    .await
    .map(|added| {
        added.map(|(entry, _)| {
            let (date, now) = (entry.published_at, laravel::now().timestamp());
            say_saved(request, words(of, entry.status, date, false, now));

            entry.id.to_string()
        })
    })
}

/// What the page says of a save, as WordPress says it: by how the entry stands now, and of one that is public by whether it
/// `was` that before.
fn words(of: &Type, status: Status, date: Timestamp, was: bool, now: Timestamp) -> String {
    let entry = &of.singular;

    match status {
        Status::Draft => format!("{entry} draft updated."),
        Status::Pending => format!("{entry} submitted."),
        Status::Publish if date > now => {
            format!("{entry} scheduled for: {}.", Zone::of_application().shown(date))
        }
        Status::Publish if !was => format!("{entry} published."),
        _ => format!("{entry} updated."),
    }
}

/// The parent a page's form shows, as a save's request read it before it held anything: the
/// parent the row named then, and that parent when it was a page that was there.
#[derive(Debug, Clone, Copy)]
struct Showed {
    named: Option<i64>,
    shown: Option<i64>,
}

impl Showed {
    /// The parent the form of the held `entry` shows. Where the row still names the parent it
    /// named when the request arrived, that reading stands, and nothing more is asked. Where it
    /// names another, the page was moved meanwhile, and that parent is asked for by its key.
    async fn for_held(self, of: &Type, entry: &Stored) -> laravel::Result<Option<i64>> {
        let named = entry.parent_id.0.filter(|_| of.nested);
        if named == self.named {
            return Ok(self.shown);
        }

        Ok(match named {
            Some(parent) if there(of.kind, parent).await? => Some(parent),
            _ => None,
        })
    }
}

/// What a save's request brought, and what it knew when it arrived.
#[derive(Clone, Copy)]
struct Arrived<'a> {
    entered: &'a Entered,
    values: &'a Values,
    /// What the form says it showed, when it says.
    drawn: Option<&'a str>,
    showed: Showed,
    /// The entry's featured image when the request arrived: the admin judged what the form asks
    /// for only where it asks for another.
    featured: &'a str,
    /// Who is to have the entry, where that is another author than it had then.
    author: Option<&'a Person>,
}

/// What a save found once it held the entry and had read everything again.
enum Saved {
    Done {
        actor: i64,
        entry: i64,
        status: Status,
        filed: Changed,
        /// What the page says of it.
        words: String,
        /// Whether what the entry said before went into its history.
        reworded: bool,
        /// Whose it was and whose it is, where that is somebody else's.
        given: Option<(i64, i64)>,
    },
    Gone,
    Refused(Invalid),
    /// The page was moved, or a page of the line above the parent it asks for was, between
    /// what this try knew and what it then held. Nothing was written. It carries the parent the
    /// page's row names now, for the next try to go by.
    Meanwhile(Option<i64>),
}

impl Saved {
    /// Said once the change is kept, or may be, and by the task that made it.
    fn told(&self, kind: Kind, kept: Option<&str>) {
        let Self::Done {
            actor,
            entry,
            status,
            filed,
            given,
            ..
        } = self
        else {
            return;
        };
        filed.told(*actor, kept);
        let [put, taken] = filed.keys();
        tracing::info!(
            actor = %actor,
            entry = %entry,
            kind = kind.name(),
            status = status.name(),
            put,
            taken,
            author_was = given.map(|(was, _)| was),
            author = given.map(|(_, is)| is),
            kept,
            "Content: an entry was changed"
        );
    }
}

/// Saves an entry, inside a transaction.
///
/// A save that moves nothing holds one row, the entry's own. A save that MOVES a page holds
/// that page and the line of pages above the parent it asks for, eleven rows at most, and all
/// of them in one statement, by their keys and in the order of their keys
/// ([`rows_held_by_key`]): there is one order in which a change holds the rows of this table,
/// and a move has no other, its own page included.
///
/// So that the page's own row is not held first, whether the save is a move is decided before
/// anything is held, by [`update`]: from `named`, the parent the page's row was last seen to
/// name. A move comes here with `looked`, the line above the parent it asks for as it was read
/// with nothing held, and found to be one the person may choose and one with room: a move that
/// is refused never comes here, and holds nothing. Here the rows are held, and what is held is
/// held against what was known: the parent the page names, and every pointer of the line. Where
/// either changed meanwhile, nothing is written and the answer is [`Saved::Meanwhile`]:
/// [`update`] looks again and runs the save again, by what the rows said. What is under the
/// moved page is counted again behind the hold ([`levels_under`]).
///
/// Of two moves that would each put a page under the other, both ask for the same rows in the
/// same order: one holds them first and is made, and the other then finds the line changed,
/// looks again, and finds its own page in the line above the parent it asked for. Two moves at
/// once leave no loop among the pages, and the database has no deadlock to break between them.
///
/// `request.showed` is the parent the page's form shows, as the request read it on its way in.
async fn save<U: AdminUser>(
    tx: &mut Transaction<'_>,
    of: &Type,
    id: i64,
    request: &Arrived<'_>,
    named: Option<i64>,
    looked: Option<&Looked>,
) -> laravel::Result<Saved> {
    let Arrived {
        entered,
        values,
        drawn,
        showed,
        featured: arrived,
        author,
    } = *request;
    if let Err(invalid) = author::held(author).await? {
        return Ok(Saved::Refused(invalid));
    }
    let kind = of.kind;
    let (entry, leaning) = match looked {
        None => {
            // One row, asked for as every held row is: in the order of the keys.
            let entry: Vec<Stored> = stored(kind, id)
                .order_by(Entry::id.asc())
                .lock_for_update()
                .get()
                .await?;
            let Some(entry) = entry.into_iter().next() else {
                return Ok(Saved::Gone);
            };

            (entry, None)
        }
        Some(looked) => {
            let held: Vec<Stored> = page_and_line(kind, id, &looked.line).get().await?;
            let (mut own, line): (Vec<Stored>, Vec<Stored>) = held.into_iter().partition(|row| row.id == id);
            let Some(entry) = own.pop() else {
                return Ok(Saved::Gone);
            };
            let pointers: Vec<(i64, Option<i64>)> = line.iter().map(|page| (page.id, page.parent_id.0)).collect();
            let parent = line.iter().find(|page| page.id == looked.parent).map(Stored::standing);
            let Some(parent) = parent.filter(|_| as_read(&looked.line, &pointers)) else {
                return Ok(Saved::Meanwhile(entry.parent_id.0));
            };
            let levels = 1 + levels_under(id).await?;

            (entry, Some(Leaning { looked, parent, levels }))
        }
    };
    // The parent the row names is the one this try went by, or the try was decided by what is
    // no longer so: a page that was moved meanwhile.
    if of.nested && entry.parent_id.0 != named {
        return Ok(Saved::Meanwhile(entry.parent_id.0));
    }
    // Who is asking, read again now that the entry is held.
    let actor = actor::now::<U>(entered, kind, Door::Save).await?;
    let editing = actor.editing(kind).await?;
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let standing = entry.standing();
    if !open_to(&editing, &standing, now)? {
        return Ok(Saved::Gone);
    }
    // What a post is filed under, read again behind its row: only the post's own changes and the
    // deletion of a category write it, and both wait for this one or come before it.
    let filed = match kind {
        Kind::Post => term::filed(&[id]).await?.remove(&id).unwrap_or_default(),
        Kind::Page | Kind::Own(_) => Filed::default(),
    };
    // The form was drawn from the entry as it was then. Saved as drawn, it would put back what
    // someone else has since changed.
    if let Some(drawn) = drawn {
        let author = author_of::<U>(&entry).await?;
        let pictures = actor.library().await?.is_some();
        let fields = form_fields(of, &editing, Some(&standing), Vec::new(), Vec::new(), pictures, None);
        let parent = showed.for_held(of, &entry).await?;
        let default = match kind {
            Kind::Post if filed.categories.is_empty() => filing::default_category().await?,
            _ => None,
        };
        let filed = as_a_save_leaves_it(&filed, default);
        if drawn
            != fingerprint(&shown(
                &fields,
                &values_of(of, &entry, author.as_deref(), &zone, parent, &filed),
            ))
        {
            return Ok(Saved::Refused(Invalid::stale()));
        }
    }
    let author_id = match given_to::<U>(kind, &editing, author).await? {
        Ok(given) => given.unwrap_or(entry.author_id.0),
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    // What let the body through unfiltered is asked again, of the account as it is now and of
    // the body the held row has.
    if !entered
        .body_stands(&actor, value(values, BODY), Some(&entry.body.0))
        .await?
    {
        return Ok(Saved::Refused(Invalid::stale()));
    }
    // So is the picture, where it was let through as the one the entry has: sent back over one
    // that was chosen meanwhile, it is a choice nobody judged.
    if values.get(FEATURED).is_some_and(|sent| sent == arrived) && entry.featured() != arrived {
        return Ok(Saved::Refused(Invalid::stale()));
    }
    let featured_media = match featured(&actor, values, Some(&entry)).await? {
        Ok(picture) => picture,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let asked = asked_status(values)?;
    if !editing.may_set(Some(standing.status), asked) {
        laravel::abort!(403);
    }
    if let Err(invalid) = titled(values) {
        return Ok(Saved::Refused(invalid));
    }
    let chosen = match chosen_date(&editing, &zone, values, entry.date()) {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let was_published = standing.status == Status::Publish;
    let date = date_after_save(now, entry.date(), chosen, was_published, asked == Status::Publish);
    let (parent_id, menu_order) = match place(of, &editing, Some((&entry, leaning.as_ref())), values, now).await? {
        Ok(place) => place,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let slugs = match slug_for(kind, Some(&entry), parent_id, values, asked == Status::Publish, now).await? {
        Ok(slugs) => slugs,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    // The last thing that may refuse the save, and the first that writes.
    let filed = if kind == Kind::Post {
        let asked = match Asked::of(values) {
            Ok(asked) => asked,
            Err(invalid) => return Ok(Saved::Refused(invalid)),
        };
        match Box::pin(filing::file(entry.id, &filed, &asked)).await? {
            Ok(changed) => changed,
            Err(invalid) => return Ok(Saved::Refused(invalid)),
        }
    } else {
        Changed::default()
    };
    // The row is written by its key: it is held. Every column a row this version knows depends
    // on is written, so a row that something else wrote in some other shape is from here on one
    // this version knows: its public slug follows the status and the slug, or stays the address
    // a published entry already has, its month follows the date as it does when the model
    // writes it, an entry outside the Trash remembers no status, and a date or an author that
    // couldn't be read is written as it was read. The body of a row this version knows is
    // written only where this save changed it: the row holds it already, and a body written
    // again would be read again by a connection that may not carry it, with nobody reading it
    // back. In a row this version doesn't know the body may be no text at all: it is written.
    let (title, body, excerpt) = (value(values, TITLE), value(values, BODY), value(values, EXCERPT));
    let held = entry.known.0.then_some(entry.body.0.as_str());
    let (was, says) = (
        (&entry.title.0, &entry.body.0, &entry.excerpt.0),
        (title, body, excerpt),
    );
    let reworded = (was.0.as_str(), was.1.as_str(), was.2.as_str()) != says;
    let mut written = Written::of(&entry);
    if reworded {
        // What it said goes into its history while the row still holds it.
        if Limit::of_application() != Limit::Newest(0) {
            history::keep_what_was(entry.id, &written).await?;
        }
        written = Written::now(actor.id, now, says);
    }
    let mut change = db::values! {
        title: title,
        public_slug: slugs.public.as_deref(),
        slug: slugs.slug,
        excerpt: excerpt,
        status: asked.name(),
        trashed_status: None::<String>,
        author_id: author_id,
        parent_id: parent_id,
        menu_order: menu_order,
        featured_media: featured_media,
        published_at: date,
        month: zone.month(date),
        created_at: dated(entry.created_at.0).unwrap_or(now),
        // Who wrote these words, also where this save changed none of them: what is known of that now is known of
        // the next revision then, whatever becomes of the row's other dates.
        written_by: written.by,
        written_at: written.at,
        written_mark: written.mark,
    };
    if held != Some(body) {
        change = change.set("body", body);
    }
    // Those three are no columns of the model, so that no list and no page of the site reads them. The update is the
    // model's all the same: it runs no hooks, and it dates the row.
    Entry::query()
        .filter(Entry::id.eq(entry.id))
        .update_values(change)
        .await?;
    // A body this save wrote is read back where it was written, as at an add, whoever
    // saved it. Where the row holds anything else the save is undone: the error ends the
    // transaction. A table whose engine undoes nothing would keep the body, so the one the row
    // held is put back first.
    if !Entered::body_is_as_written(tx, entry.id, body, held).await? {
        db::table(TABLE)
            .filter(db::col("id").eq(entry.id))
            .update(db::values! { body: entry.body.0.clone() })
            .await?;
        return Err(Invalid::not_as_written(BODY, BODY_LABEL).into());
    }
    let (was_public, is) = (
        standing.is_public(now),
        Standing::of(author_id, asked, None, Some(date), true),
    );
    let was_at = Address {
        kind,
        parent_id: entry.parent_id.0,
        public_slug: entry.public_slug.0.as_deref().filter(|_| was_public),
    };
    let is_at = Address {
        kind,
        parent_id,
        public_slug: slugs.public.as_deref().filter(|_| is.is_public(now)),
    };
    old_addresses::keep(entry.id, was_at, is_at).await?;
    // Also where this save changed nothing of the entry: its row is held all the same, so of two saves of one box the
    // second finds what the first one stored.
    entered.boxes.save(entry.id).await?;
    changes::terms_made(&filed.made).await?;
    changes::entries(
        kind,
        Change::Saved,
        [entry.id],
        was_published || asked == Status::Publish,
    )
    .await?;

    Ok(Saved::Done {
        actor: actor.id,
        entry: entry.id,
        status: asked,
        filed,
        words: words(of, asked, date, was_public, now),
        reworded,
        given: (author_id != entry.author_id.0).then_some((entry.author_id.0, author_id)),
    })
}

/// `PUT {admin}/posts/{id}/edit`: saves an entry.
pub(crate) async fn update<U: AdminUser>(
    of: &Type,
    check: Option<&Check>,
    request: &Request,
    id: &str,
    values: &Values,
) -> laravel::Result<Option<Result<(), Invalid>>> {
    let (of, kind) = (of.clone(), of.kind);
    let entered = actor::entered(request, Some(BODY)).await?;
    // Before the entry's row is held: is it this person's to save at all? A save that held the
    // row first and asked afterwards would let anyone who has the screen hold anyone's row for
    // as long as the asking takes, as often as they like. The entry is read here
    // as the edit screen reads it, with nothing held, by what the person held when the request
    // arrived; the save asks again once it holds the row.
    let Some(entry) = opened(kind, request, id).await? else {
        return Ok(None);
    };
    if of.read_only {
        return save_beside::<U>(of, request, entered, entry.id).await;
    }
    let (id, editing) = (entry.id, Actor::of(request)?.editing(kind).await?);
    let showed = Showed {
        named: entry.parent_id.0.filter(|_| of.nested),
        shown: shown_parent(&of, request, editing.sight(), &entry).await?,
    };
    let author = match author::asked::<U>(values, entry.author_id.0).await? {
        Ok(author) => author,
        Err(invalid) => return Ok(Some(Err(invalid))),
    };
    if let Err(invalid) = checked(check, &of, &editing, Some(&entry), values).await? {
        return Ok(Some(Err(invalid)));
    }
    let (values, drawn, featured) = (values.clone(), seen(request).map(str::to_owned), entry.featured());

    let saved = actor::to_the_end(async move {
        let request = Arrived {
            entered: &entered,
            values: &values,
            drawn: drawn.as_deref(),
            showed,
            featured: &featured,
            author: author.as_ref(),
        };
        // The parent the page's row was last seen to name: as the request read it, and then as
        // each try found it.
        let (mut tries, mut named) = (0, showed.named);
        let saved = loop {
            tries += 1;
            // Whether this save moves the page, by the parent its row was last seen to name. A
            // move looks at the line above the parent it asks for before any transaction is
            // begun and with nothing held, and is judged there by what the person held when the
            // request arrived: one that is refused holds nothing, its own page included.
            let looked = match asked_parent(&values) {
                Ok(Some(parent)) if of.nested && Some(parent) != named => {
                    let looked = looked(kind, &editing, laravel::now().timestamp(), Some(id), parent).await?;
                    if let Err(invalid) = looked.takes(&of, Some(id)) {
                        break Ok(Err(invalid));
                    }
                    Some(looked)
                }
                _ => None,
            };
            let saved = actor::change(Some(&entered), async |tx| {
                Ok(
                    match Box::pin(save::<U>(tx, &of, id, &request, named, looked.as_ref())).await? {
                        Saved::Refused(invalid) => Err(invalid),
                        saved => Ok(saved),
                    },
                )
            })
            .await
            .and_then(|made| made.said(|saved, kept| saved.iter().for_each(|saved| saved.told(kind, kept))));
            // A save that found the page, or the line above its new parent, moved between what
            // it knew and what it held wrote nothing and has let go of everything. It is run
            // again from its start, in a transaction of its own, by what the rows said, and after
            // a few of them the person is told.
            match saved {
                Ok(Ok(Saved::Meanwhile(now))) if tries < LOOKS => named = now,
                Ok(Ok(Saved::Meanwhile(_))) => break Ok(Err(moved_meanwhile(&of))),
                saved => break saved,
            }
        };
        // The versions beyond the setting are deleted once the save that added one is made.
        if let Ok(Ok(Saved::Done {
            entry, reworded: true, ..
        })) = &saved
        {
            prune::later(*entry).await;
        }

        slug_taken(&of, saved)
    })
    .await?;

    Ok(match saved {
        Ok(Saved::Gone) => None,
        Ok(saved) => {
            if let Saved::Done { words, .. } = saved {
                say_saved(request, words);
            }

            Some(Ok(()))
        }
        Err(invalid) => Some(Err(invalid)),
    })
}

/// Saves what other packages have on the form of an entry that a program writes. Nothing of the entry itself is written, not even
/// its date. Its row is held all the same: of two saves of one box the second finds what the first one stored, and nobody takes
/// the entry away meanwhile.
async fn save_beside<U: AdminUser>(
    of: Type,
    request: &Request,
    entered: Entered,
    id: i64,
) -> laravel::Result<Option<Result<(), Invalid>>> {
    let (kind, words) = (of.kind, format!("{} updated.", of.singular));
    let is_there = actor::to_the_end(async move {
        actor::change(Some(&entered), async |_| {
            let Some(entry) = held_by_key(kind, vec![id]).await?.pop() else {
                return Ok(false);
            };
            let editing = actor::now::<U>(&entered, kind, Door::Save).await?.editing(kind).await?;
            let standing = entry.standing();
            if !open_to(&editing, &standing, laravel::now().timestamp())? {
                return Ok(false);
            }
            entered.boxes.save(id).await?;
            changes::entries(kind, Change::Saved, [id], standing.status == Status::Publish).await?;

            Ok(true)
        })
        .await?
        .said(|is_there, kept| {
            if *is_there {
                tracing::info!(
                    actor = %entered.actor_id(),
                    entry = %id,
                    kind = kind.name(),
                    kept,
                    "Content: what other packages keep of an entry was saved"
                );
            }
        })
    })
    .await?;
    if !is_there {
        return Ok(None);
    }
    say_saved(request, words);

    Ok(Some(Ok(())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slug_field_says_where_an_entry_is_published_in_a_line() {
        let posts = Type::posts();
        let plain = slug_help(&posts, None);
        assert!(!plain.contains("published under"), "{plain}");
        let said = slug_help(&posts, Some("given-address"));
        assert!(said.starts_with(&plain), "{said}");
        assert!(said.contains("published under the slug given-address, which"), "{said}");
        // An address of any length, which SQLite would keep, is shown as far as a slug goes.
        let long = slug_help(&posts, Some(&"é".repeat(3_000_000)));
        assert!(
            long.chars().count() < plain.chars().count() + slug::MAX + 200,
            "{}",
            long.len()
        );
        assert!(long.contains(&format!("{}…,", "é".repeat(slug::MAX))));
        let whole = slug_help(&posts, Some(&"é".repeat(slug::MAX)));
        assert!(!whole.contains('…'), "{whole}");
    }

    #[test]
    fn an_id_is_a_keys_own_spelling() {
        assert_eq!(entry_id("7"), Some(7));
        assert_eq!(entry_id("9223372036854775807"), Some(i64::MAX));
        for other in [
            "",
            " 7",
            "7 ",
            "07",
            "+7",
            "-7",
            "0",
            "7.0",
            "7abc",
            "0x7",
            "٧",
            "9223372036854775808",
            "7\n",
        ] {
            assert_eq!(entry_id(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_last_resort_is_plain_and_differs_from_one_moment_to_the_next() {
        let at = |micros: i64| Timestamp::from_microsecond(micros).unwrap();
        let (one, next) = (
            last_resort(at(1_798_000_000_000_000)),
            last_resort(at(1_798_000_000_000_001)),
        );

        assert_ne!(one, next);
        for made in [one, next, last_resort(at(-5)), last_resort(at(35)), last_resort(at(36))] {
            assert!(slug::is_plain(&made), "{made:?}");
            assert!(made.len() <= 13, "{made}");
        }
        assert_eq!(last_resort(at(35)), "z");
        assert_eq!(last_resort(at(36)), "10");
    }

    /// A page of a line as the look's statement gives it.
    fn above(id: i64, parent_id: Option<i64>, kind: &str) -> Above {
        Above {
            id,
            parent_id: Loose(parent_id),
            kind: Loose(kind.to_owned()),
            status: Loose("draft".to_owned()),
            trashed_status: Loose(None),
            author_id: Loose(7),
            published_at: Loose(Timestamp::from_second(100).ok()),
            known: Loose(true),
            below: 0,
        }
    }

    /// The rows the look's statement would give for `parent` in a tree of `(page, parent)`
    /// pairs: the parent and the pages above it, one level past the limit at most.
    fn read_of(pages: &[(i64, Option<i64>)], parent: i64) -> Vec<Above> {
        let mut read = Vec::new();
        let mut at = Some(parent);
        while let Some(id) = at {
            let Some((_, over)) = pages.iter().find(|(page, _)| *page == id) else {
                break;
            };
            read.push(above(id, *over, "page"));
            if read.len() > MAX_DEPTH {
                break;
            }
            at = *over;
        }

        read
    }

    /// The line above `parent` in that tree.
    fn line_of(pages: &[(i64, Option<i64>)], parent: i64) -> Vec<(i64, Option<i64>)> {
        line(Kind::Page, parent, &read_of(pages, parent))
    }

    fn page(id: i64, status: &str, author_id: i64) -> Choice {
        Choice {
            id,
            title: Loose(format!("Page {id}")),
            status: Loose(status.to_owned()),
            trashed_status: Loose(None),
            author_id: Loose(author_id),
            published_at: Loose(Timestamp::from_second(100).ok()),
            known: Loose(true),
        }
    }

    fn editor() -> Editing {
        Editing {
            me: 7,
            own: true,
            others: true,
            published: true,
            publish: true,
            bin: true,
        }
    }

    fn now() -> Timestamp {
        Timestamp::from_second(1_000).unwrap()
    }

    #[test]
    fn a_page_goes_under_any_page_but_itself_and_what_is_under_it() {
        // 1 > 2 > 3, and 4 alone.
        let pages = [(1, None), (2, Some(1)), (3, Some(2)), (4, None)];
        let fits_under = |parent: i64, moved: Option<i64>, levels: usize| fits(&line_of(&pages, parent), moved, levels);

        assert_eq!(fits_under(3, Some(1), 3), Err(Misfit::Itself));
        assert_eq!(fits_under(2, Some(1), 3), Err(Misfit::Itself));
        assert_eq!(fits_under(1, Some(1), 3), Err(Misfit::Itself));
        assert_eq!(fits_under(4, Some(1), 3), Ok(()));
        assert_eq!(fits_under(1, Some(4), 1), Ok(()));
        assert_eq!(fits_under(3, Some(4), 1), Ok(()));
        assert_eq!(fits_under(3, None, 1), Ok(()));
    }

    #[test]
    fn a_parent_that_is_not_there_ends_the_line() {
        // 2 names a parent that isn't there: it is a top page, and so the line above 3 is two long.
        let pages = [(2, Some(99)), (3, Some(2)), (4, None)];
        let line = line_of(&pages, 3);

        assert_eq!(line, [(3, Some(2)), (2, Some(99))]);
        assert_eq!(fits(&line, Some(4), MAX_DEPTH - 2), Ok(()));
        assert_eq!(fits(&line, Some(4), MAX_DEPTH - 1), Err(Misfit::TooDeep));
        // No row at all: a parent that is no page. There is no line, and the caller says so.
        assert!(line_of(&pages, 99).is_empty());
    }

    #[test]
    fn a_row_that_is_no_page_ends_the_line_and_is_no_parent() {
        // 3 under 2 under 1, where 2 is a post, and where it is a page of another spelling,
        // which MySQL and MariaDB would read as a page.
        for other in ["post", "Page", "PAGE", ""] {
            let read = [
                above(3, Some(2), "page"),
                above(2, Some(1), other),
                above(1, None, "page"),
            ];
            assert_eq!(line(Kind::Page, 3, &read), [(3, Some(2))], "{other:?}");
            // Asked for as the parent itself, it has no line: it is no parent.
            assert!(line(Kind::Page, 2, &read[1..]).is_empty(), "{other:?}");
        }
        // Rows that are not the line asked for are no line either.
        let read = [above(5, None, "page")];
        assert!(line(Kind::Page, 3, &read).is_empty());
    }

    #[test]
    fn a_loop_among_the_parents_ends_every_walk() {
        // 1 > 2 > 3 > 1, as rows written by something else can be, 4 under 3, and 5 alone. The
        // statement goes round the loop until its limit, so its answer names each page many
        // times; the line ends where it comes to a page a second time.
        let pages = [(1, Some(2)), (2, Some(3)), (3, Some(1)), (4, Some(3)), (5, None)];
        assert_eq!(read_of(&pages, 4).len(), MAX_DEPTH + 1);
        let round = line_of(&pages, 4);
        assert_eq!(round, [(4, Some(3)), (3, Some(1)), (1, Some(2)), (2, Some(3))]);

        // A page outside the loop goes under it while there is room. One of the loop's own
        // pages is found in the line.
        assert_eq!(fits(&round, Some(5), 1), Ok(()));
        assert_eq!(fits(&round, Some(1), 3), Err(Misfit::Itself));
        // A page of the loop is moved out of it: to the top (no line is read), or under 5.
        assert_eq!(fits(&line_of(&pages, 5), Some(1), 3), Ok(()));
        // A page that is its own parent.
        let alone = [(1, Some(1)), (2, None)];
        assert_eq!(line_of(&alone, 1), [(1, Some(1))]);
        assert_eq!(fits(&line_of(&alone, 1), Some(2), 1), Ok(()));
        assert_eq!(fits(&line_of(&alone, 2), Some(1), 1), Ok(()));
    }

    fn chain(length: i64) -> Vec<(i64, Option<i64>)> {
        (1..=length).map(|id| (id, (id > 1).then(|| id - 1))).collect()
    }

    #[test]
    fn pages_go_ten_levels_deep_and_no_deeper() {
        let depth = i64::try_from(MAX_DEPTH).unwrap();
        let pages = chain(depth);
        let fits_under = |parent: i64, levels: usize| fits(&line_of(&pages, parent), Some(100), levels);

        // A page alone fits under the ninth level and not under the tenth.
        assert_eq!(fits_under(depth - 1, 1), Ok(()));
        assert_eq!(fits_under(depth, 1), Err(Misfit::TooDeep));
        assert_eq!(fits(&line_of(&pages, depth), None, 1), Err(Misfit::TooDeep));
        // A page with one level under it takes two.
        assert_eq!(fits_under(depth - 2, 2), Ok(()));
        assert_eq!(fits_under(depth - 1, 2), Err(Misfit::TooDeep));
        // A whole chain of ten goes under nothing: nine levels under a page is as many as the
        // statement counts, and already too many under any parent.
        assert_eq!(fits_under(1, MAX_DEPTH), Err(Misfit::TooDeep));
    }

    #[test]
    fn a_chain_deeper_than_the_limit_is_walked_no_further_than_the_limit() {
        // Thirty levels, as two moves at once could once leave them and an import still can.
        let pages = chain(30);
        let line = line_of(&pages, 30);

        assert_eq!(line.len(), MAX_DEPTH + 1);
        assert_eq!(fits(&line, None, 1), Err(Misfit::TooDeep));
        // Near the top of it there is room, and a page from the bottom can be moved there.
        assert_eq!(fits(&line_of(&pages, 5), Some(28), 3), Ok(()));
        assert_eq!(fits(&line_of(&pages, 5), Some(28), 6), Err(Misfit::TooDeep));
    }

    #[test]
    fn a_line_that_changed_between_its_reading_and_its_holding_is_refused() {
        // The look read 3 under 2 under 1.
        let line = line_of(&[(1, None), (2, Some(1)), (3, Some(2))], 3);
        assert!(as_read(&line, &[(1, None), (2, Some(1)), (3, Some(2))]));
        // Held, 2 is under 9: it was moved meanwhile.
        assert!(!as_read(&line, &[(1, None), (2, Some(9)), (3, Some(2))]));
        // A top page that was put under another between the look and the hold.
        assert!(!as_read(&line, &[(1, Some(9)), (2, Some(1)), (3, Some(2))]));
        // The other way round: it was under a page, and is a top page now.
        assert!(!as_read(&line, &[(1, None), (2, None), (3, Some(2))]));
        // A page of the line that was deleted meanwhile is not held at all.
        assert!(!as_read(&line, &[(1, None), (3, Some(2))]));
    }

    #[test]
    fn the_parents_offered_are_pages_the_person_is_shown_and_none_from_the_trash() {
        // 1 is the person's own draft, 2 someone else's draft, 3 someone else's in the Trash,
        // 4 the person's own, 5 someone else's and published.
        let mut pages = vec![
            page(1, "draft", 7),
            page(2, "draft", 8),
            page(3, "trash", 8),
            page(4, "draft", 7),
            page(5, "publish", 8),
        ];
        pages[2].trashed_status = Loose(Some("draft".to_owned()));
        let keys = |options: Vec<(String, String)>| options.into_iter().map(|(key, _)| key).collect::<Vec<_>>();
        let own_only = Editing {
            others: false,
            bin: false,
            ..editor()
        };

        // Whatever rows the database gave, the rule is asked of each again.
        assert_eq!(
            keys(parent_options(&Type::pages(), &pages, &editor(), now(), None, None)),
            ["1", "2", "4", "5"]
        );
        assert_eq!(
            keys(parent_options(&Type::pages(), &pages, &own_only, now(), None, None)),
            ["1", "4", "5"]
        );
        // The page itself is never among its own choices.
        assert_eq!(
            keys(parent_options(&Type::pages(), &pages, &own_only, now(), Some(4), None)),
            ["1", "5"]
        );
        // A page under a parent its author isn't shown keeps that parent, first and without its
        // title; one under a parent in the Trash that they aren't shown, the same.
        let under_hidden = parent_options(&Type::pages(), &pages, &own_only, now(), Some(4), Some(2));
        assert_eq!(
            under_hidden[0],
            ("2".to_owned(), hidden_parent(&Type::pages()).to_owned())
        );
        assert_eq!(keys(under_hidden), ["2", "1", "5"]);
        let under_trashed = parent_options(&Type::pages(), &pages, &own_only, now(), Some(4), Some(3));
        assert_eq!(
            under_trashed[0],
            ("3".to_owned(), hidden_parent(&Type::pages()).to_owned())
        );
        // Under one they are shown, it is named, and named once.
        let under_own = parent_options(&Type::pages(), &pages, &own_only, now(), Some(4), Some(1));
        assert_eq!(under_own[0], ("1".to_owned(), "Page 1".to_owned()));
        assert_eq!(keys(under_own), ["1", "5"]);
        // A parent that is no row of the answer, because it isn't there, is no choice.
        assert_eq!(
            keys(parent_options(
                &Type::pages(),
                &pages,
                &own_only,
                now(),
                Some(4),
                Some(99)
            )),
            ["1", "5"]
        );
        // An editor is shown the parent in the Trash by its title.
        let shown = parent_options(&Type::pages(), &pages, &editor(), now(), Some(4), Some(3));
        assert_eq!(shown[0], ("3".to_owned(), "Page 3".to_owned()));
    }

    #[test]
    fn a_title_holds_a_character_that_shows() {
        let titled = |title: &str| titled(&Values::from([(TITLE.to_owned(), title.to_owned())]));

        for title in ["A", "é", "٧", "!!!", "🎉", " a ", "\u{200B}x", "日本", "$", "+", "½"] {
            assert!(titled(title).is_ok(), "{title:?}");
        }
        // Separators, controls, format characters, marks alone, and what is nobody's character.
        for nothing in [
            "",
            " ",
            "\t\n",
            "\u{A0}",
            "\u{2028}\u{2029}",
            "\u{3000}",
            "\u{200B}",
            "\u{200B}\u{200D}\u{FEFF}",
            "\u{AD}",
            "\u{202E}",
            "\u{2060}",
            "\u{1D173}",
            "\u{E0001}",
            "\u{0}",
            "\u{301}",
            "\u{17B4}",
            "\u{E000}",
            "\u{FFFF}",
            "\u{378}",
        ] {
            assert!(titled(nothing).is_err(), "{nothing:?}");
        }
        // The rule is Unicode's filing, and says nothing of what is drawn: these draw as nothing
        // and are filed as letters and symbols, so a title of them is taken. No list holds them.
        for filed_as_written in ["\u{3164}", "\u{115F}", "\u{2800}", "\u{1D159}", "\u{FFFC}"] {
            assert!(titled(filed_as_written).is_ok(), "{filed_as_written:?}");
        }
    }

    /// Every character there is, by its group: the four groups that are written pass, and no
    /// character of another group does. Nothing else decides.
    #[test]
    fn a_title_is_judged_by_unicodes_groups_and_nothing_else() {
        for character in (0..=0x0010_FFFF_u32).filter_map(char::from_u32) {
            let group = character.general_category_group();
            let wanted = matches!(
                group,
                GeneralCategoryGroup::Letter
                    | GeneralCategoryGroup::Number
                    | GeneralCategoryGroup::Punctuation
                    | GeneralCategoryGroup::Symbol
            );
            let title = Values::from([(TITLE.to_owned(), format!(" {character}\u{200B}"))]);
            assert_eq!(
                titled(&title).is_ok(),
                wanted,
                "U+{:04X} {group:?}",
                u32::from(character)
            );
        }
    }
}

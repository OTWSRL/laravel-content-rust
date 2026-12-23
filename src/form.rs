//! The add and edit screens of a post or a page, and the saves behind them.
//!
//! A save reads everything that decides it again, inside its transaction and once it holds the
//! entry's row: who is asking and what they hold now, what the entry is now, and whether it is
//! still what the form showed. What the request carried when it arrived, and what the admin
//! checked before calling in here, decide nothing by themselves.

use std::sync::Arc;

use laravel::db::{self, Builder, Condition, Driver};
use laravel::http::Method;
use laravel::model::{create, update};
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, Field, Invalid, MAX_LOOKUP_OPTIONS, Values, fingerprint, searched, seen, shown};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::actor::{self, Actor, Door, Entered};
use crate::entry::{Entry, Kind, Loose, Status, TABLE, binned, driver, earliest, known_as, latest, of_kind, shown_to};
use crate::rules::{Editing, Sight, Standing, date_after_save};
use crate::slug;
use crate::when::Zone;

const TITLE: &str = "title";
const SLUG: &str = "slug";
const BODY: &str = "body";
const EXCERPT: &str = "excerpt";
const STATUS: &str = "status";
const DATE: &str = "published_at";
pub(crate) const PARENT: &str = "parent";
const ORDER: &str = "menu_order";
const AUTHOR: &str = "author";

/// The longest body, in characters of HTML. The column holds as much on every database.
const MAX_BODY: usize = 500_000;

/// How many levels deep pages go: a top page, and nine under it.
const MAX_DEPTH: usize = 10;

/// What stands in the Author field for an author who is gone, or isn't the admin's to show.
const NO_AUTHOR: &str = "—";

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
struct Stored {
    id: i64,
    title: Loose<String>,
    slug: Loose<String>,
    public_slug: Loose<Option<String>>,
    body: Loose<String>,
    excerpt: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    parent_id: Loose<Option<i64>>,
    menu_order: Loose<i32>,
    published_at: Loose<Option<Timestamp>>,
    created_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
}

impl Stored {
    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }

    /// The entry's date, when it has one an entry carries.
    fn date(&self) -> Option<Timestamp> {
        dated(self.published_at.0)
    }
}

/// `read` when it is a date an entry carries.
fn dated(read: Option<Timestamp>) -> Option<Timestamp> {
    read.filter(|date| (earliest()..=latest()).contains(date))
}

/// The entry `id` of `kind`, as a form reads it.
fn stored(kind: Kind, id: i64) -> Builder {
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
            "published_at",
            "created_at",
        ])
        .add_select([known_as()])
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
fn open_to(editing: &Editing, standing: &Standing, now: Timestamp) -> laravel::Result<bool> {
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
const HIDDEN_PARENT: &str = "(a page you are not shown)";

/// The pages a parent picker may name for one request: the parent the page has now (`under`),
/// when it is a page that is there, and at most a form's worth of the pages someone with
/// `sight` may put the page `moved` under (`None` for a new one), by title, narrowed to the
/// titles that hold `typed` when the picker's search box sent it.
///
/// One statement, and one bounded answer, however many pages there are: no form reads the tree
/// of pages. Three reviews showed what reading it cost: every title of every page in every
/// form, 21 MB a form with a hundred thousand pages, and a few forms asked at once held the
/// site up for everyone.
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
    let mut pages = db::table(TABLE)
        .filter(of_kind(kind))
        .select(["id", "title", "status", "trashed_status", "author_id", "published_at"])
        .add_select([known_as()]);
    pages = match under {
        // Its own parent first, so that it is in the answer whatever else there is.
        Some(under) => pages.filter(Entry::id.eq(under) | offered).in_order_of("id", [under]),
        None => pages.filter(offered),
    };
    // A count of choices: it is a hundred.
    let most = u64::try_from(MAX_LOOKUP_OPTIONS).unwrap_or(100);
    let pages = pages
        .order_by(Entry::title.asc())
        .order_by(Entry::id.asc())
        .limit(most)
        .get()
        .await?;

    Ok(Arc::new(pages))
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
    pages: &[Choice],
    editing: &Editing,
    now: Timestamp,
    moved: Option<i64>,
    under: Option<i64>,
) -> Vec<(String, String)> {
    let kept = pages.iter().find(|page| Some(page.id) == under).map(|page| {
        let title = if editing.sees(&page.standing(), now) {
            page.title.0.clone()
        } else {
            HIDDEN_PARENT.to_owned()
        };

        (page.id.to_string(), title)
    });
    // The rule is asked again of each row in hand: the database was asked it in its own words.
    let others = pages
        .iter()
        .filter(|page| Some(page.id) != under && Some(page.id) != moved && page.offered(editing, now))
        .map(|page| (page.id.to_string(), page.title.0.clone()));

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
async fn shown_parent(kind: Kind, request: &Request, sight: Sight, entry: &Stored) -> laravel::Result<Option<i64>> {
    let Some(under) = entry.parent_id.0.filter(|_| kind == Kind::Page) else {
        return Ok(None);
    };
    let is_there = if asks_for_a_form(request) {
        let typed = searched(request, PARENT);

        parents_on_offer(kind, sight, Some(entry.id), Some(under), typed)
            .await?
            .iter()
            .any(|page| page.id == under)
    } else {
        page_there(kind, under).await?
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
    /// A page above the parent was moved between the reading of the line and the holding of
    /// its rows: what was read is no longer the line.
    Moved,
}

/// One page of the line above a chosen parent, as a move's statement gives it: the row as it
/// is held, and the parent the statement's walk went on to from it.
#[derive(db::FromRow)]
struct Above {
    id: i64,
    /// The page above this one as the row says now, held.
    parent_id: Loose<Option<i64>>,
    /// The page above this one as the walk read it.
    line_above: Loose<Option<i64>>,
    title: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
    /// How many levels of pages are under the page that is moved.
    below: i64,
}

impl Above {
    fn choice(&self) -> Choice {
        Choice {
            id: self.id,
            title: Loose(self.title.0.clone()),
            status: Loose(self.status.0.clone()),
            trashed_status: Loose(self.trashed_status.0.clone()),
            author_id: Loose(self.author_id.0),
            published_at: Loose(self.published_at.0),
            known: Loose(self.known.0),
        }
    }
}

/// The page `parent` and the pages above it, as they are and held, with how many levels of
/// pages are under the page `moved` (none for a new page): everything a move is judged by, in
/// one statement, whose answer has eleven rows at most however many pages there are.
///
/// The statement walks up from the parent, a page at a time and no further than one level past
/// [`MAX_DEPTH`], and holds the rows it passed. A page is moved by writing its own row, which
/// the move holds first. So once a move holds the line above its new parent, no page of that
/// line can go anywhere, and in particular not under the page being moved: of two moves that
/// would each put a page under the other, the second waits for the first and then finds its own
/// page in the line, or the database ends one of the two and [`actor::change`] runs it again.
/// Two moves at once can no longer leave a loop among the pages, which they could while the
/// tree was read and held by nothing.
///
/// The walk reads the rows as the statement finds them, and the rows are held as they are
/// then: on MySQL and MariaDB, and where PostgreSQL waited for a row, those can be two readings.
/// The answer carries both pointers of each row, and [`fits`] refuses a line in which they
/// differ.
///
/// The levels under the moved page are counted by the database, going down no further than
/// [`MAX_DEPTH`], and come back as one number.
///
/// MySQL and MariaDB hold every row a statement passes, so there the walk's answer drives the
/// reading and each row of the line is fetched by its key, as every held row is.
async fn line_above(kind: Kind, parent: i64, moved: Option<i64>) -> laravel::Result<Vec<Above>> {
    let (kind, last, deepest) = (kind.name(), i64::try_from(MAX_DEPTH + 1)?, i64::try_from(MAX_DEPTH)?);
    let by_the_key = matches!(driver(), Some(Driver::MySql | Driver::MariaDb));
    // The kind is asked for by its own spelling, as everywhere: MySQL and MariaDB read `Page`
    // and `page` as one text.
    let line = if by_the_key {
        db::raw!(
            "(with recursive line (id, above, step) as (\
                 select id, parent_id, 1 from content_entries \
                 where id = {parent} and type = {kind} and cast(type as binary) = cast({kind} as binary) \
                 union all \
                 select higher.id, higher.parent_id, line.step + 1 \
                 from content_entries higher join line on higher.id = line.above \
                 where line.step < {last} and higher.type = {kind} \
                 and cast(higher.type as binary) = cast({kind} as binary)\
             ) select id as line_id, above as line_above from line) line \
             straight_join content_entries force index (primary) on content_entries.id = line.line_id"
        )
    } else {
        db::raw!(
            "(with recursive line (id, above, step) as (\
                 select id, parent_id, 1 from content_entries where id = {parent} and type = {kind} \
                 union all \
                 select higher.id, higher.parent_id, line.step + 1 \
                 from content_entries higher join line on higher.id = line.above \
                 where line.step < {last} and higher.type = {kind}\
             ) select id as line_id, above as line_above from line) line \
             join content_entries on content_entries.id = line.line_id"
        )
    };
    let below = match (moved, by_the_key) {
        (None, true) => db::raw!("cast(0 as signed)"),
        (None, false) => db::raw!("cast(0 as bigint)"),
        (Some(moved), true) => db::raw!(
            "(with recursive under (id, step) as (\
                 select id, 1 from content_entries force index (content_entries_parent_id_index) \
                 where parent_id = {moved} and type = {kind} and cast(type as binary) = cast({kind} as binary) \
                 union all \
                 select lower.id, under.step + 1 \
                 from under straight_join content_entries lower force index (content_entries_parent_id_index) \
                 on lower.parent_id = under.id \
                 where under.step < {deepest} and lower.type = {kind} \
                 and cast(lower.type as binary) = cast({kind} as binary)\
             ) select cast(coalesce(max(step), 0) as signed) from under)"
        ),
        (Some(moved), false) => db::raw!(
            "(with recursive under (id, step) as (\
                 select id, 1 from content_entries where parent_id = {moved} and type = {kind} \
                 union all \
                 select lower.id, under.step + 1 \
                 from content_entries lower join under on lower.parent_id = under.id \
                 where under.step < {deepest} and lower.type = {kind}\
             ) select cast(coalesce(max(step), 0) as bigint) from under)"
        ),
    };

    db::table(line)
        .select([
            "content_entries.id",
            "content_entries.parent_id",
            "line_above",
            "title",
            "status",
            "trashed_status",
            "author_id",
            "published_at",
        ])
        .add_select([known_as(), below.alias("below")])
        .lock_for_update()
        .get()
        .await
}

/// Whether a page that takes `levels` levels, the page `moved` or a new one, can go under
/// `parent`, whose line `above` holds.
///
/// The line is followed from the parent by the pointers of the held rows. It ends at a top
/// page, at a parent that isn't there or isn't a page, at a page it has already passed (rows
/// written by something else can hold a loop), and one level past [`MAX_DEPTH`], which is
/// already more than any page has room under.
fn fits(above: &[Above], parent: i64, moved: Option<i64>, levels: usize) -> Result<(), Misfit> {
    if above.iter().any(|page| page.parent_id.0 != page.line_above.0) {
        return Err(Misfit::Moved);
    }
    if moved.is_some_and(|moved| above.iter().any(|page| page.id == moved)) {
        return Err(Misfit::Itself);
    }
    let over = |id: i64| {
        above
            .iter()
            .find(|page| page.id == id)
            .and_then(|page| page.parent_id.0)
    };
    let mut line = vec![parent];
    let mut at = parent;
    while line.len() <= MAX_DEPTH {
        match over(at) {
            Some(higher) if !line.contains(&higher) && above.iter().any(|page| page.id == higher) => {
                line.push(higher);
                at = higher;
            }
            _ => break,
        }
    }
    if line.len() + levels > MAX_DEPTH {
        return Err(Misfit::TooDeep);
    }

    Ok(())
}

fn no_such_parent() -> Invalid {
    Invalid::field(PARENT, "Choose one of the options for Parent.")
}

/// Whether `editing` may put the page `moved` (`None` for a new one) under the page `parent`:
/// the parent is a page they could choose, as it is now, and the page fits under it with what
/// is under it.
///
/// A parent the person isn't shown, one in the Trash, one that isn't there, a post's key, and
/// the page itself or one under it all get one answer, and all cost this one statement.
async fn takes(
    kind: Kind,
    editing: &Editing,
    now: Timestamp,
    moved: Option<i64>,
    parent: i64,
) -> laravel::Result<Result<(), Invalid>> {
    let above = line_above(kind, parent, moved).await?;
    let offered = above
        .iter()
        .find(|page| page.id == parent)
        .is_some_and(|page| page.choice().offered(editing, now));
    // The page itself, and the levels of pages under it.
    let levels = 1 + above
        .first()
        .map_or(0, |page| usize::try_from(page.below).unwrap_or(MAX_DEPTH));

    Ok(match fits(&above, parent, moved, levels) {
        Ok(()) if offered => Ok(()),
        Err(Misfit::TooDeep) if offered => Err(Invalid::field(
            PARENT,
            format!(
                "Pages go {MAX_DEPTH} levels deep at most, and under that parent this page would go deeper. Choose a parent nearer the top."
            ),
        )),
        Err(Misfit::Moved) if offered => Err(Invalid::field(
            PARENT,
            "A page above that parent was moved while this was saved. Nothing was changed: save again.",
        )),
        _ => Err(no_such_parent()),
    })
}

/// The form's fields for someone who holds `editing`, for an entry that is `current` now
/// (`None` on the add screen). The same fields are built again by the save, for what the form
/// showed: so they depend on nothing but what is given here.
///
/// `address` is the slug a published entry is found under when that is not its slug, which only
/// something else can have stored: the slug field then says so. It is help, and no part of
/// what a form is held to have shown.
fn form_fields(
    kind: Kind,
    editing: &Editing,
    current: Option<Status>,
    parents: Vec<(String, String)>,
    address: Option<&str>,
) -> Vec<Field> {
    let config = laravel::config::config();
    let zone = &config.section::<crate::ContentConfig>().timezone;
    let statuses = editing
        .statuses(current)
        .into_iter()
        .map(|status| (status.name(), status.label()));
    let date = Field::date_time(DATE, "Publish on").side("Publish");
    let date = if editing.sets_date() {
        date.help(format!(
            "In the time zone {zone}. Left as it is, the entry is published when you publish it. A later time \
             schedules it: it is published then, by itself."
        ))
    } else {
        date.disabled().help("Chosen by whoever publishes the entry.")
    };
    let mut fields = vec![
        Field::text(TITLE, "Title").required().title(),
        Field::text(SLUG, "Slug")
            .max(slug::MAX)
            .under_title()
            .help(slug_help(address)),
        Field::rich_text(BODY, "Body").max(MAX_BODY),
        Field::textarea(EXCERPT, "Excerpt"),
        Field::select(STATUS, "Status", statuses)
            .required()
            .initial(Status::Draft.name())
            .side("Publish")
            .post_status(Status::Draft.name(), Status::Pending.name(), Status::Publish.name()),
        date,
    ];
    if kind == Kind::Page {
        fields.push(
            Field::lookup(PARENT, "Parent", parents)
                .max(20)
                .side("Page Attributes")
                .help(
                    "Search for a page by its title. A page can't go under itself, or under a page that is under it.",
                ),
        );
        fields.push(
            Field::text(ORDER, "Order")
                .max(11)
                .initial("0")
                .side("Page Attributes")
                .help("Pages with a lower number come first."),
        );
    }
    fields.push(Field::text(AUTHOR, "Author").disabled());

    fields
}

/// What the slug field says under it.
fn slug_help(address: Option<&str>) -> String {
    let help = "The entry's name in its address: lowercase letters, digits and hyphens. Leave it empty to make it \
                from the title. When the entry is published and another published entry has the slug, it is given \
                a number.";
    let Some(address) = address else {
        return help.to_owned();
    };
    // Printed as text, and as it is stored: an import wrote it. SQLite keeps text of any length
    // in any column, so what is shown of it is as long as a slug may be, and no longer.
    let shown: String = address.chars().take(slug::MAX).collect();
    let cut = if shown.len() < address.len() { "…" } else { "" };

    format!(
        "{help} This entry is published under the slug {shown}{cut}, which something else stored for it. It stays \
         there until this slug is changed."
    )
}

/// The slug a published entry is found under, when that is not the slug its form shows.
fn other_address(entry: &Stored) -> Option<&str> {
    let published = entry.standing().status == Status::Publish;

    entry
        .public_slug
        .0
        .as_deref()
        .filter(|public| published && *public != entry.slug.0)
}

/// What the form shows of an entry. `parent` is the parent it shows for a page.
fn values_of(kind: Kind, entry: &Stored, author: Option<&str>, zone: &Zone, parent: Option<i64>) -> Values {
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
    ]);
    if kind == Kind::Page {
        let parent = parent.map(|id| id.to_string()).unwrap_or_default();
        values.insert(PARENT.to_owned(), parent);
        values.insert(ORDER.to_owned(), entry.menu_order.0.to_string());
    }

    values
}

async fn author_of<U: AdminUser>(entry: &Stored) -> laravel::Result<Option<String>> {
    Ok(actor::names::<U>(&[entry.author_id.0])
        .await?
        .remove(&entry.author_id.0))
}

/// The fields of the add screen (`id` is `None`) or of an entry's edit screen.
pub(crate) async fn fields<U: AdminUser>(
    kind: Kind,
    request: &Request,
    id: Option<&str>,
) -> laravel::Result<Vec<Field>> {
    let editing = Actor::of(request)?.editing(kind).await?;
    let entry = match id.and_then(entry_id) {
        Some(id) => loaded(kind, id, editing.sight()).await?,
        None => None,
    };
    // A form is sent the picker's choices. A save is sent none: the value it carries is checked
    // for what it is, inside the change.
    let parents = if kind == Kind::Page && asks_for_a_form(request) {
        let moved = entry.as_ref().map(|entry| entry.id);
        let under = entry.as_ref().and_then(|entry| entry.parent_id.0);
        let pages = parents_on_offer(kind, editing.sight(), moved, under, searched(request, PARENT)).await?;

        parent_options(&pages, &editing, laravel::now().timestamp(), moved, under)
    } else {
        Vec::new()
    };
    let current = entry.as_ref().map(|entry| entry.standing().status);
    let address = entry.as_deref().and_then(other_address);
    let mut fields = form_fields(kind, &editing, current, parents, address);
    // The add screen says who the author will be: whoever is adding.
    if id.is_none() {
        let me: Option<U> = request.user().await?;
        let name = me.map(|me| me.admin_name()).unwrap_or_default();
        fields = fields
            .into_iter()
            .map(|field| {
                if field.key == AUTHOR {
                    field.initial(name.clone())
                } else {
                    field
                }
            })
            .collect();
    }

    Ok(fields)
}

/// The values of the entry `id`, for its edit screen.
///
/// An entry the person isn't shown answers as one that isn't there. One they are shown and may
/// not edit is refused. One in the Trash has no edit screen: it is restored first.
pub(crate) async fn find<U: AdminUser>(kind: Kind, request: &Request, id: &str) -> laravel::Result<Option<Values>> {
    let editing = Actor::of(request)?.editing(kind).await?;
    let Some(id) = entry_id(id) else {
        return Ok(None);
    };
    let Some(entry) = loaded(kind, id, editing.sight()).await? else {
        return Ok(None);
    };
    if !open_to(&editing, &entry.standing(), laravel::now().timestamp())? {
        return Ok(None);
    }
    let author = author_of::<U>(&entry).await?;
    let parent = shown_parent(kind, request, editing.sight(), &entry).await?;

    Ok(Some(values_of(
        kind,
        &entry,
        author.as_deref(),
        &Zone::of_application(),
        parent,
    )))
}

fn value<'a>(values: &'a Values, key: &str) -> &'a str {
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
/// such characters is kept here: one was, and the next review found two it didn't have.
fn written(character: char) -> bool {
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

/// A few characters no other save has: the time, to the microsecond, in letters and digits.
fn last_resort(now: Timestamp) -> String {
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
    /// `slug`, which is also the entry's address when it is to be `public`.
    fn of(slug: String, public: bool) -> Self {
        Self {
            public: public.then(|| slug.clone()),
            slug,
        }
    }
}

/// The slugs the entry is saved under. `public` says that it is to be published or scheduled.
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
/// Two saves at once may still choose the same slug. The table's unique index refuses the
/// second, and [`slug_taken`] says so to the person.
async fn slug_for(
    kind: Kind,
    current: Option<&Stored>,
    values: &Values,
    public: bool,
    now: Timestamp,
) -> laravel::Result<Result<Slugs, Invalid>> {
    let typed = value(values, SLUG);
    let kept = current.filter(|entry| typed == entry.slug.0);
    if let Some(entry) = kept {
        // Left as it is, by an entry that is not to be public: it needs no address.
        if !public {
            return Ok(Ok(Slugs::of(entry.slug.0.clone(), false)));
        }
        // Left as it is, by an entry that is published and stays so: it stays at its address.
        if let Some(address) = entry.public_slug.0.as_deref()
            && entry.standing().status == Status::Publish
        {
            return Ok(Ok(Slugs {
                slug: entry.slug.0.clone(),
                public: Some(address.to_owned()),
            }));
        }
    }
    // Asked as the table's unique index asks: on MySQL and MariaDB that takes in a row whose
    // kind is spelled in capitals, and a slug that only such a row has is taken all the same.
    let mut others = db::table(TABLE).filter(Entry::kind.eq(kind));
    if let Some(entry) = current {
        others = others.filter(Entry::id.ne(entry.id));
    }
    let base = match kept {
        Some(entry) => entry.slug.0.clone(),
        None if typed.is_empty() => {
            slug::cut(&slug::made_from(value(values, TITLE), kind.name(), others.clone()).await?)
        }
        None => {
            let made = slug::made_from(typed, kind.name(), others.clone()).await?;
            // What a person typed is taken whole or not at all.
            if made.len() > slug::MAX {
                return Ok(Err(Invalid::field(
                    SLUG,
                    format!("A slug can be at most {} characters. Type a shorter one.", slug::MAX),
                )));
            }
            made
        }
    };
    if !public {
        return Ok(Ok(Slugs::of(base, false)));
    }
    let taken = slug::taken(others, slug::candidates(&base)).await?;
    let free = slug::first_free(&base, &taken, &last_resort(now));
    if free.len() > slug::MAX {
        return Ok(Err(Invalid::field(
            SLUG,
            "Another published entry has that slug, and it is too long to be given a number. Type a shorter one.",
        )));
    }

    Ok(Ok(Slugs::of(free, true)))
}

/// A page's parent and its place among its siblings, as the form asks for them.
///
/// A form that asks for the parent the page has, or for none, is answered from the form and
/// the page's own row: nothing is read of any other page. One that asks for another parent is
/// a move, and is judged by [`takes`].
async fn place(
    kind: Kind,
    editing: &Editing,
    current: Option<&Stored>,
    values: &Values,
    now: Timestamp,
) -> laravel::Result<Result<(Option<i64>, i32), Invalid>> {
    if kind != Kind::Page {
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
    let stored = current.and_then(|entry| entry.parent_id.0);
    let parent = match asked_parent(values) {
        Ok(asked) if asked == stored => stored,
        Ok(None) => None,
        Ok(Some(parent)) => {
            if let Err(invalid) = takes(kind, editing, now, current.map(|entry| entry.id), parent).await? {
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
fn slug_taken<T>(result: laravel::Result<Result<T, Invalid>>) -> laravel::Result<Result<T, Invalid>> {
    match result {
        Err(error) if db::is_unique_violation(&error) => Ok(Err(Invalid::field(
            SLUG,
            "Another published entry has that slug. Save again to be given the next one that is free, or type another.",
        ))),
        Err(error) if actor::ended_by_the_database(&error) => Ok(Err(Invalid::form(actor::IN_THE_WAY))),
        other => other,
    }
}

/// Adds an entry, inside a transaction.
async fn add<U: AdminUser>(kind: Kind, entered: &Entered, values: &Values) -> laravel::Result<Result<Entry, Invalid>> {
    let actor = actor::now::<U>(entered, kind, Door::Add).await?;
    let editing = actor.editing(kind).await?;
    if !editing.own {
        laravel::abort!(403);
    }
    let asked = asked_status(values)?;
    if !editing.may_set(None, asked) {
        laravel::abort!(403);
    }
    if let Err(invalid) = titled(values) {
        return Ok(Err(invalid));
    }
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let chosen = match chosen_date(&editing, &zone, values, None) {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let date = date_after_save(now, None, chosen, false, asked == Status::Publish);
    let (parent_id, menu_order) = match place(kind, &editing, None, values, now).await? {
        Ok(place) => place,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let slug = match slug_for(kind, None, values, asked == Status::Publish, now).await? {
        Ok(slugs) => slugs.slug,
        Err(invalid) => return Ok(Err(invalid)),
    };
    // The entry's public slug and its month are set as it is written: see `Hooks for Entry`.
    let entry = create!(Entry {
        kind: kind,
        title: value(values, TITLE),
        slug: slug,
        body: value(values, BODY),
        excerpt: value(values, EXCERPT),
        status: asked,
        // The author is whoever is signed in. Nothing the form sends names one.
        author_id: actor.id,
        parent_id: parent_id,
        menu_order: menu_order,
        published_at: date,
        month: zone.month(date),
    })
    .await?;

    Ok(Ok(entry))
}

/// `POST {admin}/posts`: adds an entry and returns its id.
pub(crate) async fn create<U: AdminUser>(
    kind: Kind,
    request: &Request,
    values: &Values,
) -> laravel::Result<Result<String, Invalid>> {
    let entered = actor::entered::<U>(request).await?;
    let values = values.clone();

    actor::to_the_end(async move {
        let added = slug_taken(actor::change(async |_| add::<U>(kind, &entered, &values).await).await)?;
        // Said once the entry is kept, and by the task that added it.
        if let Ok(entry) = &added {
            tracing::info!(
                actor = %entry.author_id,
                entry = %entry.id,
                kind = kind.name(),
                status = entry.status.name(),
                "Content: an entry was added"
            );
        }

        Ok(added.map(|entry| entry.id.to_string()))
    })
    .await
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
    async fn for_held(self, kind: Kind, entry: &Stored) -> laravel::Result<Option<i64>> {
        let named = entry.parent_id.0.filter(|_| kind == Kind::Page);
        if named == self.named {
            return Ok(self.shown);
        }

        Ok(match named {
            Some(parent) if there(kind, parent).await? => Some(parent),
            _ => None,
        })
    }
}

/// What a save found once it held the entry and had read everything again.
enum Saved {
    Done { actor: i64, entry: i64, status: Status },
    Gone,
    Refused(Invalid),
}

/// Saves an entry, inside a transaction.
///
/// The entry's own row is the one row a save holds, unless it moves a page: a move then holds
/// the line of pages above the parent it asks for, a handful of rows ([`line_above`]).
///
/// `showed` is the parent the page's form shows, as this request read it on its way in.
async fn save<U: AdminUser>(
    kind: Kind,
    id: i64,
    entered: &Entered,
    values: &Values,
    drawn: Option<&str>,
    showed: Showed,
) -> laravel::Result<Saved> {
    // One row, asked for as every held row is: in the order of the keys.
    let entry: Vec<Stored> = stored(kind, id)
        .order_by(Entry::id.asc())
        .lock_for_update()
        .get()
        .await?;
    let Some(entry) = entry.into_iter().next() else {
        return Ok(Saved::Gone);
    };
    // Who is asking, read again now that the entry is held.
    let actor = actor::now::<U>(entered, kind, Door::Save).await?;
    let editing = actor.editing(kind).await?;
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let standing = entry.standing();
    if !open_to(&editing, &standing, now)? {
        return Ok(Saved::Gone);
    }
    // The form was drawn from the entry as it was then. Saved as drawn, it would put back what
    // someone else has since changed.
    if let Some(drawn) = drawn {
        let author = author_of::<U>(&entry).await?;
        let fields = form_fields(kind, &editing, Some(standing.status), Vec::new(), None);
        let parent = showed.for_held(kind, &entry).await?;
        if drawn
            != fingerprint(&shown(
                &fields,
                &values_of(kind, &entry, author.as_deref(), &zone, parent),
            ))
        {
            return Ok(Saved::Refused(Invalid::stale()));
        }
    }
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
    let (parent_id, menu_order) = match place(kind, &editing, Some(&entry), values, now).await? {
        Ok(place) => place,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let slugs = match slug_for(kind, Some(&entry), values, asked == Status::Publish, now).await? {
        Ok(slugs) => slugs,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    // The row is written by its key: it is held. Every column a row this version knows depends
    // on is written, so a row that something else wrote in some other shape is from here on one
    // this version knows: its public slug follows the status and the slug, or stays the address
    // a published entry already has, its month follows the date as it does when the model
    // writes it, an entry outside the Trash remembers no status, and a date or an author that
    // couldn't be read is written as it was read.
    let row = Entry::query().filter(Entry::id.eq(entry.id));
    update!(row {
        title: value(values, TITLE),
        public_slug: slugs.public,
        slug: slugs.slug,
        body: value(values, BODY),
        excerpt: value(values, EXCERPT),
        status: asked,
        trashed_status: None::<Status>,
        author_id: entry.author_id.0,
        parent_id: parent_id,
        menu_order: menu_order,
        published_at: date,
        month: zone.month(date),
        created_at: dated(entry.created_at.0).unwrap_or(now),
    })
    .await?;

    Ok(Saved::Done {
        actor: actor.id,
        entry: entry.id,
        status: asked,
    })
}

/// `PUT {admin}/posts/{id}/edit`: saves an entry.
pub(crate) async fn update<U: AdminUser>(
    kind: Kind,
    request: &Request,
    id: &str,
    values: &Values,
) -> laravel::Result<Option<Result<(), Invalid>>> {
    let Some(id) = entry_id(id) else {
        return Ok(None);
    };
    let entered = actor::entered::<U>(request).await?;
    // Before the entry's row is held: is it this person's to save at all? A save that held the
    // row first and asked afterwards would let anyone who has the screen hold anyone's row for
    // as long as the asking takes, as often as they like (review f2, F1). The entry is read here
    // as the edit screen reads it, with nothing held, by what the person held when the request
    // arrived; the save asks again once it holds the row.
    let editing = Actor::of(request)?.editing(kind).await?;
    let Some(entry) = loaded(kind, id, editing.sight()).await? else {
        return Ok(None);
    };
    if !open_to(&editing, &entry.standing(), laravel::now().timestamp())? {
        return Ok(None);
    }
    let showed = Showed {
        named: entry.parent_id.0.filter(|_| kind == Kind::Page),
        shown: shown_parent(kind, request, editing.sight(), &entry).await?,
    };
    let (values, drawn) = (values.clone(), seen(request).map(str::to_owned));

    let saved = actor::to_the_end(async move {
        let saved = actor::change(async |_| {
            Ok(
                match save::<U>(kind, id, &entered, &values, drawn.as_deref(), showed).await? {
                    Saved::Refused(invalid) => Err(invalid),
                    saved => Ok(saved),
                },
            )
        })
        .await;
        let saved = slug_taken(saved)?;
        // Said once the change is kept, and by the task that made it.
        if let Ok(Saved::Done { actor, entry, status }) = &saved {
            tracing::info!(
                actor = %actor,
                entry = %entry,
                kind = kind.name(),
                status = status.name(),
                "Content: an entry was changed"
            );
        }

        Ok(saved)
    })
    .await?;

    Ok(match saved {
        Ok(Saved::Gone) => None,
        Ok(_) => Some(Ok(())),
        Err(invalid) => Some(Err(invalid)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slug_field_says_where_an_entry_is_published_in_a_line() {
        let plain = slug_help(None);
        assert!(!plain.contains("published under"), "{plain}");
        let said = slug_help(Some("given-address"));
        assert!(said.starts_with(&plain), "{said}");
        assert!(said.contains("published under the slug given-address, which"), "{said}");
        // An address of any length, which SQLite would keep, is shown as far as a slug goes.
        let long = slug_help(Some(&"é".repeat(3_000_000)));
        assert!(
            long.chars().count() < plain.chars().count() + slug::MAX + 200,
            "{}",
            long.len()
        );
        assert!(long.contains(&format!("{}…,", "é".repeat(slug::MAX))));
        let whole = slug_help(Some(&"é".repeat(slug::MAX)));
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

    /// A page of a line as a move's statement gives it: held as the walk read it.
    fn above(id: i64, parent_id: Option<i64>) -> Above {
        Above {
            id,
            parent_id: Loose(parent_id),
            line_above: Loose(parent_id),
            title: Loose(format!("Page {id}")),
            status: Loose("draft".to_owned()),
            trashed_status: Loose(None),
            author_id: Loose(7),
            published_at: Loose(Timestamp::from_second(100).ok()),
            known: Loose(true),
            below: 0,
        }
    }

    /// The line a statement would give for `parent` in a tree of `(page, parent)` pairs: the
    /// parent and the pages above it, one level past the limit at most.
    fn line_of(pages: &[(i64, Option<i64>)], parent: i64) -> Vec<Above> {
        let mut line = Vec::new();
        let mut at = Some(parent);
        while let Some(id) = at {
            let Some((_, over)) = pages.iter().find(|(page, _)| *page == id) else {
                break;
            };
            line.push(above(id, *over));
            if line.len() > MAX_DEPTH {
                break;
            }
            at = *over;
        }

        line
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
        let fits_under =
            |parent: i64, moved: Option<i64>, levels: usize| fits(&line_of(&pages, parent), parent, moved, levels);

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

        assert_eq!(line.len(), 2);
        assert_eq!(fits(&line, 3, Some(4), MAX_DEPTH - 2), Ok(()));
        assert_eq!(fits(&line, 3, Some(4), MAX_DEPTH - 1), Err(Misfit::TooDeep));
        // No row at all: a parent that is no page. The caller says so; the line itself is empty.
        assert!(line_of(&pages, 99).is_empty());
    }

    #[test]
    fn a_loop_among_the_parents_ends_every_walk() {
        // 1 > 2 > 3 > 1, as rows written by something else can be, 4 under 3, and 5 alone. The
        // statement goes round the loop until its limit, so its answer names each page many times.
        let pages = [(1, Some(2)), (2, Some(3)), (3, Some(1)), (4, Some(3)), (5, None)];
        let round = line_of(&pages, 4);
        assert_eq!(round.len(), MAX_DEPTH + 1);

        // A page outside the loop goes under none of it, for want of room: the loop is as deep
        // as the walk went. One of the loop's own pages is found in the line.
        assert_eq!(fits(&round, 4, Some(5), 1), Ok(()));
        assert_eq!(fits(&round, 4, Some(1), 3), Err(Misfit::Itself));
        // A page of the loop is moved out of it: to the top (no line is read), or under 5.
        assert_eq!(fits(&line_of(&pages, 5), 5, Some(1), 3), Ok(()));
        // A page that is its own parent.
        let alone = [(1, Some(1)), (2, None)];
        assert_eq!(fits(&line_of(&alone, 1), 1, Some(2), 1), Ok(()));
        assert_eq!(fits(&line_of(&alone, 2), 2, Some(1), 1), Ok(()));
    }

    fn chain(length: i64) -> Vec<(i64, Option<i64>)> {
        (1..=length).map(|id| (id, (id > 1).then(|| id - 1))).collect()
    }

    #[test]
    fn pages_go_ten_levels_deep_and_no_deeper() {
        let depth = i64::try_from(MAX_DEPTH).unwrap();
        let pages = chain(depth);
        let fits_under = |parent: i64, levels: usize| fits(&line_of(&pages, parent), parent, Some(100), levels);

        // A page alone fits under the ninth level and not under the tenth.
        assert_eq!(fits_under(depth - 1, 1), Ok(()));
        assert_eq!(fits_under(depth, 1), Err(Misfit::TooDeep));
        assert_eq!(fits(&line_of(&pages, depth), depth, None, 1), Err(Misfit::TooDeep));
        // A page with one level under it takes two.
        assert_eq!(fits_under(depth - 2, 2), Ok(()));
        assert_eq!(fits_under(depth - 1, 2), Err(Misfit::TooDeep));
        // A whole chain of ten goes under nothing.
        assert_eq!(fits_under(1, MAX_DEPTH), Err(Misfit::TooDeep));
    }

    #[test]
    fn a_chain_deeper_than_the_limit_is_walked_no_further_than_the_limit() {
        // Thirty levels, as two moves at once could once leave them and an import still can.
        let pages = chain(30);
        let line = line_of(&pages, 30);

        assert_eq!(line.len(), MAX_DEPTH + 1);
        assert_eq!(fits(&line, 30, None, 1), Err(Misfit::TooDeep));
        // Near the top of it there is room, and a page from the bottom can be moved there.
        assert_eq!(fits(&line_of(&pages, 5), 5, Some(28), 3), Ok(()));
        assert_eq!(fits(&line_of(&pages, 5), 5, Some(28), 6), Err(Misfit::TooDeep));
    }

    #[test]
    fn a_line_that_changed_between_its_reading_and_its_holding_is_refused() {
        // The walk read 3 under 2 under 1. Held, 2 is under 9: it was moved meanwhile.
        let mut line = line_of(&[(1, None), (2, Some(1)), (3, Some(2))], 3);
        assert_eq!(fits(&line, 3, Some(9), 1), Ok(()));
        line[1].parent_id = Loose(Some(9));
        assert_eq!(fits(&line, 3, Some(9), 1), Err(Misfit::Moved));
        // And a top page that was put under another while the statement waited for it.
        let mut line = line_of(&[(1, None)], 1);
        line[0].parent_id = Loose(Some(9));
        assert_eq!(fits(&line, 1, Some(9), 1), Err(Misfit::Moved));
        // The other way round: it was under a page, and is a top page now.
        let mut line = line_of(&[(1, None), (2, Some(1))], 2);
        line[0].parent_id = Loose(None);
        assert_eq!(fits(&line, 2, Some(9), 1), Err(Misfit::Moved));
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
            keys(parent_options(&pages, &editor(), now(), None, None)),
            ["1", "2", "4", "5"]
        );
        assert_eq!(
            keys(parent_options(&pages, &own_only, now(), None, None)),
            ["1", "4", "5"]
        );
        // The page itself is never among its own choices.
        assert_eq!(
            keys(parent_options(&pages, &own_only, now(), Some(4), None)),
            ["1", "5"]
        );
        // A page under a parent its author isn't shown keeps that parent, first and without its
        // title; one under a parent in the Trash that they aren't shown, the same.
        let under_hidden = parent_options(&pages, &own_only, now(), Some(4), Some(2));
        assert_eq!(under_hidden[0], ("2".to_owned(), HIDDEN_PARENT.to_owned()));
        assert_eq!(keys(under_hidden), ["2", "1", "5"]);
        let under_trashed = parent_options(&pages, &own_only, now(), Some(4), Some(3));
        assert_eq!(under_trashed[0], ("3".to_owned(), HIDDEN_PARENT.to_owned()));
        // Under one they are shown, it is named, and named once.
        let under_own = parent_options(&pages, &own_only, now(), Some(4), Some(1));
        assert_eq!(under_own[0], ("1".to_owned(), "Page 1".to_owned()));
        assert_eq!(keys(under_own), ["1", "5"]);
        // A parent that is no row of the answer, because it isn't there, is no choice.
        assert_eq!(
            keys(parent_options(&pages, &own_only, now(), Some(4), Some(99))),
            ["1", "5"]
        );
        // An editor is shown the parent in the Trash by its title.
        let shown = parent_options(&pages, &editor(), now(), Some(4), Some(3));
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

//! The bulk actions of the lists of entries: Move to Trash, Restore, Delete permanently.
//!
//! The ids come from the browser, and the list they were ticked in may be an old one. So each
//! entry is read twice. First with nothing held, to find the entries that are the person's to
//! act on: only those are then held, so nobody holds a row by ticking it. Then again inside the
//! transaction, held, and asked the same rule the edit screen asks, by its status and its author
//! as they are then and by what the person holds then.
//!
//! Each statement that then writes names the entries by their keys alone. They are held, so
//! they are what they were read as. The one exception is the statement that gives a deleted
//! page's child pages to its parent: it names them by the page they are under, because there
//! may be more of them than a statement takes keys.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, AssertSqlSafe, Builder, Driver};
use laravel::model::update;
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, BeginAgain, Boxes, Notice};

use crate::actor::{self, Actor, Door, Entered};
use crate::changes::{self, Change};
use crate::entry::{Entry, Kind, Loose, Status, TABLE, driver, earliest, known_as, latest, of_kind};
use crate::filing;
use crate::form::{LOOKS, entry_id};
use crate::handed_up;
use crate::registry::{Registry, Type};
use crate::rules::{Deleting, Standing};
use crate::when::Zone;

/// The key of "Move to Trash".
pub(crate) const TRASH: &str = "trash";
/// The key of "Restore".
pub(crate) const RESTORE: &str = "restore";
/// The key of "Delete permanently".
pub(crate) const DELETE: &str = "delete";
/// Every action of the list, by its key.
pub(crate) const ACTIONS: [&str; 3] = [TRASH, RESTORE, DELETE];

/// What a bulk action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Trash,
    Restore,
    Delete,
}

impl Act {
    /// The action a key names. Every action is named: one this package doesn't know does
    /// nothing, whatever capability let the request in.
    fn named(key: &str) -> Option<Self> {
        match key {
            TRASH => Some(Self::Trash),
            RESTORE => Some(Self::Restore),
            DELETE => Some(Self::Delete),
            _ => None,
        }
    }

    /// The key that names the action.
    const fn key(self) -> &'static str {
        match self {
            Self::Trash => TRASH,
            Self::Restore => RESTORE,
            Self::Delete => DELETE,
        }
    }

    /// What becomes of the entries.
    const fn change(self) -> Change {
        match self {
            Self::Trash => Change::Trashed,
            Self::Restore => Change::Restored,
            Self::Delete => Change::Deleted,
        }
    }

    /// Whether the action is for an entry in this state: the Trash takes what is outside it,
    /// and the other two act on what is in it.
    fn takes(self, entry: &Standing) -> bool {
        match self {
            Self::Trash => !entry.in_trash(),
            Self::Restore | Self::Delete => entry.in_trash(),
        }
    }
}

/// One ticked entry, as it is read: first with nothing held, to see whose it is, and then
/// again, held.
#[derive(db::FromRow)]
pub(crate) struct Held {
    pub(crate) id: i64,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    created_at: Loose<Option<Timestamp>>,
    pub(crate) parent_id: Loose<Option<i64>>,
    known: Loose<bool>,
}

impl Held {
    pub(crate) fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }
}

/// Whether the tables are on MySQL or MariaDB, which hold every row a statement passes on its
/// way to the rows it wants, in the order of the index it goes by.
pub(crate) fn holds_what_it_passes() -> bool {
    matches!(driver(), Some(Driver::MySql | Driver::MariaDb))
}

/// The table, for a read that holds the rows it names by their keys.
///
/// MySQL and MariaDB hold every row a statement passes, a write's as well as a locking read's,
/// and choose the index it goes by from their own estimate. Left to it, a locking read of a
/// kind's entries went by the index on the kind and the status, and an update of a hundred named
/// rows read the whole table: each held rows that weren't its own, in an order that changes with
/// every move to the Trash, and bulk actions over the same posts ended each other. Measured on 22
/// December 2026 with eight people each ticking a hundred of two hundred posts fifteen times, the
/// rows asked for in key order, the read told to go by the key and the writes left to choose: 48
/// transactions ended on MySQL and 137 on MariaDB, with 5 and 22 of 120 actions answered by an
/// error. (With neither told, five people ticking twenty of forty posts: 28 of 150 on MariaDB.)
///
/// There every such statement is told to go by the key: the read here, and each write in the
/// functions below. The rows named are then the rows held, in the order of their keys, and a
/// write passes no row but the ones its transaction holds. MySQL keeps to it as long as the statement reads more of a
/// row than its key, which the kind sees to; and not for a delete ([`delete_held`]).
/// PostgreSQL holds the rows a read returns, in the order it returns them, and a write holds the
/// rows it writes: it needs no telling.
pub(crate) fn by_key() -> Builder {
    if holds_what_it_passes() {
        // The table's own name and a hint: nothing here was typed by anyone.
        db::table(db::raw!(AssertSqlSafe(format!("{TABLE} force index (primary)"))))
    } else {
        db::table(TABLE)
    }
}

/// Moves the held entries `ids`, which were `was`, to the Trash. An entry in the Trash is not
/// public, so it gives up the slug the public found it by.
async fn write_trash(ids: Vec<i64>, was: Status, now: Timestamp) -> laravel::Result<()> {
    if holds_what_it_passes() {
        let (trash, was) = (Status::Trash.name(), was.name());
        db::query!(
            "update content_entries force index (primary) \
             set status = {trash}, trashed_status = {was}, public_slug = null, updated_at = {now} \
             where id in ({...ids})"
        )
        .update()
        .await?;
    } else {
        let entries = Entry::query().filter(Entry::id.is_in(ids));
        update!(entries {
            status: Status::Trash,
            trashed_status: was,
            public_slug: None::<String>,
            updated_at: now,
        })
        .await?;
    }

    Ok(())
}

/// Restores the held entries `ids` from the Trash, as drafts.
async fn write_restored(ids: Vec<i64>, now: Timestamp) -> laravel::Result<()> {
    if holds_what_it_passes() {
        let draft = Status::Draft.name();
        db::query!(
            "update content_entries force index (primary) \
             set status = {draft}, trashed_status = null, updated_at = {now} \
             where id in ({...ids})"
        )
        .update()
        .await?;
    } else {
        let entries = Entry::query().filter(Entry::id.is_in(ids));
        update!(entries {
            status: Status::Draft,
            trashed_status: None::<Status>,
            updated_at: now,
        })
        .await?;
    }

    Ok(())
}

/// Puts the pages of `kind` that are under one of the pages `from` under `to`, or at the top,
/// and returns how many there were. The pages `deleted` are on their way out and are left as
/// they are.
///
/// The pages are named by what they are, the ones under `from`, and never by their keys: a
/// page may have more child pages than a statement takes values (32,766 on SQLite, 65,535 on
/// the three servers), and a deletion that named each one could not delete such a page at all.
/// So they are not held beforehand either. The statement holds each as it writes it:
///
/// - On PostgreSQL it asks for them in the order of their keys, as every statement that holds
///   rows here does.
/// - MySQL and MariaDB hold every row a statement passes, and by the index on the parent the places
///   beside those as well, where every entry without a parent goes: no post could be added until the
///   deletion was through, and that waits for whoever holds one of the child pages. So the keys are
///   read there first, and each page is written by its own, as long as it is under one of `from`
///   still. The keys go in one value, so that there is one statement however many pages there are.
/// - On SQLite one writer works at a time.
///
/// What that leaves is said at [`actor::change`]: a deletion and another change that each
/// hold a row the other asks for next. The database ends one of the two, and it is run again.
async fn give_children(
    kind: Kind,
    from: Vec<i64>,
    deleted: Vec<i64>,
    to: Option<i64>,
    now: Timestamp,
) -> laravel::Result<u64> {
    if driver() == Some(Driver::Postgres) {
        let kind = kind.name();
        return db::query!(
            "update content_entries set parent_id = {to}, updated_at = {now} \
             where id in (\
                 select id from content_entries \
                 where type = {kind} and parent_id in ({...from}) and id not in ({...deleted}) \
                 order by id for update\
             )"
        )
        .update()
        .await;
    }
    let children =
        db::table(TABLE).filter(of_kind(kind) & Entry::parent_id.is_in(from.clone()) & Entry::id.is_not_in(deleted));
    if !holds_what_it_passes() {
        return children.update(db::values! { parent_id: to, updated_at: now }).await;
    }
    let ids: Vec<i64> = children
        .order_by(Entry::id.asc())
        .use_write_connection()
        .pluck("id")
        .await?;
    if ids.is_empty() {
        return Ok(0);
    }
    let under = vec!["?"; from.len()].join(", ");
    let gives = db::default_connection()?.query(AssertSqlSafe(format!(
        "update json_table(?, '$[*]' columns (id bigint unsigned path '$')) held \
         straight_join content_entries entries force index (primary) on entries.id = held.id \
         set entries.parent_id = ?, entries.updated_at = ? where entries.parent_id in ({under})"
    )));
    let gives = gives.bind(serde_json::to_string(&ids)?).bind(to).bind(now);

    from.into_iter().fold(gives, |gives, id| gives.bind(id)).update().await
}

/// As many keys as `ids`, as a table to look each row up from, for a statement of MySQL's or MariaDB's. They are bound in
/// this order.
fn as_a_table(ids: &[i64]) -> String {
    vec!["select cast(? as unsigned) as id"; ids.len()].join(" union all ")
}

/// Deletes the held entries `ids`.
///
/// Told to go by the key, MySQL reads the whole of a small table all the same for a delete that names many of its rows,
/// and holds all of it and its end: two people who deleted different posts ended each other, and no post was added
/// meanwhile. So these two get the keys as a table, and look for an entry for each of them. The read and the updates
/// above take the telling (`a_change_of_many_holds_those_and_no_others`).
async fn delete_held(ids: Vec<i64>) -> laravel::Result<()> {
    delete_by_key(TABLE, "id", ids).await
}

/// Deletes the rows of `table` that have one of `ids` in `key`, its primary key, in the same way: both are names of this
/// package's own.
pub(crate) async fn delete_by_key(table: &'static str, key: &'static str, ids: Vec<i64>) -> laravel::Result<()> {
    if holds_what_it_passes() {
        let keys = as_a_table(&ids);
        let deletion = db::default_connection()?.query(AssertSqlSafe(format!(
            "delete these from ({keys}) held straight_join {table} these force index (primary) on these.{key} = held.id"
        )));
        ids.into_iter()
            .fold(deletion, |deletion, id| deletion.bind(id))
            .delete()
            .await?;
    } else {
        db::table(table).filter(db::col(key).is_in(ids)).delete().await?;
    }

    Ok(())
}

/// The entries of `kind` among `ids`, held: asked for by their keys alone, in the order of their
/// keys, in one statement. What is read of each row is the caller's to say.
///
/// EVERY change that holds more than one row of this table holds them through this function: a
/// bulk action its ticked entries, and a move the page it moves together with the line of pages
/// above its new parent. So any two changes ask for the rows they share in one order, the first
/// row each takes included, and neither ever waits for a row while it has one the other waits
/// for. (A save that moves nothing holds one row, the entry's own. Nothing else holds a row it
/// names; the children of a deleted page are written by the page they are under: see
/// [`actor::change`](crate::actor::change).)
///
/// An order is the whole of what a change holds, from its first row. A move that walks up the
/// line holding as it goes has another one than a bulk action in key order. So has one that
/// holds its own page first and the line afterwards, each in key order, than an add that holds
/// the line from its lowest key. In a test of each, allowed requests ended an editor's changes.
///
/// One hold for all the pages of a kind, taken first by every such change, would have no order
/// to get wrong. It is not what this does, for three reasons. There is no row of this
/// package's to hold for a kind without a table of its own. A named lock, on MySQL and MariaDB,
/// belongs to a session and not to a transaction, so a change that ends badly could keep it.
/// And it would make every move of a kind wait for every other: the moves of whoever may move
/// only their own pages, anywhere, would stand in front of an editor's. Holding the line makes
/// only changes in that line wait.
pub(crate) fn rows_held_by_key(kind: Kind, ids: Vec<i64>) -> Builder {
    // In the order of their keys, on every database. PostgreSQL holds rows in the order the
    // read returns them, which without this is the order they lie in the table, and that
    // changes as they are written: bulk actions over the same posts would end each other. For
    // MySQL and MariaDB see `by_key`.
    by_key()
        .filter(of_kind(kind) & Entry::id.is_in(ids))
        .order_by(Entry::id.asc())
        .lock_for_update()
}

/// The entries `ids` of any kind, held with others until the change is over, in the same order: for a change that points at them and
/// leaves them as they are.
pub(crate) fn rows_held_with_others(ids: Vec<i64>) -> Builder {
    by_key()
        .filter(Entry::id.is_in(ids))
        .order_by(Entry::id.asc())
        .shared_lock()
}

/// The ticked entries of `kind` among `ids`, held ([`rows_held_by_key`]).
pub(crate) async fn held_by_key(kind: Kind, ids: Vec<i64>) -> laravel::Result<Vec<Held>> {
    ticked(rows_held_by_key(kind, ids)).get().await
}

/// What a bulk action reads of each of `rows`.
fn ticked(rows: Builder) -> Builder {
    rows.select([
        "id",
        "status",
        "trashed_status",
        "author_id",
        "published_at",
        "created_at",
        "parent_id",
    ])
    .add_select([known_as()])
}

/// Which of the ticked entries `ids` the person may act on, asked before any row is held.
///
/// A locking read holds every row it finds. Asked for all the ticked ids, it would hold, for as
/// long as the action takes to find out that they aren't the person's, the rows of whoever's
/// entries the lowest role cares to tick: twenty such requests at a time kept an editor's own
/// actions and a visitor's page waiting for seconds, in a test. So the entries are read
/// first with nothing held, by what the person held when the request arrived, and only those
/// that are theirs to act on are then held, and asked again.
///
/// One entry the person is shown and may not delete refuses the whole request here, before
/// anything is held.
async fn theirs_to_hold(of: &Type, act: Act, asking: &Deleting, ids: &[i64]) -> laravel::Result<ToHold> {
    let rows: Vec<Held> = ticked(db::table(TABLE).filter(of_kind(of.kind) & Entry::id.is_in(ids.to_vec())))
        .get()
        .await?;
    let now = laravel::now().timestamp();
    let mut theirs = BTreeSet::new();
    let mut deleted = BTreeMap::new();
    for row in &rows {
        let standing = row.standing();
        if !asking.sees(&standing, now) {
            continue;
        }
        if !asking.may_delete(&standing) {
            laravel::abort!(403);
        }
        theirs.insert(row.id);
        if act == Act::Delete && act.takes(&standing) {
            deleted.insert(row.id, row.parent_id.0);
        }
    }

    Ok(ToHold {
        heirs: heirs(of, &deleted),
        theirs,
    })
}

/// What a bulk action holds.
struct ToHold {
    /// The ticked entries that are the person's to act on.
    theirs: BTreeSet<i64>,
    /// Those that take what stands under deleted entries of an added type. What stands under one that is gone isn't on the site,
    /// so nobody deletes them in the same moment. (A page under one that is gone is a top page.)
    heirs: BTreeSet<i64>,
}

/// The ones above the entries `deleted`, each by its key with the key of its parent, that take what stands under those, where
/// they are of an added type.
fn heirs(of: &Type, deleted: &BTreeMap<i64, Option<i64>>) -> BTreeSet<i64> {
    if !of.is_placed() {
        return BTreeSet::new();
    }

    deleted.keys().filter_map(|id| heir(*id, deleted)).collect()
}

/// The child pages that deleted pages had, and the page they went to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Moved {
    /// Their new parent: `None` for the top.
    to: Option<i64>,
    /// The deleted pages they were under.
    from: Vec<i64>,
    /// How many of them there were.
    pages: u64,
}

/// What a bulk action did.
#[derive(Debug, Default)]
struct Done {
    actor: i64,
    /// The entries it changed.
    changed: Vec<i64>,
    /// How many of the ticked entries were not in the state the action is for.
    left: usize,
    /// The child pages of deleted pages, which now have those pages' parents: one for each
    /// page that took some.
    children: Vec<Moved>,
}

impl Done {
    /// Said once the change is kept, or may be, and by the task that made it.
    fn told(&self, kind: Kind, act: Act, kept: Option<&str>) {
        for entry in &self.changed {
            tracing::info!(
                actor = %self.actor,
                entry = %entry,
                kind = kind.name(),
                action = ?act,
                kept,
                "Content: an entry was moved to the Trash, restored or deleted"
            );
        }
        // Where deleted pages had child pages, a line for each page that took some: which
        // deleted pages they were under, where they went and how many they were. The children
        // are counted and not named: there is no bound on how many a page has.
        for moved in &self.children {
            tracing::info!(
                actor = %self.actor,
                kind = kind.name(),
                from = %named(&moved.from),
                parent = %moved.to.map_or_else(|| "none".to_owned(), |parent| parent.to_string()),
                children = %moved.pages,
                kept,
                "Content: what stood under deleted entries was given to the one above them"
            );
        }
    }
}

/// A deleted page that has a child page.
#[derive(db::FromRow)]
struct Under {
    parent_id: i64,
}

/// The page that takes the children of the deleted page `page`: its own parent, as in
/// WordPress, or that page's parent when it is deleted in the same action, and so on up.
/// `parents` holds the parent of each page that is being deleted. A loop among them, which only
/// something else or two moves at the same moment could have left, ends at no parent.
///
/// Categories are given to one another by the same rule (`terms`).
pub(crate) fn heir(page: i64, parents: &BTreeMap<i64, Option<i64>>) -> Option<i64> {
    let mut passed = BTreeSet::from([page]);
    let mut above = parents.get(&page).copied().flatten();
    while let Some(parent) = above {
        if !parents.contains_key(&parent) {
            return Some(parent);
        }
        if !passed.insert(parent) {
            return None;
        }
        above = parents.get(&parent).copied().flatten();
    }

    None
}

/// Gives the children of the pages that are being deleted to those pages' own parents, and
/// returns how many each parent took. `parents` holds the parent of each such page.
///
/// It first asks which of the deleted pages have a child page that stays, which is one row for
/// each at most, and then writes once for each page that takes children: for pages deleted
/// from one place in the tree that is once. Neither statement names a child, so neither grows
/// with their number. An entry of an added type gets another address with its parent:
/// [`handed_up::give`] says what that takes.
///
/// A page put under one of these in the moment after keeps a parent that is gone, and is read
/// from then on as a top page.
///
/// `there` are those of an added type that take any, as far as they are there.
async fn hand_up_children(
    kind: Kind,
    parents: &BTreeMap<i64, Option<i64>>,
    there: &BTreeSet<i64>,
) -> laravel::Result<Vec<Moved>> {
    let deleted: Vec<i64> = parents.keys().copied().collect();
    let with_children: Vec<Under> = db::table(TABLE)
        .filter(of_kind(kind) & Entry::parent_id.is_in(deleted.clone()) & Entry::id.is_not_in(deleted.clone()))
        .select(["parent_id"])
        .distinct()
        .order_by(Entry::parent_id.asc())
        .get()
        .await?;
    let named = matches!(kind, Kind::Own(_));
    let mut taken_by: BTreeMap<Option<i64>, Vec<i64>> = BTreeMap::new();
    for page in with_children {
        taken_by
            .entry(heir(page.parent_id, parents).filter(|heir| !named || there.contains(heir)))
            .or_default()
            .push(page.parent_id);
    }
    let now = laravel::now().timestamp();
    let mut moved = Vec::new();
    for (to, from) in taken_by {
        let pages = if named {
            handed_up::give(kind, &from, &deleted, to, now).await?
        } else {
            give_children(kind, from.clone(), deleted.clone(), to, now).await?
        };
        moved.push(Moved { to, from, pages });
    }

    Ok(moved)
}

/// Gives what stood under `entry`, which a program has deleted through the model, to the one above it, where it is of a nested
/// type that was added: all of it, or nothing. Returns whether anything stood there. Pages are left as they are: one whose
/// parent is gone is a top page.
pub(crate) async fn hand_up_after(entry: &Entry) -> laravel::Result<bool> {
    let registry = laravel::resolve::<Registry>().await?;
    if !registry.of(entry.kind).is_some_and(Type::is_placed) {
        return Ok(false);
    }

    // The program's own change, where it has one open, and one of ours otherwise.
    db::transaction(async |_| {
        // Held together with others who put something under it, so that it isn't gone in the moment after.
        let above: Option<i64> = match entry.parent_id {
            Some(parent) => {
                let its = db::table(TABLE).filter(of_kind(entry.kind) & Entry::id.eq(parent));
                its.shared_lock().value("id").await?
            }
            None => None,
        };
        let parents = BTreeMap::from([(entry.id, entry.parent_id)]);
        let moved = hand_up_children(entry.kind, &parents, &above.into_iter().collect()).await?;

        Ok(!moved.is_empty())
    })
    .await
}

/// `read` when it is a date an entry carries, and `now` in the place of one that isn't.
fn date_or(read: Option<Timestamp>, now: Timestamp) -> Timestamp {
    read.filter(|date| (earliest()..=latest()).contains(date))
        .unwrap_or(now)
}

/// Moves to the Trash a row this version doesn't know, and writes again what the rules could not
/// read of it: its dates, each kept when it is a date an entry carries and set to now when it
/// isn't. It is in the Trash as the draft it was read as.
async fn trash_unknown(entry: &Held, now: Timestamp) -> laravel::Result<()> {
    let date = date_or(entry.published_at.0, now);
    let row = Entry::query().filter(Entry::id.eq(entry.id));
    update!(row {
        status: Status::Trash,
        trashed_status: Status::Draft,
        public_slug: None::<String>,
        author_id: entry.author_id.0,
        published_at: date,
        month: Zone::of_application().month(date),
        created_at: date_or(entry.created_at.0, now),
    })
    .await?;

    Ok(())
}

/// Runs `act` inside a transaction, on the entries `to_hold` names.
///
/// The rows it holds are the ticked entries that were the person's to act on when the request
/// arrived. Each is asked the rule again here, held, by what the person holds now.
///
/// `None` where a deleted entry of an added type stands somewhere else by now, and the one that takes what is under it isn't held.
/// Nothing was written then, and [`run`] looks again.
async fn run_held<U: AdminUser>(
    of: &Type,
    act: Act,
    entered: &Entered,
    to_hold: &ToHold,
) -> laravel::Result<Option<Done>> {
    let kind = of.kind;
    let held = held_by_key(kind, to_hold.theirs.union(&to_hold.heirs).copied().collect()).await?;
    // Who is asking, read again now that the entries are held.
    let actor = actor::now::<U>(entered, kind, Door::Bulk(act.key())).await?;
    let deleting = actor.deleting(kind).await?;
    let now = laravel::now().timestamp();
    let mut done = Done {
        actor: actor.id,
        ..Done::default()
    };
    // The entries the action is for, by the status each has: what the Trash remembers of it.
    let mut theirs: BTreeMap<Status, Vec<i64>> = BTreeMap::new();
    let mut unknown: Vec<&Held> = Vec::new();
    let mut parents: BTreeMap<i64, Option<i64>> = BTreeMap::new();
    let mut published = false;
    for entry in held.iter().filter(|entry| to_hold.theirs.contains(&entry.id)) {
        let standing = entry.standing();
        // What the person isn't shown is, to them, not there.
        if !deleting.sees(&standing, now) {
            continue;
        }
        // One entry that isn't theirs to delete refuses the whole request: nothing is changed.
        if !deleting.may_delete(&standing) {
            laravel::abort!(403);
        }
        if !act.takes(&standing) {
            done.left += 1;
            continue;
        }
        if standing.is_odd() {
            unknown.push(entry);
        } else {
            published |= standing.status == Status::Publish;
            theirs.entry(standing.status).or_default().push(entry.id);
        }
        parents.insert(entry.id, entry.parent_id.0);
    }
    let all: Vec<i64> = parents.keys().copied().collect();
    if all.is_empty() {
        return Ok(Some(done));
    }
    match act {
        // Each entry remembers the status it had: one statement for each status there is,
        // however many entries are ticked. An entry in the Trash is not public, so it gives up
        // the slug the public found it by, and another entry may be published under it.
        Act::Trash => {
            for (was, ids) in theirs {
                write_trash(ids, was, now).await?;
            }
            // A row this version doesn't know takes a statement of its own.
            for entry in unknown {
                trash_unknown(entry, now).await?;
            }
        }
        // Restoring gives a draft, whatever the entry was, as WordPress does: so restoring is
        // never a way to publish.
        Act::Restore => {
            write_restored(all.clone(), now).await?;
        }
        Act::Delete => {
            if of.nested {
                if !heirs(of, &parents).is_subset(&to_hold.heirs) {
                    return Ok(None);
                }
                // One that was asked for and isn't held is gone, or of another type by now.
                let there = held.iter().map(|entry| entry.id).collect();
                done.children = hand_up_children(kind, &parents, &there).await.map_err(or_begin_again)?;
            }
            if kind == Kind::Post {
                filing::hold_what_they_carry(&all).await?;
            }
            delete_held(all.clone()).await?;
            if kind == Kind::Post {
                Box::pin(filing::take_off(&all)).await?;
            }
            Boxes::gone(kind.screen(), &all).await?;
        }
    }
    // What stood under a deleted entry is somewhere else now, and may be public.
    let public = published || !done.children.is_empty();
    changes::entries(kind, act.change(), all.iter().copied(), public).await?;
    done.changed = all;

    Ok(Some(done))
}

/// "Something else has just taken that name" as a reason to begin again: the next try finds it taken.
pub(crate) fn or_begin_again(error: laravel::Error) -> laravel::Error {
    if db::is_unique_violation(&error) {
        BeginAgain.into()
    } else {
        error
    }
}

/// The keys `pages`, as a line of the log names them.
fn named(pages: &[i64]) -> String {
    let pages: Vec<String> = pages.iter().map(i64::to_string).collect();

    pages.join(",")
}

/// What the person is told, in WordPress's words, from what was changed.
fn notice(act: Act, (singular, plural): (&str, &str), done: &Done) -> Notice {
    let noun = |count: usize| if count == 1 { singular } else { plural };
    let left = match (done.left, act) {
        (0, _) => String::new(),
        (left, Act::Trash) => format!(" {left} already in the Trash."),
        (left, Act::Restore | Act::Delete) => format!(" {left} not in the Trash, and left as they are."),
    };
    let changed = done.changed.len();
    if changed == 0 {
        let nothing = match act {
            Act::Trash => format!("No {plural} were moved to the Trash."),
            Act::Restore => format!("No {plural} were restored."),
            Act::Delete => format!("No {plural} were deleted."),
        };
        return Notice::error(format!("{nothing}{left}"));
    }
    let what = match act {
        Act::Trash => "moved to the Trash",
        Act::Restore => "restored from the Trash",
        Act::Delete => "permanently deleted",
    };

    Notice::success(format!("{changed} {} {what}.{left}", noun(changed)))
}

/// `POST {admin}/posts/bulk`: runs a bulk action on the ticked entries.
pub(crate) async fn run<U: AdminUser>(
    of: &Type,
    request: &Request,
    action: &str,
    ids: &[String],
) -> laravel::Result<Notice> {
    let Some(act) = Act::named(action) else {
        laravel::abort!(403);
    };
    // An id that is no entry's key names nothing, and one ticked twice is one entry.
    let ids: BTreeSet<i64> = ids.iter().filter_map(|id| entry_id(id)).collect();
    let entered = actor::entered(request, None).await?;
    // What the person held when the request arrived: it decides which rows are held at all.
    let asking = Actor::of(request)?.deleting(of.kind).await?;
    let (its, kind) = (of.clone(), of.kind);

    let done = actor::to_the_end(async move {
        let ids: Vec<i64> = ids.into_iter().collect();
        let mut looks = 0;
        let done = loop {
            looks += 1;
            // Outside the transaction, so that what the transaction reads of the person and of the
            // entries is read after it holds them, on every database.
            let to_hold = theirs_to_hold(&its, act, &asking, &ids).await?;
            if to_hold.theirs.is_empty() {
                return Ok(Ok(Done::default()));
            }
            let done = actor::change(Some(&entered), async |_| {
                Box::pin(run_held::<U>(&its, act, &entered, &to_hold)).await
            })
            .await
            .and_then(|made| made.said(|done, kept| done.iter().for_each(|done| done.told(kind, act, kept))));
            match done {
                Ok(Some(done)) => break Ok(done),
                Ok(None) if looks < LOOKS => {}
                Ok(None) => break Err(BeginAgain.into()),
                Err(error) => break Err(error),
            }
        };

        match done {
            Ok(done) => Ok(Ok(done)),
            Err(error) => actor::on_the_list(error, entered.actor_id(), &ids).map(Err),
        }
    })
    .await?;

    let [one, several] = &of.nouns;

    Ok(done.map_or_else(|refused| refused, |done| notice(act, (one, several), &done)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(changed: usize, left: usize) -> Done {
        Done {
            actor: 1,
            changed: (1..=changed).map(|id| i64::try_from(id).unwrap()).collect(),
            left,
            children: Vec::new(),
        }
    }

    fn said(act: Act, changed: usize, left: usize) -> Notice {
        notice(act, ("post", "posts"), &done(changed, left))
    }

    #[test]
    fn every_action_is_named() {
        assert_eq!(Act::named("trash"), Some(Act::Trash));
        assert_eq!(Act::named("restore"), Some(Act::Restore));
        assert_eq!(Act::named("delete"), Some(Act::Delete));
        for act in [Act::Trash, Act::Restore, Act::Delete] {
            assert_eq!(Act::named(act.key()), Some(act));
        }
        for unknown in ["", "publish", "Trash", "delete ", "destroy", "trash\0"] {
            assert_eq!(Act::named(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn restoring_and_deleting_are_for_what_is_in_the_trash() {
        let entry = |status| Standing::of(1, status, None, Timestamp::from_second(1).ok(), true);

        for outside in [Status::Draft, Status::Pending, Status::Publish] {
            assert!(Act::Trash.takes(&entry(outside)), "{outside:?}");
            assert!(!Act::Restore.takes(&entry(outside)), "{outside:?}");
            assert!(!Act::Delete.takes(&entry(outside)), "{outside:?}");
        }
        assert!(!Act::Trash.takes(&entry(Status::Trash)));
        assert!(Act::Restore.takes(&entry(Status::Trash)));
        assert!(Act::Delete.takes(&entry(Status::Trash)));
    }

    #[test]
    fn a_deleted_pages_children_go_to_the_nearest_page_above_that_stays() {
        // 1 ─ 2 ─ 3, and 9 on top by itself.
        let parents = |deleted: &[(i64, Option<i64>)]| deleted.iter().copied().collect::<BTreeMap<_, _>>();

        assert_eq!(heir(2, &parents(&[(2, Some(1))])), Some(1));
        assert_eq!(heir(9, &parents(&[(9, None)])), None);
        // 2 and 3 deleted together: what was under 3 goes to 1.
        assert_eq!(heir(3, &parents(&[(2, Some(1)), (3, Some(2))])), Some(1));
        // The whole line deleted: to the top.
        assert_eq!(heir(3, &parents(&[(1, None), (2, Some(1)), (3, Some(2))])), None);
        // A loop among the deleted pages ends the walk.
        assert_eq!(heir(2, &parents(&[(2, Some(3)), (3, Some(2))])), None);
        assert_eq!(heir(2, &parents(&[(2, Some(2))])), None);
    }

    #[test]
    fn a_line_names_the_deleted_pages_and_no_child() {
        assert_eq!(named(&[]), "");
        assert_eq!(named(&[7]), "7");
        assert_eq!(named(&[3, 12, i64::MAX]), "3,12,9223372036854775807");
    }

    #[test]
    fn a_date_that_cannot_be_read_is_written_as_now() {
        let at = |seconds: i64| Timestamp::from_second(seconds).unwrap();
        let now = at(1_800_000_000);

        assert_eq!(date_or(Some(at(1_700_000_000)), now), at(1_700_000_000));
        assert_eq!(date_or(None, now), now);
        assert_eq!(date_or(Some(earliest()), now), earliest());
        assert_eq!(date_or(Some(latest()), now), latest());
        assert_eq!(date_or(Some(at(earliest().as_second() - 1)), now), now);
        assert_eq!(date_or(Some(at(latest().as_second() + 1)), now), now);
    }

    #[test]
    fn the_notice_counts_what_was_changed() {
        assert_eq!(said(Act::Trash, 1, 0), Notice::success("1 post moved to the Trash."));
        assert_eq!(
            said(Act::Trash, 3, 1),
            Notice::success("3 posts moved to the Trash. 1 already in the Trash.")
        );
        assert_eq!(
            said(Act::Restore, 2, 0),
            Notice::success("2 posts restored from the Trash.")
        );
        assert_eq!(
            said(Act::Delete, 1, 2),
            Notice::success("1 post permanently deleted. 2 not in the Trash, and left as they are.")
        );
        assert_eq!(
            said(Act::Trash, 0, 0),
            Notice::error("No posts were moved to the Trash.")
        );
        assert_eq!(
            said(Act::Delete, 0, 3),
            Notice::error("No posts were deleted. 3 not in the Trash, and left as they are.")
        );
        assert_eq!(said(Act::Restore, 0, 0), Notice::error("No posts were restored."));
    }
}

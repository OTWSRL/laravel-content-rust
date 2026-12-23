//! The bulk actions of the Posts and Pages lists: Move to Trash, Restore, Delete Permanently.
//!
//! The ids come from the browser, and the list they were ticked in may be an old one. So each
//! entry is read twice. First with nothing held, to find the entries that are the person's to
//! act on: only those are then held, so nobody holds a row by ticking it. Then again inside the
//! transaction, held, and asked the same rule the edit screen asks, by its status and its author
//! as they are then and by what the person holds then.
//!
//! Each statement that then writes names the entries by their keys alone. They are held, so
//! they are what they were read as.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, AssertSqlSafe, Builder, Driver};
use laravel::model::update;
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, Notice};

use crate::actor::{self, Actor, Door, Entered};
use crate::entry::{Entry, Kind, Loose, Status, TABLE, driver, earliest, known_as, latest, of_kind};
use crate::form::entry_id;
use crate::rules::{Deleting, Standing};
use crate::when::Zone;

/// The key of "Move to Trash".
pub(crate) const TRASH: &str = "trash";
/// The key of "Restore".
pub(crate) const RESTORE: &str = "restore";
/// The key of "Delete Permanently".
pub(crate) const DELETE: &str = "delete";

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

    /// Whether the action is for an entry in this state: the Trash takes what is outside it,
    /// and the other two act on what is in it.
    fn takes(self, entry: &Standing) -> bool {
        match self {
            Self::Trash => !entry.in_trash(),
            Self::Restore | Self::Delete => entry.in_trash(),
        }
    }
}

/// One ticked entry, or a child of one, as it is read: first with nothing held, to see whose it
/// is, and then again, held.
#[derive(db::FromRow)]
struct Held {
    id: i64,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    created_at: Loose<Option<Timestamp>>,
    parent_id: Loose<Option<i64>>,
    known: Loose<bool>,
}

impl Held {
    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }
}

/// Whether the entries are on MySQL or MariaDB, which hold every row a statement passes on its
/// way to the rows it wants, in the order of the index it goes by.
fn holds_what_it_passes() -> bool {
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
/// write passes no row but the ones its transaction holds.
/// PostgreSQL holds the rows a read returns, in the order it returns them, and a write holds the
/// rows it writes: it needs no telling.
fn by_key() -> Builder {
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

/// Puts the pages `ids` under `parent`, or at the top.
async fn write_parent(ids: Vec<i64>, parent: Option<i64>, now: Timestamp) -> laravel::Result<()> {
    if holds_what_it_passes() {
        db::query!(
            "update content_entries force index (primary) \
             set parent_id = {parent}, updated_at = {now} \
             where id in ({...ids})"
        )
        .update()
        .await?;
    } else {
        let pages = Entry::query().filter(Entry::id.is_in(ids));
        update!(pages {
            parent_id: parent,
            updated_at: now,
        })
        .await?;
    }

    Ok(())
}

/// Deletes the held entries `ids`.
async fn delete_held(ids: Vec<i64>) -> laravel::Result<()> {
    if holds_what_it_passes() {
        // The one form of a delete in which these two take the telling.
        db::query!(
            "delete entries from content_entries entries force index (primary) \
             where entries.id in ({...ids})"
        )
        .delete()
        .await?;
    } else {
        Entry::query().filter(Entry::id.is_in(ids)).delete().await?;
    }

    Ok(())
}

/// The ticked entries and the children of ticked pages, of `kind`, among the entries `ids`.
/// `held` says whether the rows are to be held: then they are asked for by their keys alone, in
/// the order of their keys.
fn ticked(kind: Kind, ids: Vec<i64>, children_of: Vec<i64>, held: bool) -> Builder {
    let wanted = if children_of.is_empty() {
        Entry::id.is_in(ids)
    } else {
        Entry::id.is_in(ids) | Entry::parent_id.is_in(children_of)
    };
    let table = if held { by_key() } else { db::table(TABLE) };
    let rows = table
        .filter(of_kind(kind) & wanted)
        .select([
            "id",
            "status",
            "trashed_status",
            "author_id",
            "published_at",
            "created_at",
            "parent_id",
        ])
        .add_select([known_as()]);

    if held {
        // In the order of their keys, on every database. Two actions over the same entries then
        // ask for them in one order, and neither ever waits for a row while it has one the other
        // waits for. PostgreSQL holds rows in the order the read returns them, which without this
        // is the order they lie in the table, and that changes as they are written (review f2,
        // F1: bulk actions over the same posts ended each other). For MySQL and MariaDB see
        // `by_key`.
        rows.order_by(Entry::id.asc()).lock_for_update()
    } else {
        rows
    }
}

/// The rows a bulk action will hold: the ticked entries that are the person's to act on, and,
/// when pages are to be deleted, the child pages that will be given a new parent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Hold {
    /// The ticked entries the person is shown and may delete, by their keys.
    theirs: BTreeSet<i64>,
    /// The children of the pages among them that the action would delete.
    children: BTreeSet<i64>,
}

impl Hold {
    fn all(&self) -> Vec<i64> {
        self.theirs.union(&self.children).copied().collect()
    }
}

/// Which of the ticked entries `ids` the person may act on, asked before any row is held.
///
/// A locking read holds every row it finds. Asked for all the ticked ids, it would hold, for as
/// long as the action takes to find out that they aren't the person's, the rows of whoever's
/// entries the lowest role cares to tick: twenty such requests at a time kept an editor's own
/// actions and a visitor's page waiting for seconds (review f2, F1). So the entries are read
/// first with nothing held, by what the person held when the request arrived, and only those
/// that are theirs to act on are then held, and asked again.
///
/// One entry the person is shown and may not delete refuses the whole request here, before
/// anything is held.
async fn theirs_to_hold(kind: Kind, act: Act, asking: &Deleting, ids: &[i64]) -> laravel::Result<Hold> {
    let with_children = act == Act::Delete && kind == Kind::Page;
    let children_of = if with_children { ids.to_vec() } else { Vec::new() };
    let rows: Vec<Held> = ticked(kind, ids.to_vec(), children_of, false).get().await?;
    let now = laravel::now().timestamp();
    let asked: BTreeSet<i64> = ids.iter().copied().collect();
    let mut hold = Hold::default();
    let mut doomed = BTreeSet::new();
    for row in rows.iter().filter(|row| asked.contains(&row.id)) {
        let standing = row.standing();
        if !asking.sees(&standing, now) {
            continue;
        }
        if !asking.may_delete(&standing) {
            laravel::abort!(403);
        }
        hold.theirs.insert(row.id);
        if with_children && act.takes(&standing) {
            doomed.insert(row.id);
        }
    }
    hold.children = rows
        .iter()
        .filter(|row| !hold.theirs.contains(&row.id))
        .filter(|row| row.parent_id.0.is_some_and(|parent| doomed.contains(&parent)))
        .map(|row| row.id)
        .collect();

    Ok(hold)
}

/// The child pages a deleted page had, and the page they went to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Moved {
    /// Their new parent: `None` for the top.
    to: Option<i64>,
    pages: Vec<i64>,
}

/// What a bulk action did.
#[derive(Debug, Default)]
struct Done {
    actor: i64,
    /// The entries it changed.
    changed: Vec<i64>,
    /// How many of the ticked entries were not in the state the action is for.
    left: usize,
    /// The child pages of each deleted page, which now have its parent.
    children: BTreeMap<i64, Moved>,
}

/// A child page of a page that is being deleted.
#[derive(db::FromRow)]
struct Child {
    id: i64,
    parent_id: i64,
}

/// The page that takes the children of the deleted page `page`: its own parent, as in
/// WordPress, or that page's parent when it is deleted in the same action, and so on up.
/// `parents` holds the parent of each page that is being deleted. A loop among them, which only
/// something else or two moves at the same moment could have left, ends at no parent.
fn heir(page: i64, parents: &BTreeMap<i64, Option<i64>>) -> Option<i64> {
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
/// returns the children each page had. `parents` holds the parent of each such page.
///
/// It writes once for each page that takes children, which for pages deleted from one place in
/// the tree is once. The children that were there when the action began are held with the
/// pages themselves. A page put under one of these since is written here without having been
/// held; one put there in the moment after keeps a parent that is gone, and is read from then on
/// as a top page.
async fn hand_up_children(kind: Kind, parents: &BTreeMap<i64, Option<i64>>) -> laravel::Result<BTreeMap<i64, Moved>> {
    let deleted: Vec<i64> = parents.keys().copied().collect();
    let children: Vec<Child> = db::table(TABLE)
        .filter(of_kind(kind) & Entry::parent_id.is_in(deleted))
        .select(["id", "parent_id"])
        .order_by(Entry::id.asc())
        .get()
        .await?;
    let mut had: BTreeMap<i64, Moved> = BTreeMap::new();
    let mut taken_by: BTreeMap<Option<i64>, Vec<i64>> = BTreeMap::new();
    // A child that is itself being deleted goes nowhere.
    for child in children.iter().filter(|child| !parents.contains_key(&child.id)) {
        let to = heir(child.parent_id, parents);
        let moved = had.entry(child.parent_id).or_default();
        moved.to = to;
        moved.pages.push(child.id);
        taken_by.entry(to).or_default().push(child.id);
    }
    let now = laravel::now().timestamp();
    for (parent, children) in taken_by {
        write_parent(children, parent, now).await?;
    }

    Ok(had)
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

/// Runs `act` inside a transaction, on the entries `hold` names.
///
/// The rows it holds are the ticked entries that were the person's to act on when the request
/// arrived, and the children then under the pages it deletes. Each ticked entry is asked the
/// rule again here, held, by what the person holds now.
async fn run_held<U: AdminUser>(kind: Kind, act: Act, entered: &Entered, hold: &Hold) -> laravel::Result<Done> {
    let held: Vec<Held> = ticked(kind, hold.all(), Vec::new(), true).get().await?;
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
    for entry in held.iter().filter(|entry| hold.theirs.contains(&entry.id)) {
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
            theirs.entry(standing.status).or_default().push(entry.id);
        }
        parents.insert(entry.id, entry.parent_id.0);
    }
    let all: Vec<i64> = parents.keys().copied().collect();
    if all.is_empty() {
        return Ok(done);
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
            if kind == Kind::Page {
                done.children = hand_up_children(kind, &parents).await?;
            }
            delete_held(all.clone()).await?;
        }
    }
    done.changed = all;

    Ok(done)
}

/// How many child pages one line of the log names: a line stays short however many there were.
const NAMED: usize = 100;

/// The lines that name the child pages a deleted page had, as `(their new parent, their keys)`:
/// every child is named, a hundred to a line.
fn moved_lines(moved: &Moved) -> Vec<(String, String)> {
    let parent = moved.to.map_or_else(|| "none".to_owned(), |parent| parent.to_string());

    moved
        .pages
        .chunks(NAMED)
        .map(|pages| {
            let pages: Vec<String> = pages.iter().map(i64::to_string).collect();
            (parent.clone(), pages.join(","))
        })
        .collect()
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
    kind: Kind,
    noun: (&str, &str),
    request: &Request,
    action: &str,
    ids: &[String],
) -> laravel::Result<Notice> {
    let Some(act) = Act::named(action) else {
        laravel::abort!(403);
    };
    // An id that is no entry's key names nothing, and one ticked twice is one entry.
    let ids: BTreeSet<i64> = ids.iter().filter_map(|id| entry_id(id)).collect();
    let entered = actor::entered::<U>(request).await?;
    // What the person held when the request arrived: it decides which rows are held at all.
    let asking = Actor::of(request)?.deleting(kind).await?;

    let done = actor::to_the_end(async move {
        let ids: Vec<i64> = ids.into_iter().collect();
        // Outside the transaction, so that what the transaction reads of the person and of the
        // entries is read after it holds them, on every database.
        let hold = theirs_to_hold(kind, act, &asking, &ids).await?;
        if hold.theirs.is_empty() {
            return Ok(Done::default());
        }
        let done = actor::change(async |_| run_held::<U>(kind, act, &entered, &hold).await).await?;
        // Said once the change is kept, and by the task that made it. A deleted page's line
        // says how many child pages went to its parent, and the lines after it name them.
        for entry in &done.changed {
            let children = done.children.get(entry);
            tracing::info!(
                actor = %done.actor,
                entry = %entry,
                kind = kind.name(),
                action = ?act,
                children = %children.map_or(0, |moved| moved.pages.len()),
                "Content: an entry was moved to the Trash, restored or deleted"
            );
            for (parent, pages) in children.into_iter().flat_map(moved_lines) {
                tracing::info!(
                    actor = %done.actor,
                    entry = %entry,
                    parent = %parent,
                    children = %pages,
                    "Content: a deleted page's child pages were given its parent"
                );
            }
        }

        Ok(done)
    })
    .await?;

    Ok(notice(act, noun, &done))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(changed: usize, left: usize) -> Done {
        Done {
            actor: 1,
            changed: (1..=changed).map(|id| i64::try_from(id).unwrap()).collect(),
            left,
            children: BTreeMap::new(),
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
    fn every_child_page_that_was_moved_is_named_a_hundred_to_a_line() {
        let moved = |to, pages: std::ops::RangeInclusive<i64>| Moved {
            to,
            pages: pages.collect(),
        };

        assert!(moved_lines(&Moved::default()).is_empty());
        assert_eq!(
            moved_lines(&moved(Some(7), 1..=3)),
            [("7".to_owned(), "1,2,3".to_owned())]
        );
        assert_eq!(moved_lines(&moved(None, 4..=4)), [("none".to_owned(), "4".to_owned())]);
        let many = moved_lines(&moved(None, 1..=250));
        assert_eq!(many.len(), 3);
        let named: Vec<i64> = many
            .iter()
            .flat_map(|(_, pages)| pages.split(','))
            .map(|page| page.parse().unwrap())
            .collect();
        assert_eq!(named, (1..=250).collect::<Vec<i64>>());
        // The longest line names a hundred keys of nineteen digits.
        let longest = moved_lines(&moved(None, i64::MAX - 99..=i64::MAX));
        assert_eq!(longest.len(), 1);
        assert!(longest[0].1.len() < 2_000, "{}", longest[0].1.len());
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

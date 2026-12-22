//! The bulk actions of the Posts and Pages lists: Move to Trash, Restore, Delete Permanently.
//!
//! The ids come from the browser, and the list they were ticked in may be an old one. So each
//! entry is read again inside the transaction, held, and asked the same rule the edit screen
//! asks, by its status and its author as they are then.
//!
//! Each statement that then writes names the entries by their keys alone. They are held, so
//! they are what they were read as.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db;
use laravel::model::update;
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, Notice};

use crate::actor::{self, Entered};
use crate::entry::{Entry, Kind, Status, TABLE, of_kind};
use crate::form::entry_id;
use crate::rules::Standing;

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

    /// Whether the action is for an entry in this state: the Trash takes what is outside it,
    /// and the other two act on what is in it.
    fn takes(self, entry: &Standing) -> bool {
        match self {
            Self::Trash => !entry.in_trash(),
            Self::Restore | Self::Delete => entry.in_trash(),
        }
    }
}

/// One ticked entry, as the transaction holds it.
#[derive(db::FromRow)]
struct Held {
    id: i64,
    status: String,
    trashed_status: Option<String>,
    author_id: i64,
    published_at: Timestamp,
    parent_id: Option<i64>,
}

impl Held {
    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id,
            &self.status,
            self.trashed_status.as_deref(),
            self.published_at,
        )
    }
}

/// What a bulk action did.
#[derive(Debug, Default)]
struct Done {
    actor: i64,
    /// The entries it changed.
    changed: Vec<i64>,
    /// How many of the ticked entries were not in the state the action is for.
    left: usize,
    /// How many child pages each deleted page had, which now have its parent.
    children: BTreeMap<i64, usize>,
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
/// returns how many children each page had. `parents` holds the parent of each such page.
///
/// It writes once for each page that takes children, which for pages deleted from one place in
/// the tree is once. A page put under one of these in the same moment keeps a parent that is
/// gone, and is read from then on as a top page.
async fn hand_up_children(kind: Kind, parents: &BTreeMap<i64, Option<i64>>) -> laravel::Result<BTreeMap<i64, usize>> {
    let deleted: Vec<i64> = parents.keys().copied().collect();
    let children: Vec<Child> = db::table(TABLE)
        .filter(of_kind(kind) & Entry::parent_id.is_in(deleted))
        .select(["id", "parent_id"])
        .get()
        .await?;
    let mut had: BTreeMap<i64, usize> = BTreeMap::new();
    let mut taken_by: BTreeMap<Option<i64>, Vec<i64>> = BTreeMap::new();
    // A child that is itself being deleted goes nowhere.
    for child in children.iter().filter(|child| !parents.contains_key(&child.id)) {
        *had.entry(child.parent_id).or_default() += 1;
        taken_by
            .entry(heir(child.parent_id, parents))
            .or_default()
            .push(child.id);
    }
    for (parent, children) in taken_by {
        let children = Entry::query().filter(Entry::id.is_in(children));
        update!(children { parent_id: parent }).await?;
    }

    Ok(had)
}

/// Runs `act` on the entries `ids`, inside a transaction.
///
/// The ticked entries' own rows are the rows it holds. A page's children are written when it is
/// deleted, and held by nothing before that.
async fn run_held<U: AdminUser>(kind: Kind, act: Act, entered: &Entered, ids: Vec<i64>) -> laravel::Result<Done> {
    let held: Vec<Held> = db::table(TABLE)
        .filter(of_kind(kind) & Entry::id.is_in(ids))
        .select([
            "id",
            "status",
            "trashed_status",
            "author_id",
            "published_at",
            "parent_id",
        ])
        .lock_for_update()
        .get()
        .await?;
    // Who is asking, read again now that the entries are held.
    let actor = actor::now::<U>(entered).await?;
    let deleting = actor.deleting(kind).await?;
    let now = laravel::now().timestamp();
    let mut done = Done {
        actor: actor.id,
        ..Done::default()
    };
    // The entries the action is for, by the status each has: what the Trash remembers of it.
    let mut theirs: BTreeMap<Status, Vec<i64>> = BTreeMap::new();
    let mut parents: BTreeMap<i64, Option<i64>> = BTreeMap::new();
    for entry in held {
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
        theirs.entry(standing.status).or_default().push(entry.id);
        parents.insert(entry.id, entry.parent_id);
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
                let entries = Entry::query().filter(Entry::id.is_in(ids));
                update!(entries {
                    status: Status::Trash,
                    trashed_status: was,
                    public_slug: None::<String>,
                })
                .await?;
            }
        }
        // Restoring gives a draft, whatever the entry was, as WordPress does: so restoring is
        // never a way to publish.
        Act::Restore => {
            let entries = Entry::query().filter(Entry::id.is_in(all.clone()));
            update!(entries {
                status: Status::Draft,
                trashed_status: None::<Status>,
            })
            .await?;
        }
        Act::Delete => {
            if kind == Kind::Page {
                done.children = hand_up_children(kind, &parents).await?;
            }
            Entry::query().filter(Entry::id.is_in(all.clone())).delete().await?;
        }
    }
    done.changed = all;

    Ok(done)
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

    let done = actor::to_the_end(async move {
        let ids: Vec<i64> = ids.into_iter().collect();
        let done = actor::change(async |_| run_held::<U>(kind, act, &entered, ids.clone()).await).await?;
        // Said once the change is kept, and by the task that made it. A deleted page's line
        // says how many child pages went to its parent.
        for entry in &done.changed {
            let children = done.children.get(entry).copied().unwrap_or_default();
            tracing::info!(
                actor = %done.actor,
                entry = %entry,
                kind = kind.name(),
                action = ?act,
                children = %children,
                "Content: an entry was moved to the Trash, restored or deleted"
            );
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
        for unknown in ["", "publish", "Trash", "delete ", "destroy", "trash\0"] {
            assert_eq!(Act::named(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn restoring_and_deleting_are_for_what_is_in_the_trash() {
        let entry = |status| Standing::of(1, status, None, Timestamp::from_second(1).unwrap());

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

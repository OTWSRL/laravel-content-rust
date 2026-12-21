//! The bulk actions of the Posts and Pages lists: Move to Trash, Restore, Delete Permanently.
//!
//! The ids come from the browser, and the list they were ticked in may be an old one. So each
//! entry is read again inside the transaction, held, and asked the same rule the edit screen
//! asks, by its status and its author as they are then.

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
}

impl Held {
    fn standing(&self) -> Option<Standing> {
        Some(Standing {
            author_id: self.author_id,
            status: Status::named(&self.status)?,
            trashed_status: match &self.trashed_status {
                Some(status) => Some(Status::named(status)?),
                None => None,
            },
            published_at: self.published_at,
        })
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
}

/// Sets `status` on the entries `ids` that are `from` now, and returns how many that was.
async fn set_status(
    kind: Kind,
    ids: Vec<i64>,
    from: Status,
    status: Status,
    trashed: Option<Status>,
) -> laravel::Result<u64> {
    let entries = Entry::query().filter(of_kind(kind) & Entry::id.is_in(ids) & Entry::status.eq(from));

    update!(entries {
        status: status,
        trashed_status: trashed,
    })
    .await
}

/// Runs `act` on the entries `ids`, inside a transaction.
async fn run_held<U: AdminUser>(kind: Kind, act: Act, entered: &Entered, ids: Vec<i64>) -> laravel::Result<Done> {
    // Deleting pages changes their children too. A save that moves a page holds every page, in
    // the order of the keys, so this takes the same rows in the same order first: the two then
    // wait for each other, and never each for a row the other has.
    if kind == Kind::Page && act == Act::Delete {
        let _held: Vec<i64> = db::table(TABLE)
            .filter(of_kind(kind))
            .order_by(Entry::id.asc())
            .lock_for_update()
            .pluck("id")
            .await?;
    }
    // Held in the order of their keys, so that two bulk actions on the same entries wait for
    // each other and never for each other's second row.
    let held: Vec<Held> = db::table(TABLE)
        .filter(of_kind(kind) & Entry::id.is_in(ids))
        .select(["id", "status", "trashed_status", "author_id", "published_at"])
        .order_by(Entry::id.asc())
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
    // The entries the action is for, by the status that decides what each becomes.
    let mut theirs: BTreeMap<Status, Vec<i64>> = BTreeMap::new();
    for entry in held {
        // An entry in a status nobody knows is nobody's to act on.
        let Some(standing) = entry.standing() else {
            laravel::abort!(403);
        };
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
        let decides = match act {
            Act::Trash => standing.status,
            Act::Restore | Act::Delete => standing.counts_as(),
        };
        theirs.entry(decides).or_default().push(entry.id);
    }
    let all: Vec<i64> = theirs.values().flatten().copied().collect();
    if all.is_empty() {
        return Ok(done);
    }
    let mut changed = 0;
    match act {
        // Each entry remembers the status it had, which restoring gives back: one statement
        // for each status there is, however many entries are ticked.
        Act::Trash => {
            for (was, ids) in theirs {
                changed += set_status(kind, ids, was, Status::Trash, Some(was)).await?;
            }
        }
        Act::Restore => {
            for (back_to, ids) in theirs {
                changed += set_status(kind, ids, Status::Trash, back_to, None).await?;
            }
        }
        Act::Delete => {
            changed = Entry::query()
                .filter(of_kind(kind) & Entry::id.is_in(all.clone()) & Entry::status.eq(Status::Trash))
                .delete()
                .await?;
            // A deleted page's children stay, as pages with no parent.
            if kind == Kind::Page {
                let children = Entry::query().filter(of_kind(kind) & Entry::parent_id.is_in(all.clone()));
                update!(children { parent_id: None::<i64> }).await?;
            }
        }
    }
    // The entries were held, so each statement changed every one of them. If it didn't, the
    // answer would say what wasn't done: the whole action is taken back instead.
    if usize::try_from(changed).ok() != Some(all.len()) {
        return Err(laravel::Error::msg(format!(
            "a bulk action on content changed {changed} entries where it held {}",
            all.len()
        )));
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
        let done = db::transaction(async |_| run_held::<U>(kind, act, &entered, ids).await).await?;
        // Said once the change is kept, and by the task that made it.
        for entry in &done.changed {
            tracing::info!(
                actor = %done.actor,
                entry = %entry,
                kind = kind.name(),
                action = ?act,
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
        let entry = |status| Standing {
            author_id: 1,
            status,
            trashed_status: None,
            published_at: Timestamp::from_second(1).unwrap(),
        };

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

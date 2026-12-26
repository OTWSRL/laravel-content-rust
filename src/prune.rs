//! How many earlier versions of an entry are kept, and what deletes the ones beyond that.
//!
//! No save does it: whoever saves waits for the one statement that keeps what was there. The versions beyond the
//! setting are deleted a moment later, by one piece of background work for the whole process, with one connection.
//! Until then the admin counts and shows no more than the setting says.
//!
//! A setting that was lowered leaves entries with more than it allows. `content_state` holds the number no entry is
//! above; the first save of a text in a process that keeps fewer has the same work go through all of them.

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use laravel::config::Config;
use laravel::console::{Command, Console, clap};
use laravel::container::Inject;
use laravel::db::{self, AssertSqlSafe, Driver, col};
use otwdesign_admin::change_within;

use crate::config::ContentConfig;
use crate::entry::driver;
use crate::history::REVISIONS;
use crate::unfiled::{STATE, looked, rested, the_row};

/// How many versions one statement deletes: their texts may be half a million characters each.
const AT_ONCE: u64 = 50;

/// How many entries one look at them counts the versions of.
const LOOKED_AT: u64 = 500;

/// How long one deletion may take, in seconds, the wait for whoever holds a version included. The work is the only one of
/// its kind in the process: waiting without an end for one version, it would be the last.
const TAKES: u16 = 8;

/// How many earlier versions of an entry are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Limit {
    Newest(u32),
    All,
}

impl Limit {
    /// What the setting says, when it says something: a number, `none` or `all`.
    pub(crate) fn named(setting: &str) -> Option<Self> {
        match setting {
            "all" => Some(Self::All),
            "none" => Some(Self::Newest(0)),
            number if number.bytes().all(|byte| byte.is_ascii_digit()) => number.parse().ok().map(Self::Newest),
            _ => None,
        }
    }

    /// The application's setting. One that says nothing stops the application when it starts, so here it is only
    /// ever a setting that keeps everything that stands in.
    pub(crate) fn of(config: &Config) -> Self {
        Self::named(&config.section::<ContentConfig>().revisions).unwrap_or(Self::All)
    }

    pub(crate) fn of_application() -> Self {
        Self::of(&laravel::config::config())
    }

    /// The number, and nothing where all are kept.
    pub(crate) fn most(self) -> Option<u64> {
        match self {
            Self::Newest(most) => Some(most.into()),
            Self::All => None,
        }
    }
}

/// The entries whose versions wait to be counted. One piece of work goes through them, however many saves there are:
/// an entry that is saved a hundred times meanwhile waits once.
#[derive(Debug, Default)]
pub(crate) struct Waiting(Mutex<Line>);

#[derive(Debug, Default)]
struct Line {
    entries: BTreeSet<i64>,
    /// Whether somebody goes through them.
    running: bool,
    /// Whether this process has looked for what an earlier, larger setting left.
    looked: bool,
}

impl Waiting {
    fn line(&self) -> MutexGuard<'_, Line> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether whoever adds this one is to go through them.
    fn begins_with(&self, entry: i64) -> bool {
        let mut line = self.line();
        line.entries.insert(entry);

        !std::mem::replace(&mut line.running, true)
    }

    /// The next entry. When there is none the work has ended, in the same step.
    fn next(&self) -> Option<i64> {
        let mut line = self.line();
        let next = line.entries.pop_first();
        line.running = next.is_some();

        next
    }

    fn is_first_look(&self) -> bool {
        !std::mem::replace(&mut self.line().looked, true)
    }
}

/// Whoever goes through them. Where that is cut short, by an error or because the application stops, the next save
/// may begin all the same, with the entries that are left.
struct Running {
    waiting: Inject<Waiting>,
    ended: bool,
}

impl Running {
    fn next(&mut self) -> Option<i64> {
        let next = self.waiting.next();
        self.ended = next.is_none();

        next
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Ended by itself, it has let go already, and another may be running.
        if !self.ended {
            self.waiting.line().running = false;
        }
    }
}

/// Deletes what the entry `id` has beyond the setting, once the save that added a version is made. What goes wrong is
/// said in the log and to nobody else: the entry is saved.
pub(crate) async fn later(id: i64) {
    let waiting = match laravel::resolve::<Waiting>().await {
        Ok(waiting) => waiting,
        Err(error) => return failed(&error),
    };
    if !waiting.begins_with(id) {
        return;
    }
    let mut running = Running { waiting, ended: false };
    let begun = laravel::task::background(async move {
        let limit = Limit::of_application();
        if running.waiting.is_first_look()
            && let Err(error) = lowered(limit).await
        {
            failed(&error);
        }
        while let Some(entry) = running.next() {
            if let Err(error) = beyond(entry, limit).await {
                failed(&error);
                break;
            }
        }

        Ok(())
    });
    if let Err(error) = begun {
        failed(&error);
    }
}

fn failed(error: &laravel::Error) {
    tracing::error!(
        error = %error,
        "Content: earlier versions beyond CONTENT_REVISIONS are left, and are deleted when the entry is next saved, or \
         by `content:prune-revisions`"
    );
}

/// Deletes the versions of the entry `id` beyond `limit`, the oldest first in the end, and returns how many.
///
/// They are looked up with nothing held and then deleted by their keys, [`AT_ONCE`] in a statement that is a change of
/// its own. A save of another entry waits for none of it.
async fn beyond(id: i64, limit: Limit) -> laravel::Result<u64> {
    let Some(most) = limit.most() else {
        return Ok(0);
    };
    let mut deleted = 0;
    loop {
        let old = db::table(REVISIONS)
            .filter(col("entry_id").eq(id))
            .order_by(col("id").desc())
            .limit(AT_ONCE)
            .offset(most)
            .use_write_connection();
        let old: Vec<i64> = looked(old.pluck("id")).await?;
        if old.is_empty() {
            return Ok(deleted);
        }
        let last = (old.len() as u64) < AT_ONCE;
        deleted += change_within(TAKES, delete_by_key(old)).await?;
        if last {
            return Ok(deleted);
        }
    }
}

/// Deletes the versions `ids`, and holds no others.
async fn delete_by_key(ids: Vec<i64>) -> laravel::Result<u64> {
    match driver() {
        // For a statement that names many keys MySQL reads the whole of a small table, whatever index it is told to use,
        // and holds the end of it too, where the version of every save goes. So it is given the keys as a table, and
        // looks for a version for each of them.
        Some(Driver::MySql) => {
            let keys = vec!["select cast(? as unsigned) as id"; ids.len()].join(" union all ");
            let deletion = db::default_connection()?.query(AssertSqlSafe(format!(
                "delete versions from ({keys}) theirs \
                 straight_join content_revisions versions force index (primary) on versions.id = theirs.id"
            )));

            ids.into_iter()
                .fold(deletion, |deletion, id| deletion.bind(id))
                .delete()
                .await
        }
        // Left to choose, it does the same. It uses the index it is told to.
        Some(Driver::MariaDb) => {
            db::query!(
                "delete versions from content_revisions versions force index (primary) \
                 where versions.id in ({...ids})"
            )
            .delete()
            .await
        }
        _ => db::table(REVISIONS).filter(col("id").is_in(ids)).delete().await,
    }
}

/// Goes through all entries, where the setting keeps fewer versions than the last time somebody did.
async fn lowered(limit: Limit) -> laravel::Result<()> {
    let most = limit.most().map(i64::try_from).transpose()?;
    let kept = db::table(STATE).filter(the_row()).use_write_connection();
    let kept: Option<i64> = looked(kept.value::<Option<i64>>("revisions_kept")).await?.flatten();
    if kept == most {
        return Ok(());
    }
    if most.is_some_and(|most| kept.is_none_or(|kept| kept > most)) {
        let deleted = everywhere(limit, true).await?;
        if deleted > 0 {
            tracing::info!(
                revisions = deleted,
                "Content: earlier versions beyond CONTENT_REVISIONS were deleted"
            );
        }
    }

    note(most).await
}

/// Writes down that no entry has more versions than `most`.
async fn note(most: Option<i64>) -> laravel::Result<()> {
    let noted = db::table(STATE)
        .filter(the_row())
        .update(db::values! { revisions_kept: most });

    change_within(TAKES, noted).await.map(drop)
}

/// How many versions an entry has.
#[derive(db::FromRow)]
struct Counted {
    entry_id: i64,
    versions: i64,
}

/// Deletes what every entry has beyond `limit`, in the order of their keys, and returns how many versions that were.
/// One that `rests` gives the others as much time as it takes, and ends when the application is told to stop.
async fn everywhere(limit: Limit, rests: bool) -> laravel::Result<u64> {
    let Some(most) = limit.most() else {
        return Ok(0);
    };
    let (mut after, mut deleted) = (0, 0);
    loop {
        let mut began = Instant::now();
        let entries = db::table(REVISIONS)
            .filter(col("entry_id").gt(after))
            .select((col("entry_id"), db::col("*").count().alias("versions")))
            .group_by(["entry_id"])
            .order_by(col("entry_id").asc())
            .limit(LOOKED_AT)
            .use_write_connection();
        let entries: Vec<Counted> = looked(entries.get()).await?;
        let Some(last) = entries.last() else {
            return Ok(deleted);
        };
        after = last.entry_id;
        for entry in &entries {
            if u64::try_from(entry.versions)? > most {
                deleted += beyond(entry.entry_id, limit).await?;
                began = rested(began, rests).await?;
            }
        }
        rested(began, rests).await?;
    }
}

/// Deletes the earlier versions of every entry that are beyond `CONTENT_REVISIONS`. A lowered setting does it by
/// itself, once somebody next changes a text; this does it now. It can be run while the site is.
#[derive(clap::Parser)]
#[command(name = "content:prune-revisions")]
pub(crate) struct PruneRevisions;

impl Command for PruneRevisions {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let limit = Limit::of_application();
        let Some(most) = limit.most() else {
            console.success("CONTENT_REVISIONS is `all`: every version is kept.");
            return Ok(0);
        };
        let deleted = everywhere(limit, false).await?;
        note(Some(i64::try_from(most)?)).await?;
        let were = if deleted == 1 { "version was" } else { "versions were" };
        console.success(format!(
            "{deleted} earlier {were} deleted: no entry has more than {most} now."
        ));

        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_is_a_number_none_or_all() {
        assert_eq!(Limit::named("25"), Some(Limit::Newest(25)));
        assert_eq!(Limit::named("0"), Some(Limit::Newest(0)));
        assert_eq!(Limit::named("none"), Some(Limit::Newest(0)));
        assert_eq!(Limit::named("all"), Some(Limit::All));
        for other in ["", "-1", "+5", " 5", "5 ", "All", "true", "2.5", "4294967296", "٥"] {
            assert_eq!(Limit::named(other), None, "{other:?}");
        }
    }

    #[test]
    fn one_goes_through_the_entries_however_many_are_saved() {
        let waiting = Waiting::default();
        assert!(waiting.begins_with(1));
        assert!(!waiting.begins_with(2));
        assert!(!waiting.begins_with(2));
        assert_eq!((waiting.next(), waiting.next()), (Some(1), Some(2)));
        // Saved again while it is gone through: it is gone through again.
        assert!(!waiting.begins_with(2));
        assert_eq!((waiting.next(), waiting.next()), (Some(2), None));
        assert!(waiting.begins_with(3), "it has ended");
        assert!(waiting.is_first_look() && !waiting.is_first_look());
    }
}

//! Posts without a category, put under the default one a few at a time.
//!
//! A deleted category may have been the only one of any number of posts, and Spatie's package files
//! one post a call. The deletion does it for a few itself (`terms::delete`). For more it would keep
//! what it holds, and everyone who waits for that with a connection in hand, for as long as they take:
//! so it leaves them, and they are filed here once it has ended. Until its turn comes such a post is
//! what a post from before there were categories is: under none, and given the default one when it is
//! saved. Nothing rests on every one of them being filed, so work that is cut short leaves nothing
//! wrong behind.
//!
//! That some are left is written down with the deletion, and stays so until somebody has gone through all
//! posts. Where nobody has worked on it for a minute, since the application was stopped or the database
//! refused something, whoever opens the posts, a post or the categories next has it go on
//! ([`term::tree`]). So does `content:file-posts`.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use laravel::console::{Command, Console, clap};
use laravel::db::{self, Condition, col};
use laravel::time::ToSpan;
use spatie_tags::{Tag, Taggable};

use crate::actor::{self, Again};
use crate::bulk::rows_held_by_key;
use crate::entry::{Kind, TABLE, of_kind};
use crate::filing::{self, Made};
use crate::term::{self, CARRIER, TermKind};

/// How many posts one change files. Whoever saves one of them meanwhile waits for that change, and for
/// no more than it.
pub(crate) const AT_ONCE: usize = 50;

/// How many posts one look at them reads the keys of. Nothing is held meanwhile.
const LOOKED_AT: u64 = 500;

/// The table that holds one row for all categories and tags, and the key of the row.
pub(crate) const STATE: &str = "content_state";
const ROW: i64 = 1;

/// After how long without a sign of whoever files posts another does, in microseconds. One change files
/// fifty posts, and rests as long as that took.
const NOBODY_WORKS_AFTER: i64 = 60_000_000;
/// How often whoever files posts gives a sign.
const SIGN_EVERY: Duration = Duration::from_secs(10);

/// That row.
pub(crate) fn the_row() -> Condition {
    col("content_state.id").eq(ROW)
}

/// Holds, for this change alone, the row that every change of the tree of categories holds.
pub(crate) async fn hold_the_tree() -> laravel::Result<()> {
    let hold = || {
        db::table(STATE)
            .filter(the_row())
            .lock_for_update()
            .select(["id"])
            .pluck::<i64>("id")
    };
    if hold().await?.is_empty() {
        // Somebody emptied the table.
        db::table(STATE).insert_or_ignore(db::values! { id: ROW }).await?;
        hold().await?;
    }

    Ok(())
}

fn now() -> i64 {
    laravel::now().timestamp().as_microsecond()
}

/// Writes down that posts are left without a category, inside the change that leaves them, which holds the
/// row.
pub(crate) async fn are_left() -> laravel::Result<()> {
    db::table(STATE)
        .filter(the_row())
        .update(db::values! { unfiled_at: now() })
        .await?;

    Ok(())
}

/// Whether posts that were left at `unfiled_at` are nobody's work any more.
pub(crate) fn is_left(unfiled_at: i64) -> bool {
    now().saturating_sub(unfiled_at) > NOBODY_WORKS_AFTER
}

/// The sign that somebody files the posts that are left: what is written down of them, as whoever does it
/// wrote it last. Another deletion that leaves some writes over it, and from then on it is that one's.
struct Sign {
    last: Option<i64>,
    given: Instant,
}

impl Sign {
    /// Takes over what is written down, if anything is.
    async fn take() -> laravel::Result<Self> {
        let last = db::table(STATE)
            .filter(the_row())
            .use_write_connection()
            .pluck::<Option<i64>>("unfiled_at")
            .await?
            .into_iter()
            .next()
            .flatten();
        let mut sign = Self {
            last,
            given: Instant::now(),
        };
        sign.write(Some(now())).await?;

        Ok(sign)
    }

    async fn write(&mut self, new: Option<i64>) -> laravel::Result<()> {
        let Some(last) = self.last else {
            return Ok(());
        };
        let written = db::table(STATE)
            .filter(the_row() & col("unfiled_at").eq(last))
            .update(db::values! { unfiled_at: new })
            .await?;
        self.last = new.filter(|_| written > 0);
        self.given = Instant::now();

        Ok(())
    }

    async fn give(&mut self) -> laravel::Result<()> {
        if self.given.elapsed() < SIGN_EVERY {
            return Ok(());
        }

        self.write(Some(now())).await
    }

    /// Every post has been gone through.
    async fn done(mut self) -> laravel::Result<()> {
        self.write(None).await
    }
}

/// Whether this copy of the application is filing posts. One goes through them at a time, with one
/// connection, however many deletions ask for it.
#[derive(Debug, Default)]
pub(crate) struct Rounds(AtomicU8);

const IDLE: u8 = 0;
const RUNNING: u8 = 1;
/// Asked for again while it runs: posts behind the ones it has come to may have lost their category.
const ONCE_MORE: u8 = 2;

impl Rounds {
    /// Whether whoever asks is the one to do it.
    fn begin(&self) -> bool {
        // In one step: between two, the one that runs could end, and nobody would go through them.
        let asked = |is| Some(if is == IDLE { RUNNING } else { ONCE_MORE });

        self.0.try_update(Ordering::AcqRel, Ordering::Acquire, asked) == Ok(IDLE)
    }

    /// Whether to go through them once more: otherwise it has ended.
    fn goes_on(&self) -> bool {
        self.0
            .compare_exchange(RUNNING, IDLE, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
            && self.0.swap(RUNNING, Ordering::AcqRel) == ONCE_MORE
    }
}

/// The one that goes through them. Where it is cut short, by an error or because the application stops, the
/// next may begin all the same.
struct Running {
    rounds: laravel::container::Inject<Rounds>,
    ended: bool,
}

impl Running {
    fn goes_on(&mut self) -> bool {
        self.ended = !self.rounds.goes_on();

        !self.ended
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Ended by itself, it has let go already, and another may be running.
        if !self.ended {
            self.rounds.0.store(IDLE, Ordering::Release);
        }
    }
}

/// Files every post without a category, after the change that left some: as work of its own, which rests
/// as long as it works. What goes wrong is said in the log and to nobody else, since the deletion is
/// made.
pub(crate) async fn file_later() {
    let rounds = match laravel::resolve::<Rounds>().await {
        Ok(rounds) => rounds,
        Err(error) => return stopped(&error),
    };
    if !rounds.begin() {
        return;
    }
    let begun = laravel::task::background(async move {
        let mut running = Running { rounds, ended: false };
        let mut filed = 0;
        let ended = loop {
            if let Err(error) = every_round(&mut filed, true).await {
                break Err(error);
            }
            if !running.goes_on() {
                break Ok(());
            }
        };
        tracing::info!(posts = %filed, "Content: posts without a category were put under the default one");
        if let Err(error) = ended {
            stopped(&error);
        }

        Ok(())
    });
    if let Err(error) = begun {
        stopped(&error);
    }
}

fn stopped(error: &laravel::Error) {
    tracing::error!(
        error = %error,
        "Content: posts of a deleted category are left without one. They are gone on with when somebody next opens \
         the posts or the categories, in a minute at the earliest, or by `content:file-posts`"
    );
}

/// Goes through the posts once, in the order of their keys, puts those without a category under the default
/// one, and adds to `filed` how many that were. One that `rests` gives the others as much time as it
/// takes, and ends when the application is told to stop: a stop waits for work like this, and a
/// deployment for the stop.
async fn every_round(filed: &mut usize, rests: bool) -> laravel::Result<()> {
    let mut after = None;
    let mut sign = Sign::take().await?;
    loop {
        let began = Instant::now();
        let posts = db::table(TABLE).filter(of_kind(Kind::Post));
        let posts = match after {
            Some(after) => posts.filter(col("id").gt(after)),
            None => posts,
        };
        let mut posts: BTreeSet<i64> = posts
            .order_by(col("id").asc())
            .limit(LOOKED_AT)
            .use_write_connection()
            .pluck::<i64>("id")
            .await?
            .into_iter()
            .collect();
        let Some(last) = posts.last() else {
            return sign.done().await;
        };
        after = Some(*last);
        for categorised in term::categorised(&posts, &[]).await? {
            posts.remove(&categorised);
        }
        let posts: Vec<i64> = posts.into_iter().collect();
        let mut began = began;
        for few in posts.chunks(AT_ONCE) {
            let (put, made) = actor::change(async |_| Box::pin(file(few)).await).await?;
            *filed += put;
            if let Some(made) = made {
                made.told("the application");
            }
            sign.give().await?;
            began = rested(began, rests).await?;
        }
        if posts.is_empty() {
            sign.give().await?;
            rested(began, rests).await?;
        }
    }
}

/// Rests for as long as the work since `began` took, where it `rests` at all, and says when the next
/// begins.
pub(crate) async fn rested(began: Instant, rests: bool) -> laravel::Result<Instant> {
    if rests {
        laravel::task::sleep(i64::try_from(began.elapsed().as_millis())?.milliseconds()).await;
        // Refused, as every new work is, once it is stopping.
        laravel::task::background(std::future::ready(Ok(())))?;
    }

    Ok(Instant::now())
}

/// Puts those of `posts` that still have no category under the default one, inside a transaction, and returns
/// how many they were, and that category where it had to be made. What it holds, and in which order, is what
/// a save of each holds: the posts, and then the category.
async fn file(posts: &[i64]) -> laravel::Result<(usize, Option<Made>)> {
    let mut posts: BTreeSet<i64> = rows_held_by_key(Kind::Post, posts.to_vec())
        .select(["id"])
        .pluck::<i64>("id")
        .await?
        .into_iter()
        .collect();
    for categorised in term::categorised(&posts, &[]).await? {
        posts.remove(&categorised);
    }
    if posts.is_empty() {
        return Ok((0, None));
    }
    let (default, made) = match filing::default_category().await? {
        Some(default) => (default, None),
        None => filing::make_default().await?,
    };
    let held = term::held(term::rows_by_key([default].into()).shared_lock()).await?;
    if held.get(&default) != Some(&TermKind::Category) {
        return Err(Again.into());
    }
    for post in &posts {
        Taggable::<Tag>::for_model(CARRIER, *post).attach(&[default]).await?;
    }

    Ok((posts.len(), made))
}

/// Puts every post that has no category under the default one, fifty at a time: posts from before there were
/// categories, and those a stopped application left when a category of many posts was deleted. It can be run
/// while the site is, and any number of times.
#[derive(clap::Parser)]
#[command(name = "content:file-posts")]
pub(crate) struct FilePosts;

impl Command for FilePosts {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let mut filed = 0;
        every_round(&mut filed, false).await?;
        match filed {
            0 => console.success("Every post has a category."),
            1 => console.success("1 post had no category, and is under the default one now."),
            posts => console.success(format!(
                "{posts} posts had no category, and are under the default one now."
            )),
        }

        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;

    #[test]
    fn one_goes_through_them_and_once_more_when_it_was_asked_meanwhile() {
        let rounds = Rounds::default();
        assert!(rounds.begin());
        assert!(!rounds.goes_on());
        assert!(rounds.begin());
        assert!(!rounds.begin());
        assert!(!rounds.begin());
        assert!(rounds.goes_on(), "twice asked is once more");
        assert!(!rounds.goes_on());
        assert!(rounds.begin(), "it has ended");
    }

    /// Has two threads at the same moment, for the `nth` time.
    fn meet(met: &AtomicU32, nth: u32) {
        met.fetch_add(1, Ordering::AcqRel);
        while met.load(Ordering::Acquire) < 2 * nth {
            std::hint::spin_loop();
        }
    }

    /// Whoever asks in the very moment another ends is told to do it, or that one goes on.
    #[test]
    fn nobody_is_told_that_one_runs_which_has_ended() {
        const PAIRS: u32 = 100_000;
        let (rounds, met) = (Rounds::default(), AtomicU32::new(0));
        let missed = std::thread::scope(|scope| {
            scope.spawn(|| {
                for pair in 0..PAIRS {
                    meet(&met, 2 * pair + 1);
                    rounds.goes_on();
                    meet(&met, 2 * pair + 2);
                }
            });

            (0..PAIRS)
                .filter(|pair| {
                    rounds.0.store(RUNNING, Ordering::Release);
                    meet(&met, 2 * pair + 1);
                    let does_it = rounds.begin();
                    meet(&met, 2 * pair + 2);

                    !does_it && rounds.0.load(Ordering::Acquire) == IDLE
                })
                .count()
        });
        assert_eq!(missed, 0);
    }
}

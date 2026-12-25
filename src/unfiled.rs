//! Posts without a category, put under the default one a few at a time.
//!
//! A deleted category may have been the only one of any number of posts, and Spatie's package files
//! one post a call. The deletion does it for a few itself (`terms::delete`). For more it would keep
//! what it holds, and everyone who waits for that with a connection in hand, for as long as they take:
//! so it leaves them, and they are filed here once it has ended. Until its turn comes such a post is
//! what a post from before there were categories is: under none, and given the default one when it is
//! saved. Nothing rests on every one of them being filed, so work that is cut short leaves nothing
//! wrong behind, and `content:file-posts` goes on with it.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use laravel::console::{Command, Console, clap};
use laravel::db::{self, Builder, col};
use laravel::time::ToSpan;
use spatie_tags::{Tag, Taggable};

use crate::actor::{self, Again};
use crate::bulk::rows_held_by_key;
use crate::entry::{Kind, TABLE, of_kind};
use crate::filing;
use crate::term::{self, CARRIER, TAGS, TermKind};

/// How many posts one change files. Whoever saves one of them meanwhile waits for that change, and for
/// no more than it.
pub(crate) const AT_ONCE: usize = 50;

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
        self.0
            .compare_exchange(IDLE, RUNNING, Ordering::AcqRel, Ordering::Acquire)
            .or_else(|_| {
                self.0
                    .compare_exchange(RUNNING, ONCE_MORE, Ordering::AcqRel, Ordering::Acquire)
            })
            == Ok(IDLE)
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
        "Content: posts of a deleted category are left without one; `content:file-posts` puts them under the default one"
    );
}

/// Goes through the posts without a category once, in the order of their keys, and adds to `filed` how many
/// it filed. One that `rests` gives the others as much time as it takes, and ends when the application is
/// told to stop: a stop waits for work like this, and a deployment for the stop.
async fn every_round(filed: &mut usize, rests: bool) -> laravel::Result<()> {
    let mut after = None;
    loop {
        let began = Instant::now();
        let posts = without_a_category();
        let posts = match after {
            Some(after) => posts.filter(col("content_entries.id").gt(after)),
            None => posts,
        };
        let posts: Vec<i64> = posts.limit(AT_ONCE as u64).pluck("content_entries.id").await?;
        let Some(last) = posts.last() else {
            return Ok(());
        };
        after = Some(*last);
        let posts = &posts;
        *filed += actor::change(async |_| Box::pin(file(posts)).await).await?;
        if rests {
            laravel::task::sleep(i64::try_from(began.elapsed().as_millis())?.milliseconds()).await;
            // Refused, as every new work is, once it is stopping.
            laravel::task::background(std::future::ready(Ok(())))?;
        }
    }
}

/// The posts that are under no category, by their keys.
fn without_a_category() -> Builder {
    let pivot = term::pivot();
    let category = pivot
        .of_entries()
        .join(TAGS, col("tags.id").eq(col(pivot.tag())))
        .filter(col(pivot.entry()).eq(col("content_entries.id")))
        .filter(col("tags.type").eq(TermKind::Category.name()));

    db::table(TABLE)
        .filter(of_kind(Kind::Post) & !db::exists(category))
        .order_by(col("content_entries.id").asc())
}

/// Puts those of `posts` that still have no category under the default one, inside a transaction. What it
/// holds, and in which order, is what a save of each holds: the posts, and then the category.
async fn file(posts: &[i64]) -> laravel::Result<usize> {
    rows_held_by_key(Kind::Post, posts.to_vec())
        .select(["id"])
        .pluck::<i64>("id")
        .await?;
    let posts: Vec<i64> = without_a_category()
        .filter(col("content_entries.id").is_in(posts.to_vec()))
        .pluck("content_entries.id")
        .await?;
    if posts.is_empty() {
        return Ok(0);
    }
    let default = match filing::default_category().await? {
        Some(default) => default,
        None => filing::make_default().await?.0,
    };
    let held = term::held(term::rows_by_key([default].into()).shared_lock()).await?;
    if held.get(&default) != Some(&TermKind::Category) {
        return Err(Again.into());
    }
    for post in &posts {
        Taggable::<Tag>::for_model(CARRIER, *post).attach(&[default]).await?;
    }

    Ok(posts.len())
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
}

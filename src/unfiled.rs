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
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use laravel::console::{Command, Console, clap};
use laravel::db::{self, Condition, Driver, col};
use laravel::time::ToSpan;
use otwdesign_admin::{BeginAgain, NotKnown, change_within};
use spatie_tags::{Tag, Taggable};

use crate::actor;
use crate::bulk::rows_held_by_key;
use crate::changes::{self, Change};
use crate::entry::{Kind, Loose, Status, TABLE, driver, of_kind};
use crate::filing::{self, LeftBehind, Made};
use crate::mending;
use crate::on_each;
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

/// Whether this copy of the application is writing down that something of the application's took a category away, in one
/// database.
#[derive(Debug, Default)]
pub(crate) struct Notes(Rounds);

/// How long, in seconds, one try to write it may take, how long it is until the next, and how many there are.
const NOTES_WITHIN: u16 = 5;
const NEXT_NOTE_AFTER: i64 = 10;
const NOTE_TRIES: usize = 6;

/// Writes down that posts may be left without a category, since something of the application's took one away. It is work
/// of its own, which the application doesn't wait for: one task writes it, once a second at most however many are taken
/// away, always after the last of them, and again where something was in its way.
pub(crate) async fn may_be_left() {
    let notes = match on_each::here::<Notes>().await {
        Ok(notes) => notes,
        Err(error) => return not_noted(&error),
    };
    if !notes.0.begin() {
        return;
    }
    let mut running = Running::of(&notes.0);
    let begun = laravel::task::background(async move {
        loop {
            if let Err(error) = is_noted().await {
                not_noted(&error);
            }
            if !running.goes_on() {
                return Ok(());
            }
            laravel::task::sleep(1.second()).await;
        }
    });
    // The application is about to stop, and starts nothing any more.
    if begun.is_err()
        && let Err(error) = note().await
    {
        not_noted(&error);
    }
}

async fn is_noted() -> laravel::Result<()> {
    let mut tried = 1;
    while let Err(error) = note().await {
        if tried == NOTE_TRIES {
            return Err(error);
        }
        tried += 1;
        for _ in 0..NEXT_NOTE_AFTER {
            laravel::task::sleep(1.second()).await;
            if is_stopping() {
                return Err(error);
            }
        }
    }

    Ok(())
}

async fn note() -> laravel::Result<()> {
    change_within(NOTES_WITHIN, async {
        hold_the_tree().await?;

        are_left().await
    })
    .await
}

fn not_noted(error: &laravel::Error) {
    tracing::error!(
        %error,
        connection = on_each::connection(),
        "Content: the application took a category away, and it couldn't be written down that posts may be left without \
         one: `content:file-posts` puts them under the default one"
    );
}

/// Whether the application begins no new work any more.
fn is_stopping() -> bool {
    laravel::task::background(std::future::ready(Ok(()))).is_err()
}

/// Whether posts that were left at `unfiled_at` are nobody's work any more.
fn is_left(unfiled_at: i64) -> bool {
    // A sign from ahead of now is from a clock that is: by more than a minute, it is nobody's either.
    now().abs_diff(unfiled_at) > NOBODY_WORKS_AFTER.unsigned_abs()
}

/// Has the posts that are left gone on with, if nobody works on them, by a screen that has read when that was beside the
/// categories. Without a category there is no row to read it beside, and it is asked for by itself: the one that was
/// deleted may have been the last. Says whether any are left that anybody knows of.
pub(crate) async fn go_on(read: Option<Option<i64>>) -> laravel::Result<bool> {
    let unfiled_at = match read {
        Some(unfiled_at) => unfiled_at,
        None => {
            let read = db::table(STATE)
                .filter(the_row())
                .value::<Option<i64>>("unfiled_at")
                .await?;

            read.flatten()
        }
    };
    if unfiled_at.is_some_and(is_left) {
        file_later().await;
    }

    Ok(unfiled_at.is_some())
}

/// When the log was told last that posts are without a category.
#[derive(Debug, Default)]
pub(crate) struct Said(mending::Said);

/// Says in the log that some posts have no category and nobody puts them under the default one, as a list has just seen:
/// once a minute at most. That is so where a query took the category away, or where the application was killed before it
/// was written down. Nothing files them by itself: while a backup is being put back it looks the same.
pub(crate) async fn are_without() -> laravel::Result<()> {
    if !term::tree().await?.1 && on_each::here::<Said>().await?.0.is_due() {
        tracing::warn!(
            connection = on_each::connection(),
            "Content: some posts have no category, and nothing is written down of why. `content:file-posts` puts them \
             under the default one. Where a backup is being put back, run it once that is through"
        );
    }

    Ok(())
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
        let last = db::table(STATE).filter(the_row()).use_write_connection();
        let last = looked(last.pluck::<Option<i64>>("unfiled_at")).await?;
        let last = last.into_iter().next().flatten();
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
            .update(db::values! { unfiled_at: new });
        let written = change_within(SIGNS_WITHIN, written).await?;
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

/// Whether this copy of the application is filing the posts of one database. One goes through them at a time, with one
/// session there, however many deletions ask for it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Rounds(Arc<AtomicU8>);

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
    rounds: Rounds,
    ended: bool,
}

impl Running {
    fn of(rounds: &Rounds) -> Self {
        Self {
            rounds: rounds.clone(),
            ended: false,
        }
    }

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
    let rounds = match on_each::here::<Rounds>().await {
        Ok(rounds) => rounds,
        Err(error) => return stopped(&error),
    };
    if !rounds.begin() {
        return;
    }
    let mut running = Running::of(&rounds);
    let begun = laravel::task::background(async move {
        let mut filed = Filed::default();
        let ended = loop {
            if let Err(error) = every_round(&mut filed, true).await {
                break Err(error);
            }
            if !running.goes_on() {
                break Ok(());
            }
        };
        tracing::info!(
            posts = %filed.posts,
            refused = %filed.refused,
            held = %filed.held,
            "Content: posts without a category were put under the default one"
        );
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
        connection = on_each::connection(),
        "Content: posts of a deleted category are left without one. They are gone on with when somebody next opens \
         the posts or the categories, in a minute at the earliest, or by `content:file-posts`"
    );
}

/// How long one look at the posts may take, in seconds. Nothing is held for it: the limit is there for a connection
/// that falls silent, which would keep this copy of the application from ever filing again.
const LOOKS_WITHIN: i64 = 30;
/// And how long a sign may, which waits for a deletion that holds the row.
const SIGNS_WITHIN: u16 = 10;

/// `look`, given up at its limit.
pub(crate) async fn looked<T>(look: impl Future<Output = laravel::Result<T>>) -> laravel::Result<T> {
    laravel::task::timeout(LOOKS_WITHIN.seconds(), look).await?
}

/// What a change that failed was refused for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// For what it asked: another may be let through, and this one won't be. A rule of the database's or a trigger of the
    /// application's says so, or a value that can't be read.
    OfThis,
    /// For what stands in its way now, or for a reason nobody here knows: something holds what it needs, the disk is full,
    /// a listener of the application's failed. The next may be let through, or none.
    ForNow,
    /// For whatever is asked: there is no database to ask, nobody knows what became of the change, or a new default
    /// category can't be made ([`LeftBehind`]).
    OfAnything,
}

impl Refusal {
    /// Only what is known to be the change's own is taken for that. What is taken for it is left for good, and a reason
    /// that is the server's, such as a full disk, would be every one's.
    pub(crate) fn of(error: &laravel::Error) -> Self {
        if error.is::<NotKnown>() || error.is::<LeftBehind>() {
            return Self::OfAnything;
        }
        match error.downcast_ref::<db::DatabaseError>() {
            Some(db::DatabaseError::Database(server)) if server.kind == db::ErrorKind::LostConnection => {
                Self::OfAnything
            }
            Some(db::DatabaseError::Database(server)) if is_its_own(server) => Self::OfThis,
            Some(db::DatabaseError::ColumnDecode { .. }) => Self::OfThis,
            Some(db::DatabaseError::Database(_)) | None => Self::ForNow,
            Some(_) => Self::OfAnything,
        }
    }
}

/// Whether the server refuses what was asked for what it is: a rule it holds rows to, a value it can't take, or an error
/// that a trigger raises.
fn is_its_own(server: &db::ServerError) -> bool {
    let code = server.code.as_deref().unwrap_or_default();
    if matches!(
        server.kind,
        db::ErrorKind::UniqueViolation
            | db::ErrorKind::ForeignKeyViolation
            | db::ErrorKind::CheckViolation
            | db::ErrorKind::NotNullViolation
    ) {
        return true;
    }
    match driver() {
        // A constraint, which a trigger's `raise` is too; what is too big; and a value of the wrong kind.
        Some(Driver::Sqlite) => code.parse::<i32>().is_ok_and(|code| matches!(code & 0xff, 18..=20)),
        // The class of the state: a value, a constraint, a view's rule, and what `raise` and `signal` say.
        _ => ["22", "23", "44"].iter().any(|class| code.starts_with(class)) || matches!(code, "P0001" | "45000"),
    }
}

/// What going through the posts has come to.
#[derive(Debug, Default)]
struct Filed {
    posts: usize,
    /// Those that are left without a category, and named in the log: refused by the database, or by a listener of
    /// the application's.
    refused: usize,
    /// Those that something else held for longer than a change waits, or that were refused for a reason that isn't
    /// theirs. They are gone on with later.
    held: usize,
}

/// After how many posts that are held, one after the other, the rest of the few beside them are left as well. Each is waited
/// for as long as a change may take.
const HELD_IN_A_ROW: usize = 5;
/// How many are left so before the rest waits for another time.
const HELD_AT_MOST: usize = 100;

impl Filed {
    /// Files `few`, which had no category a moment ago: in one change, or one by one where that is refused, so that a
    /// post that can't be filed keeps no other from it. It fails where going on is of no use: without a database, or
    /// where something holds post after post.
    async fn put(&mut self, few: &[i64], sign: &mut Sign) -> laravel::Result<()> {
        match filed_together(few).await {
            Ok(posts) => {
                self.posts += posts;
                return Ok(());
            }
            Err(error) if Refusal::of(&error) == Refusal::OfAnything => return Err(error),
            Err(_) => {}
        }
        let (mut refused, mut why, mut in_a_row, mut ended) = (Vec::new(), None, 0, Ok(()));
        let mut why_for_now = None;
        for (number, post) in few.iter().enumerate() {
            sign.give().await?;
            let error = match filed_together(&[*post]).await {
                Ok(posts) => {
                    self.posts += posts;
                    in_a_row = 0;
                    continue;
                }
                Err(error) => error,
            };
            match Refusal::of(&error) {
                Refusal::OfAnything => return Err(error),
                Refusal::OfThis => {
                    refused.push(*post);
                    (why, in_a_row) = (Some(error), 0);
                }
                Refusal::ForNow => {
                    self.held += 1;
                    in_a_row += 1;
                    if self.held >= HELD_AT_MOST {
                        ended = Err(error);
                        break;
                    }
                    why_for_now = Some(error);
                    if in_a_row == HELD_IN_A_ROW {
                        self.held += few.len() - number - 1;
                        break;
                    }
                }
            }
        }
        if let Some(why) = why_for_now {
            tracing::warn!(
                error = %why,
                "Content: some posts without a category couldn't be put under the default one for now. They are gone on \
                 with when somebody next opens the posts or the categories, in a minute at the earliest"
            );
        }
        if let Some(why) = why {
            self.refused += refused.len();
            // One line for all of them, however many a site has.
            tracing::error!(
                entries = ?refused,
                error = %why,
                "Content: posts without a category couldn't be put under the default one, and are left without. The reason \
                 is the last one's. `content:file-posts` tries them again, and so does whoever saves one"
            );
        }

        ended
    }
}

/// Files `posts` in a change of their own, and says how many had no category still.
async fn filed_together(posts: &[i64]) -> laravel::Result<usize> {
    let change = actor::change(None, async |_| Box::pin(file(posts)).await).await?;
    let (posts, _) = change.said(|(_, made), kept| {
        if let Some(made) = made {
            made.told("the application", kept);
        }
    })?;

    Ok(posts)
}

/// Goes through the posts once, in the order of their keys, puts those without a category under the default
/// one, and counts them in `filed`. One that `rests` gives the others as much time as it
/// takes, and ends when the application is told to stop: a stop waits for work like this, and a
/// deployment for the stop.
async fn every_round(filed: &mut Filed, rests: bool) -> laravel::Result<()> {
    let mut after = None;
    let held = filed.held;
    let mut sign = Sign::take().await?;
    loop {
        let mut began = Instant::now();
        let posts = db::table(TABLE).filter(of_kind(Kind::Post));
        let posts = match after {
            Some(after) => posts.filter(col("id").gt(after)),
            None => posts,
        };
        let posts = posts.order_by(col("id").asc()).limit(LOOKED_AT).use_write_connection();
        let mut posts: BTreeSet<i64> = looked(posts.pluck::<i64>("id")).await?.into_iter().collect();
        let Some(last) = posts.last() else {
            // Where somebody held one, what is written down stays, and whoever comes by later goes on with it.
            return if filed.held > held { Ok(()) } else { sign.done().await };
        };
        after = Some(*last);
        for categorised in looked(term::categorised(&posts, &[])).await? {
            posts.remove(&categorised);
        }
        let posts: Vec<i64> = posts.into_iter().collect();
        for few in posts.chunks(AT_ONCE) {
            filed.put(few, &mut sign).await?;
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
    #[derive(db::FromRow)]
    struct Post {
        id: i64,
        status: Loose<String>,
    }

    let held: Vec<Post> = rows_held_by_key(Kind::Post, posts.to_vec())
        .select(["id", "status"])
        .get()
        .await?;
    let mut posts: BTreeSet<i64> = held.iter().map(|post| post.id).collect();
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
    let is = term::held(term::rows_by_key([default].into()).shared_lock()).await?;
    if is.get(&default) != Some(&TermKind::Category) {
        return Err(BeginAgain.into());
    }
    for post in &posts {
        Taggable::<Tag>::for_model(CARRIER, *post).attach(&[default]).await?;
    }
    let published = held
        .iter()
        .any(|post| posts.contains(&post.id) && post.status.0 == Status::Publish.name());
    changes::terms_made(made.as_slice()).await?;
    changes::entries(Kind::Post, Change::Saved, posts.iter().copied(), published).await?;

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
        let mut filed = Filed::default();
        match every_round(&mut filed, false).await {
            Err(error) if error.is::<LeftBehind>() => {
                console.error(format!(
                    "There are posts without a category, and no default one to put them under: {error}. Then run this again."
                ));
                return Ok(1);
            }
            ended => ended?,
        }
        match (filed.posts, filed.refused + filed.held) {
            (0, 0) => console.success("Every post has a category."),
            (0, _) => {}
            (1, _) => console.success("1 post had no category, and is under the default one now."),
            (posts, _) => console.success(format!(
                "{posts} posts had no category, and are under the default one now."
            )),
        }
        if filed.held > 0 {
            console.error(format!(
                "Posts without a category that something else is changing: {}. Run this again in a moment.",
                filed.held
            ));
        }
        if filed.refused > 0 {
            console.error(format!(
                "Posts that couldn't be put under it: {}. The log says which and why.",
                filed.refused
            ));
        }

        Ok(u8::from(filed.refused + filed.held > 0))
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

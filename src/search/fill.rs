//! `content:search`: the words of every published entry, where the search doesn't have them or has others.
//!
//! A save writes the words of its entry. Three things leave one without them, or with words it doesn't say any more: it was
//! there before the search was switched on, a query of the application's wrote it past the model, or this package makes the
//! words of a text by other rules now. The command goes through all entries, the newest first, and writes what isn't right, a
//! few at a time and each few in a change of their own. So the site is used meanwhile, and a run that is cut short has done
//! what it has done: the next one goes on with the rest.

use std::time::Instant;

use laravel::console::{Command, Console, clap};
use laravel::db::{self, DatabaseError, Driver, ErrorKind, col};
use laravel::task::sleep;
use laravel::time::ToSpan;
use otwdesign_admin::{NotKnown, transaction_within};

use crate::entry::{Loose, Status, TABLE as ENTRIES, driver, has_status, of_kind};
use crate::kind::Kind;
use crate::registry::Registry;
use crate::unfiled::{Refusal, looked, rested};

use super::table::{self, AT_ONCE, Order, TABLE, Text, has_a_row};

/// How many entries one look at them reads the keys of. Nothing is held meanwhile.
const LOOKED_AT: u64 = 500;

/// How long, in seconds, one change of the command's may take, the wait for whoever holds one of its entries included.
const TAKES_WITHIN: u16 = 10;

/// How long emptying the table may take, in seconds.
const EMPTIES_WITHIN: u16 = 60;
/// So often it is tried. Each time waits two seconds at most for whoever uses the table, since whoever comes meanwhile waits
/// behind it, and between two tries those have their turn.
const TRIES: usize = 15;

/// The migration that makes the table comes with the search. Whoever ran `migrate` before that was switched on has none.
const NOT_MIGRATED: &str =
    "The search has a table of its own, and it isn't there yet. Run `migrate`, then this again. Nothing was changed.";

/// After how many entries, one after the other, that something is in the way of, the command ends: with a full disk the rest
/// would be no better off.
const IN_A_ROW: usize = 5;

/// Writes the words of every published entry for the search of visitors, where the search doesn't have them or has others.
///
/// Each save writes those of its entry, so this is for entries that were there before the search was switched on, for what a
/// query wrote past the model, and for a new version of this package that says so. It can be run while the site is, cut short,
/// and run any number of times: it writes what isn't right, the newest entries first, and says how many that were. It ends
/// with 1 where some are left.
#[derive(clap::Parser)]
#[command(name = "content:search")]
pub(crate) struct FillSearch {
    /// Empty the table first, which gives the disk back what it has grown by. Until the command is through, visitors find
    /// what is written again already, and nothing else.
    #[arg(long)]
    fresh: bool,
}

impl Command for FillSearch {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !db::default_connection()?.schema().has_table(TABLE).await? {
            console.error(NOT_MIGRATED);
            return Ok(1);
        }
        let searched: Vec<Kind> = laravel::resolve::<Registry>().await?.searched().collect();
        if self.fresh {
            empty().await?;
            console.info("The table of the search is empty. An entry is found again once its words are written.");
        }
        let (published, missing) = looked(how_many(&searched)).await?;
        console.info(match missing {
            0 => format!("Published entries: {published}. The search has words of each."),
            _ => format!("Published entries: {published}. The search has no words of {missing} of them."),
        });
        let mut progress = console.progress(published, "Reading entries")?;
        let mut filled = Filled::default();
        let ended = filled.every_entry(&searched, |entries| progress.advance(entries)).await;
        match &ended {
            Ok(()) => progress.finish("Every entry was read.")?,
            Err(_) => {
                progress.fail("It ended before every entry was read. Run it again, and it goes on with the rest.")?
            }
        }
        for (entries, said) in [
            (filled.missing, "had no words in the search, and have them now"),
            (
                filled.others,
                "said something else than the search knew, which is put right",
            ),
            (
                filled.gone,
                "were in it and are no longer there to be found, and were taken out",
            ),
        ] {
            if entries > 0 {
                console.success(format!("Entries that {said}: {entries}."));
            }
        }
        ended?;
        if filled.left > 0 {
            console.error(format!(
                "Entries whose words couldn't be written: {}. The log says which and why. Run this again once that is put right.",
                filled.left
            ));
        } else if filled.missing + filled.others + filled.gone == 0 {
            console.success("The search has the words of every published entry.");
        }

        Ok(u8::from(filled.left > 0))
    }
}

/// How many entries are published that the search finds, and of how many of those it has no words.
async fn how_many(searched: &[Kind]) -> laravel::Result<(u64, u64)> {
    #[derive(db::FromRow)]
    struct Counted {
        published: i64,
        known: i64,
    }

    let counted: Option<Counted> = with_their_rows()
        .filter(db::any(searched.iter().map(|kind| of_kind(*kind))) & has_status(Status::Publish))
        .select((
            col("*").count().alias("published"),
            col("content_search.entry_id").count().alias("known"),
        ))
        .first()
        .await?;

    Ok(counted.map_or((0, 0), |Counted { published, known }| {
        (published.unsigned_abs(), published.abs_diff(known))
    }))
}

/// All entries, each with its row in the table of the search where it has one.
fn with_their_rows() -> db::Builder {
    db::table(ENTRIES)
        .left_join(TABLE, col("content_search.entry_id").eq(col("content_entries.id")))
        .use_write_connection()
}

/// An entry, and what the search has of it.
#[derive(db::FromRow)]
struct Seen {
    id: i64,
    kind: Loose<String>,
    status: Loose<String>,
    made_of: Option<String>,
}

/// What the command did.
#[derive(Debug, Default)]
struct Filled {
    missing: usize,
    others: usize,
    gone: usize,
    /// Those whose words couldn't be written, each named in the log.
    left: usize,
    /// How many of the last ones something was in the way of.
    in_a_row: usize,
}

impl Filled {
    /// Goes through the entries once, the newest first, and tells `read` how many of those that are found it has read.
    async fn every_entry(&mut self, searched: &[Kind], mut read: impl FnMut(u64)) -> laravel::Result<()> {
        let mut before = None;
        loop {
            let entries = match before {
                Some(before) => with_their_rows().filter(col("content_entries.id").lt(before)),
                None => with_their_rows(),
            };
            let entries = entries
                .order_by(col("content_entries.id").desc())
                .limit(LOOKED_AT)
                .select([
                    col("content_entries.id").into(),
                    col("type").alias("kind"),
                    col("status").into(),
                    col("made_of").into(),
                ]);
            let entries: Vec<Seen> = looked(entries.get()).await?;
            let Some(last) = entries.last() else {
                return Ok(());
            };
            before = Some(last.id);
            let (found, others): (Vec<Seen>, Vec<Seen>) = entries
                .into_iter()
                .partition(|entry| has_a_row(&entry.status, &entry.kind, searched));
            let gone = others.iter().filter(|entry| entry.made_of.is_some());
            let gone: Vec<i64> = gone.map(|entry| entry.id).collect();
            for few in gone.chunks(AT_ONCE) {
                self.gone += self.write(few, searched).await?;
            }
            for few in found.chunks(AT_ONCE) {
                let began = Instant::now();
                let (known, missing): (Vec<&Seen>, Vec<&Seen>) = few.iter().partition(|entry| entry.made_of.is_some());
                let missing: Vec<i64> = missing.iter().map(|entry| entry.id).collect();
                self.missing += self.write(&missing, searched).await?;
                let others = looked(that_say_something_else(&known)).await?;
                self.others += self.write(&others, searched).await?;
                read(few.len() as u64);
                // One who writes is all that SQLite has room for: the others get as much time as this took.
                rested(began, driver() == Some(Driver::Sqlite)).await?;
            }
        }
    }

    /// Brings the rows of `few` in step with the entries, and says of how many. Those that are refused together are tried one
    /// by one, so that none keeps another from it.
    async fn write(&mut self, few: &[i64], searched: &[Kind]) -> laravel::Result<usize> {
        if few.is_empty() {
            return Ok(0);
        }
        match in_a_change(few, searched).await {
            Ok(()) => {
                self.in_a_row = 0;
                return Ok(few.len());
            }
            Err(error) if refused(&error) == Refusal::OfAnything => return Err(error),
            Err(_) => {}
        }
        let mut written = 0;
        for id in few {
            let Err(error) = in_a_change(&[*id], searched).await else {
                (written, self.in_a_row) = (written + 1, 0);
                continue;
            };
            self.left += 1;
            self.in_a_row = match refused(&error) {
                Refusal::OfThis => 0,
                Refusal::ForNow if self.in_a_row + 1 < IN_A_ROW => self.in_a_row + 1,
                Refusal::ForNow | Refusal::OfAnything => return Err(error),
            };
            tracing::error!(entry = id, %error, "Content: the words of an entry couldn't be written for the search");
        }

        Ok(written)
    }
}

/// What a change of the command's was refused for. One that nobody knows the end of is in the way for now alone: a small MySQL
/// server can take longer over a commit than a change may, and whoever looks at the entry again sees whether its words were kept.
fn refused(error: &laravel::Error) -> Refusal {
    if error.is::<NotKnown>() {
        Refusal::ForNow
    } else {
        Refusal::of(error)
    }
}

async fn in_a_change(ids: &[i64], searched: &[Kind]) -> laravel::Result<()> {
    transaction_within(TAKES_WITHIN, async |_| {
        table::write(ids, searched, Order::Falling).await
    })
    .await
}

/// Those of `known` that say something else than the search has of them. Nothing is held for the look: whoever writes one
/// reads it again.
async fn that_say_something_else(known: &[&Seen]) -> laravel::Result<Vec<i64>> {
    let ids: Vec<i64> = known.iter().map(|entry| entry.id).collect();
    if ids.is_empty() {
        return Ok(ids);
    }
    let texts: Vec<Text> = table::texts(&ids).use_write_connection().get().await?;
    let made_of = |id: i64| known.iter().find(|entry| entry.id == id)?.made_of.as_deref();

    Ok(texts
        .iter()
        .filter(|text| made_of(text.id) != Some(text.kept().checksum.as_str()))
        .map(|text| text.id)
        .collect())
}

/// Empties the table.
async fn empty() -> laravel::Result<()> {
    for _ in 1..TRIES {
        match transaction_within(EMPTIES_WITHIN, async |_| emptied().await).await {
            Err(error) if waited_in_vain(&error) => sleep(1.second()).await,
            ended => return ended,
        }
    }

    transaction_within(EMPTIES_WITHIN, async |_| emptied().await).await
}

/// A server gives the disk back what a table took when it is truncated, and not when its rows are deleted.
async fn emptied() -> laravel::Result<()> {
    let statements = match driver() {
        Some(Driver::Postgres) => ["set local lock_timeout = '2s'", "truncate table content_search"],
        // The end of the change sets this back.
        Some(Driver::MySql | Driver::MariaDb) => ["set session lock_wait_timeout = 2", "truncate table content_search"],
        // The words first, all in one: a row after the other would take them out by the trigger.
        _ => [
            "insert into content_search_words (content_search_words) values ('delete-all')",
            "delete from content_search",
        ],
    };
    for statement in statements {
        db::default_connection()?.query(statement).unprepared().await?;
    }

    Ok(())
}

/// Whether something used the table for longer than this waited.
fn waited_in_vain(error: &laravel::Error) -> bool {
    let Some(DatabaseError::Database(server)) = error.downcast_ref::<DatabaseError>() else {
        return false;
    };

    server.kind == ErrorKind::Busy || server.mysql_errno == Some(1205) || server.code.as_deref() == Some("55P03")
}

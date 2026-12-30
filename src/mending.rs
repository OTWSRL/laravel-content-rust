//! What this package keeps of categories and tags, made to fit the tags that are there.
//!
//! A tag that the application makes through a model this package hears of is given its row at once
//! (`filing::tag_made`). Three things leave one without, or with a row that says what the tag no longer is: a query of
//! the application's own, a model that nobody told this package about ([`listen`](crate::listen)), and a listener of
//! the application's that fails after the same change, before this package's turn. Such a tag has no address and isn't
//! offered, and `content:mend-tags` gives each its row. Until then one is given its row as soon as somebody saves it
//! on its screen, or types its name on a post.
//!
//! Nothing of this begins by itself. A backup that is being put back while the site runs looks the same for as long as
//! it takes, and rows made meanwhile would be in the way of those that are on their way back, with every address,
//! parent and description somebody wrote. The screens say in the log that some are without ([`are_without`]), and
//! whoever runs the site knows when it is time.
//!
//! What is left of a tag or an entry that is gone, or of a tag that is the application's own now, is counted by the
//! command and taken away by it only when it is told to (`--forget`), for the same reason. Where most of what there is
//! would go, that is what half a backup looks like, and it has to be told so as well (`--most`).

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use laravel::console::{Command, Console, clap};
use laravel::db::{self, Builder, Condition, col};
use otwdesign_admin::change_within;
use spatie_tags::{Tag, Taggable};

use crate::entry::{Loose, TABLE};
use crate::filing::{self, Beside, Heard};
use crate::on_each;
use crate::term::{self, TAGS, TERMS, TermKind};
use crate::unfiled::{Refusal, looked};

/// How many tags one look at them reads. Nothing is held meanwhile.
const LOOKED_AT: u64 = 500;

/// How long, in seconds, one change of the command's may take.
const TAKES_WITHIN: u16 = 5;

/// How often the log is told that something is without what it should have.
const SAID_EVERY: Duration = Duration::from_secs(60);

/// When it was told last.
#[derive(Debug, Default)]
pub(crate) struct Said(Mutex<Option<Instant>>);

impl Said {
    /// Whether it is time to say it, which it then is said.
    pub(crate) fn is_due(&self) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_due = last.is_none_or(|last| last.elapsed() >= SAID_EVERY);
        if is_due {
            *last = Some(Instant::now());
        }

        is_due
    }
}

/// Says in the log that some categories or tags are without a row of this package's that is right for them, as a screen
/// has just seen: once a minute at most.
pub(crate) async fn are_without() -> laravel::Result<()> {
    if on_each::here::<Said>().await?.is_due() {
        tracing::warn!(
            connection = on_each::connection(),
            "Content: some categories or tags were made or changed by something this package doesn't hear of, and have \
             no address or aren't found by their names. `content:mend-tags` gives them what they lack. Where a backup is \
             being put back, run it once that is through"
        );
    }

    Ok(())
}

/// What the command did.
#[derive(Debug, Default)]
struct Mended {
    /// The tags whose row was written.
    tags: usize,
    /// Those the database refused, each with a line in the log.
    left: usize,
    /// How many of the last ones it refused for a reason that isn't theirs.
    in_a_row: usize,
}

/// After how many of those, one after the other, the command ends: each may have been waited for as long as a change
/// takes, and with a full disk or a table that something holds the rest would be no better off.
const IN_A_ROW: usize = 5;

/// What is left of what is gone.
#[derive(Debug, Default)]
struct Remains {
    /// The tags that are gone, or are of a type of the application's own, and that this package keeps something of: a
    /// row, or that a category is under it.
    rows: Vec<i64>,
    /// The entries with links to categories and tags where one of the two is gone.
    entries: Vec<i64>,
    /// Whether these are most of the rows, or most of what entries carry.
    are_most: bool,
}

impl Mended {
    /// Goes through every category and tag, and gives each the row that is right for it.
    async fn every_tag(&mut self) -> laravel::Result<()> {
        let locale = term::locale();
        let mut after = i64::MIN;
        loop {
            let tags = Beside::of(db::table(TAGS)).filter(is_ours() & col("tags.id").gt(after));
            let tags: Vec<Beside> = looked(page_of(tags, "tags.id").get()).await?;
            let Some(last) = tags.last() else {
                return Ok(());
            };
            after = last.id;
            for tag in tags.iter().filter(|tag| !tag.fits(&locale)) {
                let fitted = filing::fit_now(tag.id, Heard::Changed).await;
                if self.made(fitted, |error| filing::not_fitted(tag.id, error))?.is_some() {
                    self.tags += 1;
                }
            }
        }
    }

    /// What a change of the command's made, or nothing where the database refused it, which is said. It is an error
    /// where going on is of no use: without a database, or where one after another is refused for what isn't its own.
    fn made<T>(&mut self, made: laravel::Result<T>, say: impl Fn(&laravel::Error)) -> laravel::Result<Option<T>> {
        let error = match made {
            Ok(made) => {
                self.in_a_row = 0;
                return Ok(Some(made));
            }
            Err(error) => error,
        };
        match Refusal::of(&error) {
            Refusal::OfAnything => return Err(error),
            Refusal::OfThis => self.in_a_row = 0,
            Refusal::ForNow => self.in_a_row += 1,
        }
        if self.in_a_row == IN_A_ROW {
            return Err(error);
        }
        self.left += 1;
        say(&error);

        Ok(None)
    }

    /// Takes away `remains`, each looked at again behind what holds it as it is, and says how many tags' and entries'
    /// that was.
    async fn forget(&mut self, remains: &Remains) -> laravel::Result<(usize, usize)> {
        let (mut rows, mut entries) = (0, 0);
        for tag in &remains.rows {
            let taken = self.made(forget_tag(*tag).await, |error| {
                tracing::error!(
                    term = %tag,
                    %error,
                    "Content: what is left of a category or a tag that is gone couldn't be taken away"
                );
            })?;
            rows += usize::from(taken == Some(true));
        }
        for entry in &remains.entries {
            let taken = change_within(TAKES_WITHIN, forget_links(*entry)).await;
            let taken = self.made(taken, |error| {
                tracing::error!(
                    %entry,
                    %error,
                    "Content: the links of an entry to categories and tags where one of the two is gone couldn't be taken away"
                );
            })?;
            entries += usize::from(taken == Some(true));
        }

        Ok((rows, entries))
    }
}

impl Remains {
    async fn find() -> laravel::Result<Self> {
        let (mut rows, entries) = (rows_without_a_tag().await?, entries_with_gone_links().await?);
        rows.extend(parents_without_a_row().await?);
        let most = async |gone: Builder, all: Builder| -> laravel::Result<bool> {
            Ok(looked(gone.count()).await? * 2 > looked(all.count()).await?)
        };
        let are_most = !rows.is_empty() && most(gone_rows(), db::table(TERMS)).await?
            || !entries.is_empty() && most(gone_links(), term::pivot().of_entries()).await?;

        Ok(Self {
            rows,
            entries,
            are_most,
        })
    }

    fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.entries.is_empty()
    }

    /// How many there are, in words.
    fn said(&self) -> String {
        let (rows, entries) = (self.rows.len(), self.entries.len());
        let of_tags = format!(
            "what this package keeps of {rows} categories and tags that are gone or have a type of the application's own"
        );
        let of_entries = format!("the links of {entries} entries to categories and tags where one of the two is gone");
        match (rows, entries) {
            (_, 0) => of_tags,
            (0, _) => of_entries,
            _ => format!("{of_tags}, and {of_entries}"),
        }
    }
}

/// Whether a tag is one of this package's.
fn is_ours() -> Condition {
    term::is_a(TermKind::Category) | term::is_a(TermKind::Tag)
}

/// The rows beside a tag that is gone or isn't one of this package's.
fn gone_rows() -> Builder {
    db::table(TERMS)
        .left_join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("tags.type").is_null() | !is_ours())
}

/// The links of entries to categories and tags where one of the two is gone.
fn gone_links() -> Builder {
    let pivot = term::pivot();

    pivot
        .of_entries()
        .left_join(TABLE, col("content_entries.id").eq(col(pivot.entry())))
        .left_join(TAGS, col("tags.id").eq(col(pivot.tag())))
        .filter(col("content_entries.id").is_null() | col("tags.id").is_null())
}

/// The keys of those rows.
async fn rows_without_a_tag() -> laravel::Result<Vec<i64>> {
    let (mut found, mut after) = (Vec::new(), i64::MIN);
    loop {
        let rows = gone_rows().filter(col("content_terms.tag_id").gt(after));
        let rows: Vec<i64> = looked(page_of(rows, "content_terms.tag_id").pluck("content_terms.tag_id")).await?;
        let Some(last) = rows.last() else {
            return Ok(found);
        };
        after = *last;
        found.extend(rows);
    }
}

/// The keys that categories say they are under, and that have no row. The next category with that number would have them
/// under it.
async fn parents_without_a_row() -> laravel::Result<Vec<i64>> {
    let theirs = db::table(TERMS).select(["tag_id"]);
    let gone = col("parent_id").is_not_null() & col("parent_id").is_not_in(theirs);
    let gone = db::table(TERMS)
        .filter(gone)
        .select(["parent_id"])
        .distinct()
        .order_by(col("parent_id").asc());

    looked(gone.pluck::<i64>("parent_id")).await
}

/// The keys of the entries that have such links.
async fn entries_with_gone_links() -> laravel::Result<Vec<i64>> {
    #[derive(db::FromRow)]
    struct Gone {
        entry: Loose<i64>,
    }

    let pivot = term::pivot();
    let (mut found, mut after) = (Vec::new(), i64::MIN);
    loop {
        let links = gone_links()
            .filter(col(pivot.entry()).gt(after))
            .select([col(pivot.entry()).alias("entry")])
            .distinct();
        let gone: Vec<Gone> = looked(page_of(links, &pivot.entry()).get()).await?;
        let Some(last) = gone.last() else {
            return Ok(found);
        };
        after = last.entry.0;
        found.extend(gone.into_iter().map(|gone| gone.entry.0));
    }
}

/// How many links of what isn't an entry one change takes away.
const LINKS_AT_ONCE: u64 = 200;

/// Takes away what is left of the tag `id`, and says whether there was anything.
async fn forget_tag(id: i64) -> laravel::Result<bool> {
    // What the application tagged with it itself, a few at a time. Entries are gone through by themselves.
    while change_within(TAKES_WITHIN, forget_records(id)).await? {}

    change_within(TAKES_WITHIN, forget_row(id)).await
}

/// Takes the tag `id` off some of what the application put it on, inside a change, where there is no such tag any more:
/// the next that is given its number would be on them. Says whether there may be more.
async fn forget_records(id: i64) -> laravel::Result<bool> {
    #[derive(db::FromRow)]
    struct Record {
        carrier: String,
        id: i64,
    }

    let is_there = db::table(TAGS).filter(col("id").eq(id)).shared_lock();
    if !is_there.pluck::<i64>("id").await?.is_empty() {
        return Ok(false);
    }
    let pivot = term::pivot();
    let carry_it = col(pivot.tag()).eq(id) & col(pivot.carrier()).ne(term::CARRIER);
    let records: Vec<Record> = pivot
        .of_anything()
        .filter(carry_it)
        .select([col(pivot.carrier()).alias("carrier"), col(pivot.entry()).alias("id")])
        .limit(LINKS_AT_ONCE)
        .get()
        .await?;
    let mut taken = 0;
    for record in &records {
        taken += Taggable::<Tag>::for_model(&record.carrier, record.id)
            .detach(&[id])
            .await?;
    }

    Ok(taken > 0)
}

/// Takes away the row beside the tag `id`, inside a change, unless that is one of this package's by now. What was under
/// it is under nothing then, and not under the next that is given its number.
async fn forget_row(id: i64) -> laravel::Result<bool> {
    let is_one = !term::held(term::rows_by_key([id].into()).shared_lock())
        .await?
        .is_empty();
    if is_one {
        return Ok(false);
    }

    let under = db::table(TERMS).filter(col("parent_id").eq(id));
    let under = under.update(db::values! { parent_id: None::<i64> }).await?;

    Ok(under + db::table(TERMS).filter(col("tag_id").eq(id)).delete().await? > 0)
}

/// Takes what the entry `id` carries off it, inside a change: all of it, or what is gone alone where the entry is there
/// by now.
async fn forget_links(id: i64) -> laravel::Result<bool> {
    let is_there = db::table(TABLE)
        .filter(col("id").eq(id))
        .shared_lock()
        .select(["id"])
        .pluck::<i64>("id")
        .await?;
    let taken = if is_there.is_empty() {
        filing::take_all_off(id).await?
    } else {
        filing::take_the_gone_off(id).await?
    };

    Ok(taken > 0)
}

fn page_of(query: Builder, key: &str) -> Builder {
    query.order_by(col(key).asc()).limit(LOOKED_AT)
}

/// Gives every category and tag that something else made or changed its address, and has it found by its name. It
/// takes nothing away, and says what is left of those that are gone. It can be run while the site is, and any number
/// of times, but not while a backup is being put back: rows made meanwhile would be in the way of the backup's.
#[derive(clap::Parser)]
#[command(name = "content:mend-tags")]
pub(crate) struct MendTags {
    /// Take away what is left of categories, tags and entries that are gone. It can't be brought back, and a backup
    /// that isn't put back whole looks the same.
    #[arg(long)]
    forget: bool,

    /// Take it away also where it is most of what there is, as half a backup would have it.
    #[arg(long, requires = "forget")]
    most: bool,
}

impl Command for MendTags {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let mut mended = Mended::default();
        mended.every_tag().await?;
        match mended.tags {
            // What was refused is said below.
            0 if mended.left > 0 => {}
            0 => console.success("Every category and tag is found by its name."),
            1 => console.success("1 category or tag had changed, and is found by its name now."),
            tags => console.success(format!(
                "{tags} categories and tags had changed, and are found by their names now."
            )),
        }
        let remains = Remains::find().await?;
        if !remains.is_empty() {
            let said = remains.said();
            if !self.forget {
                console.info(format!(
                    "There is still {said}. Nothing of it was taken away. Where no backup is being put back, \
                     `content:mend-tags --forget` takes it away for good."
                ));
            } else if remains.are_most && !self.most {
                console.error(format!(
                    "There is still {said}. That is most of what there is, as it is where a backup is put back by half. \
                     Nothing was taken away. If they are gone for good, `content:mend-tags --forget --most` does it."
                ));
                return Ok(1);
            } else {
                let (rows, entries) = mended.forget(&remains).await?;
                console.success(format!(
                    "Taken away: what was left of {rows} categories and tags, and such links of {entries} entries."
                ));
            }
        }
        if mended.left > 0 {
            console.error(format!(
                "The database refused {} of them. The log says which and why.",
                mended.left
            ));
            return Ok(1);
        }

        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_is_told_once_a_minute() {
        let said = Said::default();
        assert!(said.is_due());
        assert!(!said.is_due(), "it was told a moment ago");
        *said.0.lock().unwrap() = Some(Instant::now().checked_sub(SAID_EVERY).unwrap());
        assert!(said.is_due());
    }
}

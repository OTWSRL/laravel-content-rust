//! What this package keeps of categories and tags, made to fit the tags that are there.
//!
//! A tag that the application makes through a model this package hears of is given its row at once
//! (`filing::tag_made`). Three things leave one without, or with a row that says what the tag no longer is: a query of the
//! application's own, a model that nobody told this package about ([`listen`](crate::listen)), and a listener of the
//! application's that fails after the same change, before this package's turn. Such a tag isn't found by its name, and
//! a second one of that name is made as soon as somebody types it. So whoever opens the tags or the
//! categories, whose screens read all of them, has them mended when they see one ([`mend_later`]), and
//! `content:mend-tags` does it at any time.
//!
//! What is left of a tag or an entry that isn't there is taken away by the command alone. A backup that is being put back
//! while the site runs looks the same for as long as it takes, and with those rows would go every address, parent
//! and description somebody wrote.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use laravel::console::{Command, Console, clap};
use laravel::db::{self, Builder, col};
use spatie_tags::{Tag, Taggable};

use crate::entry::{Loose, TABLE};
use crate::filing::{self, Beside};
use crate::term::{self, CARRIER, TAGS, TERMS, TermKind};
use crate::unfiled::{self, looked};

/// How many tags one look at them reads. Nothing is held meanwhile.
const LOOKED_AT: u64 = 500;

/// How long after one mending the next may begin, so that a row the database refuses to have written isn't
/// tried at every page that is opened.
const NOT_BEFORE: Duration = Duration::from_secs(60);

/// Whether this copy of the application is mending, and when it last did.
#[derive(Debug, Default)]
pub(crate) struct Mending(Mutex<Last>);

#[derive(Debug, Default, Clone, Copy)]
enum Last {
    #[default]
    Never,
    Runs,
    Ended(Instant),
}

impl Mending {
    /// Whether whoever asks is the one to do it.
    fn begin(&self) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let may = match *last {
            Last::Never => true,
            Last::Runs => false,
            Last::Ended(at) => at.elapsed() >= NOT_BEFORE,
        };
        if may {
            *last = Last::Runs;
        }

        may
    }

    fn ended(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Last::Ended(Instant::now());
    }
}

/// The one that mends. However it ends, the next may begin after a while.
struct Runs(laravel::container::Inject<Mending>);

impl Drop for Runs {
    fn drop(&mut self) {
        self.0.ended();
    }
}

/// Mends every tag, as work of its own, where nobody does it already and nobody has a moment ago. What goes wrong is
/// said in the log: whoever opened the screen sees what is there.
pub(crate) async fn mend_later() {
    let mending = match laravel::resolve::<Mending>().await {
        Ok(mending) => mending,
        Err(error) => return stopped(&error),
    };
    if !mending.begin() {
        return;
    }
    let runs = Runs(mending);
    let begun = laravel::task::background(async move {
        let _runs = runs;
        let mut mended = Mended::default();
        if let Err(error) = mended.those_that_are_there(true).await {
            stopped(&error);
        }
        if mended.tags > 0 {
            tracing::info!(
                tags = %mended.tags,
                "Content: what this package keeps of categories and tags was made to fit them"
            );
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
        "Content: categories and tags that something else changed aren't all found by their names. That is gone on with \
         when somebody next opens them, in a minute at the earliest, or by `content:mend-tags`"
    );
}

/// What was mended.
#[derive(Debug, Default)]
struct Mended {
    /// The tags whose row was written or taken away.
    tags: usize,
    /// The deleted entries whose tags were taken off them.
    entries: usize,
    /// Those the database refused, each with a line in the log.
    left: usize,
}

impl Mended {
    /// Goes through every tag, and every row beside one that is none of this package's any more. One that `rests` gives the
    /// others as much time as it takes, and ends when the application is told to stop.
    async fn those_that_are_there(&mut self, rests: bool) -> laravel::Result<()> {
        self.tags_without_theirs(rests).await?;

        self.rows_of(col("tags.id").is_not_null(), rests).await
    }

    /// Takes away what is left of the tags and the entries that are gone.
    async fn those_that_are_gone(&mut self) -> laravel::Result<()> {
        self.rows_of(col("tags.id").is_null(), false).await?;

        self.links_without_an_entry().await
    }

    async fn tags_without_theirs(&mut self, rests: bool) -> laravel::Result<()> {
        let locale = term::locale();
        let mut after = i64::MIN;
        loop {
            let began = Instant::now();
            let tags = Beside::of(db::table(TAGS))
                .filter((term::is_a(TermKind::Category) | term::is_a(TermKind::Tag)) & col("tags.id").gt(after));
            let tags: Vec<Beside> = looked(page_of(tags, "tags.id").get()).await?;
            let Some(last) = tags.last() else {
                return Ok(());
            };
            after = last.id;
            for tag in tags.iter().filter(|tag| !tag.fits(&locale)) {
                self.fit(tag.id).await?;
            }
            unfiled::rested(began, rests).await?;
        }
    }

    /// The rows beside a tag that isn't one of this package's, of those `which`.
    async fn rows_of(&mut self, which: db::Condition, rests: bool) -> laravel::Result<()> {
        let mut after = i64::MIN;
        loop {
            let began = Instant::now();
            let ours = term::is_a(TermKind::Category) | term::is_a(TermKind::Tag);
            let rows = db::table(TERMS)
                .left_join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
                .filter((col("tags.type").is_null() | !ours) & which.clone() & col("content_terms.tag_id").gt(after));
            let rows: Vec<i64> = looked(page_of(rows, "content_terms.tag_id").pluck("content_terms.tag_id")).await?;
            let Some(last) = rows.last() else {
                return Ok(());
            };
            after = *last;
            for tag in rows {
                self.fit(tag).await?;
            }
            unfiled::rested(began, rests).await?;
        }
    }

    /// An entry's key is never another's, so what a deleted one left is nobody's.
    async fn links_without_an_entry(&mut self) -> laravel::Result<()> {
        #[derive(db::FromRow)]
        struct Gone {
            entry: Loose<i64>,
        }

        let pivot = term::pivot();
        let mut after = i64::MIN;
        loop {
            let links = pivot
                .of_entries()
                .left_join(TABLE, col("content_entries.id").eq(col(pivot.entry())))
                .filter(col("content_entries.id").is_null() & col(pivot.entry()).gt(after))
                .select([col(pivot.entry()).alias("entry")])
                .distinct();
            let gone: Vec<Gone> = looked(page_of(links, &pivot.entry()).get()).await?;
            let Some(last) = gone.last() else {
                return Ok(());
            };
            after = last.entry.0;
            for gone in gone {
                let entry = gone.entry.0;
                let taken = otwdesign_admin::change_within(5, async move {
                    Taggable::<Tag>::for_model(CARRIER, entry).detach_all().await
                });
                match taken.await {
                    Ok(_) => self.entries += 1,
                    Err(error) if unfiled::Refusal::of(&error) == unfiled::Refusal::OfAnything => return Err(error),
                    Err(error) => {
                        self.left += 1;
                        tracing::error!(
                            entry = %entry,
                            error = %error,
                            "Content: the categories and tags of a deleted entry couldn't be taken off it"
                        );
                    }
                }
            }
        }
    }

    async fn fit(&mut self, tag: i64) -> laravel::Result<()> {
        match filing::fit_now(tag).await {
            Ok(()) => self.tags += 1,
            Err(error) if unfiled::Refusal::of(&error) == unfiled::Refusal::OfAnything => return Err(error),
            Err(error) => {
                self.left += 1;
                filing::not_fitted(tag, &error);
            }
        }

        Ok(())
    }
}

fn page_of(query: Builder, key: &str) -> Builder {
    query.order_by(col(key).asc()).limit(LOOKED_AT)
}

/// Makes what this package keeps of categories and tags fit the ones that are there: those that a query wrote, that a
/// model of the application's own made, or that weren't come to because a listener failed. It can be run while
/// the site is, and any number of times.
#[derive(clap::Parser)]
#[command(name = "content:mend-tags")]
pub(crate) struct MendTags;

impl Command for MendTags {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let mut mended = Mended::default();
        mended.those_that_are_there(false).await?;
        mended.those_that_are_gone().await?;
        match mended.tags {
            0 => console.success("Every category and tag is found by its name."),
            1 => console.success("1 category or tag had changed, and is found by its name now."),
            tags => console.success(format!(
                "{tags} categories and tags had changed, and are found by their names now."
            )),
        }
        if mended.entries > 0 {
            console.success(format!(
                "Entries that are deleted and had tags still: {}. They have none now.",
                mended.entries
            ));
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
    fn one_mends_at_a_time_and_not_again_at_once() {
        let mending = Mending::default();
        assert!(mending.begin());
        assert!(!mending.begin(), "one runs");
        mending.ended();
        assert!(!mending.begin(), "one has just ended");
        *mending.0.lock().unwrap() = Last::Ended(Instant::now().checked_sub(NOT_BEFORE).unwrap());
        assert!(mending.begin());
    }
}

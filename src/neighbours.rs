//! The entry before one and the entry after it, among those a list has.

use std::collections::BTreeMap;

use laravel::db::{self, Builder, Driver, FromRow, Row, col};
use serde::Serialize;

use crate::brief::{Brief, in_brief};
use crate::entry::{Entry, Narrowed, Published, TABLE, driver, earliest, latest, public_by_its_date, public_now};
use crate::reading::{carriers, carries_one};
use crate::term;

/// A category or a tag that no more entries than these carry has its neighbours found among them, by their keys.
const FEW: usize = 100;

/// The entries on both sides of one, as [`Published::next_to`] finds them: what a post's page links to at its foot.
/// Each is `None` where there is none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Neighbours {
    /// The one published last before it.
    pub older: Option<Brief>,
    /// The one published next after it.
    pub newer: Option<Brief>,
}

impl Published {
    /// The entry before `entry` and the one after it, in the order of this list.
    ///
    /// ```ignore
    /// let beside = published(Kind::Post).next_to(&post).await?;
    /// if let Some(older) = &beside.older {
    ///     // older.title, older.public_slug
    /// }
    /// // Within the category the reader came from.
    /// let beside = published(Kind::Post).in_category("news").next_to(&post).await?;
    /// ```
    ///
    /// They are looked for from its date on, among what is public now: `entry` itself needn't be. So a preview has them
    /// too, and an entry that was withdrawn since it was read has those between which it stood. Of entries published in
    /// the same second, the one that was added first is the older one.
    ///
    /// It is one statement, and goes to the place in the list as quickly as to an entry by its key, however many there
    /// are. In a category or with a tag it is two. A [`limit`](Self::limit) or an [`offset`](Self::offset) of the list
    /// means nothing here.
    ///
    /// # Errors
    ///
    /// Returns the database's error when a query fails.
    pub async fn next_to(self, entry: &Entry) -> laravel::Result<Neighbours> {
        match self.few().await? {
            Some(few) => self.among(few, entry).await,
            None => self.on_both_sides(entry).await,
        }
    }

    /// The keys of all that the categories and tags of this list have, where they are few: none for a category that isn't
    /// there. By the dates a server would pass over every entry that isn't under it, from here to the nearest that is.
    async fn few(&self) -> laravel::Result<Option<Vec<i64>>> {
        let entry = term::pivot().entry();
        let links = self
            .narrowed
            .iter()
            .filter_map(|narrowed| match narrowed {
                Narrowed::By(_) => None,
                Narrowed::Under(terms) => Some(carriers(terms.clone())),
            })
            .reduce(|links, others| links.filter(col(&*entry).is_in(others)));
        let Some(links) = links else {
            return Ok(None);
        };
        let few: Vec<(i64,)> = links.limit(FEW as u64 + 1).get().await?;

        Ok((few.len() <= FEW).then(|| few.into_iter().map(|(key,)| key).collect()))
    }

    /// The neighbours of `entry` among those with these keys.
    async fn among(self, keys: Vec<i64>, entry: &Entry) -> laravel::Result<Neighbours> {
        if keys.is_empty() {
            return Ok(Neighbours::default());
        }
        let by_their_keys = if driver() == Some(Driver::Sqlite) {
            // Without statistics it would take an index that every post is in for the shorter way.
            db::table(db::raw!("content_entries not indexed"))
        } else {
            db::table(TABLE)
        };
        let mut found = by_their_keys
            .filter(public_now(self.kind, self.now))
            .filter(Entry::id.is_in(keys))
            .filter(Entry::id.ne(entry.id));
        for narrowed in self.narrowed {
            if let Narrowed::By(condition) = narrowed {
                found = found.filter(condition);
            }
        }
        let found: Vec<Brief> = in_brief(found).get().await?;
        let place = |brief: &Brief| (brief.published_at, brief.id);
        let (newer, older): (Vec<_>, Vec<_>) = found
            .into_iter()
            .partition(|brief| place(brief) > (entry.published_at, entry.id));

        Ok(Neighbours {
            older: older.into_iter().max_by_key(place),
            newer: newer.into_iter().min_by_key(place),
        })
    }

    /// The neighbours of `entry` by the dates.
    ///
    /// Each is looked for twice in the one statement: in the same second by the key, and beyond it. Beyond it the
    /// nearest moment comes first, by the index alone, and then what was published at it. Asked for by date and key at
    /// once, a server puts a whole second in order, and PostgreSQL before 13 all there is.
    async fn on_both_sides(self, entry: &Entry) -> laravel::Result<Neighbours> {
        let (now, id) = (self.now, entry.id);
        let at = entry.published_at.clamp(earliest(), latest());
        let date = Entry::published_at;
        let due = date.le(now);
        // The mark keeps SQLite from compiling the statement anew at each run, as it does for a bare value here.
        let the_same = if driver() == Some(Driver::Sqlite) {
            col("content_entries.published_at").eq(db::raw!("+{at}"))
        } else {
            date.eq(at)
        };
        let here = || self.but(entry).filter(the_same.clone() & due.clone());
        let at_the = |moment: Builder| {
            self.but(entry).filter(
                col("content_entries.published_at").eq(moment.select(["content_entries.published_at"]).limit(1)),
            )
        };
        let earlier = if at <= now { date.lt(at) } else { due.clone() };
        let earlier = self.but(entry).filter(earlier).order_by(date.desc());
        let later = self.but(entry).filter(date.gt(at) & due.clone()).order_by(date.asc());
        let found: Vec<Found> = db::union_all(
            [
                (OLDER_HERE, here().filter(Entry::id.lt(id)).order_by(Entry::id.desc())),
                (OLDER, at_the(earlier).order_by(Entry::id.desc())),
                (NEWER_HERE, here().filter(Entry::id.gt(id)).order_by(Entry::id.asc())),
                (NEWER, at_the(later).order_by(Entry::id.asc())),
            ]
            .map(|(side, entries)| {
                in_brief(entries)
                    .add_select([db::raw!("{side}").alias("side")])
                    .limit(1)
            }),
        )
        .get()
        .await?;
        let mut found: BTreeMap<String, Brief> = found.into_iter().map(|found| (found.side, found.brief)).collect();
        let mut first = |here: &str, beyond: &str| found.remove(here).or_else(|| found.remove(beyond));

        Ok(Neighbours {
            older: first(OLDER_HERE, OLDER),
            newer: first(NEWER_HERE, NEWER),
        })
    }

    /// What this list has besides `entry`, without a date of its own.
    fn but(&self, entry: &Entry) -> Builder {
        let mut others = if matches!(driver(), Some(Driver::MySql | Driver::MariaDb)) {
            // Left to itself, MySQL reads from the newest entry down to the place.
            db::table(db::raw!(
                "content_entries force index (content_entries_type_status_published_at_index)"
            ))
        } else {
            db::table(TABLE)
        };
        others = others
            .filter(public_by_its_date(self.kind))
            .filter(Entry::id.ne(entry.id));
        for narrowed in self.narrowed.clone() {
            others = others.filter(match narrowed {
                Narrowed::By(condition) => condition,
                Narrowed::Under(terms) => carries_one(terms),
            });
        }

        others
    }
}

/// Where in the one statement a neighbour was found.
const OLDER_HERE: &str = "older, in the same second";
const OLDER: &str = "older";
const NEWER_HERE: &str = "newer, in the same second";
const NEWER: &str = "newer";

struct Found {
    side: String,
    brief: Brief,
}

impl FromRow for Found {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            side: row.try_get("side")?,
            brief: Brief::from_row(row)?,
        })
    }
}

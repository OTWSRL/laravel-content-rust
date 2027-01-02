//! The statements of a search, as each database answers them quickest.
//!
//! Each finds the entries by their words first and reads those alone, by their keys. Who is public is asked of them there and
//! counted there, by the conditions that the whole package goes by. So a number says nothing of an entry that nobody may
//! see, and a planned one is found from its time on.

use laravel::db::{self, AssertSqlSafe, Builder, Condition, Driver, IntoExpr, Raw, col};
use laravel::time::Timestamp;

use crate::brief::{Brief, in_brief};
use crate::entry::{TABLE, Words};
use crate::few::those_of;
use crate::kind::Kind;
use crate::path::all_above_are_public;

use super::places::Time;
use super::question::{Asks, Question};

/// An entry that was found, and how many there are in all.
#[derive(db::FromRow)]
pub(super) struct Found {
    pub(super) id: i64,
    pub(super) total: i64,
}

/// An entry that is shown.
pub(super) struct Shown {
    pub(super) entry: Brief,
    /// 100,000 characters of its text. Where the words stand behind those, what is shown of it is its beginning.
    pub(super) body: String,
}

impl db::FromRow for Shown {
    fn from_row(row: &db::Row) -> laravel::Result<Self> {
        Ok(Self {
            entry: Brief::from_row(row)?,
            body: row.try_get("body")?,
        })
    }
}

/// The entries of `kinds` that `question` finds and that are public at `now`: the keys of the first `most`, the best first.
pub(super) async fn found(
    time: &Time,
    question: &Question,
    kinds: &[Kind],
    now: Timestamp,
    most: u64,
) -> laravel::Result<Vec<Found>> {
    let asks = question.asks(time.driver);
    let found = match time.driver {
        Driver::Postgres => on_postgres(asks),
        Driver::Sqlite => on_sqlite(asks),
        _ => on_mysql(asks),
    };
    let found = found
        .filter(public(kinds, now))
        .order_by(col("published_at").desc())
        .order_by(col("content_entries.id").desc())
        .select([
            col("content_entries.id").alias("id"),
            db::raw!("count(*) over ()").alias("total"),
        ])
        .limit(most);

    time.select(found).await
}

/// Those of the entries `ids` that are still public at `now`, in the order of their keys there.
pub(super) async fn shown(time: &Time, ids: &[i64], kinds: &[Kind], now: Timestamp) -> laravel::Result<Vec<Shown>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let keys = db::table(TABLE)
        .filter(col("id").is_in(ids.to_vec()))
        .select([col("id").alias("entry_id")]);
    let mut shown: Vec<Shown> = time
        .select(
            in_brief(those_of(keys.into_expr()))
                .add_select([db::raw!("substr(body, 1, 100000)").alias("body")])
                .filter(public(kinds, now)),
        )
        .await?;
    shown.sort_by_key(|shown| ids.iter().position(|id| *id == shown.entry.id));

    Ok(shown)
}

/// What a visitor may see of `kinds` at `now`.
fn public(kinds: &[Kind], now: Timestamp) -> Condition {
    db::any(kinds.iter().map(|kind| {
        let public = Words::Bound.public_now(*kind, now);

        match all_above_are_public(*kind, now) {
            Some(above) => public & above,
            None => public,
        }
    }))
}

/// Each set of words is looked up in the index once, and an entry has the marks of those it is in: the last bit says that it
/// has all the words, and the others in which of the better ones it is. An entry is read for its key alone and judged after
/// that. Left to itself PostgreSQL takes the common word for a reason to read them all by their dates.
fn on_postgres(Asks { found, first }: Asks) -> Builder {
    let each = first.into_iter().rev().enumerate().fold(
        db::raw!("select entry_id, 1 as marks from content_search where words::tsvector @@ {found}::text::tsquery"),
        |each, (better, words)| {
            // A number of ours.
            let marks = db::raw!(AssertSqlSafe((2_u32 << better).to_string()));

            db::raw!(
                "{each} union all \
                 select entry_id, {marks} as marks from content_search where words::tsvector @@ {words}::text::tsquery"
            )
        },
    );

    db::table(db::raw!(
        "(select entry_id, sum(marks) as marks from ({each}) each group by entry_id having sum(marks) % 2 = 1) found \
         cross join lateral (select * from content_entries where id = found.entry_id offset 0) content_entries"
    ))
    .order_by(col("found.marks").desc())
}

fn on_mysql(Asks { found, first }: Asks) -> Builder {
    let matches = |words: String| db::raw!("match (words) against ({words} in boolean mode)");
    let from = db::table(db::raw!(
        "content_search straight_join content_entries on content_entries.id = content_search.entry_id"
    ))
    .filter(Condition::from(matches(found)));

    better_first(
        from,
        first.into_iter().map(|words| {
            let matches = matches(words);

            db::raw!("{matches} > 0")
        }),
    )
}

/// The first table of a `cross join` is the one that SQLite begins with.
fn on_sqlite(Asks { found, first }: Asks) -> Builder {
    let from = db::table(db::raw!(
        "content_search_words cross join content_entries on content_entries.id = content_search_words.rowid"
    ))
    .filter(Condition::from(db::raw!("content_search_words match {found}")));

    better_first(
        from,
        first.into_iter().map(|words| {
            db::raw!(
                "content_search_words.rowid in \
             (select rowid from content_search_words where content_search_words match {words})"
            )
        }),
    )
}

fn better_first(from: Builder, sets: impl Iterator<Item = Raw>) -> Builder {
    sets.fold(from, |from, set| from.order_by(db::expr(set).desc()))
}

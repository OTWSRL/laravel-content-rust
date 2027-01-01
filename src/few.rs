//! What a category or a tag has, where that is little: a list of it is read by the keys of its entries.
//!
//! By its dates a list goes through all that is public until it has enough. That is quick where every second post is in
//! the category, and goes through every post there is where three are.

use laravel::db::{self, AssertSqlSafe, Builder, Condition, Driver, Expr, IntoExpr, col};
use laravel::time::Timestamp;

use crate::entry::{Narrowed, Published, TABLE, driver};
use crate::reading::is_on_one;
use crate::term::{self, CARRIER, TermKind};

/// A category or a tag that no more entries than these carry has few: its lists and the neighbours in it are found among
/// them, by their keys.
pub(crate) const FEW: u64 = 100;

/// The entries of the longest list that is a page of one: see [`Wanted::Page`].
const PAGE: u64 = 100;

/// What is asked for of a list in a category or with a tag, and with it how: see [`Published::within_terms`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// A hundred entries of it at most, wherever in the list they begin.
    Page,
    /// More than that, or all there are.
    Whole,
    /// How many there are.
    Count,
}

impl Published {
    /// What a call for the entries of this list wants of it.
    pub(crate) fn wanted(&self) -> Wanted {
        if self.limit.is_some_and(|limit| limit <= PAGE) {
            Wanted::Page
        } else {
            Wanted::Whole
        }
    }

    /// The keys of this list within its categories and tags, as a query whose rows come in no order: `None` for a list that
    /// is narrowed to neither, and for one that is to be read by its dates all the same.
    ///
    /// The list can be read by the keys of what each category and tag has, or by its dates. The first of them that has few
    /// is taken, and the dates where none has.
    ///
    /// For a page and for a count one statement has both ways in it: another is a way to the server and back, nobody here
    /// knows how long that is, and a page takes less than a millisecond. For a longer list it is a short statement that asks
    /// what there is, and then the list the way it is best read: the one statement finds the keys first and the entries by
    /// them, which would take all 10,000 posts of a category 109 ms in place of 84. SQLite is in this process, where another
    /// statement costs next to nothing, and would run through all the ways of the one: it is always asked first.
    ///
    /// # Errors
    ///
    /// Returns the database's error when a query fails.
    pub(crate) async fn within_terms(&self, wanted: Wanted) -> laravel::Result<Option<Expr>> {
        let terms: Vec<(usize, &Builder)> = self
            .narrowed
            .iter()
            .enumerate()
            .filter_map(|(place, narrowed)| match narrowed {
                Narrowed::Under(kind, terms) if !is_seen(*kind) => Some((place, terms)),
                _ => None,
            })
            .collect();
        if terms.is_empty() {
            return Ok(None);
        }
        if wanted != Wanted::Whole && driver() != Some(Driver::Sqlite) {
            return Ok(Some(self.one_way_or_the_other(&terms, wanted)));
        }
        for (place, terms) in terms {
            if keys_of(terms).limit(FEW + 1).count().await? <= FEW {
                return Ok(Some(its_keys(self.by_the_keys(place, keys_of(terms))).into_expr()));
            }
        }

        Ok(None)
    }

    /// Both ways in one statement, which first takes the keys of each of `terms`, no more than say whether it has few. One
    /// way alone gives rows, and a server doesn't begin with the others.
    ///
    /// It gives keys, not entries: to take ten of a category with many, MariaDB from 11 on puts them all in order, and did
    /// so with their bodies. For a count they come in no order, or PostgreSQL would put all of them in one.
    fn one_way_or_the_other(&self, terms: &[(usize, &Builder)], wanted: Wanted) -> Expr {
        let its_keys = |way: Builder| its_keys(if wanted == Wanted::Count { way.unordered() } else { way });
        let mut keys = Vec::new();
        let mut ways = Vec::new();
        for (number, (place, terms)) in terms.iter().enumerate() {
            let its = db::table("content_few").filter(is_number(number)).select(["entry_id"]);
            let way = self.by_the_keys(*place, its).filter(has_few(number));
            ways.push(its_keys(
                (0..number).fold(way, |way, before| way.filter(!has_few(before))),
            ));
            let term = db::raw!(AssertSqlSafe(number.to_string())).alias("term");
            keys.push(keys_of(terms).add_select([term]).limit(FEW + 1));
        }
        let by_dates = self.clone().of(db::table(TABLE));
        ways.push(its_keys(
            (0..terms.len()).fold(by_dates, |way, term| way.filter(!has_few(term))),
        ));
        let (keys, ways) = (db::union_all(keys), db::union_all(ways));

        db::raw!("with content_few (entry_id, term) as {keys} {ways}").into_expr()
    }

    /// This list by the keys of what the category or tag at `place` has. The others are asked of each of its entries.
    fn by_the_keys(&self, place: usize, keys: Builder) -> Builder {
        let mut others = self.clone();
        others.narrowed.remove(place);
        for narrowed in &mut others.narrowed {
            if let Narrowed::Under(_, terms) = narrowed {
                *narrowed = Narrowed::By(is_on_one(terms.clone()));
            }
        }

        others.of(by_their_keys(keys))
    }

    /// Puts the entries whose keys [`within_terms`](Self::within_terms) gave in the order of this list.
    ///
    /// The statement that reads them asks for no order. PostgreSQL has them in that of their keys all the same, since it looks
    /// each up after the one before it. The others go through them as they like.
    pub(crate) fn put_in_order<T>(&self, entries: &mut [T], place: impl Fn(&T) -> (Timestamp, i64)) {
        entries.sort_by(|one, other| {
            let (one, other) = (place(one), place(other));
            if self.oldest_first {
                one.cmp(&other)
            } else {
                other.cmp(&one)
            }
        });
    }
}

/// Whether the database sees for itself how many entries a category or a tag has, and begins with those where they are the
/// least. MySQL and MariaDB do so for a tag, which they find by its slug. A category's keys come out of the statement itself.
fn is_seen(kind: TermKind) -> bool {
    kind == TermKind::Tag && matches!(driver(), Some(Driver::MySql | Driver::MariaDb))
}

/// The keys of the entries that carry one of `terms`, a query for keys of Spatie's tags.
///
/// They are looked for from the terms on, by the index that begins with the tag. Left to itself a server that doesn't
/// know which tags they are may read what every entry carries.
fn keys_of(terms: &Builder) -> Builder {
    let (pivot, terms) = (term::pivot(), terms.clone());
    let its = col(pivot.tag()).eq(col("terms.tag_id"));
    let links = col(&*pivot.table);
    let (links, is_an_entrys) = match driver() {
        Some(Driver::Postgres) => {
            // Kept from being looked into, as in `those_of`.
            let links = pivot.of_entries().filter(its).select([pivot.entry()]).offset(0);

            return db::table(db::sub(terms, "terms"))
                .cross_join(db::raw!("lateral {links} links"))
                .select([col(format!("links.{}", pivot.entry)).alias("entry_id")]);
        }
        Some(Driver::MySql | Driver::MariaDb) => (
            db::raw!("{terms} terms straight_join {links}"),
            col(pivot.carrier()).eq(CARRIER),
        ),
        // SQLite, whose cross join is one in the order it is written.
        _ => (db::raw!("{terms} terms cross join {links}"), pivot.is_an_entrys_link()),
    };

    db::table(links)
        .filter(its & is_an_entrys)
        .select([col(pivot.entry()).alias("entry_id")])
}

/// Whether a row of the keys is one of the category or tag that is number `term` of the list.
fn is_number(term: usize) -> Condition {
    Condition::from(db::raw!(AssertSqlSafe(format!("term = {term}"))))
}

/// Whether the category or tag that is number `term` of the list has few entries.
fn has_few(term: usize) -> Condition {
    Condition::from(db::raw!(AssertSqlSafe(format!(
        "(select count(*) from content_few where term = {term}) <= {FEW}"
    ))))
}

/// The keys of `entries`, in place of the entries.
fn its_keys(entries: Builder) -> Builder {
    entries.select([col("content_entries.id").alias("entry_id")])
}

/// The entries that have one of `keys`, each looked up by its key and judged after that.
fn by_their_keys(keys: Builder) -> Builder {
    those_of(keys.distinct().into_expr())
}

/// The entries whose keys the query `few` gives, each looked up by its key. No key may come twice.
pub(crate) fn those_of(few: Expr) -> Builder {
    match driver() {
        // It takes no hint, but looks into nothing that has an offset.
        Some(Driver::Postgres) => db::table(db::raw!(
            "{few} few cross join lateral (select * from content_entries where id = few.entry_id offset 0) content_entries"
        )),
        Some(Driver::MySql | Driver::MariaDb) => db::table(db::raw!("{few} few straight_join content_entries"))
            .filter(col("content_entries.id").eq(col("few.entry_id"))),
        // Without statistics SQLite would take an index that every post is in for the shorter way.
        _ => db::table(db::raw!("content_entries not indexed")).filter(db::raw!("content_entries.id in {few}")),
    }
}

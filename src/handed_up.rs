//! Where what stands under a deleted entry of an added type goes: to the one that stood above it, as the pages under a deleted
//! page do.
//!
//! The public slug of such an entry has the key of the one above it in it, so each gets another with its new place. Names that
//! were apart can meet there. One whose name is taken is given the next number that is free, as a save would give it.

use std::collections::BTreeSet;

use laravel::db::{self, AssertSqlSafe, Builder, Condition, Driver, col};
use laravel::time::Timestamp;

use crate::bulk::holds_what_it_passes;
use crate::entry::{Entry, Kind, TABLE, driver, in_its_place, of_kind};
use crate::form::{last_resort, others};
use crate::slug;

/// The keys `ids` as a table of MySQL's and MariaDB's, and each entry looked up from it by its key, in their order.
const EACH_BY_ITS_KEY: &str = "json_table(?, '$[*]' columns (id bigint unsigned path '$')) held \
     straight_join content_entries force index (primary) on content_entries.id = held.id";

/// An entry that keeps no name where it goes, and the one it had.
#[derive(db::FromRow)]
struct Nameless {
    id: i64,
    name: String,
}

/// An entry's own part of its public slug, by the database: what [`its_own_part`](crate::entry::its_own_part) says of it.
fn own_part() -> &'static str {
    match driver() {
        Some(Driver::Postgres) => {
            "case when strpos(public_slug, '/') > 0 then substr(public_slug, strpos(public_slug, '/') + 1) else public_slug end"
        }
        _ => {
            "case when instr(public_slug, '/') > 0 then substr(public_slug, instr(public_slug, '/') + 1) else public_slug end"
        }
    }
}

/// The entries of `kind` that stand under one of `from` and aren't among the `deleted` themselves.
fn those_under(kind: Kind, from: &[i64], deleted: &[i64]) -> Builder {
    db::table(TABLE)
        .filter(of_kind(kind) & Entry::parent_id.is_in(from.to_vec()) & Entry::id.is_not_in(deleted.to_vec()))
}

/// The keys of those, held in the order of their keys, as every change holds the entries it takes more than one of.
async fn held(kind: Kind, from: &[i64], deleted: &[i64]) -> laravel::Result<Vec<i64>> {
    let under = those_under(kind, from, deleted).order_by(Entry::id.asc());
    if !holds_what_it_passes() {
        return under.lock_for_update().pluck("id").await;
    }
    // Asked for by what they are under, these two would hold the places in that index too, in its order.
    let ids: Vec<i64> = under.use_write_connection().pluck("id").await?;
    if ids.is_empty() {
        return Ok(ids);
    }
    let those = vec!["?"; from.len()].join(", ");
    // MySQL holds no table of keys, and says so unless it is told which table is meant. MariaDB doesn't know the word.
    let held = if driver() == Some(Driver::MySql) {
        "for update of content_entries"
    } else {
        "for update"
    };
    let holds = db::default_connection()?
        .query(AssertSqlSafe(format!(
            "select content_entries.id as id from {EACH_BY_ITS_KEY} where content_entries.parent_id in ({those}) {held}"
        )))
        .bind(serde_json::to_string(&ids)?);
    let rows = from.iter().fold(holds, |holds, id| holds.bind(*id)).select().await?;

    rows.iter().map(|row| row.try_get::<i64>("id")).collect()
}

/// Which of those under `from` can't have their names under `to`: one has it there, or another that comes along with the same
/// name has a lower key. The database says which are the same, as its unique index will.
async fn without_a_name(kind: Kind, from: &[i64], deleted: &[i64], to: Option<i64>) -> laravel::Result<Vec<Nameless>> {
    let own = own_part();
    let named = those_under(kind, from, deleted)
        .filter(Entry::public_slug.is_not_null())
        .select(["id"])
        .add_select([
            db::raw!(AssertSqlSafe(own)).alias("name"),
            db::raw!(AssertSqlSafe(format!(
                "row_number() over (partition by {own} order by id)"
            )))
            .alias("nth"),
        ]);
    let place = in_its_place(kind, to, "");
    let there = others(kind, to).await?.filter(Condition::from(match driver() {
        Some(Driver::MySql | Driver::MariaDb) => db::raw!("content_entries.public_slug = concat({place}, named.name)"),
        Some(Driver::Postgres) => db::raw!("content_entries.public_slug = {place}::text || named.name"),
        _ => db::raw!("content_entries.public_slug = {place} || named.name"),
    }));

    db::table(db::sub(named, "named"))
        .filter(col("named.nth").gt(1) | db::exists(there))
        .order_by(col("named.id").asc())
        .select(["named.id", "named.name"])
        .get()
        .await
}

/// Puts the held entries `ids` under `to`, each with the name it has, or with none.
async fn put(kind: Kind, ids: &[i64], to: Option<i64>, named: bool, now: Timestamp) -> laravel::Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let (ids, place, own) = (serde_json::to_string(ids)?, in_its_place(kind, to, ""), own_part());
    if holds_what_it_passes() {
        let address = if named {
            format!("concat(?, {own})")
        } else {
            "null".to_owned()
        };
        let puts = db::default_connection()?
            .query(AssertSqlSafe(format!(
                "update {EACH_BY_ITS_KEY} set content_entries.parent_id = ?, content_entries.public_slug = {address}, \
                 content_entries.updated_at = ?"
            )))
            .bind(ids)
            .bind(to);
        let puts = if named { puts.bind(place) } else { puts };
        puts.bind(now).update().await?;

        return Ok(());
    }
    let own = db::raw!(AssertSqlSafe(own));
    let (address, keys) = if driver() == Some(Driver::Postgres) {
        (
            db::raw!("{place}::text || {own}"),
            db::raw!("id in (select value::bigint from jsonb_array_elements_text({ids}::jsonb))"),
        )
    } else {
        (
            db::raw!("{place} || {own}"),
            db::raw!("id in (select value from json_each({ids}))"),
        )
    };
    let puts = db::values! { parent_id: to, updated_at: now };
    let puts = if named {
        puts.set("public_slug", address)
    } else {
        puts.set("public_slug", None::<String>)
    };
    db::table(TABLE).filter(Condition::from(keys)).update(puts).await?;

    Ok(())
}

/// Names the entry `one`, which stands under `to` by now, by what it was called and a number.
async fn name(kind: Kind, one: &Nameless, to: Option<i64>, now: Timestamp) -> laravel::Result<()> {
    let base = match slug::cut_for(kind, &slug::plain(&one.name)) {
        nothing if nothing.is_empty() => slug::plain(kind.name()),
        base => base,
    };
    let candidates = slug::candidates(&base).map(|slug| in_its_place(kind, to, &slug));
    let taken = slug::taken(others(kind, to).await?, candidates).await?;
    // No other that is named in this moment has its key.
    let a_moment_of_its_own = Timestamp::from_microsecond(now.as_microsecond().wrapping_add(one.id)).unwrap_or(now);
    let free = slug::first_free(&base, &taken, &last_resort(a_moment_of_its_own));
    db::table(TABLE)
        .filter(Entry::id.eq(one.id))
        .update(db::values! { slug: free.clone(), public_slug: in_its_place(kind, to, &free), updated_at: now })
        .await?;

    Ok(())
}

/// Gives the entries of `kind` under any of `from`, which are among the `deleted`, to the entry `to`, or puts them at the top.
/// Returns how many they were.
///
/// However many there are it is five statements, and two more for each whose name is taken there. Another change may take a
/// name meanwhile: the unique index refuses the second, as an error.
pub(crate) async fn give(
    kind: Kind,
    from: &[i64],
    deleted: &[i64],
    to: Option<i64>,
    now: Timestamp,
) -> laravel::Result<u64> {
    let all = held(kind, from, deleted).await?;
    if all.is_empty() {
        return Ok(0);
    }
    let nameless = without_a_name(kind, from, deleted, to).await?;
    let without: BTreeSet<i64> = nameless.iter().map(|one| one.id).collect();
    let (waiting, going): (Vec<i64>, Vec<i64>) = all.iter().partition(|id| without.contains(id));
    // Whoever keeps a name has it before a number is looked for: one of them may be called `install-2`.
    put(kind, &waiting, to, false, now).await?;
    put(kind, &going, to, true, now).await?;
    for one in &nameless {
        name(kind, one, to, now).await?;
    }

    Ok(u64::try_from(all.len())?)
}

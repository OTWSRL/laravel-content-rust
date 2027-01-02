//! The addresses that entries had while they were public and have no more: each leads on to where its entry is now.
//!
//! One is kept when a save of the admin's, or a program's through the model, ends it: from then on the entry has another name
//! or another place, or isn't public. Of two entries that had the same address one after the other, the last one has it.
//!
//! They are asked for only where nothing else was found at an address, in one statement however deep it goes.

use std::borrow::Cow;

use laravel::db::{self, AssertSqlSafe, Builder, Condition, Expr, IntoExpr, col};
use laravel::model::Changes;
use laravel::time::Timestamp;

use crate::entry::{self, Entry, Kind, is_in_its_place, its_own_part, public_now};
use crate::form::MAX_DEPTH;
use crate::path::{Found, is_a_part, is_under, links_to, to_the_letter};
use crate::rules::Standing;
use crate::slug;

/// The table they are in.
const TABLE: &str = "content_old_addresses";

/// What stands for the one above where there is none.
const AT_THE_TOP: i64 = 0;

/// Where an entry is found at one moment, as far as its own row says.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Address<'a> {
    pub(crate) kind: Kind,
    pub(crate) parent_id: Option<i64>,
    /// Its public slug, and `None` where the entry isn't public.
    pub(crate) public_slug: Option<&'a str>,
}

/// Whether `slug` is one whose old address is kept: what this package makes is. Something else may have stored one in other
/// letters, and its entry is found at the address it has alone.
fn is_kept(slug: &str) -> bool {
    is_a_part(slug) && slug.len() <= slug::MAX && slug.bytes().all(|byte| byte.is_ascii_graphic())
}

impl Address<'_> {
    /// The key of the one above that the address has in it, 0 where it has none, and the slug, where a visitor could ask for
    /// the address.
    fn place_and_slug(&self) -> Option<(i64, &str)> {
        let public_slug = self.public_slug?;
        let (place, slug) = match self.kind {
            Kind::Post | Kind::Page => (AT_THE_TOP, public_slug),
            Kind::Own(_) if is_in_its_place(self.kind, self.parent_id, public_slug) => (
                self.parent_id.unwrap_or(AT_THE_TOP),
                its_own_part(self.kind, public_slug),
            ),
            Kind::Own(_) => return None,
        };

        is_kept(slug).then_some((place, slug))
    }
}

/// Keeps the address that the entry `id` had, where a change ends it: one statement then, and none otherwise.
pub(crate) async fn keep(id: i64, was: Address<'_>, is: Address<'_>) -> laravel::Result<()> {
    let Some((place, slug)) = was.place_and_slug() else {
        return Ok(());
    };
    if (was.kind, was.public_slug) == (is.kind, is.public_slug) {
        return Ok(());
    }
    db::table(TABLE)
        .upsert(
            db::values! {
                type: was.kind,
                slug: slug,
                place: place,
                entry_id: id,
            },
            ["type", "place", "slug"],
            ["entry_id"],
        )
        .await?;

    Ok(())
}

/// The same after a program has written `entry` through the model.
pub(crate) async fn keep_after(entry: &Entry, changes: &Changes<Entry>) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let was = Standing::of(
        *changes.old(Entry::author_id),
        *changes.old(Entry::status),
        *changes.old(Entry::trashed_status),
        Some(*changes.old(Entry::published_at)),
        true,
    );
    let was_at = Address {
        kind: *changes.old(Entry::kind),
        parent_id: *changes.old(Entry::parent_id),
        public_slug: changes
            .old(Entry::public_slug)
            .as_deref()
            .filter(|_| was.is_public(now)),
    };
    let is_at = Address {
        kind: entry.kind,
        parent_id: entry.parent_id,
        public_slug: entry.public_slug.as_deref().filter(|_| entry.standing().is_public(now)),
    };

    keep(entry.id, was_at, is_at).await
}

/// What the entry that had the address `parts` is now, where nothing is found at it: the entry of `kinds` that had it last,
/// and of several the one of the first of `kinds`. `None` where that one isn't on the site. Nobody is told that it was.
///
/// It is one statement where nobody had the address, and three more where somebody did.
pub(crate) async fn whose_it_was(kinds: &[Kind], parts: &[Cow<'_, str>]) -> laravel::Result<Option<Found>> {
    let meant = those_meant(kinds, parts, laravel::now().timestamp()).await?;
    if meant.is_empty() {
        return Ok(None);
    }
    let links = links_to(&meant.iter().map(|(_, id)| *id).collect::<Vec<_>>()).await?;
    for (kind, id) in meant {
        // One that is of another type by now is at an address of that type's.
        let Some(link) = links.get(&id).filter(|link| link.kind == kind) else {
            continue;
        };
        let now = laravel::now().timestamp();
        let entry = Entry::query()
            .filter(public_now(kind, now) & Entry::id.eq(id))
            .first()
            .await?;
        if let Some(entry) = entry {
            return Ok(Some(Found::of(entry, link.path.clone(), parts)));
        }
    }

    Ok(None)
}

/// The entries that `parts` may mean, with the type each was asked for as: those of the first of `kinds` first, and of one
/// kind the one that is there before the one that was.
async fn those_meant(kinds: &[Kind], parts: &[Cow<'_, str>], now: Timestamp) -> laravel::Result<Vec<(Kind, i64)>> {
    /// The keys are 0 where there is no such entry.
    #[derive(db::FromRow)]
    struct Meant {
        nth: i64,
        is_there: i64,
        was_there: i64,
    }

    let asked: Vec<Builder> = (0..)
        .zip(kinds)
        .filter_map(|(nth, kind)| {
            let nth = AssertSqlSafe(i64::to_string(&nth));

            Some(those_of(*kind, parts, now)?.add_select([db::raw!(nth).alias("nth")]))
        })
        .collect();
    if asked.is_empty() {
        return Ok(Vec::new());
    }
    let mut meant: Vec<Meant> = db::union_all(asked).get().await?;
    meant.sort_by_key(|one| one.nth);

    Ok(meant
        .into_iter()
        .filter_map(|one| Some((*kinds.get(usize::try_from(one.nth).ok()?)?, one)))
        .flat_map(|(kind, one)| [(kind, one.is_there), (kind, one.was_there)])
        .filter(|(_, id)| *id != 0)
        .collect())
}

/// The query for the entries of `kind` that `parts` may mean, or `None` where there can be none. It gives one row at most:
/// the key of the one that is there, as far as its own row says, and the key of the one that was there last.
fn those_of(kind: Kind, parts: &[Cow<'_, str>], now: Timestamp) -> Option<Builder> {
    let (slug, above) = parts.split_last()?;
    let kept = |place: Option<Expr>| is_kept(slug).then(|| kept_at(kind, place, slug));
    // A page is found by its slug, whatever stands before it. And what is at the top was looked for before this.
    if kind == Kind::Page || above.is_empty() {
        return Some(kept(None)?.select([db::raw!("0").alias("is_there"), col("entry_id").alias("was_there")]));
    }
    // PostgreSQL takes no text with a NUL in it, and no entry has such a part.
    let can_be = |part: &Cow<'_, str>| is_a_part(part) && !part.contains('\0');
    if kind == Kind::Post || parts.len() > MAX_DEPTH || !parts.iter().all(can_be) {
        return None;
    }
    let above = whoever_was_at(kind, above, now)?;
    let place = || Some(col("step.id").into_expr());
    let (is, was) = (public_at(kind, place(), slug, now), kept(place()));

    Some(db::table(db::raw!("{above} step")).select([
        db::raw!("coalesce({is}, 0)").alias("is_there"),
        match was {
            Some(was) => db::raw!("coalesce({was}, 0)").alias("was_there"),
            None => db::raw!("0").alias("was_there"),
        },
    ]))
}

/// The key of the one that is public at `above`, or else of the one that was there last, part by part from the top down: a
/// query within a query for each part, by two unique indexes.
fn whoever_was_at(kind: Kind, above: &[Cow<'_, str>], now: Timestamp) -> Option<db::Raw> {
    above.iter().fold(None, |above: Option<db::Raw>, slug| {
        let place = || above.as_ref().map(|_| col("step.id").into_expr());
        let is = public_at(kind, place(), slug, now);
        let key = if is_kept(slug) {
            let was = kept_at(kind, place(), slug);
            db::raw!("coalesce({is}, {was})")
        } else {
            db::raw!("{is}")
        };

        // The key of a step is used twice by the next one. By its `limit` a step is a table of its own, which a database
        // reads once: written into the next one instead, the first of nine would be read five hundred times.
        Some(match &above {
            None => db::raw!("select {key} as id limit 1"),
            Some(above) => db::raw!("select {key} as id from {above} step limit 1"),
        })
    })
}

/// The key of the entry of `kind` that is public itself and has the slug `slug` under `place`, or at the top.
fn public_at(kind: Kind, place: Option<Expr>, slug: &str, now: Timestamp) -> Builder {
    db::table(entry::TABLE)
        .filter(public_now(kind, now))
        .filter(is_under(place, slug))
        .filter(to_the_letter(slug))
        .select(["content_entries.id"])
}

/// The key of the entry of `kind` that had the slug `slug` under `place`, or at the top, and was the last to have it.
fn kept_at(kind: Kind, place: Option<Expr>, slug: &str) -> Builder {
    let place = place.unwrap_or_else(|| AT_THE_TOP.into_expr());

    db::table(TABLE)
        .filter(col("type").eq(kind))
        .filter(Condition::from(db::raw!("content_old_addresses.place = {place}")))
        .filter(col("slug").eq(slug))
        .select(["entry_id"])
}

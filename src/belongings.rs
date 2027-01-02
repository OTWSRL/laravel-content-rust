//! What people have written, for the page that asks once more before they are deleted: how much it is, and who gets it.

use std::collections::BTreeMap;

use laravel::db::{self, IntoExpr, col};
use otwdesign_admin::{Belongings, Given, Person, Piece};

use crate::actor::spelled;
use crate::bulk::holds_what_it_passes;
use crate::changes::{self, Change};
use crate::entry::{Entry, Kind, Loose, Status, TABLE, binned, of_kind};
use crate::registry::{Registry, Type};

/// The entries of the package, whatever type they are of.
pub(crate) struct Written;

/// So many entries of one type, or of none that the application has, in the Trash or not.
#[derive(db::FromRow)]
struct Counted {
    /// The name of the kind, and nothing for a row that is of none.
    kind: Loose<String>,
    in_trash: Loose<bool>,
    entries: i64,
}

/// One that is given to somebody else.
#[derive(db::FromRow)]
struct Theirs {
    id: i64,
    kind: Loose<String>,
    status: Loose<String>,
}

impl Belongings for Written {
    fn id(&self) -> &'static str {
        "content"
    }

    /// What the lists say: "All" without the Trash, and the Trash. One whose status is the Trash counts as there whatever its
    /// dates are, where the lists have one with a date that nobody can read among the drafts: to look at the dates of a million
    /// entries takes SQLite many seconds.
    async fn of(&self, users: &[String]) -> laravel::Result<Vec<String>> {
        let users: Vec<i64> = users.iter().filter_map(|user| spelled(user)).collect();
        let registry = laravel::resolve::<Registry>().await?;
        // By each kind's own spelling, which MySQL and MariaDB would put in one group with others.
        let kind = registry.types().iter().rev().fold(db::raw!("''"), |others, one| {
            let (is_one, name) = (of_kind(one.kind), one.kind.name());

            db::raw!("case when {is_one} then {name} else {others} end")
        });
        let counted: Vec<Counted> = db::table(TABLE)
            .filter(Entry::author_id.is_in(users))
            .select((
                kind.alias("kind"),
                binned().into_expr().alias("in_trash"),
                col("*").count().alias("entries"),
            ))
            .group_by(["kind", "in_trash"])
            .get()
            .await?;

        Ok(in_words(registry.types(), &counted))
    }

    /// The next of them by their keys, whatever they are: a draft, one in the Trash, a row this version doesn't know. When an
    /// entry was changed stays as it was, and so do its earlier versions with the names of those who wrote them. Of words that
    /// have no such note yet it is noted who added them: see [`Written::of`](crate::history::Written::of).
    async fn give(&self, from: &str, to: &Person, piece: &Piece) -> laravel::Result<Given> {
        let number = |id: &str| spelled(id).ok_or_else(|| laravel::Error::msg(format!("`{id}` is no user's key here")));
        let (from, to) = (number(from)?, number(to.id())?);
        let behind = piece.behind().map(number).transpose()?;
        let mut theirs = db::table(TABLE).filter(Entry::author_id.eq(from));
        if let Some(behind) = behind {
            theirs = theirs.filter(Entry::id.gt(behind));
        }
        let theirs: Vec<Theirs> = theirs
            .order_by(Entry::id.asc())
            .limit(piece.at_most() as u64)
            .select([col("id"), col("status")])
            .add_select([col("type").alias("kind")])
            .get()
            .await?;
        if theirs.is_empty() {
            return Ok(Given::all(0));
        }
        let ids: Vec<i64> = theirs.iter().map(|one| one.id).collect();
        let place = ids.clone();
        // By their keys, as every write of entries: see `bulk::by_key`.
        let given = if holds_what_it_passes() {
            db::query!(
                "update content_entries force index (primary) set author_id = {to}, \
                 written_by = case when written_by is null and written_mark is null then {from} else written_by end \
                 where id in ({...ids}) and author_id = {from}"
            )
        } else {
            db::query!(
                "update content_entries set author_id = {to}, \
                 written_by = case when written_by is null and written_mark is null then {from} else written_by end \
                 where id in ({...ids}) and author_id = {from}"
            )
        }
        .update()
        .await?;
        // One of a type that this application doesn't know is nobody's to hear of.
        let mut by_kind: BTreeMap<Kind, Vec<&Theirs>> = BTreeMap::new();
        for one in &theirs {
            if let Some(kind) = Kind::named(&one.kind.0) {
                by_kind.entry(kind).or_default().push(one);
            }
        }
        for (kind, these) in by_kind {
            let published = these.iter().any(|one| one.status.0 == Status::Publish.name());
            changes::entries(kind, Change::Saved, these.iter().map(|one| one.id), published).await?;
        }

        Ok(piece.given(given, &place))
    }
}

/// "12 posts", "1 post in the Trash", "3 pages".
fn in_words(types: &[Type], counted: &[Counted]) -> Vec<String> {
    let of = |kind: &str, in_trash| -> i64 {
        let these = |one: &&Counted| one.kind.0 == kind && one.in_trash.0 == in_trash;

        counted.iter().filter(these).map(|one| one.entries).sum()
    };

    types
        .iter()
        .map(|one| (one.kind.name(), [&*one.nouns[0], &*one.nouns[1]]))
        .chain([("", ["other entry", "other entries"])])
        .flat_map(|(kind, nouns)| {
            [(false, ""), (true, " in the Trash")].map(|(in_trash, place)| (of(kind, in_trash), nouns, place))
        })
        .filter(|(many, ..)| *many > 0)
        .map(|(many, [one, more], place)| format!("{many} {}{place}", if many == 1 { one } else { more }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(kind: &str, in_trash: bool, entries: i64) -> Counted {
        Counted {
            kind: Loose(kind.to_owned()),
            in_trash: Loose(in_trash),
            entries,
        }
    }

    #[test]
    fn it_is_said_as_the_lists_count_it() {
        let types = Registry::default();
        assert!(in_words(types.types(), &[]).is_empty());
        assert_eq!(
            in_words(
                types.types(),
                &[
                    counted("page", false, 1),
                    counted("post", true, 1),
                    counted("", false, 2),
                    counted("post", false, 12),
                ]
            ),
            ["12 posts", "1 post in the Trash", "1 page", "2 other entries"]
        );
    }
}

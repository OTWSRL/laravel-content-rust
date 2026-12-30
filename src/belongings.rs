//! What people have written, for the page that asks once more before they are deleted: how much it is, and who gets it.

use laravel::db::{self, IntoExpr, col};
use otwdesign_admin::{Belongings, Given, Person, Piece};

use crate::actor::spelled;
use crate::bulk::holds_what_it_passes;
use crate::entry::{Entry, Kind, Loose, TABLE, binned, of_kind};

/// The entries of the package, posts and pages together.
pub(crate) struct Written;

/// So many entries, of one of the two kinds or of neither, in the Trash or not.
#[derive(db::FromRow)]
struct Counted {
    posts: Loose<bool>,
    pages: Loose<bool>,
    in_trash: Loose<bool>,
    entries: i64,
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
        let counted: Vec<Counted> = db::table(TABLE)
            .filter(Entry::author_id.is_in(users))
            .select((
                of_kind(Kind::Post).into_expr().alias("posts"),
                of_kind(Kind::Page).into_expr().alias("pages"),
                binned().into_expr().alias("in_trash"),
                col("*").count().alias("entries"),
            ))
            .group_by(["posts", "pages", "in_trash"])
            .get()
            .await?;

        Ok(in_words(&counted))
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
        let ids: Vec<i64> = theirs
            .order_by(Entry::id.asc())
            .limit(piece.at_most() as u64)
            .pluck(Entry::id)
            .await?;
        if ids.is_empty() {
            return Ok(Given::all(0));
        }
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

        Ok(piece.given(given, &place))
    }
}

/// "12 posts", "1 post in the Trash", "3 pages".
fn in_words(counted: &[Counted]) -> Vec<String> {
    let of = |posts, pages, in_trash| -> i64 {
        let these = |one: &&Counted| one.posts.0 == posts && one.pages.0 == pages && one.in_trash.0 == in_trash;

        counted.iter().filter(these).map(|one| one.entries).sum()
    };

    [
        ((true, false), ["post", "posts"]),
        ((false, true), ["page", "pages"]),
        ((false, false), ["other entry", "other entries"]),
    ]
    .into_iter()
    .flat_map(|((posts, pages), [one, more])| {
        [(false, ""), (true, " in the Trash")].map(|(in_trash, place)| (of(posts, pages, in_trash), [one, more], place))
    })
    .filter(|(many, ..)| *many > 0)
    .map(|(many, [one, more], place)| format!("{many} {}{place}", if many == 1 { one } else { more }))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(posts: bool, pages: bool, in_trash: bool, entries: i64) -> Counted {
        Counted {
            posts: Loose(posts),
            pages: Loose(pages),
            in_trash: Loose(in_trash),
            entries,
        }
    }

    #[test]
    fn it_is_said_as_the_lists_count_it() {
        assert!(in_words(&[]).is_empty());
        assert_eq!(
            in_words(&[
                counted(false, true, false, 1),
                counted(true, false, true, 1),
                counted(false, false, false, 2),
                counted(true, false, false, 12),
            ]),
            ["12 posts", "1 post in the Trash", "1 page", "2 other entries"]
        );
    }
}

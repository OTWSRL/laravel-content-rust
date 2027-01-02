//! The texts of posts, pages and their terms, for whoever has to find something in all of them or to change it: see
//! [`Texts`].

use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, Builder, Transaction, col};
use otwdesign_admin::{Piece, Text, Texts, stored_as_written};

use crate::actor::change;
use crate::changes::{self, Change, ContentChanged};
use crate::entry::{Entry, Kind, Loose, Status, TABLE};
use crate::history::{AUTOSAVES, REVISIONS, key_of, mark_of};
use crate::registry::Registry;
use crate::term::{TERMS, TermKind};

/// Everything somebody wrote here: what the entries say, what they said before, what was typed and not saved, and
/// what the categories and tags are described with.
pub(crate) struct Written;

/// A column that holds texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Column {
    table: &'static str,
    /// The column a row is found by.
    key: &'static str,
    /// What the row belongs to: the entry, or the term.
    of: &'static str,
    /// Whose it is, in a table with a row for each person.
    by: &'static str,
    name: &'static str,
}

impl Column {
    const fn of_an_entry(name: &'static str) -> Self {
        Self {
            table: TABLE,
            key: "id",
            of: "id",
            by: "id",
            name,
        }
    }

    const fn of_a_version(name: &'static str) -> Self {
        Self {
            table: REVISIONS,
            key: "id",
            of: "entry_id",
            by: "id",
            name,
        }
    }

    const fn of_an_autosave(name: &'static str) -> Self {
        Self {
            table: AUTOSAVES,
            key: "id",
            of: "entry_id",
            by: "user_id",
            name,
        }
    }

    /// The value of the key column that `written` stands for.
    fn key(self, written: &str) -> laravel::Result<db::Value<'static>> {
        Ok(match self.table {
            AUTOSAVES => written.to_owned().into(),
            _ => written.parse::<i64>()?.into(),
        })
    }

    /// The key of the last of the next [`A_LOOK`] rows behind `behind`. `None` when no row is behind it.
    async fn ends_at(self, behind: Option<db::Value<'static>>) -> laravel::Result<Option<db::Value<'static>>> {
        let mut rows = db::table(self.table).order_by(col(self.key).asc()).limit(A_LOOK);
        if let Some(behind) = behind {
            rows = rows.filter(col(self.key).gt(behind));
        }
        let rows = rows.use_write_connection();

        Ok(match self.table {
            AUTOSAVES => rows.pluck::<String>(self.key).await?.pop().map(Into::into),
            _ => rows.pluck::<i64>(self.key).await?.pop().map(Into::into),
        })
    }

    /// What was found in a row of this column, the `nth` of all.
    fn text(self, nth: usize, named: &Named, found: Found) -> Text {
        let row = match self.table {
            AUTOSAVES => key_of(found.of, found.by),
            _ => found.by.to_string(),
        };

        Text::new(format!("{nth}.{row}"), named.title(self, &found), found.text.0)
    }

    fn row(self, key: &str) -> laravel::Result<Builder> {
        Ok(db::table(self.table).filter(col(self.key).eq(self.key(key)?)))
    }
}

/// How many rows one statement looks through. Asked for the first ten of a whole table that hold some words, in the order
/// of their keys, PostgreSQL may read and sort all of it, for every ten again.
const A_LOOK: u64 = 100;

/// All there are, in the order they are gone through.
const COLUMNS: [Column; 10] = [
    Column::of_an_entry("body"),
    Column::of_an_entry("excerpt"),
    Column::of_an_entry("title"),
    Column::of_a_version("body"),
    Column::of_a_version("excerpt"),
    Column::of_a_version("title"),
    Column::of_an_autosave("body"),
    Column::of_an_autosave("excerpt"),
    Column::of_an_autosave("title"),
    Column {
        table: TERMS,
        key: "tag_id",
        of: "tag_id",
        by: "tag_id",
        name: "description",
    },
];

/// The column and the row that `key` names, as [`Text::key`] has them: `3.12`.
fn place(key: &str) -> laravel::Result<(usize, &str)> {
    let place = key
        .split_once('.')
        .and_then(|(nth, row)| Some((nth.parse().ok()?, row)));

    place
        .filter(|(nth, _)| *nth < COLUMNS.len())
        .ok_or_else(|| laravel::Error::msg(format!("`{key}` names no text of this package")))
}

#[derive(db::FromRow)]
struct Found {
    of: i64,
    by: i64,
    text: Loose<String>,
}

impl Texts for Written {
    fn id(&self) -> &'static str {
        "content"
    }

    async fn holding(&self, words: &str, piece: &Piece) -> laravel::Result<Vec<Text>> {
        let (first, mut behind) = match piece.behind() {
            Some(key) => place(key).map(|(nth, row)| (nth, Some(row)))?,
            None => (0, None),
        };
        for (nth, column) in COLUMNS.iter().enumerate().skip(first) {
            let mut behind = behind.take().map(|row| column.key(row)).transpose()?;
            while let Some(last) = column.ends_at(behind.clone()).await? {
                let mut rows = db::table(column.table)
                    .filter(col(column.name).contains(words))
                    .filter(col(column.key).le(last.clone()));
                if let Some(behind) = behind.replace(last) {
                    rows = rows.filter(col(column.key).gt(behind));
                }
                let found: Vec<Found> = rows
                    .order_by(col(column.key).asc())
                    .limit(piece.at_most() as u64)
                    .use_write_connection()
                    .select([
                        col(column.of).alias("of"),
                        col(column.by).alias("by"),
                        col(column.name).alias("text"),
                    ])
                    .get()
                    .await?;
                if !found.is_empty() {
                    let named = Named::of(column.table, &found).await?;

                    return Ok(found.into_iter().map(|found| column.text(nth, &named, found)).collect());
                }
            }
        }

        Ok(Vec::new())
    }

    async fn rewrite(&self, text: &Text, new: &str) -> laravel::Result<bool> {
        let (nth, row) = place(text.key())?;
        let (column, row) = (COLUMNS[nth], row.to_owned());
        let (was, new) = (text.text().to_owned(), new.to_owned());

        change(None, async |tx| write(tx, column, &row, (&was, &new)).await)
            .await?
            .said(|_, _| {})
    }
}

/// The three texts of an entry, of a version or of an autosave, held; the mark they were written under; and of an entry what it
/// is, for whoever hears that it was rewritten.
#[derive(db::FromRow)]
struct Held {
    title: Loose<String>,
    body: Loose<String>,
    excerpt: Loose<String>,
    written_mark: Loose<Option<i64>>,
    kind: Loose<String>,
    status: Loose<String>,
}

/// The description of a category or a tag, held.
#[derive(db::FromRow)]
struct Described {
    description: Loose<String>,
    kind: Loose<String>,
}

/// Tells that the text of the row `id` of `table` was rewritten, which is `kind` and stands as `status`, inside the change. An
/// earlier version and an autosave are no content.
async fn told(table: &str, id: &str, (kind, status): (&str, &str)) -> laravel::Result<()> {
    if table == TABLE
        && let Some(kind) = Kind::named(kind)
    {
        return changes::entries(kind, Change::Saved, [id.parse()?], status == Status::Publish.name()).await;
    }
    if table == TERMS
        && let Some(kind) = TermKind::named(kind)
    {
        return ContentChanged::terms(kind, Change::Saved, [id.parse()?]).tell().await;
    }

    Ok(())
}

/// Writes `new` where the row says `was`, inside a transaction. `false` where it says something else by now.
///
/// Nobody edited it: who wrote the words, when, and when the row was changed stay as they are. The mark that says that
/// the three texts are the ones that were written there is made anew, where it was theirs. Without that, an earlier
/// version would be shown to nobody, and nobody would be known to have written the entry.
async fn write(tx: &mut Transaction<'_>, column: Column, row: &str, (was, new): (&str, &str)) -> laravel::Result<bool> {
    let held = column.row(row)?.lock_for_update();
    let (says, change, is) = if column.table == TERMS {
        let held: Option<Described> = held.select(["description", "kind"]).first().await?;
        let Some(held) = held else {
            return Ok(false);
        };

        (held.description.0, db::Values::new(), (held.kind.0, String::new()))
    } else {
        let [kind, status] = match column.table {
            TABLE => ["type", "status"].map(|column| db::expr(col(column))),
            _ => [db::raw!("''"), db::raw!("''")].map(db::expr),
        };
        let held: Option<Held> = held
            .select(["title", "body", "excerpt", "written_mark"])
            .add_select([kind.alias("kind"), status.alias("status")])
            .first()
            .await?;
        let Some(mut held) = held else {
            return Ok(false);
        };
        let was_theirs = held.written_mark.0 == Some(mark_of(&held.title.0, &held.body.0, &held.excerpt.0));
        let text = match column.name {
            "title" => &mut held.title.0,
            "body" => &mut held.body.0,
            _ => &mut held.excerpt.0,
        };
        let says = std::mem::replace(text, new.to_owned());
        let mark = mark_of(&held.title.0, &held.body.0, &held.excerpt.0);
        let change = if was_theirs {
            db::values! { written_mark: mark }
        } else {
            db::Values::new()
        };

        (says, change, (held.kind.0, held.status.0))
    };
    if says != was {
        return Ok(false);
    }
    column.row(row)?.update(change.set(column.name, new)).await?;
    if !stored_as_written(tx, column.table, column.name, column.key, column.key(row)?, new).await? {
        // A table that undoes nothing says again what it said.
        column.row(row)?.update(db::Values::new().set(column.name, was)).await?;

        return Err(laravel::Error::msg(format!(
            "`{}.{}` doesn't keep this text whole, so it was left as it was",
            column.table, column.name
        )));
    }
    told(column.table, row, (&is.0, &is.1)).await?;

    Ok(true)
}

/// What the entries, or the terms, of some texts are called.
enum Named {
    /// What one of its type is called, and its title.
    Entries(BTreeMap<i64, (String, Loose<String>)>),
    Terms(BTreeMap<i64, String>),
}

impl Named {
    async fn of(table: &str, found: &[Found]) -> laravel::Result<Self> {
        #[derive(db::FromRow)]
        struct Called {
            id: i64,
            kind: Loose<String>,
            title: Loose<String>,
        }

        let ids: BTreeSet<i64> = found.iter().map(|found| found.of).collect();
        if table == TERMS {
            let kinds: Vec<(i64, String)> = db::table(TERMS)
                .filter(col("tag_id").is_in(ids))
                .select([col("tag_id"), col("kind")])
                .get()
                .await?;

            return Ok(Self::Terms(kinds.into_iter().collect()));
        }
        let entries: Vec<Called> = db::table(TABLE)
            .filter(Entry::id.is_in(ids))
            .select([
                col("id").alias("id"),
                col("type").alias("kind"),
                col("title").alias("title"),
            ])
            .get()
            .await?;

        let registry = laravel::resolve::<Registry>().await?;
        // One of a type that the application has no longer, or that something else wrote, is an entry.
        let called = |kind: &str| match registry.types().iter().find(|one| one.kind.name() == kind) {
            Some(one) => one.nouns[0].to_string(),
            None => "entry".to_owned(),
        };

        Ok(Self::Entries(
            entries
                .into_iter()
                .map(|entry| (entry.id, (called(&entry.kind.0), entry.title)))
                .collect(),
        ))
    }

    /// "The text of post 12 (Opening hours)".
    fn title(&self, column: Column, found: &Found) -> String {
        let what = match column.name {
            "body" => "text",
            name => name,
        };
        let whose = match self {
            Self::Terms(kinds) => {
                let kind = kinds.get(&found.of).and_then(|kind| TermKind::named(kind));

                format!("{} {}", kind.map_or("term", |kind| kind.noun().0), found.of)
            }
            Self::Entries(entries) => match entries.get(&found.of) {
                Some((one, title)) => format!("{one} {} ({})", found.of, title.0),
                None => format!("entry {}", found.of),
            },
        };

        match column.table {
            REVISIONS => format!("The {what} of an earlier version of {whose}"),
            AUTOSAVES => format!("The {what} that user {} typed into {whose} and didn't save", found.by),
            _ => format!("The {what} of {whose}"),
        }
    }
}

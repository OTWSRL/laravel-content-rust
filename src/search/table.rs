//! The table the search looks in: a row for each entry that is published, with its words. It is written in the change that the
//! entry is, so it says at every moment what the entries say.
//!
//! It doesn't say who is public. A planned entry has its row from the day it is planned, and so has one under a draft. That is
//! asked of the entries themselves, in the moment of a search.

use laravel::db::{self, AssertSqlSafe, Driver, col};
use laravel::event::Event;

use crate::bulk::{by_key, delete_by_key, holds_what_it_passes};
use crate::changes::{About, Change, ContentChanged};
use crate::entry::{Entry, Loose, Status, driver};
use crate::kind::Kind;
use crate::registry::Registry;

use super::kept::Kept;
use super::spelling::Spelling;

pub(crate) const TABLE: &str = "content_search";

/// So many entries are read and written at a time: 16 MB of text at most, which is eight of the longest.
pub(super) const AT_ONCE: usize = 8;

/// The most bytes of words that one statement brings, where it brings those of more than one entry. MariaDB takes none of more
/// than 16 MB unless it is told to, and older servers none of more than 4.
const MOST_AT_ONCE: usize = 2_000_000;

/// An entry as far as the search knows one. The form takes no body of more than 500,000 characters, and a program may have stored
/// one of any length: what stands behind those isn't found.
#[derive(db::FromRow)]
pub(super) struct Text {
    pub(super) id: i64,
    kind: Loose<String>,
    status: Loose<String>,
    title: Loose<String>,
    excerpt: Loose<String>,
    body: Loose<String>,
}

impl Text {
    /// What the search keeps of it.
    pub(super) fn kept(&self) -> Kept {
        let spelling = Spelling::of(driver().unwrap_or(Driver::Sqlite));

        Kept::of(spelling, &self.title.0, &self.excerpt.0, &self.body.0)
    }
}

/// The entries `ids`, each read by its key and in the order that every change holds them in.
pub(super) fn texts(ids: &[i64]) -> db::Builder {
    by_key()
        .filter(Entry::id.is_in(ids.to_vec()))
        .order_by(Entry::id.asc())
        .select([col("id"), col("status"), col("title"), col("excerpt")])
        .add_select([
            col("type").alias("kind"),
            db::raw!("substr(body, 1, 500000)").alias("body"),
        ])
}

/// Whether an entry of this status and this type has a row: it is published, and the type is one of `searched`.
pub(super) fn has_a_row(status: &Loose<String>, kind: &Loose<String>, searched: &[Kind]) -> bool {
    status.0 == Status::Publish.name() && searched.iter().any(|one| one.name() == kind.0)
}

/// Writes what the entries of a change say now, inside that change.
///
/// # Errors
///
/// What the database says. The change must not be kept then.
pub(crate) async fn content_changed(event: Event<ContentChanged>) -> laravel::Result<()> {
    let About::Entries(kind) = event.about else {
        return Ok(());
    };
    // A draft has no row, and the rows of entries that are deleted go with them.
    if !event.public || event.leaves_the_texts() || event.change == Change::Deleted {
        return Ok(());
    }
    let searched: Vec<Kind> = laravel::resolve::<Registry>().await?.searched().collect();
    if !searched.contains(&kind) {
        return Ok(());
    }
    if event.change == Change::Trashed {
        return forget(event.ids.clone()).await;
    }
    // Whoever tells of what it wrote past the model may have no transaction open, and between a read and what is written of it
    // somebody else could save the entry.
    if db::in_transaction()? {
        write(&event.ids, &searched, Order::Rising).await
    } else {
        db::transaction(async |_| write(&event.ids, &searched, Order::Rising).await).await
    }
}

/// The order that a change writes its rows in, by their keys. MySQL and MariaDB leave a page half empty for a row that comes
/// before the last one written, unless that one came before the last as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    Rising,
    /// For who goes through all entries, the newest first.
    Falling,
}

/// Brings the rows of the entries `ids` in step with what those say, inside a change: a row for each that is published and of a type
/// that is `searched`, and none for any other.
pub(crate) async fn write(ids: &[i64], searched: &[Kind], order: Order) -> laravel::Result<()> {
    for ids in ids.chunks(AT_ONCE) {
        // Held: what is written below is what they say until this change ends.
        let texts: Vec<Text> = texts(ids).shared_lock().get().await?;
        let (found, others): (Vec<Text>, Vec<Text>) = texts
            .into_iter()
            .partition(|text| has_a_row(&text.status, &text.kind, searched));
        if !others.is_empty() {
            forget(others.iter().map(|text| text.id).collect()).await?;
        }
        let mut rows: Vec<(i64, Kept)> = found.iter().map(|text| (text.id, text.kept())).collect();
        drop(found);
        if order == Order::Falling && holds_what_it_passes() {
            rows.reverse();
        }
        keep(rows).await?;
    }

    Ok(())
}

/// Takes the rows of the entries `ids` out, those of them that have one.
pub(crate) async fn forget(mut ids: Vec<i64>) -> laravel::Result<()> {
    // Told to delete a row that isn't there, MySQL and MariaDB hold the gap where it would be, and the last one is where every
    // new entry has its row: two changes would wait for each other for ever.
    if holds_what_it_passes() {
        ids = db::table(TABLE)
            .filter(col("entry_id").is_in(ids))
            .pluck("entry_id")
            .await?;
    }
    if ids.is_empty() {
        return Ok(());
    }

    delete_by_key(TABLE, "entry_id", ids).await
}

/// Writes each of `rows` that is another than the one that is there.
async fn keep(mut rows: Vec<(i64, Kept)>) -> laravel::Result<()> {
    if driver() == Some(Driver::Sqlite) {
        for (id, kept) in &rows {
            keep_on_sqlite(*id, kept).await?;
        }

        return Ok(());
    }
    while !rows.is_empty() {
        let mut bytes = 0;
        let fit = rows
            .iter()
            .take_while(|(_, kept)| {
                bytes += kept.words.len();

                bytes <= MOST_AT_ONCE
            })
            .count();
        let rest = rows.split_off(fit.max(1));
        upsert(std::mem::replace(&mut rows, rest)).await?;
    }

    Ok(())
}

/// Whether a row is another one is asked by the statement that writes it. Read before that, it could have been written by somebody
/// else meanwhile.
async fn upsert(rows: Vec<(i64, Kept)>) -> laravel::Result<()> {
    let connection = db::default_connection()?;
    let (places, unless_it_is_there) = match connection.driver() {
        Driver::Postgres => (
            (0..rows.len())
                .map(|row| format!("(${}, ${}, ${})", row * 3 + 1, row * 3 + 2, row * 3 + 3))
                .collect(),
            " on conflict (entry_id) do update set made_of = excluded.made_of, words = excluded.words \
             where content_search.made_of <> excluded.made_of",
        ),
        Driver::MariaDb => (
            vec!["(?, ?, ?)".to_owned(); rows.len()],
            " on duplicate key update \
             words = if(content_search.made_of = values(made_of), content_search.words, values(words)), \
             made_of = values(made_of)",
        ),
        _ => (
            vec!["(?, ?, ?)".to_owned(); rows.len()],
            " as news on duplicate key update \
             words = if(content_search.made_of = news.made_of, content_search.words, news.words), made_of = news.made_of",
        ),
    };
    // Written here, every letter of it: what an entry says is handed over beside it.
    let statement = connection.query(AssertSqlSafe(format!(
        "insert into content_search (entry_id, made_of, words) values {}{unless_it_is_there}",
        places.join(", ")
    )));
    rows.into_iter()
        .fold(statement, |statement, (id, Kept { words, checksum })| {
            statement.bind(id).bind(checksum).bind(words)
        })
        .insert()
        .await?;

    Ok(())
}

/// The words are in a table of their own there, which takes them without a question.
async fn keep_on_sqlite(id: i64, Kept { words, checksum }: &Kept) -> laravel::Result<()> {
    let written = db::query!(
        "insert into content_search (entry_id, made_of) values ({id}, {checksum}) \
         on conflict (entry_id) do update set made_of = excluded.made_of where content_search.made_of <> excluded.made_of"
    );
    if written.update().await? > 0 {
        db::query!("insert or replace into content_search_words (rowid, words) values ({id}, {words})")
            .insert()
            .await?;
    }

    Ok(())
}

//! The table the search looks in, as the tests read it.

use super::types::under;
use super::*;
use laravel::db::{self, AssertSqlSafe};
use laravel::model::update;
use laravel::task;
use otwdesign_content::{ContentType, Search};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// The host with a search, and with `types` beside posts and pages.
pub fn searching(types: impl IntoIterator<Item = ContentType>) -> ApplicationBuilder {
    with(content(Search::new(), types))
}

/// What a host says of this package that has `search` and `types`.
pub fn content(search: Search, types: impl IntoIterator<Item = ContentType>) -> ContentServiceProvider<Account> {
    types.into_iter().fold(
        otwdesign_content::service_provider().search(search),
        ContentServiceProvider::content_type,
    )
}

/// The keys of the entries that have `word`, which is as the table has it: in small letters without accents, letters of ASCII
/// alone, `+` in front of it for the title and `=` for what a text says often.
pub async fn having_word(word: &str) -> laravel::Result<Vec<i64>> {
    let sql = match driver().as_str() {
        "sqlite" => format!(
            "select rowid as entry_id from content_search_words where content_search_words match '\"{word}\"' order by rowid"
        ),
        "postgres" => format!(
            "select entry_id from content_search where words::tsvector @@ '''{word}'''::tsquery order by entry_id"
        ),
        // Not by the index: it knows what is kept for good alone, and a test undoes what it did.
        _ => {
            let word = match word.split_at(1) {
                ("+", word) => format!("zt{word}"),
                ("=", word) => format!("zm{word}"),
                _ => format!("zz{word}"),
            };
            format!(
                "select entry_id from content_search where concat(' ', words, ' ') like '% {word} %' order by entry_id"
            )
        }
    };

    laravel::db::connection(&driver())?
        .query(AssertSqlSafe(sql))
        .select_as::<(i64,)>()
        .await
        .map(|rows| rows.into_iter().map(|(id,)| id).collect())
}

/// The keys of the entries that have a row.
pub async fn rows() -> laravel::Result<Vec<i64>> {
    laravel::db::table("content_search")
        .order_by(laravel::db::col("entry_id").asc())
        .pluck("entry_id")
        .await
}

/// The statements that ran since the last asking and name the table, or one that belongs to it.
pub fn asked_of_the_table() -> impl Fn() -> Vec<String> {
    let seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
    let keep = std::sync::Arc::clone(&seen);
    laravel::db::listen(move |query| {
        if query.sql.contains("content_search") {
            keep.lock().unwrap().push(query.sql.to_string());
        }
    });

    move || std::mem::take(&mut *seen.lock().unwrap())
}

/// Takes the table out, with the second one that it has on SQLite.
pub async fn drop_it() -> laravel::Result<()> {
    for table in ["content_search_words", "content_search"] {
        db::default_connection()?.schema().drop_if_exists(table).await?;
    }

    Ok(())
}

/// A public post with this title and text.
pub async fn post(author: &Account, title: &str, body: &str) -> laravel::Result<Entry> {
    let mut post = under(Kind::Post, author, title, None).await?;
    update!(post { body: body }).await?;

    Ok(post)
}

async fn run(sql: &str) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql.to_owned()))
        .unprepared()
        .await
        .map(drop)
}

/// What keeps every search from its end: somebody else has the table, or on SQLite, where a reader waits for nobody, the
/// entries are more than anything can count.
pub struct InTheWay(Option<(oneshot::Sender<()>, JoinHandle<laravel::Result<()>>)>);

impl InTheWay {
    pub async fn of_every_search() -> laravel::Result<Self> {
        if driver() == "sqlite" {
            run("alter table content_entries rename to content_entries_kept").await?;
            run(
                "create view content_entries as select rowid, * from content_entries_kept where \
                 (with recursive n (i) as (select 1 union all select i + 1 from n) select count(*) from n) > 0",
            )
            .await?;
            return Ok(Self(None));
        }
        let (let_go, waits) = oneshot::channel::<()>();
        let (is_held, held) = oneshot::channel::<()>();
        let holds = task::spawn(async {
            db::transaction(async |tx| {
                let (hold, end) = if driver() == "postgres" {
                    ("lock table content_search in access exclusive mode", "select 1")
                } else {
                    ("lock tables content_search write", "unlock tables")
                };
                tx.query(hold).unprepared().await?;
                let _ = is_held.send(());
                let _ = waits.await;
                tx.query(end).unprepared().await.map(drop)
            })
            .await
        });
        held.await.expect("it is held");

        Ok(Self(Some((let_go, holds))))
    }

    pub async fn goes_away(self) -> laravel::Result<()> {
        let Some((let_go, holds)) = self.0 else {
            run("drop view content_entries").await?;
            return run("alter table content_entries_kept rename to content_entries").await;
        };
        let _ = let_go.send(());

        holds.await?
    }
}

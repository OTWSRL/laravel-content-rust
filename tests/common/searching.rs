//! The table the search looks in, as the tests read it.

use super::*;
use laravel::db::AssertSqlSafe;
use otwdesign_content::{ContentType, Search};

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

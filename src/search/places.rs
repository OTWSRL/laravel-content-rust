//! How many searches go on at a time, and for how long.
//!
//! A search runs beside pages that people wait for, and one by a common word goes through thousands of entries. So each copy of
//! the application has a few places for searches in each database, never more than half of its connections. Whoever finds them
//! taken waits for a moment, and holds nothing meanwhile.
//!
//! The database itself ends a statement that takes too long. A limit in the program alone would leave it running there for
//! nobody, and give its place to the next. So a place is given back when the database is through, and not when the visitor is
//! gone.

use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use laravel::db::{self, AssertSqlSafe, Builder, Driver, FromRow};
use laravel::http::StatusCode;
use laravel::http::header::{HeaderValue, RETRY_AFTER};
use laravel::task::{self, TimedOut};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::mending::Said;
use crate::on_each;

/// So many searches of one copy of the application are on their way in one database at most.
const AT_ONCE: u32 = 4;
/// So many wait for a place, and for so long. Fifty who search at the same moment all have their turn, and whoever waits holds no
/// connection.
const IN_LINE: usize = 64;
const WAITS_FOR: Duration = Duration::from_secs(2);

/// How long one statement may take: the database ends it then.
const A_STATEMENT: Duration = Duration::from_secs(3);
/// And how long a visitor waits for all of a search that has its place. A statement that is begun before that goes on to its
/// own end.
const ALL_OF_IT: Duration = Duration::from_secs(5);
/// A server that has said nothing for so long is taken for gone.
const IS_BROKEN: Duration = Duration::from_secs(30);

/// The error of a search for which there is no place, or which took too long. Whoever asks again in a moment may be answered.
///
/// As the answer of a handler it is a `429` with a `Retry-After`. It says that the site has many searches at the moment, and
/// nothing of how often this visitor asked. Match it with `error.is::<SearchIsBusy>()` to say so on a page of your own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchIsBusy;

impl fmt::Display for SearchIsBusy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("There are too many searches at the moment. Try again in a moment.")
    }
}

impl Error for SearchIsBusy {}

/// After how many seconds whoever was turned away may ask again.
pub(crate) const ASK_AGAIN_AFTER: HeaderValue = HeaderValue::from_static("5");

impl SearchIsBusy {
    /// As it is handed over. It is no error of the server's own: each of those is written to the log and says nothing to the
    /// visitor, and what stands in front of several copies may take this one for broken.
    fn error() -> laravel::Error {
        laravel::Error::new(StatusCode::TOO_MANY_REQUESTS, Self).with_header(RETRY_AFTER, ASK_AGAIN_AFTER)
    }
}

/// The places for searches in one database.
#[derive(Debug, Default)]
pub(super) struct Places {
    free: OnceLock<Arc<Semaphore>>,
    waiting: AtomicUsize,
    said: Said,
}

/// How many places there are where an application has `connections` at most.
const fn places(connections: u32) -> usize {
    let half = connections / 2;
    let places = if half < AT_ONCE { half } else { AT_ONCE };

    if places == 0 { 1 } else { places as usize }
}

/// Whoever waits for a place is counted for as long as they wait.
struct InLine<'a>(&'a AtomicUsize);

impl<'a> InLine<'a> {
    /// `None` where the line is long enough.
    fn at_the_end_of(waiting: &'a AtomicUsize) -> Option<Self> {
        let before = waiting.fetch_add(1, Ordering::AcqRel);
        let it = Self(waiting);

        (before < IN_LINE).then_some(it)
    }
}

impl Drop for InLine<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Places {
    /// A place for one search, which is free again when this is dropped.
    async fn take(&self, connections: u32) -> Result<OwnedSemaphorePermit, SearchIsBusy> {
        let free = self.free.get_or_init(|| Arc::new(Semaphore::new(places(connections))));
        if let Ok(place) = Arc::clone(free).try_acquire_owned() {
            return Ok(place);
        }
        let _waits = InLine::at_the_end_of(&self.waiting).ok_or(SearchIsBusy)?;
        let place = task::timeout(WAITS_FOR, Arc::clone(free).acquire_owned()).await;

        place.ok().and_then(Result::ok).ok_or(SearchIsBusy)
    }

    /// Says in the log that somebody was turned away: once a minute at most, and nothing of what was looked for.
    fn turned_away(&self, why: &str) {
        if self.said.is_due() {
            tracing::warn!(
                connection = on_each::connection(),
                "Content: a search was turned away with \"try again in a moment\": {why}. This is said once a minute at most"
            );
        }
    }
}

/// Runs `look`, which reads for one search, in a place of its own.
///
/// It goes on in a task of its own when whoever asked is gone, until the database is through with it. Inside a transaction it
/// runs there, since nobody else sees what that has changed.
///
/// # Errors
///
/// Fails with [`SearchIsBusy`] where no place is free, or where it isn't through in time, and with what the database says.
pub(super) async fn in_a_place<T, Look>(look: impl FnOnce(Time) -> Look) -> laravel::Result<T>
where
    T: Send + 'static,
    Look: Future<Output = laravel::Result<T>> + Send + 'static,
{
    let places = on_each::here::<Places>().await?;
    let connection = db::default_connection()?;
    let Ok(place) = places.take(connection.configuration().max_connections).await else {
        places.turned_away("as many were on their way as this copy of the application has places for");

        return Err(SearchIsBusy::error());
    };
    let look = look(Time {
        driver: connection.driver(),
        began: Instant::now(),
    });
    // Of its own on the heap: it is large, and whoever asks may have little room left on the stack.
    let look = Box::pin(async move {
        let found = look.await;
        drop(place);

        found
    });
    let found = if db::in_transaction()? {
        look.await
    } else {
        task::timeout(ALL_OF_IT, task::spawn(look))
            .await
            .and_then(|ended| ended.map_err(laravel::Error::from))
            .flatten()
    };

    found.map_err(|error| {
        if !took_too_long(&error) {
            return error;
        }
        places.turned_away("it took too long");

        SearchIsBusy::error()
    })
}

/// The time of one search, and where it is looked for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Time {
    pub(super) driver: Driver,
    began: Instant,
}

impl Time {
    /// Runs `looks`, all the statements of a search, so that PostgreSQL itself ends each of them in time. What the others have to
    /// be told stands in each statement.
    pub(super) async fn limits<T>(&self, looks: impl Future<Output = laravel::Result<T>>) -> laravel::Result<T> {
        if self.driver != Driver::Postgres {
            return looks.await;
        }
        // What is set here is so until this ends, also where it is a part of another transaction.
        let mut apart = db::begin().await?;
        let found = apart
            .scope(async |_| {
                as_a_search_needs_it().await?;

                looks.await
            })
            .await;
        apart.rollback().await?;

        found
    }

    /// Runs one statement of them that reads. None is begun that nobody waits for any more.
    pub(super) async fn select<T: FromRow>(&self, query: Builder) -> laravel::Result<Vec<T>> {
        if self.began.elapsed() > ALL_OF_IT {
            return Err(SearchIsBusy::error());
        }
        let sql = query.to_sql()?;
        // Made of the package's own words and of placeholders: what somebody typed is handed over beside it.
        let select = db::default_connection()?.query(AssertSqlSafe(in_time(self.driver, sql.text())));
        let select = sql
            .bindings()
            .iter()
            .fold(select, |select, value| select.bind(value.clone()));
        // SQLite has no server to end it, and ends it itself when nobody waits any more. Of the others nothing is heard behind
        // their limit where the connection is broken, and while MySQL looks into its index, which it ends for nobody.
        let waits = if self.driver == Driver::Sqlite {
            A_STATEMENT
        } else {
            IS_BROKEN
        };

        task::timeout(waits, select.select_as::<T>()).await?
    }
}

/// Sets PostgreSQL's limit of time for each statement that follows in this transaction, the server's own where that is shorter,
/// and has it take the way by the index of the words. Left to itself it reads all rows of the table for a common word, which
/// takes fifty times as long, and plans the statement anew for each search.
async fn as_a_search_needs_it() -> laravel::Result<()> {
    let limit = format!("{}ms", A_STATEMENT.as_millis());
    db::query!(
        "select set_config('statement_timeout', \
                case when current_setting('statement_timeout')::interval between interval '1 ms' and {limit}::text::interval \
                     then current_setting('statement_timeout') else {limit}::text end, true), \
            set_config('enable_seqscan', 'off', true), \
            set_config('jit', 'off', true), \
            case when current_setting('server_version_num')::int >= 120000 \
                 then set_config('plan_cache_mode', 'force_generic_plan', true) end"
    )
    .select()
    .await?;

    Ok(())
}

/// `select`, a statement that reads, with the limit of time in it where a database takes that from the statement.
fn in_time(driver: Driver, select: &str) -> String {
    match driver {
        Driver::MySql => {
            let rest = select.strip_prefix("select").unwrap_or_default();

            format!("select /*+ MAX_EXECUTION_TIME({}) */{rest}", A_STATEMENT.as_millis())
        }
        Driver::MariaDb => format!(
            "set statement max_statement_time = {} for {select}",
            A_STATEMENT.as_secs()
        ),
        _ => select.to_owned(),
    }
}

/// Whether `error` says that a statement was ended for the time it took, or waited for a table that something else holds.
fn took_too_long(error: &laravel::Error) -> bool {
    if error.is::<TimedOut>() || error.is::<SearchIsBusy>() {
        return true;
    }
    let server = error
        .downcast_ref::<db::DatabaseError>()
        .and_then(db::DatabaseError::as_server_error);

    server.is_some_and(|server| {
        matches!(server.mysql_errno, Some(1205 | 1969 | 3024))
            || matches!(server.code.as_deref(), Some("57014" | "55P03"))
    })
}

#[cfg(test)]
mod tests {
    use tokio::task::{JoinSet, yield_now};

    use super::*;

    /// Runs `test` in one thread, where each who asks comes as far as their turn goes before the next one does.
    fn one_after_another(test: impl Future<Output = ()>) {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(test);
    }

    #[test]
    fn fifty_who_search_at_once_all_have_their_turn() {
        one_after_another(async {
            let places = Arc::new(Places::default());
            let mut asked = JoinSet::new();
            for _ in 0..50 {
                let places = Arc::clone(&places);
                asked.spawn(async move {
                    let place = places.take(100).await;
                    // The others ask while this one searches.
                    yield_now().await;

                    place.is_ok()
                });
            }
            assert!(asked.join_all().await.into_iter().all(|had_one| had_one));
        });
    }

    #[test]
    fn the_line_has_an_end_and_who_comes_behind_it_is_told_at_once() {
        one_after_another(async {
            let places = Arc::new(Places::default());
            let mut searching = Vec::new();
            for _ in 0..AT_ONCE {
                searching.push(places.take(100).await.expect("a free place"));
            }
            let mut asked = JoinSet::new();
            for _ in 0..IN_LINE + 3 {
                let places = Arc::clone(&places);
                asked.spawn(async move { places.take(100).await.map(drop) });
            }
            for _ in 0..IN_LINE + 3 {
                yield_now().await;
            }
            let mut told = Vec::new();
            while let Some(answer) = asked.try_join_next() {
                told.push(answer.unwrap());
            }
            assert_eq!(told, [Err(SearchIsBusy); 3]);

            // Whoever waits is still in line, and has their turn.
            searching.clear();
            assert_eq!(asked.join_all().await, vec![Ok(()); IN_LINE]);
            assert_eq!(places.waiting.load(Ordering::Acquire), 0);
        });
    }

    #[test]
    fn searches_have_half_of_the_connections_at_most() {
        for (connections, at_once) in [(0, 1), (1, 1), (2, 1), (3, 1), (4, 2), (7, 3), (8, 4), (100, 4)] {
            assert_eq!(places(connections), at_once, "of {connections}");
        }
    }

    #[test]
    fn a_database_is_told_of_the_limit_where_it_takes_it_from_the_statement() {
        let select = "select a from b";
        assert_eq!(
            in_time(Driver::MySql, select),
            "select /*+ MAX_EXECUTION_TIME(3000) */ a from b"
        );
        assert_eq!(
            in_time(Driver::MariaDb, select),
            "set statement max_statement_time = 3 for select a from b"
        );
        assert_eq!(in_time(Driver::Postgres, select), select);
    }
}

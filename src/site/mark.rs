//! How many changes the site has seen: one number, by which every copy of it knows whether what it has kept is still right.
//!
//! The number is the sum of a fixed number of rows. A change adds one to a row that no other change holds at that moment, in
//! its own transaction, so no change waits for another to say that it was made. The sum is another one from the moment the
//! change is kept, and not before: a page that was drawn while a change was on its way was drawn under the lower number, and
//! isn't right any more once the change is there, however late that is.

use laravel::db::{self, Driver, col};
use laravel::event::Event;
use laravel::time::Timestamp;

use crate::changes::ContentChanged;
use crate::entry::{Kind, Status, TABLE, driver};
use crate::registry::Registry;

/// Has every page of the theme drawn again when it is asked for next, in every copy of the site.
///
/// What is changed in the admin says so by itself. Call this where something else changes that a visitor sees: a package whose
/// [part](crate::Place) shows records of its own, or an import that writes past the models. It belongs into the change, in the
/// same transaction, so that it is kept or undone with it:
///
/// ```ignore
/// db::transaction(async |_| {
///     update!(offer { ends_at: tomorrow }).await?;
///     otwdesign_content::redraw_pages().await
/// })
/// .await?;
/// ```
///
/// It is one statement, and waits for no other change. In an application without a [theme](crate::Theme) it does nothing: where
/// the site is an application of its own beside this one, on the same database, both name the theme.
///
/// # Errors
///
/// Fails when the database can't be asked, or has no such table yet.
pub async fn redraw_pages() -> laravel::Result<()> {
    if laravel::resolve::<Registry>().await?.site.themed {
        changed().await?;
    }

    Ok(())
}

/// How many rows the migration writes.
const ROWS: i64 = 64;

/// How many changes the site has seen. It is asked where the application reads.
pub(crate) async fn now() -> laravel::Result<i64> {
    // A sum is a number of another kind on each database.
    let sum = match driver() {
        Some(Driver::Postgres) => db::query!("select cast(coalesce(sum(changes), 0) as bigint) from content_changes"),
        Some(Driver::MySql | Driver::MariaDb) => {
            db::query!("select cast(coalesce(sum(changes), 0) as signed) from content_changes")
        }
        _ => db::query!("select coalesce(sum(changes), 0) from content_changes"),
    };

    Ok(sum.scalar().await?.unwrap_or(0))
}

/// Hears of a change of the content, inside it. What no visitor sees, such as a draft that is saved, leaves every page as it is.
pub(crate) async fn content_changed(event: Event<ContentChanged>) -> laravel::Result<()> {
    if event.public {
        changed().await?;
    }

    Ok(())
}

/// Says that what visitors see is being changed. It belongs into the change: kept with it, and undone with it.
///
/// # Errors
///
/// What the database says. The change must not be kept then.
pub(crate) async fn changed() -> laravel::Result<()> {
    let took_a_free_one = match driver() {
        Some(Driver::Postgres) => db::query!(
            // Any of them, so that two changes seldom have the same: under an isolation level that is stricter than the
            // server's own, one that was written since this change began can't be written in it.
            "with free as (select id from content_changes order by random() limit 1 for update skip locked) \
             update content_changes set changes = changes + 1 from free where content_changes.id = free.id"
        ),
        Some(Driver::MySql | Driver::MariaDb) => db::query!(
            "update content_changes \
             join (select id from content_changes order by id limit 1 for update skip locked) free \
             on free.id = content_changes.id \
             set content_changes.changes = content_changes.changes + 1"
        ),
        // One writer works at a time.
        _ => db::query!("update content_changes set changes = changes + 1 where id = 1"),
    };
    if took_a_free_one.update().await? > 0 {
        return Ok(());
    }
    // Sixty-four others are at work, and this one waits for one of them, or the rows are gone.
    let row = laravel::now().timestamp().as_microsecond().rem_euclid(ROWS) + 1;
    let again = match driver() {
        Some(Driver::MySql | Driver::MariaDb) => db::query!(
            "insert into content_changes (id, changes) values ({row}, 1) on duplicate key update changes = changes + 1"
        ),
        _ => db::query!(
            "insert into content_changes (id, changes) values ({row}, 1) \
             on conflict (id) do update set changes = content_changes.changes + 1"
        ),
    };
    again.update().await?;

    Ok(())
}

/// When the next of the planned entries of `kinds` is public. What is drawn now isn't right any more from then on.
pub(crate) async fn next_planned(kinds: &[Kind], now: Timestamp) -> laravel::Result<Option<Timestamp>> {
    let kinds: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();

    db::table(TABLE)
        .filter(col("type").is_in(kinds) & col("status").eq(Status::Publish.name()) & col("published_at").gt(now))
        .min("published_at")
        .await
}

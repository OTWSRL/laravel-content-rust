//! What the application has read of the site, in memory for as long as it is right.

use std::any::{Any, TypeId};
use std::sync::Arc;

use laravel::time::{Timestamp, ToSpan};
use laravel::{db, lang, task};

use crate::on_each;

use super::engine::Engine;
use super::mark;
use super::serve::{TAKES, facts_of};
use super::shelf::{Lasting, Shelf, Turn, arrival};

/// Reads something of the site with `read`, and remembers it until something that a visitor sees is changed.
///
/// It is for what many answers of the application need, that are not the same for everybody: all pages in their order, to say
/// where each of the results of a search stands. An answer that is the same for everybody is better kept whole, with
/// [`kept_like_a_page`](crate::kept_like_a_page).
///
/// ```no_run
/// use otwdesign_content::{Kind, PageInTree, remembered, tree_of};
///
/// struct AllPages(Vec<PageInTree>);
///
/// async fn path_of_page(id: i64) -> laravel::Result<Option<String>> {
///     let pages = remembered(|| async { Ok(AllPages(tree_of(Kind::Page).await?)) }).await?;
///
///     Ok(pages.0.iter().find(|page| page.id == id).map(|page| page.path.clone()))
/// }
/// ```
///
/// - **One value of each type is remembered,** in each language. So give what you read a type of its own, as above, and always
///   read the same into it.
/// - **Nothing of who asks may be in it.** The next one is given the same.
/// - **It costs the one short question** that a kept page does, which says whether anything was changed.
/// - **It stays in memory,** beside the 24 MB of the pages, in each copy of the application: 64 of them at the most, those that
///   are asked for. So it is for a list, and not for the texts of all entries.
/// - **One reads for all who ask at the same moment,** also right after a change. Where that one fails or breaks off, each of the
///   others reads for itself.
/// - **Inside a transaction** it is read for this call alone.
/// - **What it has of other records** than entries changes where whoever changes them says so, with
///   [`redraw_pages`](crate::redraw_pages). It is never older than ten minutes.
///
/// # Errors
///
/// What `read` fails with, what the database said, or that the site has no theme.
pub async fn remembered<T, F, A>(read: F) -> laravel::Result<Arc<T>>
where
    T: Send + Sync + 'static,
    F: FnOnce() -> A,
    A: Future<Output = laravel::Result<T>>,
{
    let engine: Arc<Engine> = laravel::resolve::<Engine>()
        .await
        .map_err(|error| laravel::Error::msg(format!("`remembered` needs a site with a theme: {error:#}")))?
        .into();
    // What a change has made may be undone, and then the number it would be remembered under is the next one's.
    if db::in_transaction()? {
        return Ok(Arc::new(read().await?));
    }
    let shelf = on_each::here::<Shelf>().await?;
    let mark = mark::now().await?;
    let name = (lang::locale(), TypeId::of::<T>());
    let there = || {
        let there = shelf.remembered().get(&name, mark, laravel::now().timestamp())?;

        there.what.downcast::<T>().ok()
    };
    if let Some(there) = there() {
        return Ok(there);
    }
    // No address has such a name, so no page is waited for in its place.
    let _reading = match shelf.turn(&format!("{:?} {}", name.1, name.0), mark) {
        Turn::Draws(reading) => Some(reading),
        Turn::Waits(reading) => {
            // It is there by the time that the one who reads it lets go.
            let _ = task::timeout(TAKES.seconds(), arrival(reading)).await;
            if let Some(there) = there() {
                return Ok(there);
            }

            None
        }
    };
    // Before anything is read: so it is asked where the change was made that it goes by.
    let facts = facts_of(&engine, Some(&shelf), &name.0, mark).await?;
    let what = Arc::new(read().await?);
    let remembered = Remembered {
        what: Arc::<T>::clone(&what),
        mark,
        until: facts.until,
    };
    shelf.remembered().put(name, remembered, laravel::now().timestamp());

    Ok(what)
}

/// A value of whatever type, and how long it is right.
#[derive(Debug, Clone)]
pub(crate) struct Remembered {
    what: Arc<dyn Any + Send + Sync>,
    mark: i64,
    until: Timestamp,
}

impl Lasting for Remembered {
    fn mark(&self) -> i64 {
        self.mark
    }

    fn until(&self) -> Timestamp {
        self.until
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_thinks_of_languages_fills_no_memory() {
        let (shelf, now) = (Shelf::default(), Timestamp::UNIX_EPOCH);
        let name = |number: usize| (format!("x-{number}"), TypeId::of::<String>());
        let asked = name(1_000);
        let value = || Remembered {
            what: Arc::new(String::new()),
            mark: 1,
            until: Timestamp::MAX,
        };
        shelf.remembered().put(asked.clone(), value(), now);
        for number in 0..100 {
            shelf.remembered().put(name(number), value(), now);
            assert!(shelf.remembered().get(&asked, 1, now).is_some(), "{number}");
        }
        let held = (0..100)
            .rev()
            .filter(|number| shelf.remembered().get(&name(*number), 1, now).is_some())
            .count();
        assert!((30..=64).contains(&held), "{held}");
    }
}

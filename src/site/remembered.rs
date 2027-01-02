//! What the application has read of the site, in memory for as long as it is right.

use std::any::{Any, TypeId};
use std::sync::Arc;

use laravel::time::Timestamp;
use laravel::{db, lang};

use crate::on_each;

use super::engine::Engine;
use super::mark;
use super::serve::facts_of;
use super::shelf::{Lasting, Shelf};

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
/// - **It stays in memory,** beside the 24 MB of the pages, in each copy of the application. So it is for a list, and not for the
///   texts of all entries.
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
    let there = shelf.remembered().get(&name, mark, laravel::now().timestamp());
    if let Some(there) = there.and_then(|there| there.what.downcast::<T>().ok()) {
        return Ok(there);
    }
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

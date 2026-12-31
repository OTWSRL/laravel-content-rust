//! An entry in brief: what a list, a menu or a sitemap shows of it, read without its body.

use laravel::db::{self, Builder, col};
use laravel::time::Timestamp;
use serde::Serialize;

#[cfg(doc)]
use crate::entry::Entry;
use crate::entry::{Kind, Published, TABLE};
use crate::few::those_of;

/// A published entry without its body, as [`Published::in_brief`] reads it.
///
/// **It has no body.** A page that prints one reads an [`Entry`], by [`Published::get`] or
/// [`find_published`](crate::find_published). It is a type of its own for that reason: an `Entry` whose body was left
/// out would look like one whose body is empty.
///
/// Everything in it is text, to escape in a page: a title and an excerpt are what somebody typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, db::FromRow)]
pub struct Brief {
    /// The entry's key: what [`filed_by_key`](crate::filed_by_key) takes.
    pub id: i64,
    /// Whether it is a post or a page.
    pub kind: Kind,
    /// The title, as plain text.
    pub title: String,
    /// The slug the public finds the entry by, and [`find_published`](crate::find_published) too. In a link it is one
    /// part of the path, percent-encoded: a row that something else wrote can hold anything in it.
    pub public_slug: String,
    /// A short summary, as plain text.
    pub excerpt: String,
    /// The key of the application's user who wrote it.
    pub author_id: i64,
    /// A page's parent page, whether that one is public or not.
    pub parent_id: Option<i64>,
    /// A page's place among its siblings: lower numbers first.
    pub menu_order: i32,
    /// The id of its featured image in the admin's library, or nothing.
    pub featured_media: Option<i64>,
    /// When it was published.
    pub published_at: Timestamp,
    /// When it was last saved.
    pub updated_at: Timestamp,
}

impl Published {
    /// The entries without their bodies, for a list, a menu or a sitemap. They are the entries that [`get`](Self::get)
    /// hands out, in the same order and by as many statements.
    ///
    /// ```ignore
    /// for post in published(Kind::Post).limit(10).in_brief().await? {
    ///     // post.title, post.public_slug, post.excerpt …
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the database's error when a query fails.
    pub async fn in_brief(self) -> laravel::Result<Vec<Brief>> {
        let Some(keys) = self.within_terms(self.wanted()).await? else {
            return in_brief(self.of(db::table(TABLE))).get().await;
        };
        let mut entries = in_brief(those_of(keys)).get::<Brief>().await?;
        self.put_in_order(&mut entries, |entry| (entry.published_at, entry.id));

        Ok(entries)
    }
}

/// `entries` with the columns a [`Brief`] is read from.
pub(crate) fn in_brief(entries: Builder) -> Builder {
    entries
        .select([
            "id",
            "title",
            "public_slug",
            "excerpt",
            "author_id",
            "parent_id",
            "menu_order",
            "featured_media",
            "published_at",
            "updated_at",
        ])
        .add_select([col("type").alias("kind")])
}

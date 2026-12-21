//! An entry: a post or a page, and how the application's own pages read what is published.

use laravel::db::{self, Builder, Condition};
use laravel::model::{Changes, Draft, Hooks, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::rules::Standing;
use crate::when::Zone;

/// The table every entry lives in, whatever its kind. It carries the package's own prefix, so
/// an application's `posts` or `pages` table is never in its way.
pub const TABLE: &str = "otw_content_entries";

/// What kind of content an entry is. It is the `type` column of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A post.
    Post,
    /// A page.
    Page,
}

impl Kind {
    /// The kind's name in the table and in a slug that has nothing else to be made of: `post`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Post => "post",
            Self::Page => "page",
        }
    }
}

/// Where an entry stands. A scheduled entry has no status of its own: it is one that is
/// [`Publish`](Self::Publish) with a date still to come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Being written.
    Draft,
    /// Waiting for someone who may publish it.
    Pending,
    /// Published, from its date on.
    Publish,
    /// In the Trash.
    Trash,
}

impl Status {
    /// The status as the table stores it: `draft`, `pending`, `publish` or `trash`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Pending => "pending",
            Self::Publish => "publish",
            Self::Trash => "trash",
        }
    }

    /// The status a stored name stands for.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        [Self::Draft, Self::Pending, Self::Publish, Self::Trash]
            .into_iter()
            .find(|status| status.name() == name)
    }

    /// The status as a person reads it, in WordPress's words.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Pending => "Pending Review",
            Self::Publish => "Published",
            Self::Trash => "Trash",
        }
    }
}

/// A post or a page.
///
/// The admin's screens write entries. The application's own pages read them, through
/// [`published`] and [`find_published`], which hand out only what the public may see.
#[model(table = "otw_content_entries", hooks)]
pub struct Entry {
    /// The entry's key.
    pub id: i64,
    /// Whether it is a post or a page.
    #[column("type")]
    pub kind: Kind,
    /// The title, as plain text.
    pub title: String,
    /// The entry's name in an address: lowercase letters, digits and hyphens, and no other
    /// entry of its kind has the same.
    pub slug: String,
    /// The body, as HTML. What the admin's editor saved has been cleaned by the admin: no
    /// script, no event handler, no frame, no form. What the application writes here itself is
    /// the application's to clean (`otwdesign_admin::clean_html`).
    pub body: String,
    /// A short summary, as plain text.
    pub excerpt: String,
    /// Where it stands.
    pub status: Status,
    /// The status an entry in the Trash had before, which restoring gives back.
    pub trashed_status: Option<Status>,
    /// The key of the application's user who wrote it.
    pub author_id: i64,
    /// A page's parent page.
    pub parent_id: Option<i64>,
    /// A page's place among its siblings: lower numbers first.
    #[default]
    pub menu_order: i32,
    /// When the entry is, or will be, published. Until it is published, this is the time of
    /// its last save, or the later time chosen for it.
    pub published_at: Timestamp,
    /// The year and month of [`published_at`](Self::published_at) in the application's time
    /// zone, as 202612. It is kept in step with the date whenever the entry is saved.
    pub month: i32,
    /// When it was added.
    pub created_at: Timestamp,
    /// When it was last saved.
    pub updated_at: Timestamp,
}

/// Keeps an entry's month in step with its date, wherever the entry is written from.
impl Hooks for Entry {
    async fn creating(entry: &mut Draft<Self>) -> laravel::Result<()> {
        if let Some(date) = entry.get(Self::published_at).copied() {
            entry.set(Self::month, Zone::of_application().month(date));
        }

        Ok(())
    }

    async fn updating(&mut self, _: &Changes<Self>) -> laravel::Result<()> {
        self.month = Zone::of_application().month(self.published_at);

        Ok(())
    }
}

impl Entry {
    /// Whether the public may see the entry now: it is published, and its date has come.
    #[must_use]
    pub fn is_public(&self) -> bool {
        self.standing().is_public(laravel::now().timestamp())
    }

    /// Whether the entry is published for a time still to come.
    #[must_use]
    pub fn is_scheduled(&self) -> bool {
        self.status == Status::Publish && !self.is_public()
    }

    pub(crate) const fn standing(&self) -> Standing {
        Standing {
            author_id: self.author_id,
            status: self.status,
            trashed_status: self.trashed_status,
            published_at: self.published_at,
        }
    }
}

/// Entries that are `status`, by the status's own spelling.
///
/// The status is asked for twice. MySQL and MariaDB read `Publish`, and MariaDB `publish `, as
/// the status `publish`; the second asking takes the spelling as it is written. So a row that
/// something else stored under a status of its own is that status on no database: it is not
/// public, and no view of the list counts or shows it.
pub(crate) fn status_is(status: Status) -> Condition {
    Entry::status.eq(status) & db::col("status").like_case_sensitive(status.name())
}

/// Entries in one of the four statuses there are.
pub(crate) fn status_known() -> Condition {
    db::any([Status::Draft, Status::Pending, Status::Publish, Status::Trash].map(status_is))
}

/// What makes an entry public at `now`: it is published, and its date has come. A draft, an
/// entry waiting for review, one in the Trash and one scheduled for later are not.
pub(crate) fn public_at(now: Timestamp) -> Condition {
    status_is(Status::Publish) & Entry::published_at.le(now)
}

/// Entries of `kind`, by the kind's own spelling, for the same reason.
pub(crate) fn of_kind(kind: Kind) -> Condition {
    Entry::kind.eq(kind) & db::col("type").like_case_sensitive(kind.name())
}

/// The published entries of one kind, newest first: what the application's own pages may show.
/// An entry scheduled for later is not among them until its time comes, and nothing has to run
/// for it to appear: every call asks for what is public at that moment.
///
/// It is a query, so that a page takes only what it shows:
///
/// ```ignore
/// use otwdesign_content::{Kind, published};
///
/// let latest = published(Kind::Post).limit(10).get().await?;
/// ```
///
/// A filter the application adds narrows it. The body of each entry is HTML: print it as HTML,
/// and everything else as text.
#[must_use]
pub fn published(kind: Kind) -> Builder<Entry> {
    Entry::query()
        .filter(of_kind(kind) & public_at(laravel::now().timestamp()))
        .order_by(Entry::published_at.desc())
        .order_by(Entry::id.desc())
}

/// The published entry of `kind` whose slug is `slug`, or `None`: there is none, or it isn't
/// public now.
///
/// ```ignore
/// let Some(page) = otwdesign_content::find_published(Kind::Page, &slug).await? else {
///     laravel::abort!(404);
/// };
/// ```
///
/// A slug is lowercase letters, digits and hyphens. Anything else finds nothing, whatever the
/// database makes of capitals and accents.
pub async fn find_published(kind: Kind, slug: &str) -> laravel::Result<Option<Entry>> {
    if !crate::slug::is_plain(slug) {
        return Ok(None);
    }

    published(kind).filter(Entry::slug.eq(slug)).first().await
}

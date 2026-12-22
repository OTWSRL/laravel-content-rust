//! An entry: a post or a page, and how the application's own pages read what is published.

use laravel::db::{self, Builder, Condition, IntoCondition};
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
    /// A status this version doesn't know, whatever its spelling: something else wrote the row.
    /// Such an entry is not public. The admin reads it as a draft that only someone who may
    /// edit other people's entries is shown, and no form sets it.
    #[serde(other)]
    Unknown,
}

impl Status {
    /// The status as the table stores it: `draft`, `pending`, `publish` or `trash`. A status
    /// this version doesn't know is `unknown` here, whatever the row holds.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Pending => "pending",
            Self::Publish => "publish",
            Self::Trash => "trash",
            Self::Unknown => "unknown",
        }
    }

    /// The status a stored name stands for, when it is one of the four there are.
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
            Self::Unknown => "Unknown",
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
    /// The entry's name in an address: lowercase letters, digits and hyphens. Until the entry
    /// is published it is the slug its author asked for, and other entries may have the same.
    pub slug: String,
    /// The slug the public finds the entry by: [`slug`](Self::slug) while the entry is published
    /// or scheduled, and nothing otherwise. No two entries of one kind share one, by the table's
    /// unique index. It follows the status and the slug whenever the entry is saved.
    pub public_slug: Option<String>,
    /// The body, as HTML. What the admin's editor saved has been cleaned by the admin: no
    /// script, no event handler, no frame, no form. What the application writes here itself is
    /// the application's to clean (`otwdesign_admin::clean_html`).
    pub body: String,
    /// A short summary, as plain text.
    pub excerpt: String,
    /// Where it stands.
    pub status: Status,
    /// The status an entry in the Trash had before. It decides who may restore the entry or
    /// delete it for good; restoring gives a draft, whatever it was.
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

/// Keeps an entry's month in step with its date, and its public slug in step with its status
/// and its slug, wherever the entry is written from.
impl Hooks for Entry {
    async fn creating(entry: &mut Draft<Self>) -> laravel::Result<()> {
        if let Some(date) = entry.get(Self::published_at).copied() {
            entry.set(Self::month, Zone::of_application().month(date));
        }
        let public = match (entry.get(Self::status), entry.get(Self::slug)) {
            (Some(Status::Publish), Some(slug)) => Some(slug.clone()),
            _ => None,
        };
        entry.set(Self::public_slug, public);

        Ok(())
    }

    async fn updating(&mut self, _: &Changes<Self>) -> laravel::Result<()> {
        self.month = Zone::of_application().month(self.published_at);
        self.public_slug = (self.status == Status::Publish).then(|| self.slug.clone());

        Ok(())
    }
}

impl Entry {
    /// Whether the public may see the entry now: it is published, its date has come, and it
    /// has the slug the public finds it by.
    #[must_use]
    pub fn is_public(&self) -> bool {
        self.standing().is_public(laravel::now().timestamp()) && self.public_slug.is_some()
    }

    /// Whether the entry is published for a time still to come.
    #[must_use]
    pub fn is_scheduled(&self) -> bool {
        let standing = self.standing();

        standing.status == Status::Publish && !standing.is_public(laravel::now().timestamp())
    }

    pub(crate) fn standing(&self) -> Standing {
        Standing::of(self.author_id, self.status, self.trashed_status, self.published_at)
    }
}

/// The four statuses there are.
const STATUSES: [Status; 4] = [Status::Draft, Status::Pending, Status::Publish, Status::Trash];

/// Rows whose `column` holds `status`, by the status's own spelling.
///
/// The status is asked for twice. MySQL and MariaDB read `Publish`, and MariaDB `publish `, as
/// the status `publish`; the second asking takes the spelling as it is written. So a row that
/// something else stored under a status of its own is that status on no database.
fn spelled(column: &'static str, status: Status) -> Condition {
    db::col(column).eq(status.name()) & db::col(column).like_case_sensitive(status.name())
}

/// Rows whose status and remembered status are ones this version knows. Any other row is read
/// as a draft that only someone who may edit other people's entries is shown: see
/// [`Standing::of`], which says the same of a row in hand.
pub(crate) fn known() -> Condition {
    let remembered =
        Entry::trashed_status.is_null() | db::any(STATUSES.map(|status| spelled("trashed_status", status)));

    db::any(STATUSES.map(|status| spelled("status", status))) & remembered
}

/// Entries that stand as `status`: it is their status, by its own spelling, and nothing else
/// about the row makes it a row this version doesn't know.
pub(crate) fn stands(status: Status) -> Condition {
    spelled("status", status) & known()
}

/// What makes an entry public at `now`: it is published, and its date has come. A draft, an
/// entry waiting for review, one in the Trash and one scheduled for later are not.
pub(crate) fn public_at(now: Timestamp) -> Condition {
    stands(Status::Publish) & Entry::published_at.le(now)
}

/// What narrows a query to the entries the person `me` is shown, when they aren't shown all:
/// the same rule as [`Standing`]'s, asked of the database. A list's search, its counts and its
/// page of rows, and the reading of one entry for its form, are all taken from what is left, so
/// nothing of an entry that isn't theirs to read answers through them.
pub(crate) fn shown_to(me: i64, sees_others: bool, now: Timestamp) -> Option<Condition> {
    (!sees_others).then(|| (Entry::author_id.eq(me) & known()) | public_at(now))
}

/// Entries of `kind`, by the kind's own spelling, for the same reason as [`spelled`]. A row of
/// a type this version doesn't know is of neither kind: no screen and no reading finds it.
pub(crate) fn of_kind(kind: Kind) -> Condition {
    Entry::kind.eq(kind) & db::col("type").like_case_sensitive(kind.name())
}

/// The published entries of one kind, newest first: what the application's own pages may show.
/// It is what [`published`] returns.
///
/// It is a query, so that a page takes only what it shows. [`get`](Self::get) reads it.
#[derive(Debug, Clone)]
pub struct Published {
    entries: Builder<Entry>,
    now: Timestamp,
}

impl Published {
    /// Narrows the entries by a condition of the application's own, such as
    /// `Entry::author_id.eq(7)`. It is handed nothing more by doing so.
    #[must_use]
    pub fn filter(mut self, condition: impl IntoCondition) -> Self {
        self.entries = self.entries.filter(condition);
        self
    }

    /// At most `entries` entries.
    #[must_use]
    pub fn limit(mut self, entries: u64) -> Self {
        self.entries = self.entries.limit(entries);
        self
    }

    /// Leaves out the first `entries` entries: with [`limit`](Self::limit), a later page.
    #[must_use]
    pub fn offset(mut self, entries: u64) -> Self {
        self.entries = self.entries.offset(entries);
        self
    }

    /// The entries.
    ///
    /// The database is asked for what is published and due. Each entry's date is then read
    /// again here, as a moment in time: SQLite keeps a date as text and compares it as text, so
    /// a row that something else wrote in another spelling of its date could pass there before
    /// its time. It doesn't pass here.
    ///
    /// # Errors
    ///
    /// Returns the database's error when the query fails.
    pub async fn get(self) -> laravel::Result<Vec<Entry>> {
        let now = self.now;
        let entries = self.entries.get().await?;

        Ok(entries.into_iter().filter(|entry| entry.published_at <= now).collect())
    }

    /// How many entries there are, as the database counts them: the number for a page's
    /// "1 of 12". On SQLite a row that something else wrote in another spelling of its date is
    /// counted by its text; [`get`](Self::get) is what decides whether it is handed out.
    ///
    /// # Errors
    ///
    /// Returns the database's error when the query fails.
    pub async fn count(self) -> laravel::Result<u64> {
        self.entries.count().await
    }
}

/// The published entries of one kind, newest first: what the application's own pages may show.
/// An entry scheduled for later is not among them until its time comes, and nothing has to run
/// for it to appear: every call asks for what is public at that moment.
///
/// ```ignore
/// use otwdesign_content::{Kind, published};
///
/// let latest = published(Kind::Post).limit(10).get().await?;
/// ```
///
/// The body of each entry is HTML: print it as HTML when it was written through the admin, and
/// everything else as text.
#[must_use]
pub fn published(kind: Kind) -> Published {
    let now = laravel::now().timestamp();

    Published {
        entries: Entry::query()
            .filter(of_kind(kind) & public_at(now) & !Entry::public_slug.is_null())
            .order_by(Entry::published_at.desc())
            .order_by(Entry::id.desc()),
        now,
    }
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
/// A slug is lowercase letters, digits and hyphens. Anything else finds nothing, and an entry is
/// found by its slug's exact spelling, whatever the database makes of capitals and accents.
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn find_published(kind: Kind, slug: &str) -> laravel::Result<Option<Entry>> {
    if !crate::slug::is_plain(slug) {
        return Ok(None);
    }
    let found = published(kind)
        .filter(Entry::public_slug.eq(slug))
        .limit(1)
        .get()
        .await?;

    // MySQL and MariaDB find `Summer-Sale` and `summér-sale` under `summer-sale`.
    Ok(found
        .into_iter()
        .find(|entry| entry.public_slug.as_deref() == Some(slug)))
}

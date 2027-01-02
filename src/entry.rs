//! An entry: a post, a page or one of a type that was added, and how the application's own pages read what is published.

use laravel::db::{self, AssertSqlSafe, Builder, Condition, Decode, Driver, IntoCondition, IntoExpr, Row, Selection};
use laravel::model::{Changes, Draft, Hooks, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::few::{Wanted, those_of};
pub use crate::kind::Kind;
use crate::on_site::refuse_to_save;
use crate::path::{all_above_are_public, is_a_part};
use crate::reading::carries;
use crate::rules::{Sight, Standing};
use crate::term::TermKind;
use crate::when::Zone;

/// The table every entry lives in, whatever its kind. It carries the package's own prefix, so
/// an application's `posts` or `pages` table is never in its way.
pub const TABLE: &str = "content_entries";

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
    /// edit other people's entries is shown, and no form sets it. See "Rows this version
    /// doesn't know" in the README for what else makes a row one.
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

/// A post, a page, or an entry of a type that was added.
///
/// The admin's screens write entries. The application's own pages read them, through
/// [`published`] and [`find_published`], which hand out only what the public may see.
///
/// A post is filed under categories and tags in Spatie's `taggables` table, under the name
/// `content_entry`.
#[model(table = "content_entries", morph = "content_entry", hooks)]
pub struct Entry {
    /// The entry's key.
    pub id: i64,
    /// Whether it is a post, a page or of a type that was added.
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
    ///
    /// Two entries of a [nested](crate::ContentType::nested) type may have the same slug, each under another one. So this
    /// says for one under another which that is, by its key: `12/install`. For a link to it ask
    /// [`path_of`](crate::path_of).
    pub public_slug: Option<String>,
    /// The body, as HTML to print as it is. It is what its writer saved through the admin:
    /// whoever holds the admin's `unfiltered_html` capability saves the HTML they wrote, scripts
    /// included, as in WordPress, and everyone else's is filtered by the admin first
    /// (`otwdesign_admin::filter_html`). What the application writes here itself is the
    /// application's to filter.
    pub body: String,
    /// A short summary, as plain text. An entry that a program adds without one has none.
    #[default]
    pub excerpt: String,
    /// Where it stands.
    pub status: Status,
    /// The status an entry in the Trash had before. It decides who may restore the entry or
    /// delete it for good; restoring gives a draft, whatever it was.
    pub trashed_status: Option<Status>,
    /// The key of the application's user who wrote it.
    pub author_id: i64,
    /// The one it stands under: a page's parent page, and for an entry of a nested type one of that type.
    pub parent_id: Option<i64>,
    /// Its place among its siblings, for a page and an entry of a nested type: lower numbers first.
    #[default]
    pub menu_order: i32,
    /// The entry's featured image: the id of a picture in the admin's library, or nothing. The
    /// library says which file it is, and the package it came with reads the pictures of a whole
    /// list in one go. A picture that was deleted there leaves its id here until the entry's form
    /// is next saved: an id with no picture behind it is no featured image.
    pub featured_media: Option<i64>,
    /// When the entry is, or will be, published. Until it is published, this is the time of
    /// its last save, or the later time chosen for it.
    pub published_at: Timestamp,
    /// The year and month of [`published_at`](Self::published_at) in the application's time
    /// zone, as 202612. It is kept in step with the date whenever the entry is saved, so a program leaves it out.
    #[default]
    pub month: i32,
    /// When it was added.
    pub created_at: Timestamp,
    /// When it was last saved.
    pub updated_at: Timestamp,
}

/// The columns an [`Entry`] is read from, without its body: for a statement that reads some entries whole and others not.
pub(crate) const ALL_BUT_THE_BODY: [&str; 16] = [
    "id",
    "type",
    "title",
    "slug",
    "public_slug",
    "excerpt",
    "status",
    "trashed_status",
    "author_id",
    "parent_id",
    "menu_order",
    "featured_media",
    "published_at",
    "month",
    "created_at",
    "updated_at",
];

/// Lets an application read and write what an entry is tagged with through Spatie's own calls.
impl spatie_tags::HasTags for Entry {
    type Tag = spatie_tags::Tag;
}

/// Keeps an entry's month in step with its date, and its public slug in step with its status
/// and its slug, wherever the entry is written from.
impl Hooks for Entry {
    async fn creating(entry: &mut Draft<Self>) -> laravel::Result<()> {
        if let Some(date) = entry.get(Self::published_at).copied() {
            entry.set(Self::month, Zone::of_application().month(date));
        }
        // The table asks for one, and has none of its own to give.
        if entry.get(Self::excerpt).is_none() {
            entry.set(Self::excerpt, String::new());
        }
        let parent = entry.get(Self::parent_id).copied().flatten();
        let public = match (entry.get(Self::kind), entry.get(Self::status), entry.get(Self::slug)) {
            (Some(kind), Some(status), Some(slug)) => a_public_slug(*kind, parent, *status, slug)?,
            _ => None,
        };
        entry.set(Self::public_slug, public);

        Ok(())
    }

    async fn updating(&mut self, _: &Changes<Self>) -> laravel::Result<()> {
        refuse_to_save()?;
        self.month = Zone::of_application().month(self.published_at);
        self.public_slug = a_public_slug(self.kind, self.parent_id, self.status, &self.slug)?;

        Ok(())
    }
}

/// The slug the public finds an entry by, from its status, its slug and where it stands: the slug
/// while the entry is published or scheduled, and nothing otherwise. The one place that says so,
/// for a row written through the model and for one the admin's save writes.
pub(crate) fn public_slug(kind: Kind, parent: Option<i64>, status: Status, slug: &str) -> Option<String> {
    (status == Status::Publish).then(|| in_its_place(kind, parent, slug))
}

/// `slug` as the table's unique index has it for an entry of `kind` that stands under `parent`.
///
/// A page and a post have their slug alone: no two of them share one, wherever they stand. In an added type two entries may
/// share one, each under another one. So what the index has for an entry under another begins with that one's key, and the
/// index holds apart what stands under one entry and nothing else. No slug has a `/` in it, so what stands before it is
/// always the key.
pub(crate) fn in_its_place(kind: Kind, parent: Option<i64>, slug: &str) -> String {
    match (kind, parent) {
        (Kind::Own(_), Some(parent)) => format!("{parent}/{slug}"),
        _ => slug.to_owned(),
    }
}

/// The slug within `public_slug`, as an entry of `kind` has it there: what [`in_its_place`] was given.
pub(crate) fn its_own_part(kind: Kind, public_slug: &str) -> &str {
    match (kind, public_slug.split_once('/')) {
        (Kind::Own(_), Some((_, slug))) => slug,
        _ => public_slug,
    }
}

/// Whether `public_slug` is one that leads to an entry of an added type under `parent`. Something else may have stored one of
/// another place, or one that no address can have.
pub(crate) fn is_in_its_place(kind: Kind, parent: Option<i64>, public_slug: &str) -> bool {
    let own = its_own_part(kind, public_slug);

    is_a_part(own) && in_its_place(kind, parent, own) == public_slug
}

/// [`public_slug`] for what a program writes. An entry of an added type is found part by part, so one that is to be public
/// has a slug that can be a part of an address. What posts and pages are written with was never asked for that.
fn a_public_slug(kind: Kind, parent: Option<i64>, status: Status, slug: &str) -> laravel::Result<Option<String>> {
    if matches!(kind, Kind::Own(_)) && status == Status::Publish && !is_a_part(slug) {
        return Err(laravel::Error::msg(format!(
            "an entry of the type `{}` was to be published under the slug {slug:?}, which can't be a part of an address: \
             write letters, digits and hyphens, without a `/`",
            kind.name()
        )));
    }

    Ok(public_slug(kind, parent, status, slug))
}

impl Entry {
    /// Whether the public may see the entry now, as far as the entry in hand says: it is
    /// published, its date has come, and nothing about it makes it a row this version doesn't
    /// know. [`published`] is what asks the database, and what a page should go by.
    #[must_use]
    pub fn is_public(&self) -> bool {
        self.standing().is_public(laravel::now().timestamp())
    }

    /// Whether the entry is published for a time still to come.
    #[must_use]
    pub fn is_scheduled(&self) -> bool {
        let standing = self.standing();

        standing.status == Status::Publish && !standing.is_public(laravel::now().timestamp())
    }

    pub(crate) fn standing(&self) -> Standing {
        let dated = [self.published_at, self.created_at, self.updated_at]
            .into_iter()
            .all(|date| (earliest()..=latest()).contains(&date));
        let addressed = self.status != Status::Publish || self.public_slug.is_some();

        Standing::of(
            self.author_id,
            self.status,
            self.trashed_status,
            Some(self.published_at),
            dated && addressed,
        )
    }
}

/// The earliest date an entry carries: the first moment of the year 1000, in UTC. Every
/// database's date-and-time column holds a date from here on.
pub(crate) const fn earliest() -> Timestamp {
    Timestamp::constant(-30_610_224_000, 0)
}

/// The latest date an entry carries: the first moment of 30 December 9999, in UTC. The framework
/// reads no moment after that day.
pub(crate) const fn latest() -> Timestamp {
    Timestamp::constant(253_402_128_000, 0)
}

/// A column read as a `T`, or as the empty `T` when the row holds nothing there or holds
/// something the framework can't read as one: a date outside its calendar, and on SQLite, where
/// a column takes anything, text in a number's place.
///
/// The reading is the framework's own. Only its refusal is taken here, as an answer: a row that
/// something else wrote must not be an error on a screen. [`known`] says in SQL which rows those
/// are, and such a row is read as a draft: see [`Standing::of`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Loose<T>(pub(crate) T);

impl<T: Decode + Default> Decode for Loose<T> {
    const NULLABLE: bool = true;

    fn decode(row: &Row, index: usize) -> laravel::Result<Self> {
        let read: laravel::Result<Option<T>> = Option::<T>::decode(row, index);

        Ok(Self(read.ok().flatten().unwrap_or_default()))
    }
}

/// The four statuses there are.
const STATUSES: [Status; 4] = [Status::Draft, Status::Pending, Status::Publish, Status::Trash];

/// How our own words stand in a statement on PostgreSQL: the kinds, the statuses, and the first and the last date.
///
/// **It says nothing of which entries are found.** Both ways are one rule, each part of it written once, below, and the
/// tests ask both about the same rows. It says which plan PostgreSQL makes, and how often.
///
/// PostgreSQL makes a plan for the values at hand each time a statement runs, which takes 0.1 to 0.3 ms, until the one
/// plan for all values looks no dearer. Of a word it isn't told it takes few rows to match, so a list's one plan looks
/// dear beside its own and is never taken.
///
/// - [`Written`](Self::Written), for all that isn't named below: the first page of a list, an entry by its address, its
///   neighbours, the admin's lists. The plan is made once, and by what the table holds: ten posts of 20,000 take 0.16 ms
///   in place of 0.29, and the admin's list 10.4 in place of 14.4.
/// - [`Bound`](Self::Bound), for what goes further into a list than [`FIRST_PAGE`], takes all of it or counts it, for
///   what a site narrows, and for the tags most posts have. Of a date bound at the run PostgreSQL takes a third of the
///   rows to be before it. With the words written that is the only guess left, and a wrong one here: the page in the
///   middle of 20,000 posts would put all of them in order, for 19.7 ms in place of 7.4, and a category's page would take
///   2.0 in place of 0.5 where nearly all posts are planned ones. With the words bound no size and no mixture of entries
///   was found where the one plan is a bad one.
///
/// The conditions stand in the order that was measured, one by one and not put together: without statistics PostgreSQL 11
/// reckons an entry by its address as dear by the index of the dates as by that of the addresses, and what they are and how
/// they stand is all that has it take the right one, for 0.08 ms and not 3.6.
///
/// SQLite has the words in the statement either way, and MySQL and MariaDB have them bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Words {
    /// In the statement itself.
    Written,
    /// Handed over at each run, as what a visitor asks for is.
    Bound,
}

/// The entries a list may go through and still have its plan made once: see [`Words`]. From about a third of all entries
/// on that plan is a bad one, so this is few enough for a site with a hundred posts.
const FIRST_PAGE: u64 = 20;

impl Words {
    /// Whether `column` holds `word`, letter for letter, asked with the word in the statement itself, where it stands there.
    ///
    /// On SQLite it always does: a statement is compiled anew at each run where a bound value might have it choose another
    /// index, as the pattern of a `glob` might, and what a column is compared with. The `+` keeps the pattern from being
    /// taken for bounds.
    ///
    /// On PostgreSQL it is as `self` says, and asked for once, of the column as a text, which `=` compares letter for
    /// letter. The server takes a second question for one that leaves fewer rows still, and on a table without statistics,
    /// as after an import, it then read all posts for the neighbours of one: 18 ms in place of 0.2.
    ///
    /// Nothing is escaped here, and `&'static str` doesn't say so: **only a column of this package's own table and a word
    /// this package has written itself, or a [`Kind`]'s name, may be handed in**, of letters, digits and `_`, and on SQLite
    /// the column with a `+` before it. A quote in one would end the text it stands in, and a `*` or a `%` would match any
    /// other word. A type's key is the one word here that an application writes, and no kind is made of a key with anything
    /// else in it. Whatever comes from a request, a row or a setting is bound.
    fn in_the_statement(self, column: &'static str, word: &'static str) -> Option<Condition> {
        let holds = match (driver(), self) {
            (Some(Driver::Sqlite), _) => format!("({column} = '{word}' and {column} glob +'{word}')"),
            (Some(Driver::Postgres), Self::Written) => format!("{column}::text = '{word}'"),
            _ => return None,
        };

        Some(Condition::from(db::raw!(AssertSqlSafe(holds))))
    }

    /// Rows whose `column` holds `status`, by the status's own spelling.
    ///
    /// The status is asked for twice. MySQL and MariaDB read `Publish`, and MariaDB `publish `, as the status `publish`;
    /// the second asking takes the spelling as it is written. So a row that something else stored under a status of its
    /// own is that status on no database.
    fn spelled(self, column: &'static str, status: Status) -> Condition {
        self.in_the_statement(column, status.name())
            .unwrap_or_else(|| db::col(column).eq(status.name()) & to_the_letter(column, status.name()))
    }

    /// Entries of `kind`, by the kind's own spelling, for the same reason. A row of a type this version doesn't know is of
    /// neither kind: no screen and no reading finds it.
    fn of_kind(self, kind: Kind) -> Condition {
        self.in_the_statement("type", kind.name())
            .unwrap_or_else(|| Entry::kind.eq(kind) & to_the_letter("type", kind.name()))
    }

    /// Rows whose date in `column` is one this version reads: there is one, and it lies between [`earliest`] and
    /// [`latest`]. A column without a date, PostgreSQL's `infinity`, a date before the year 1000 and MySQL's `0000-00-00`
    /// are none; nor is a day no calendar has, nor, on SQLite, a date in another spelling than the framework's.
    fn dated(self, column: &'static str) -> Condition {
        let within = || db::col(column).is_not_null() & db::col(column).ge(earliest()) & db::col(column).le(latest());

        match driver() {
            // A list also asks for dates up to its own now. Of a lower and an upper bound on one column, one of them
            // handed over at the run, PostgreSQL takes one row in two hundred to lie between them, and the one plan for
            // all values looks dear again. The `is true` changes no answer, and behind it the two aren't taken for a pair.
            Some(Driver::Postgres) if self == Self::Written => {
                let (earliest, latest) = (earliest(), latest());
                // A column name of this table and the two dates above: nothing here was typed by anyone.
                Condition::from(db::raw!(AssertSqlSafe(format!(
                    "({column} is not null and ({column} >= '{earliest}') is true and {column} <= '{latest}')"
                ))))
            }
            Some(Driver::Postgres) => within(),
            Some(Driver::MySql | Driver::MariaDb) => on_the_calendar(column) & within(),
            // SQLite, and the safe side for a database nobody has named.
            _ => written(column) & within(),
        }
    }

    /// [`dated`](Self::dated) for a statement that names a place among the dates itself. SQLite goes by the first bound it
    /// is given for a date, and from the year 1000 on it reads every entry there is. Marked with a `+`, a bound is asked of
    /// each row and no index begins with it.
    fn dated_beside(self, column: &'static str) -> Condition {
        if !on_sqlite() {
            return self.dated(column);
        }
        // A column name of this table: nothing here was typed by anyone.
        let asked = || db::expr(db::raw!(AssertSqlSafe(format!("+{column}"))));

        written(column) & asked().ge(earliest()) & asked().le(latest())
    }

    /// Rows whose status is one of the four there are.
    ///
    /// Nearly every row has one, so it is asked of what something else has led to, and leads to none itself. On SQLite the `+`
    /// says that. Once somebody had it make statistics, it went through the index by each of the four for the entry that
    /// follows another, and put all behind it in order: 64 ms with 20,000 posts, for what takes one.
    fn has_one_of_the_four(self) -> Condition {
        let column = if on_sqlite() { "+status" } else { "status" };

        db::any(STATUSES.map(|status| self.spelled(column, status)))
    }

    /// Rows this version knows: ones it could have written itself.
    ///
    /// - The status and the remembered status are among the four there are.
    /// - A published or scheduled row has the slug the public finds it by.
    /// - Each of its three dates is one this version reads.
    ///
    /// Any other row was written by something else. It is an error on no screen and in neither of the two functions: it is
    /// not public, and the admin reads it as a draft that only someone who may edit other people's entries is shown, who
    /// can open it, save it and move it to the Trash, which makes it a row this version knows. [`Standing::of`] says the
    /// same of a row in hand, and is told this condition's own answer for the row ([`known_as`]).
    ///
    /// The condition is true or false for every row, never unknown: its negation is asked too.
    fn known(self) -> Condition {
        self.known_with(self.dated("published_at"))
    }

    /// [`known`](Self::known), with `published` for whether the date an entry is published at is one this version reads.
    fn known_with(self, published: Condition) -> Condition {
        let remembered =
            Entry::trashed_status.is_null() | db::any(STATUSES.map(|status| self.spelled("trashed_status", status)));
        let addressed = !self.spelled("status", Status::Publish) | Entry::public_slug.is_not_null();
        let known = self.has_one_of_the_four()
            & remembered
            & addressed
            & published
            & self.dated("created_at")
            & self.dated("updated_at");

        if on_sqlite() { typed() & known } else { known }
    }

    /// Entries that stand as `status`: it is their status, by its own spelling, and nothing else about the row makes it a
    /// row this version doesn't know.
    fn stands(self, status: Status) -> Condition {
        self.spelled("status", status) & self.known()
    }

    /// What makes an entry public at `now`: it is published, its date has come, and it is a row this version knows, which
    /// for a published row includes the slug the public finds it by. A draft, an entry waiting for review, one in the Trash
    /// and one scheduled for later are not.
    ///
    /// The one rule for "public": the list's views and counts, what a person is shown, and the two functions the site reads
    /// through all ask it.
    pub(crate) fn public_at(self, now: Timestamp) -> Condition {
        self.stands(Status::Publish) & Entry::published_at.le(now)
    }

    /// Entries of `kind` that are public at `now`.
    pub(crate) fn public_now(self, kind: Kind, now: Timestamp) -> Condition {
        self.of_kind(kind) & self.public_at(now)
    }
}

/// Whether `column` holds `name` letter for letter.
///
/// MySQL and MariaDB compare the bytes. A comparison in a collation of the package's choosing is refused by a server
/// whose connection speaks another character set, `latin1` or `utf8mb3`, and then nothing of the package works there.
pub(crate) fn to_the_letter(column: &'static str, name: &'static str) -> Condition {
    match driver() {
        Some(Driver::MySql | Driver::MariaDb) => {
            db::expr(db::raw!(AssertSqlSafe(format!("cast({column} as binary)")))).eq(name)
        }
        _ => db::col(column).like_case_sensitive(name),
    }
}

/// The database the entries are on.
pub(crate) fn driver() -> Option<Driver> {
    db::default_connection().ok().map(|connection| connection.driver())
}

/// Whether the entries are on SQLite, which keeps a date as text, compares it as text, and takes
/// any kind of value in any column.
fn on_sqlite() -> bool {
    driver() == Some(Driver::Sqlite)
}

/// The spellings of a date that the framework writes on SQLite: `2026-12-22T14:30:00+00:00`,
/// with no fraction of a second or one of three, six or nine digits.
const WRITTEN: [&str; 4] = [
    // The commonest first: a moment taken from the clock has microseconds, and one typed has none.
    "[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9]+00:00",
    "[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]+00:00",
    "[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]+00:00",
    "[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]+00:00",
];

/// On SQLite: rows whose date in `column` is spelled as the framework writes one, and names a
/// day and a time there are.
///
/// SQLite compares dates as the texts they are, and one spelling is what makes that comparison
/// the comparison of the moments: every answer taken from a condition on a date (a row, a count,
/// a month, a search's total) is then the same answer. SQLite's own reading of the text has to
/// give the same day and time back: `2026-02-30` and `25:00` are spelled right and are no date.
fn written(column: &'static str) -> Condition {
    let spellings = WRITTEN
        .map(|spelling| format!("{column} glob '{spelling}'"))
        .join(" or ");
    // Column names of this table and patterns written above: nothing here was typed by anyone.
    Condition::from(db::raw!(AssertSqlSafe(format!(
        "(typeof({column}) = 'text' and ({spellings}) \
         and strftime('%Y-%m-%dT%H:%M:%S', {column}) is substr({column}, 1, 19))"
    ))))
}

/// On MySQL and MariaDB: rows whose date in `column` names a day there is. Both store, when told
/// not to refuse them, a date with no month or no day (`2026-00-00`) and a day its month doesn't
/// have (`2026-02-31`), and the framework reads neither. The day has to be one of its month's,
/// by the server's own calendar.
fn on_the_calendar(column: &'static str) -> Condition {
    // A column name of this table: nothing here was typed by anyone.
    Condition::from(db::raw!(AssertSqlSafe(format!(
        "(coalesce(dayofmonth({column}) between 1 and dayofmonth(last_day({column})), 0) = 1)"
    ))))
}

/// On SQLite, where a column takes a value of any kind: rows whose columns each hold the kind
/// of value the column is for. A row with text where a number belongs is one that something
/// else wrote, and the model can't read it.
fn typed() -> Condition {
    let texts = ["type", "title", "slug", "body", "excerpt", "status"]
        .map(|column| format!("typeof({column}) = 'text'"))
        .join(" and ");
    let numbers = ["author_id", "menu_order", "month"]
        .map(|column| format!("typeof({column}) = 'integer'"))
        .join(" and ");

    Condition::from(db::raw!(AssertSqlSafe(format!(
        "({texts} and {numbers} \
         and menu_order between -2147483648 and 2147483647 and month between -2147483648 and 2147483647 \
         and typeof(public_slug) in ('text', 'null') and typeof(trashed_status) in ('text', 'null') \
         and typeof(parent_id) in ('integer', 'null') and typeof(featured_media) in ('integer', 'null'))"
    ))))
}

/// Rows this version knows: see [`Words::known`].
pub(crate) fn known() -> Condition {
    Words::Written.known()
}

/// [`known`]'s answer for each row, as a column called `known` beside whatever else is read of
/// the row. The rules ask the database's own answer of a row in hand, and never work it out a
/// second time.
pub(crate) fn known_as() -> Selection {
    known().into_expr().alias("known")
}

/// Entries that stand as `status`: see [`Words::stands`].
pub(crate) fn stands(status: Status) -> Condition {
    Words::Written.stands(status)
}

/// Entries whose status is `status`, by its own spelling. Such an entry stands as that where its row is one this version
/// knows, which is for the asker to have asked: see [`stands`].
pub(crate) fn has_status(status: Status) -> Condition {
    Words::Written.spelled("status", status)
}

/// Entries that are public at `now`: see [`Words::public_at`].
pub(crate) fn public_at(now: Timestamp) -> Condition {
    Words::Written.public_at(now)
}

/// Entries of `kind` that are public `now`: see [`Words::public_at`].
pub(crate) fn public_now(kind: Kind, now: Timestamp) -> Condition {
    Words::Written.public_now(kind, now)
}

/// Entries of `kind` that are public once their date has come, for a statement that names the dates it is about: it asks
/// for no date after its own now. With [`public_at`] it is one rule.
pub(crate) fn public_by_its_date(kind: Kind) -> Condition {
    let words = Words::Written;

    words.of_kind(kind)
        & words.spelled("status", Status::Publish)
        & words.known_with(words.dated_beside("published_at"))
}

/// Entries in the Trash that were public when they went there, or would be by `now`: what
/// someone who may delete other people's entries could have moved there, and so may restore.
/// Whether the row is one this version knows is asked beside it, in [`shown_to`].
fn binned_from_public(now: Timestamp) -> Condition {
    let words = Words::Written;

    words.spelled("status", Status::Trash)
        & words.spelled("trashed_status", Status::Publish)
        & Entry::published_at.le(now)
}

/// Entries in the Trash, by the status's own spelling.
pub(crate) fn binned() -> Condition {
    has_status(Status::Trash)
}

/// What narrows a query to the entries a person is shown, when they aren't shown all: the same
/// rule as [`Standing`]'s, asked of the database. A list's search, its counts and its page of
/// rows, and the reading of one entry for its form, are all taken from what is left, so nothing
/// of an entry that isn't theirs to read answers through them.
pub(crate) fn shown_to(sight: Sight, now: Timestamp) -> Option<Condition> {
    if sight.others {
        return None;
    }
    // Their own, what is published and due, and what went to the Trash from there: each only
    // when it is a row this version knows. What a row says of itself is asked first, and costs a
    // comparison; whether it is a known row is asked once, of the rows that are left, and on
    // SQLite costs a reading of its three dates.
    let published = has_status(Status::Publish) & Entry::published_at.le(now);
    let theirs = Entry::author_id.eq(sight.me) | published;
    let theirs = if sight.bin {
        theirs | binned_from_public(now)
    } else {
        theirs
    };

    Some(theirs & known())
}

/// Entries of `kind`: see [`Words::of_kind`].
pub(crate) fn of_kind(kind: Kind) -> Condition {
    Words::Written.of_kind(kind)
}

/// The published entries of one kind, newest first unless told otherwise: what the application's own pages may show.
/// It is what [`published`] returns.
///
/// It is a query, so that a page takes only what it shows. [`get`](Self::get) reads the entries whole, and
/// [`in_brief`](Self::in_brief) without their bodies.
#[derive(Debug, Clone)]
pub struct Published {
    pub(crate) kind: Kind,
    /// The moment the list was asked for: what is public then is in it.
    pub(crate) now: Timestamp,
    pub(crate) narrowed: Vec<Narrowed>,
    pub(crate) oldest_first: bool,
    pub(crate) limit: Option<u64>,
    offset: Option<u64>,
}

/// What narrows a list to some of what is public.
#[derive(Debug, Clone)]
pub(crate) enum Narrowed {
    /// A condition of the entry's own.
    By(Condition),
    /// What it is filed under, a category or a tag: the entry carries one of these, a query for keys of Spatie's tags.
    Under(TermKind, Builder),
}

impl Published {
    /// Narrows the entries by a condition of the application's own, such as
    /// `Entry::author_id.eq(7)`. It is handed nothing more by doing so.
    #[must_use]
    pub fn filter(mut self, condition: impl IntoCondition) -> Self {
        self.narrowed.extend(condition.into_condition().map(Narrowed::By));
        self
    }

    /// The oldest first, in place of the newest: for a course read from its beginning, or an archive.
    #[must_use]
    pub const fn oldest_first(mut self) -> Self {
        self.oldest_first = true;
        self
    }

    /// At most `entries` entries.
    #[must_use]
    pub const fn limit(mut self, entries: u64) -> Self {
        self.limit = Some(entries);
        self
    }

    /// Leaves out the first `entries` entries: with [`limit`](Self::limit), a later page.
    #[must_use]
    pub const fn offset(mut self, entries: u64) -> Self {
        self.offset = Some(entries);
        self
    }

    /// How our own words stand in the statement: see [`Words`].
    fn words(&self) -> Words {
        let last = self.limit.map(|limit| limit.saturating_add(self.offset.unwrap_or(0)));
        if self.narrowed.is_empty() && last.is_some_and(|last| last <= FIRST_PAGE) {
            Words::Written
        } else {
            Words::Bound
        }
    }

    /// These entries as `entries` reads them, a query for all there are.
    pub(crate) fn of<M>(self, entries: Builder<M>) -> Builder<M> {
        let mut entries = entries
            .filter(self.words().public_now(self.kind, self.now))
            .filter(all_above_are_public(self.kind, self.now));
        for narrowed in self.narrowed {
            entries = entries.filter(match narrowed {
                Narrowed::By(condition) => condition,
                Narrowed::Under(_, terms) => carries(terms),
            });
        }
        entries = if self.oldest_first {
            entries.order_by(Entry::published_at.asc()).order_by(Entry::id.asc())
        } else {
            entries.order_by(Entry::published_at.desc()).order_by(Entry::id.desc())
        };
        if let Some(limit) = self.limit {
            entries = entries.limit(limit);
        }
        if let Some(offset) = self.offset {
            entries = entries.offset(offset);
        }

        entries
    }

    /// The entries, whole: each with its body, of up to 500,000 characters. A page that shows no body takes
    /// [`in_brief`](Self::in_brief).
    ///
    /// It is one statement. In a category or with a tag a list without a limit, or with one above a hundred, takes a short
    /// one before it, and on SQLite every list does.
    ///
    /// # Errors
    ///
    /// Returns the database's error when a query fails.
    pub async fn get(self) -> laravel::Result<Vec<Entry>> {
        let Some(keys) = self.within_terms(self.wanted()).await? else {
            return self.of(Entry::query()).get().await;
        };
        let mut entries = whole(those_of(keys)).get::<Entry>().await?;
        self.put_in_order(&mut entries, |entry| (entry.published_at, entry.id));

        Ok(entries)
    }

    /// How many entries there are: the number for a page's "1 of 12". It counts what
    /// [`get`](Self::get) hands out, by the same condition.
    ///
    /// # Errors
    ///
    /// Returns the database's error when a query fails.
    pub async fn count(self) -> laravel::Result<u64> {
        // MariaDB begins with the least by itself where it has no order to keep.
        if driver() != Some(Driver::MariaDb)
            && let Some(keys) = self.within_terms(Wanted::Count).await?
        {
            return db::table(db::raw!("{keys} few")).count().await;
        }
        if driver() == Some(Driver::Sqlite) {
            return self.filed_first().count().await;
        }

        self.of(Entry::query()).count().await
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
/// The body of each entry is HTML, to print as it is: see [`Entry::body`] for who wrote it.
/// Everything else of an entry is text, to escape.
#[must_use]
pub fn published(kind: Kind) -> Published {
    Published {
        kind,
        now: laravel::now().timestamp(),
        narrowed: Vec::new(),
        oldest_first: false,
        limit: None,
        offset: None,
    }
}

/// Whether `error` is MySQL's or MariaDB's refusal to hold a text against a column whose
/// character set has no way to write it: an emoji asked of a table that is still `utf8mb3`,
/// Hebrew asked of one that is `latin1`. Such a table is one the second migration has not
/// converted yet, or could not (see the README, "Installing").
///
/// A text the column can't hold is the text of no row in it. So where a visitor's address or
/// someone's search is held against a column, this refusal means "nothing found", and is no
/// error of the site's, with a line in the log each time.
///
/// The two are known by their numbers, each seen on its own server with a statement of this
/// package: MySQL's 3988 ("Conversion from collation ... impossible for parameter") and
/// MariaDB's 1267 ("Illegal mix of collations ... for operation"). Any other refusal stays the
/// error it is.
pub(crate) fn not_in_the_column(error: &laravel::Error) -> bool {
    error
        .downcast_ref::<db::DatabaseError>()
        .and_then(db::DatabaseError::as_server_error)
        .is_some_and(|server| matches!(server.mysql_errno, Some(1267 | 3988)))
}

/// `entries` with the columns an [`Entry`] is read from.
pub(crate) fn whole(entries: Builder) -> Builder {
    entries.select(ALL_BUT_THE_BODY).add_select(["body"])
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
/// An entry is found under its public slug as it is stored, letter for letter, on every
/// database. The database finds the row by its unique index, which on MySQL and MariaDB holds
/// `Summer-Sale`, `summér-sale` and `summer-sale` for one slug, and on MariaDB `summer-sale `
/// with a space after it too; the row it finds is then held against the slug asked for, so
/// none of those answers for another.
///
/// Of a [nested](crate::ContentType::nested) type it finds what stands at the top. What stands under another one is found by
/// the whole of its path: see [`find_by_path`](crate::find_by_path).
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn find_published(kind: Kind, slug: &str) -> laravel::Result<Option<Entry>> {
    // What stands in the index for one under another is no address: see `in_its_place`.
    if matches!(kind, Kind::Own(_)) && slug.contains('/') {
        return Ok(None);
    }
    // Asked in no order and without a limit: one entry at most has the slug, by the unique
    // index, and the database then goes straight to it by that index. Asked for "the newest,
    // one", PostgreSQL walked the entries by their dates instead (8 ms where this takes 3, with
    // twenty thousand posts).
    let found = Entry::query()
        .filter(public_now(kind, laravel::now().timestamp()))
        .filter(Entry::public_slug.eq(slug));
    let found = found_by_slug(slug, found.get()).await?;

    // The database compared the slug its own way. The entry's address is the one spelling it
    // is stored under: a page that answered at every spelling the database folds into it
    // would have no end of addresses.
    Ok(found
        .into_iter()
        .find(|entry| entry.public_slug.as_deref() == Some(slug)))
}

/// What `asked` finds by the public slug `slug`: nothing where no entry can have it, and then it may not be asked at all.
pub(crate) async fn found_by_slug(
    slug: &str,
    asked: impl Future<Output = laravel::Result<Vec<Entry>>>,
) -> laravel::Result<Vec<Entry>> {
    // PostgreSQL takes no text with a NUL in it, as a value or to compare with: no slug stored
    // there has one, and asking for one would be an error instead of an answer.
    if slug.contains('\0') {
        return Ok(Vec::new());
    }

    match asked.await {
        // Text the table's character set can't hold is the slug of no entry in it.
        Err(error) if not_in_the_column(&error) => Ok(Vec::new()),
        found => found,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dates_an_entry_carries_run_from_the_year_1000_to_the_end_of_9999() {
        let moment = |text: &str| text.parse::<Timestamp>().unwrap();

        assert_eq!(earliest(), moment("1000-01-01T00:00:00Z"));
        assert_eq!(latest(), moment("9999-12-30T00:00:00Z"));
    }

    /// On SQLite and PostgreSQL these words stand in a statement as they are ([`Words::in_the_statement`]).
    #[test]
    fn a_kind_and_a_status_are_named_with_letters_and_an_underscore_alone() {
        // Whoever adds one is told by the compiler to add it here. What a key of a type may have in it, `kind` tests.
        let next_kind = |kind| match kind {
            Kind::Post => Some(Kind::Page),
            Kind::Page => Some(Kind::own("team_members")),
            Kind::Own(_) => None,
        };
        let next_status = |status| match status {
            Status::Draft => Some(Status::Pending),
            Status::Pending => Some(Status::Publish),
            Status::Publish => Some(Status::Trash),
            Status::Trash => Some(Status::Unknown),
            Status::Unknown => None,
        };
        let kinds = std::iter::successors(Some(Kind::Post), |kind| next_kind(*kind)).map(Kind::name);
        let statuses = std::iter::successors(Some(Status::Draft), |status| next_status(*status)).map(Status::name);
        let names: Vec<&str> = kinds.chain(statuses).collect();
        assert_eq!(names.len(), 8, "{names:?}");
        for name in names {
            let plain = name.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_');
            assert!(plain && !name.is_empty(), "{name:?}");
        }
    }

    #[test]
    fn a_public_slug_goes_with_being_published() {
        let docs = Kind::own("docs");
        for (kind, parent, expected) in [
            (Kind::Post, None, "hello"),
            (Kind::Page, None, "hello"),
            // A page is found by its slug wherever it stands.
            (Kind::Page, Some(12), "hello"),
            (docs, None, "hello"),
            (docs, Some(12), "12/hello"),
        ] {
            assert_eq!(
                public_slug(kind, parent, Status::Publish, "hello").as_deref(),
                Some(expected)
            );
            assert_eq!(its_own_part(kind, expected), "hello");
            for status in [Status::Draft, Status::Pending, Status::Trash, Status::Unknown] {
                assert_eq!(public_slug(kind, parent, status, "hello"), None, "{status:?}");
            }
        }
        // Something else may have stored one for a page.
        assert_eq!(its_own_part(Kind::Page, "a/b"), "a/b");
    }

    #[test]
    fn an_added_type_is_published_under_what_can_be_a_part_of_an_address() {
        let docs = Kind::own("docs");
        for slug in ["", ".", "..", "a/b", "/", "12/install"] {
            assert!(a_public_slug(docs, None, Status::Publish, slug).is_err(), "{slug:?}");
            assert_eq!(a_public_slug(docs, None, Status::Draft, slug).unwrap(), None);
            assert_eq!(
                a_public_slug(Kind::Page, None, Status::Publish, slug)
                    .unwrap()
                    .as_deref(),
                Some(slug)
            );
        }
        for slug in ["install", "té am 100%", "...", "a.b"] {
            assert!(a_public_slug(docs, Some(7), Status::Publish, slug).is_ok(), "{slug:?}");
        }
    }
}

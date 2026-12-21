//! The Posts and Pages screens: one resource, registered once for each kind of content.

use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::sync::Arc;

use laravel::db::{self, Condition};
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{
    Action, AdminUser, BulkAction, Column, Field, Filter, Invalid, ListQuery, Listing, Notice, Resource, Row, Values,
    View,
};

use crate::actor::{self, Actor};
use crate::entry::{Entry, Kind, Status, TABLE, of_kind, public_at, status_is, status_known};
use crate::rules::{Editing, Standing};
use crate::when::{Zone, month_from_key, month_key, month_label};
use crate::{bulk, form};

/// The key of the "All dates" filter.
const MONTH: &str = "month";

/// The views above the list, as `(key, label)`: WordPress's own, in its order. "All" is the
/// admin's, and holds everything but the Trash.
const VIEWS: [(&str, &str); 5] = [
    ("publish", "Published"),
    ("future", "Scheduled"),
    ("draft", "Drafts"),
    ("pending", "Pending"),
    ("trash", "Trash"),
];

/// The Posts screen or the Pages screen, for an application whose users are `U`.
///
/// The package's service provider registers both. Each acts on entries of its own kind and on
/// no other: a page's id sent to the Posts screen names nothing there.
pub struct Entries<U> {
    kind: Kind,
    user: PhantomData<fn() -> U>,
}

impl<U> std::fmt::Debug for Entries<U> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Entries").field("kind", &self.kind).finish()
    }
}

impl<U> Entries<U> {
    /// The Posts screen, at `{admin}/posts`.
    #[must_use]
    pub const fn posts() -> Self {
        Self::of(Kind::Post)
    }

    /// The Pages screen, at `{admin}/pages`.
    #[must_use]
    pub const fn pages() -> Self {
        Self::of(Kind::Page)
    }

    const fn of(kind: Kind) -> Self {
        Self {
            kind,
            user: PhantomData,
        }
    }
}

/// The entries of a view: `None` is "All", which leaves the Trash out as WordPress does.
fn in_view(view: Option<&str>, now: Timestamp) -> Condition {
    match view {
        Some("publish") => public_at(now),
        Some("future") => status_is(Status::Publish) & Entry::published_at.gt(now),
        Some("draft") => status_is(Status::Draft),
        Some("pending") => status_is(Status::Pending),
        Some("trash") => status_is(Status::Trash),
        _ => status_known() & Entry::status.ne(Status::Trash),
    }
}

/// What narrows a list to the entries a person is shown, when they aren't shown all: the same
/// rule as [`Editing::sees`], asked of the database. The search, the counts and the page of
/// rows are all taken from what is left, so nothing of an entry that isn't theirs to read
/// answers through them.
fn shown_to(me: i64, sees_others: bool, now: Timestamp) -> Option<Condition> {
    (!sees_others).then(|| Entry::author_id.eq(me) | public_at(now))
}

/// How many entries a person is shown, by status and by month.
#[derive(Debug, Clone, Default)]
struct Summary(Vec<Counted>);

#[derive(Debug, Clone, Copy)]
struct Counted {
    status: Status,
    month: i32,
    entries: u64,
    /// How many of them have a date still to come.
    later: u64,
}

impl Summary {
    /// How many entries `view` holds, in `month` when one is chosen.
    fn count(&self, view: Option<&str>, month: Option<i32>) -> u64 {
        self.0
            .iter()
            .filter(|counted| month.is_none_or(|month| month == counted.month))
            .map(|counted| match (view, counted.status) {
                (None, Status::Trash) => 0,
                (None, _) => counted.entries,
                (Some("publish"), Status::Publish) => counted.entries.saturating_sub(counted.later),
                (Some("future"), Status::Publish) => counted.later,
                (Some("draft"), Status::Draft)
                | (Some("pending"), Status::Pending)
                | (Some("trash"), Status::Trash) => counted.entries,
                _ => 0,
            })
            .sum()
    }

    /// The months that have entries, newest first.
    fn months(&self) -> Vec<i32> {
        let months: BTreeSet<i32> = self.0.iter().map(|counted| counted.month).collect();

        months.into_iter().rev().collect()
    }
}

/// One row of the query behind a [`Summary`].
#[derive(db::FromRow)]
struct CountedRow {
    status: String,
    month: i32,
    entries: i64,
    later: i64,
}

/// The counts behind the views and the months behind the filter, read once for a request
/// however many parts of the page ask: one query, grouped by the database.
///
/// A status this package doesn't know, written by something else, is counted nowhere.
#[laravel::once]
async fn summary(kind: Kind, me: i64, sees_others: bool) -> laravel::Result<Arc<Summary>> {
    let now = laravel::now().timestamp();
    let mut entries = db::table(TABLE).filter(of_kind(kind)).filter(status_known());
    if let Some(theirs) = shown_to(me, sees_others, now) {
        entries = entries.filter(theirs);
    }
    let rows: Vec<CountedRow> = entries
        .select((
            "status",
            "month",
            db::col("*").count().alias("entries"),
            db::raw!("count(case when published_at > {now} then 1 end)").alias("later"),
        ))
        .group_by(["status", "month"])
        .get()
        .await?;
    let counted = rows
        .into_iter()
        .filter_map(|row| {
            Some(Counted {
                status: Status::named(&row.status)?,
                month: row.month,
                entries: u64::try_from(row.entries).ok()?,
                later: u64::try_from(row.later).ok()?,
            })
        })
        .collect();

    Ok(Arc::new(Summary(counted)))
}

/// One row of the list. The body is not read: a page of twenty entries may hold megabytes.
#[derive(db::FromRow)]
struct Listed {
    id: i64,
    title: String,
    status: String,
    trashed_status: Option<String>,
    author_id: i64,
    published_at: Timestamp,
    updated_at: Option<Timestamp>,
}

impl Listed {
    /// What the rules ask of the row. A status this package doesn't know gives none, and the
    /// row is then shown shut.
    fn standing(&self) -> Option<Standing> {
        Some(Standing {
            author_id: self.author_id,
            status: Status::named(&self.status)?,
            trashed_status: match &self.trashed_status {
                Some(status) => Some(Status::named(status)?),
                None => None,
            },
            published_at: self.published_at,
        })
    }

    /// The Date column, as WordPress words it: the status, and the date that goes with it.
    fn date(&self, standing: Option<&Standing>, now: Timestamp, zone: &Zone) -> String {
        let saved = zone.shown(self.updated_at.unwrap_or(self.published_at));
        match standing {
            Some(standing) if standing.is_public(now) => format!("Published {}", zone.shown(self.published_at)),
            Some(standing) if standing.status == Status::Publish => {
                format!("Scheduled {}", zone.shown(self.published_at))
            }
            Some(standing) => format!("{}. Last Modified {saved}", standing.status.label()),
            None => format!("Last Modified {saved}"),
        }
    }
}

impl<U: AdminUser> Entries<U> {
    async fn editing(&self, request: &Request) -> laravel::Result<Editing> {
        Actor::of(request)?.editing(self.kind).await
    }

    async fn summary(&self, request: &Request) -> laravel::Result<Arc<Summary>> {
        let editing = self.editing(request).await?;

        summary(self.kind, editing.me, editing.others).await
    }
}

impl<U: AdminUser> Resource for Entries<U> {
    fn slug(&self) -> &str {
        match self.kind {
            Kind::Post => "posts",
            Kind::Page => "pages",
        }
    }

    fn label(&self) -> &str {
        match self.kind {
            Kind::Post => "Posts",
            Kind::Page => "Pages",
        }
    }

    fn noun(&self) -> (&str, &str) {
        match self.kind {
            Kind::Post => ("post", "posts"),
            Kind::Page => ("page", "pages"),
        }
    }

    /// What lets a person onto the screen at all. Which entries they may then touch is asked
    /// of each entry, by the rules in `rules`.
    fn capability(&self, action: Action<'_>) -> &str {
        let names = self.kind.capabilities();
        match action {
            Action::List | Action::Create | Action::Edit => names.edit,
            Action::Bulk(_) => names.delete,
        }
    }

    fn columns(&self) -> Vec<Column> {
        vec![
            Column::new("title", "Title").sortable(),
            Column::new("author", "Author"),
            Column::new("date", "Date").sortable(),
        ]
    }

    fn searchable(&self) -> bool {
        true
    }

    /// The admin offers every action in every view. Restoring and deleting for good act only
    /// on entries that are in the Trash, whichever view they were ticked in.
    fn bulk_actions(&self) -> Vec<BulkAction> {
        let (_, plural) = self.noun();

        vec![
            BulkAction::new(bulk::TRASH, "Move to Trash"),
            BulkAction::new(bulk::RESTORE, "Restore"),
            BulkAction::new(bulk::DELETE, "Delete Permanently").confirm(format!(
                "Delete the selected {plural} permanently? Only {plural} in the Trash are deleted, and this can't be undone."
            )),
        ]
    }

    fn creatable(&self) -> bool {
        true
    }

    fn editable(&self) -> bool {
        true
    }

    async fn views(&self, request: &Request) -> laravel::Result<Vec<View>> {
        let summary = self.summary(request).await?;

        Ok(VIEWS
            .into_iter()
            .map(|(key, label)| View::new(key, label).count(summary.count(Some(key), None)))
            .collect())
    }

    /// "All dates": the months the person's entries fall in.
    async fn filters(&self, request: &Request) -> laravel::Result<Vec<Filter>> {
        let summary = self.summary(request).await?;
        let months = summary
            .months()
            .into_iter()
            .filter_map(|month| Some((month_key(month), month_label(month)?)));

        Ok(vec![Filter::new(MONTH, "All dates", months)])
    }

    async fn fields(&self, request: &Request, id: Option<&str>) -> laravel::Result<Vec<Field>> {
        form::fields::<U>(self.kind, request, id).await
    }

    async fn list(&self, request: &Request, query: &ListQuery) -> laravel::Result<Listing> {
        let editing = self.editing(request).await?;
        let now = laravel::now().timestamp();
        let view = query.view.as_deref();
        let month = query.filters.get(MONTH).and_then(|key| month_from_key(key));
        let mut entries = db::table(TABLE).filter(of_kind(self.kind)).filter(in_view(view, now));
        if let Some(theirs) = shown_to(editing.me, editing.others, now) {
            entries = entries.filter(theirs);
        }
        if let Some(month) = month {
            entries = entries.filter(Entry::month.eq(month));
        }
        // Without a search, the counts already read say how many there are.
        let total = match &query.search {
            Some(search) => {
                entries = entries.filter(Entry::title.contains(search));
                entries.count().await?
            }
            None => self.summary(request).await?.count(view, month),
        };
        // The key settles the order of equal rows, so a row is on one page and one page only.
        let entries = match query.sort.as_ref().map(|sort| (sort.column.as_str(), sort.descending)) {
            Some(("title", false)) => entries.order_by(Entry::title.asc()).order_by(Entry::id.asc()),
            Some(("title", true)) => entries.order_by(Entry::title.desc()).order_by(Entry::id.desc()),
            Some(("date", false)) => entries.order_by(Entry::published_at.asc()).order_by(Entry::id.asc()),
            _ => entries.order_by(Entry::published_at.desc()).order_by(Entry::id.desc()),
        };
        let page: Vec<Listed> = entries
            .select([
                "id",
                "title",
                "status",
                "trashed_status",
                "author_id",
                "published_at",
                "updated_at",
            ])
            .for_page(query.page, query.per_page)
            .get()
            .await?;
        let authors: BTreeSet<i64> = page.iter().map(|listed| listed.author_id).collect();
        let authors = actor::names::<U>(&authors.into_iter().collect::<Vec<_>>()).await?;
        let zone = Zone::of_application();
        let rows = page
            .into_iter()
            .map(|listed| {
                let standing = listed.standing();
                let author = authors.get(&listed.author_id).map_or("—", String::as_str);
                let row = Row::new(listed.id)
                    .cell("title", &listed.title)
                    .cell("author", author)
                    .cell("date", listed.date(standing.as_ref(), now, &zone));
                // An entry in the Trash is restored before it is edited, as in WordPress.
                let open = standing.is_some_and(|standing| editing.may_edit(&standing) && !standing.in_trash());

                if open { row } else { row.locked() }
            })
            .collect();

        Ok(Listing { rows, total })
    }

    async fn bulk(&self, request: &Request, action: &str, ids: &[String]) -> laravel::Result<Notice> {
        bulk::run::<U>(self.kind, self.noun(), request, action, ids).await
    }

    async fn find(&self, request: &Request, id: &str) -> laravel::Result<Option<Values>> {
        form::find::<U>(self.kind, request, id).await
    }

    async fn create(&self, request: &Request, values: &Values) -> laravel::Result<Result<String, Invalid>> {
        form::create::<U>(self.kind, request, values).await
    }

    async fn update(
        &self,
        request: &Request,
        id: &str,
        values: &Values,
    ) -> laravel::Result<Option<Result<(), Invalid>>> {
        form::update::<U>(self.kind, request, id, values).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(status: Status, month: i32, entries: u64, later: u64) -> Counted {
        Counted {
            status,
            month,
            entries,
            later,
        }
    }

    #[test]
    fn the_counts_say_what_each_view_holds() {
        let summary = Summary(vec![
            counted(Status::Draft, 202_612, 3, 0),
            counted(Status::Pending, 202_612, 2, 0),
            counted(Status::Publish, 202_612, 5, 2),
            counted(Status::Publish, 202_611, 4, 0),
            counted(Status::Trash, 202_611, 7, 1),
        ]);

        // "All" leaves the Trash out, and a scheduled entry is published for a later time.
        assert_eq!(summary.count(None, None), 14);
        assert_eq!(summary.count(Some("publish"), None), 7);
        assert_eq!(summary.count(Some("future"), None), 2);
        assert_eq!(summary.count(Some("draft"), None), 3);
        assert_eq!(summary.count(Some("pending"), None), 2);
        assert_eq!(summary.count(Some("trash"), None), 7);
        assert_eq!(summary.count(Some("nope"), None), 0);
        // A month narrows every view.
        assert_eq!(summary.count(None, Some(202_611)), 4);
        assert_eq!(summary.count(Some("publish"), Some(202_612)), 3);
        assert_eq!(summary.count(Some("trash"), Some(202_612)), 0);
        assert_eq!(summary.count(None, Some(202_001)), 0);
        assert_eq!(summary.months(), [202_612, 202_611]);
        assert_eq!(Summary::default().count(None, None), 0);
    }
}

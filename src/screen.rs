//! The Posts and Pages screens: one resource, registered once for each kind of content.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::Arc;

use laravel::db::{self, Builder, Condition};
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{
    Action, AdminUser, AnyHistory, AnyOnSite, Autosaved, BulkAction, Column, Field, Filter, History, Invalid,
    KeptBeside, ListQuery, Listing, Notice, Resource, Row, SiteAddress, Values, Version, Versions, View, Which,
    look_in_turn,
};

use crate::actor::{self, Actor};
use crate::entry::{
    Entry, Kind, Loose, Status, TABLE, known, known_as, not_in_the_column, of_kind, public_at, shown_to, stands,
};
use crate::filing::{CATEGORIES, TAG_NAMES};
use crate::on_site::Site;
use crate::path::{self, Step};
use crate::rules::{Deleting, Editing, Sight, Standing};
use crate::term::{self, Filed, names_of};
use crate::terms::choice;
use crate::when::{Zone, month_from_key, month_key, month_label};
use crate::{author, bulk, form, history, unfiled};

/// The key of the "All dates" filter.
const MONTH: &str = "month";

/// The key of the "All Categories" filter.
const CATEGORY: &str = "category";

/// What a post that is under no category and has no tag is filed under.
static UNFILED: Filed = Filed {
    categories: Vec::new(),
    tags: Vec::new(),
};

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
    pub(crate) kind: Kind,
    pub(crate) site: Site,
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
            site: Site {
                address: None,
                page: None,
                behind: None,
            },
            user: PhantomData,
        }
    }

    /// The same screen, for entries that are seen on the site as `site` says.
    pub(crate) fn seen(self, site: Site) -> Self {
        Self { site, ..self }
    }
}

/// The entries of a view: `None` is "All", which leaves the Trash out as WordPress does.
///
/// A row this version doesn't know is read as a draft: it is among the drafts and in "All",
/// whatever it says of itself.
fn in_view(view: Option<&str>, now: Timestamp) -> Condition {
    match view {
        Some("publish") => public_at(now),
        Some("future") => stands(Status::Publish) & Entry::published_at.gt(now),
        Some("draft") => stands(Status::Draft) | !known(),
        Some("pending") => stands(Status::Pending),
        Some("trash") => stands(Status::Trash),
        _ => !stands(Status::Trash),
    }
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
    status: Loose<String>,
    /// Whether the rows counted are ones this version knows. The others are drafts.
    known: Loose<bool>,
    month: Loose<i32>,
    entries: i64,
    later: i64,
}

impl CountedRow {
    fn counted(&self) -> Option<Counted> {
        let known = self.known.0.then(|| Status::named(&self.status.0)).flatten();

        Some(Counted {
            status: known.unwrap_or(Status::Draft),
            month: self.month.0,
            entries: u64::try_from(self.entries).ok()?,
            // A draft is never scheduled, whatever its date.
            later: known.map_or(Some(0), |_| u64::try_from(self.later).ok())?,
        })
    }
}

/// The counts behind the views and the months behind the filter, read once for a request
/// however many parts of the page ask: one query, grouped by the database.
///
/// The rows are grouped by their status and by whether they are rows this version knows:
/// MySQL and MariaDB would put `Publish` in one group with `publish`, and the second asking
/// keeps what something else wrote apart from what is published. Such rows are counted as the
/// drafts they are read as, for whoever is shown them.
#[laravel::once]
async fn summary(kind: Kind, sight: Sight) -> laravel::Result<Arc<Summary>> {
    let now = laravel::now().timestamp();
    let mut entries = db::table(TABLE).filter(of_kind(kind));
    if let Some(theirs) = shown_to(sight, now) {
        entries = entries.filter(theirs);
    }
    let rows: Vec<CountedRow> = entries
        .select((
            "status",
            known_as(),
            "month",
            db::col("*").count().alias("entries"),
            db::raw!("count(case when published_at > {now} then 1 end)").alias("later"),
        ))
        // By the name the second asking is given above: MySQL takes an expression written
        // twice, each with its own placeholders, for two.
        .group_by(["status", "known", "month"])
        .get()
        .await?;

    Ok(Arc::new(Summary(rows.iter().filter_map(CountedRow::counted).collect())))
}

/// One row of the list. The body is not read: a page of twenty entries may hold megabytes.
#[derive(db::FromRow)]
struct Listed {
    id: i64,
    title: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    updated_at: Loose<Option<Timestamp>>,
    public_slug: Loose<Option<String>>,
    known: Loose<bool>,
}

/// A row of the list with the page it is under, which is read only where the site's address names that one.
struct Under {
    listed: Listed,
    parent_id: Loose<Option<i64>>,
}

impl db::FromRow for Under {
    fn from_row(row: &db::Row) -> laravel::Result<Self> {
        Ok(Self {
            listed: Listed::from_row(row)?,
            parent_id: row.try_get("parent_id")?,
        })
    }
}

/// The rows that `rows` asks for, and the paths of those among them that a visitor finds.
async fn with_paths(rows: Builder, now: Timestamp) -> laravel::Result<(Vec<Listed>, BTreeMap<i64, String>)> {
    let rows: Vec<Under> = rows.add_select(["parent_id"]).get().await?;
    let public: Vec<Step> = rows
        .iter()
        .filter(|row| row.listed.standing().is_public(now))
        .filter_map(|row| {
            Some(Step {
                id: row.listed.id,
                parent_id: row.parent_id.0,
                public_slug: row.listed.public_slug.0.clone()?,
            })
        })
        .collect();
    let paths = path::paths(&public, now).await?;

    Ok((rows.into_iter().map(|row| row.listed).collect(), paths))
}

impl Listed {
    /// What the rules ask of the row.
    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }

    /// The Date column, as WordPress words it: the status, and the date that goes with it. A
    /// row whose dates can't be read has the status alone.
    fn date(&self, standing: &Standing, now: Timestamp, zone: &Zone) -> String {
        let label = standing.status.label();
        match (standing.published_at, self.updated_at.0.or(self.published_at.0)) {
            (Some(date), _) if standing.is_public(now) => format!("Published {}", zone.shown(date)),
            (Some(date), _) if standing.status == Status::Publish => format!("Scheduled {}", zone.shown(date)),
            (_, Some(saved)) => format!("{label}. Last Modified {}", zone.shown(saved)),
            (_, None) => label.to_owned(),
        }
    }
}

impl<U: AdminUser> Entries<U> {
    /// Whether the site finds these by the pages above them too.
    fn by_path(&self) -> bool {
        self.site.address.as_ref().is_some_and(SiteAddress::takes_a_path)
    }

    async fn editing(&self, request: &Request) -> laravel::Result<Editing> {
        Actor::of(request)?.editing(self.kind).await
    }

    async fn summary(&self, request: &Request) -> laravel::Result<Arc<Summary>> {
        let editing = self.editing(request).await?;

        summary(self.kind, editing.sight()).await
    }
}

/// The page of the list of a `kind` that `query` asks for, as somebody who may do what `editing` and `deleting` say sees
/// it. With `by_path`, the site's address names the pages above a page.
async fn listed<U: AdminUser>(
    kind: Kind,
    editing: Editing,
    deleting: Deleting,
    query: ListQuery,
    by_path: bool,
) -> laravel::Result<Listing> {
    let now = laravel::now().timestamp();
    let view = query.view.as_deref();
    let month = query.filters.get(MONTH).and_then(|key| month_from_key(key));
    let mut entries = db::table(TABLE).filter(of_kind(kind)).filter(in_view(view, now));
    if let Some(theirs) = shown_to(editing.sight(), now) {
        entries = entries.filter(theirs);
    }
    if let Some(month) = month {
        entries = entries.filter(Entry::month.eq(month));
    }
    // A category, with those under it: what the filter's own list shows below it.
    let category = query.filters.get(CATEGORY).and_then(|key| form::entry_id(key));
    if let (Kind::Post, Some(category)) = (kind, category) {
        let tree = term::tree().await?;
        let branch: Vec<i64> = tree.branch(category).iter().map(|category| category.id).collect();
        entries = entries.filter(Entry::id.is_in(term::filed_under(branch)));
    }
    // Where only a view and a month choose, the counts already read say how many there are.
    let total = match (&query.search, category) {
        (search, category) if search.is_some() || category.is_some() => {
            if let Some(search) = search {
                entries = entries.filter(Entry::title.contains(search));
            }
            match entries.count().await {
                Ok(found) => found,
                // Text the table's character set can't hold is in no title: nothing found.
                Err(error) if not_in_the_column(&error) => {
                    return Ok(Listing {
                        rows: Vec::new(),
                        total: 0,
                    });
                }
                Err(error) => return Err(error),
            }
        }
        _ => summary(kind, editing.sight()).await?.count(view, month),
    };
    // The key settles the order of equal rows, so a row is on one page and one page only.
    let entries = match query.sort.as_ref().map(|sort| (sort.column.as_str(), sort.descending)) {
        Some(("title", false)) => entries.order_by(Entry::title.asc()).order_by(Entry::id.asc()),
        Some(("title", true)) => entries.order_by(Entry::title.desc()).order_by(Entry::id.desc()),
        Some(("date", false)) => entries.order_by(Entry::published_at.asc()).order_by(Entry::id.asc()),
        _ => entries.order_by(Entry::published_at.desc()).order_by(Entry::id.desc()),
    };
    let rows = entries
        .select([
            "id",
            "title",
            "status",
            "trashed_status",
            "author_id",
            "published_at",
            "updated_at",
            "public_slug",
        ])
        .add_select([known_as()])
        .for_page(query.page, query.per_page);
    let (page, mut paths): (Vec<Listed>, _) = if by_path {
        with_paths(rows, now).await?
    } else {
        (rows.get().await?, BTreeMap::new())
    };
    let authors: BTreeSet<i64> = page.iter().map(|listed| listed.author_id.0).collect();
    let authors = actor::names::<U>(&authors.into_iter().collect::<Vec<_>>()).await?;
    let filed = match kind {
        Kind::Post => term::filed(&page.iter().map(|listed| listed.id).collect::<Vec<_>>()).await?,
        Kind::Page => BTreeMap::new(),
    };
    let has_none = |listed: &Listed| filed.get(&listed.id).is_none_or(|filed| filed.categories.is_empty());
    if kind == Kind::Post && page.iter().any(has_none) {
        unfiled::are_without().await?;
    }
    let zone = Zone::of_application();
    let rows = page
        .into_iter()
        // The database chose the rows, by the one condition the counts, the months and a
        // search's total are taken from: a row is in all of them or in none. What each row is
        // (public, scheduled, a draft) is read here from the row, with the database's own
        // word on whether it is a row this version knows.
        .map(|listed| (listed.standing(), listed))
        .map(|(standing, listed)| {
            let author = authors.get(&listed.author_id.0).map_or("—", String::as_str);
            let mut row = Row::new(listed.id)
                .cell("title", form::called(&listed.title.0))
                .cell("author", author)
                .cell("date", listed.date(&standing, now, &zone));
            if kind == Kind::Post {
                let filed = filed.get(&listed.id).unwrap_or(&UNFILED);
                row = row
                    .cell(CATEGORIES, names_of(&filed.categories))
                    .cell(TAG_NAMES, names_of(&filed.tags));
            }
            // What a visitor finds is linked to, and what they don't find yet is previewed. A row this version
            // doesn't know is neither until it is saved.
            if standing.is_public(now) {
                let found_by = if by_path {
                    paths.remove(&listed.id)
                } else {
                    listed.public_slug.0
                };
                if let Some(found_by) = found_by {
                    row = row.public_at(found_by);
                }
            } else if !standing.is_odd() {
                row = row.previews();
            }
            // Every action of the list is one of `deleting`'s: whoever may do none of them on an entry can't tick it.
            // An entry in the Trash is restored before it is edited, as in WordPress.
            match (
                deleting.may_delete(&standing),
                editing.may_edit(&standing) && !standing.in_trash(),
            ) {
                (true, true) => row,
                (true, false) if standing.in_trash() => row.without_edit().without(bulk::TRASH),
                (true, false) => row.without_edit(),
                (false, true) => bulk::ACTIONS.into_iter().fold(row, Row::without),
                (false, false) => row.locked(),
            }
        })
        .collect();

    Ok(Listing { rows, total })
}

impl<U: AdminUser> Resource for Entries<U> {
    fn slug(&self) -> &str {
        self.kind.screen()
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
        actor::let_in(self.kind, action)
    }

    fn columns(&self) -> Vec<Column> {
        let filed: &[Column] = match self.kind {
            Kind::Post => &[Column::new(CATEGORIES, "Categories"), Column::new(TAG_NAMES, "Tags")],
            Kind::Page => &[],
        };

        [
            &[
                Column::new("title", "Title").sortable(),
                Column::new("author", "Author"),
            ],
            filed,
            &[Column::new("date", "Date").sortable()],
        ]
        .concat()
    }

    fn searchable(&self) -> bool {
        true
    }

    /// The admin offers every action in every view. Restoring and deleting for good act only
    /// on entries that are in the Trash, whichever view they were ticked in. Moving there is
    /// offered for one entry too, as in WordPress: under its row and on its form.
    fn bulk_actions(&self) -> Vec<BulkAction> {
        let (_, plural) = self.noun();

        vec![
            BulkAction::new(bulk::TRASH, "Move to Trash").on_row(),
            BulkAction::new(bulk::RESTORE, "Restore"),
            BulkAction::new(bulk::DELETE, "Delete permanently").confirm(format!(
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

    /// "All dates": the months the person's entries fall in. And for posts "All Categories".
    async fn filters(&self, request: &Request) -> laravel::Result<Vec<Filter>> {
        let summary = self.summary(request).await?;
        let months = summary
            .months()
            .into_iter()
            .filter_map(|month| Some((month_key(month), month_label(month)?)));

        let mut filters = vec![Filter::new(MONTH, "All dates", months)];
        if self.kind == Kind::Post {
            let tree = term::tree().await?;
            filters.push(Filter::new(CATEGORY, "All Categories", tree.0.iter().map(choice)));
        }

        Ok(filters)
    }

    async fn fields(&self, request: &Request, id: Option<&str>) -> laravel::Result<Vec<Field>> {
        form::fields::<U>(self.kind, request, id).await
    }

    async fn list(&self, request: &Request, query: &ListQuery) -> laravel::Result<Listing> {
        let actor = Actor::of(request)?;
        let (editing, deleting) = (actor.editing(self.kind).await?, actor.deleting(self.kind).await?);
        let listed = listed::<U>(self.kind, editing, deleting, query.clone(), self.by_path());
        // No index answers either: every title there is, is read.
        let by_title = query.search.is_some() || query.sort.as_ref().is_some_and(|sort| sort.column == "title");
        if by_title {
            return look_in_turn(request, listed).await;
        }

        listed.await
    }

    async fn bulk(&self, request: &Request, action: &str, ids: &[String]) -> laravel::Result<Notice> {
        bulk::run::<U>(self.kind, self.noun(), request, action, ids).await
    }

    async fn find(&self, request: &Request, id: &str) -> laravel::Result<Option<Values>> {
        form::find::<U>(self.kind, request, id, self.by_path()).await
    }

    /// "Move to Trash" is for whoever may delete the entry, and not for everybody who may write in it.
    async fn withholds(&self, request: &Request, id: &str) -> laravel::Result<Vec<String>> {
        let movable = form::may_trash(self.kind, request, id).await?;

        Ok(if movable {
            Vec::new()
        } else {
            vec![bulk::TRASH.to_owned()]
        })
    }

    /// The admin's question about the one lookup here, a page's parent: is the value a choice
    /// of this person's?
    ///
    /// The answer that counts is given where it holds: inside the change, by `form`'s own look
    /// at the line above the chosen parent, with those rows held and read as they are when the
    /// page is written. It asks whether this person is offered that page, whether it is the
    /// page itself or one under it, and whether the page fits. A look here would answer for a
    /// moment before the rows are held, which two moves at once get past, and would be one
    /// more statement on every move. So for a page's parent this passes the value on to that
    /// look, which `create` and `update` both reach before anything is written. An author is
    /// asked about there too, with their account held. For any other key it says no.
    async fn allows_choice(&self, _: &Request, _: Option<&str>, key: &str, _: &str) -> laravel::Result<bool> {
        Ok(key == author::AUTHOR_ID || (self.kind == Kind::Page && key == form::PARENT))
    }

    fn shown_as(&self, key: &str) -> Option<&str> {
        form::shown_as(key)
    }

    /// Yes: an add and a save read a body the admin's filter wrote back from the row, inside
    /// the transaction that wrote it, and are undone where the row holds anything else
    /// (`Entered::body_is_as_written`). A screen that didn't would be handed no filtered text.
    fn checks_what_it_stored(&self) -> bool {
        true
    }

    /// Yes: an add and a save have the boxes of other packages kept in their own transaction, behind the entry's row,
    /// and a deletion has what those keep for it deleted with it.
    fn extendable(&self) -> bool {
        true
    }

    /// As in WordPress: whoever saves a draft goes on writing it.
    fn opens_added(&self) -> bool {
        true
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

    fn history(&self) -> Option<&dyn AnyHistory> {
        Some(self)
    }

    fn on_site(&self) -> Option<&dyn AnyOnSite> {
        self.site.address.is_some().then_some(self as &dyn AnyOnSite)
    }
}

/// The title, the text and the excerpt of an entry have a history: see `history`.
impl<U: AdminUser> History for Entries<U> {
    fn texts(&self) -> Vec<&str> {
        vec![form::TITLE, form::BODY, form::EXCERPT]
    }

    fn autosaves(&self) -> bool {
        true
    }

    async fn kept(&self, request: &Request, id: &str) -> laravel::Result<KeptBeside> {
        history::kept(self.kind, request, id).await
    }

    async fn versions(
        &self,
        request: &Request,
        id: &str,
        older_than: Option<&str>,
        limit: usize,
    ) -> laravel::Result<Versions> {
        history::versions::<U>(self.kind, request, id, older_than, limit).await
    }

    async fn version(&self, request: &Request, id: &str, which: Which<'_>) -> laravel::Result<Option<Version>> {
        history::version(self.kind, request, id, which).await
    }

    async fn autosave(
        &self,
        request: &Request,
        id: Option<&str>,
        values: &Values,
    ) -> laravel::Result<Option<Result<Autosaved, Invalid>>> {
        history::autosave::<U>(self.kind, request, id, values).await
    }

    async fn forget_autosave(&self, request: &Request, id: &str, mark: &str) -> laravel::Result<()> {
        history::forget(request, id, mark).await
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

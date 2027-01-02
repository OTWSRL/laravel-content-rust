//! What the site's own pages read of categories and tags. Each function is one statement, however
//! much there is.
//!
//! A category or a tag is found by the slug this package keeps, which is unique among its kind and
//! stays when the name changes: that is its address. One that a query wrote into Spatie's table, past
//! that package, has none until somebody opens the screen it is on, and is in none of these answers.
//!
//! What nobody has approved is not in them either: whoever may write a post can name a tag, so a tag is
//! read here once a published post has it.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use laravel::db::{self, Builder, Condition, Driver, Json, col};
use serde::Serialize;
use serde_json::Value;

use crate::entry::{Entry, Kind, Loose, Narrowed, Published, driver, of_kind, public_at};
use crate::term::{self, Category, MAX_DEPTH, MOST_ASKED, TAGS, TERMS, TermKind, Tree, called, in_order};
use crate::terms::counted;
use crate::{slug, suggest};

/// A category or a tag. Everything in it is text, to escape in a page: a name and a description
/// are what somebody typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Term {
    /// Its key in Spatie's `tags` table.
    pub id: i64,
    /// Whether it is a category or a tag.
    pub kind: TermKind,
    /// What it is called, as it was typed.
    pub name: String,
    /// Its name in an address: lowercase letters, digits and hyphens.
    pub slug: String,
    /// What its screen says of it, as it was typed; empty for one without.
    pub description: String,
    /// The category a category is under.
    pub parent_id: Option<i64>,
}

/// A category or a tag of an entry: what a link to it takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TermLink {
    /// Its key in Spatie's `tags` table.
    pub id: i64,
    /// What it is called, as it was typed.
    pub name: String,
    /// Its name in an address.
    pub slug: String,
}

/// What an entry is filed under, each kind by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Filed {
    /// Its categories: a post the admin saved has one at least.
    pub categories: Vec<TermLink>,
    /// Its tags.
    pub tags: Vec<TermLink>,
}

#[derive(db::FromRow)]
struct Read {
    id: i64,
    name: Loose<Json<Value>>,
    slug: Loose<String>,
    description: Loose<String>,
    parent_id: Loose<Option<i64>>,
}

impl Read {
    fn term(self, kind: TermKind, locale: &str) -> Term {
        Term {
            id: self.id,
            kind,
            name: called(&self.name.0.0, locale),
            slug: self.slug.0,
            description: self.description.0,
            parent_id: self.parent_id.0,
        }
    }
}

/// Those of `kind` that have an address, by this package's own index.
fn addressed(kind: TermKind) -> Builder {
    db::table(TERMS)
        .join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("content_terms.kind").eq(kind.name()) & term::is_a(kind))
        .select([
            "tags.id",
            "tags.name",
            "content_terms.slug",
            "content_terms.description",
            "content_terms.parent_id",
        ])
}

/// Whether a published post has the tag: the first of the tag's own links that leads to one. As an `exists` it made MySQL
/// and MariaDB put the links of all published posts together, and SQLite without statistics go through those posts for each tag.
fn on_a_published_post() -> Condition {
    let pivot = term::pivot();
    let by_its_key = match driver() {
        Some(Driver::Sqlite) => db::raw!("content_entries not indexed"),
        _ => db::raw!("content_entries"),
    };
    let first = pivot
        .of_entries()
        .join(by_its_key, col("content_entries.id").eq(col(pivot.entry())))
        .filter(col(pivot.tag()).eq(col("tags.id")))
        .filter(of_kind(Kind::Post) & public_at(laravel::now().timestamp()))
        .select([pivot.tag()])
        .limit(1);

    db::expr(first).is_not_null()
}

/// Those of the categories and tags `ids`, a query for keys, that have a page on the site, as [`find_term`] finds them. It is
/// for a statement that reads entries too, whose conditions name columns without their table: no name here is one of theirs.
pub(crate) fn on_the_site(ids: Builder) -> Builder {
    let of = |kind: TermKind| col("content_terms.kind").eq(kind.name()) & term::is_a(kind);

    db::table(TERMS)
        .join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("content_terms.tag_id").is_in(ids))
        .filter(of(TermKind::Category) | (of(TermKind::Tag) & on_a_published_post()))
        .select([
            col("tags.id").alias("term_id"),
            col("tags.name").alias("term_names"),
            col("content_terms.slug").alias("term_slug"),
            col("content_terms.kind").alias("term_kind"),
        ])
}

/// Those of the tags `ids` that have a page on the site.
pub(crate) async fn tags_with_a_page(ids: Vec<i64>) -> laravel::Result<BTreeSet<i64>> {
    #[derive(db::FromRow)]
    struct Found {
        id: i64,
    }

    if ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let found: Vec<Found> = db::table(TAGS)
        .filter(col("tags.id").is_in(ids) & on_a_published_post())
        .select(["tags.id"])
        .get()
        .await?;

    Ok(found.into_iter().map(|tag| tag.id).collect())
}

/// Every tag with an address, or with `on_the_site` those that have a page there.
pub(crate) fn addressed_tags(on_the_site: bool) -> Builder {
    let tags = addressed(TermKind::Tag);

    if on_the_site {
        tags.filter(on_a_published_post())
    } else {
        tags
    }
}

/// Every category, each after the one it is under, with how many are above it: 0 at the top. Those
/// under one category come by name.
///
/// ```ignore
/// for (category, depth) in otwdesign_content::categories().await? {
///     // …
/// }
/// ```
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn categories() -> laravel::Result<Vec<(Term, usize)>> {
    let locale = term::locale();
    let rows: Vec<Read> = addressed(TermKind::Category).get().await?;
    let mut read: BTreeMap<i64, Term> = rows
        .into_iter()
        .map(|row| (row.id, row.term(TermKind::Category, &locale)))
        .collect();
    let tree = Tree::of(
        read.values()
            .map(|term| Category {
                id: term.id,
                name: term.name.clone(),
                slug: term.slug.clone(),
                parent: term.parent_id,
                depth: 0,
                default: false,
            })
            .collect(),
    );

    Ok(tree
        .0
        .into_iter()
        .filter_map(|category| Some((read.remove(&category.id)?, category)))
        .map(|(term, category)| {
            let parent_id = category.parent;
            (Term { parent_id, ..term }, category.depth)
        })
        .collect())
}

/// The `most` tags that the most published posts have, by name, as WordPress's cloud of tags shows 45 of them:
/// with more there, the least used are left out. Whoever writes a post makes a tag by typing it, and one that
/// stands on nothing published yet, a draft or a post waiting for review, is not the site's to show.
///
/// The database counts the posts of every tag for it, whatever `most` is: a page that many visitors open keeps the
/// answer for a while.
///
/// ```ignore
/// let cloud = otwdesign_content::tags(45).await?;
/// ```
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn tags(most: u64) -> laravel::Result<Vec<Term>> {
    let locale = term::locale();
    let rows: Vec<Read> = addressed(TermKind::Tag)
        .join(
            db::sub(suggest::used(most), "used"),
            col("used.tag_id").eq(col("content_terms.tag_id")),
        )
        .get()
        .await?;
    let mut tags: Vec<Term> = rows.into_iter().map(|row| row.term(TermKind::Tag, &locale)).collect();
    tags.sort_by_cached_key(|tag| (in_order(&tag.name), tag.id));

    Ok(tags)
}

/// The category or tag of `kind` whose slug is `slug`, or `None`. What isn't spelled as a slug is
/// (`News`, `n%C3%A9ws`) is nobody's, on every database.
///
/// A tag is found once a published post has it, and not before: see [`tags`]. A category, which only
/// who manages them makes, is found from the start.
///
/// ```ignore
/// let Some(category) = otwdesign_content::find_term(TermKind::Category, &slug).await? else {
///     laravel::abort!(404);
/// };
/// let posts = published(Kind::Post).in_category(&category.slug).limit(10).get().await?;
/// ```
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn find_term(kind: TermKind, slug: &str) -> laravel::Result<Option<Term>> {
    if !slug::is_plain(slug) {
        return Ok(None);
    }
    let locale = term::locale();
    let found = addressed(kind).filter(col("content_terms.slug").eq(slug));
    let found: Vec<Read> = match kind {
        TermKind::Category => found.get().await?,
        TermKind::Tag => found.filter(on_a_published_post()).get().await?,
    };

    Ok(found.into_iter().next().map(|row| row.term(kind, &locale)))
}

/// How many published posts each of the categories and tags `ids` has, by its key: a post under a
/// category below it is not counted, as in WordPress. One that has none is not in the answer.
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn post_counts(ids: &[i64]) -> laravel::Result<BTreeMap<i64, u64>> {
    Ok(counted(ids)
        .await?
        .into_iter()
        .filter_map(|(id, posts)| Some((id, u64::try_from(posts).ok()?)))
        .collect())
}

/// What each of `entries` is filed under, by the entry's key: one statement for a whole list. An
/// entry that is filed under nothing is not in the answer.
///
/// ```ignore
/// let posts = published(Kind::Post).limit(10).get().await?;
/// let filed = otwdesign_content::filed(&posts).await?;
/// ```
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn filed(entries: &[Entry]) -> laravel::Result<BTreeMap<i64, Filed>> {
    filed_by_key(&entries.iter().map(|entry| entry.id).collect::<Vec<_>>()).await
}

/// What each of the entries whose keys are `ids` is filed under, by its key, as [`filed`] says it: for a list [in
/// brief](Published::in_brief), which has no entry to hand in. One statement for a whole list.
///
/// ```ignore
/// let posts = published(Kind::Post).limit(10).in_brief().await?;
/// let filed = otwdesign_content::filed_by_key(&posts.iter().map(|post| post.id).collect::<Vec<_>>()).await?;
/// ```
///
/// It asks no more of an entry than its key: one that isn't public is answered for too, so hand in what
/// [`published`](crate::published) gave.
///
/// # Errors
///
/// Returns the database's error when the query fails.
pub async fn filed_by_key(ids: &[i64]) -> laravel::Result<BTreeMap<i64, Filed>> {
    #[derive(db::FromRow)]
    struct Link {
        entry: i64,
        id: i64,
        kind: Loose<String>,
        name: Loose<Json<Value>>,
        slug: Loose<String>,
    }

    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let ids: HashSet<i64> = ids.iter().copied().collect();
    let (pivot, locale) = (term::pivot(), term::locale());
    let links = pivot
        .of_entries()
        .join(TERMS, col("content_terms.tag_id").eq(col(pivot.tag())))
        .join(TAGS, col("tags.id").eq(col(pivot.tag())))
        .filter(term::is_a(TermKind::Category) | term::is_a(TermKind::Tag));
    let links = if ids.len() > MOST_ASKED {
        links
    } else {
        links.filter(col(pivot.entry()).is_in(ids.iter().copied().collect::<Vec<_>>()))
    };
    let rows: Vec<Link> = links
        .select([
            col(pivot.entry()).alias("entry"),
            col("tags.id").alias("id"),
            col("content_terms.kind").alias("kind"),
            col("tags.name").alias("name"),
            col("content_terms.slug").alias("slug"),
        ])
        .get()
        .await?;
    let mut filed: BTreeMap<i64, Filed> = BTreeMap::new();
    for row in rows.into_iter().filter(|row| ids.contains(&row.entry)) {
        let Some(kind) = TermKind::named(&row.kind.0) else {
            continue;
        };
        let link = TermLink {
            id: row.id,
            name: called(&row.name.0.0, &locale),
            slug: row.slug.0,
        };
        let filed = filed.entry(row.entry).or_default();
        match kind {
            TermKind::Category => filed.categories.push(link),
            TermKind::Tag => filed.tags.push(link),
        }
    }
    for filed in filed.values_mut() {
        for links in [&mut filed.categories, &mut filed.tags] {
            links.sort_by_cached_key(|link| (in_order(&link.name), link.id));
        }
    }

    Ok(filed)
}

impl Published {
    /// Only the entries under the category whose slug is `slug`, or under one below it, as
    /// WordPress's page of a category shows them. A slug that no category has gives no entries.
    #[must_use]
    pub fn in_category(self, slug: &str) -> Self {
        if !slug::is_plain(slug) {
            return self.with_none();
        }
        // Ten steps down and no further, whatever is stored: a loop, which only something else
        // can have left, ends there too.
        let last = MAX_DEPTH as i64;
        let category = TermKind::Category.name();
        // A tag that a query gave another type is no category any more, whatever this package's row still says. A type
        // in other capitals is another one, and MySQL and MariaDB have to be told so (`term::is_a`).
        let branch = if matches!(driver(), Some(Driver::MySql | Driver::MariaDb)) {
            db::raw!(
                "(with recursive branch (tag_id, step) as (\
                     select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id \
                     where top.kind = {category} and top.slug = {slug} and cast(tags.type as binary) = {category} \
                     union all \
                     select below.tag_id, branch.step + 1 \
                     from content_terms below join branch on below.parent_id = branch.tag_id \
                     join tags on tags.id = below.tag_id \
                     where branch.step < {last} and cast(tags.type as binary) = {category}\
                 ) select tag_id from branch) branch"
            )
        } else {
            db::raw!(
                "(with recursive branch (tag_id, step) as (\
                     select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id \
                     where top.kind = {category} and top.slug = {slug} and tags.type = {category} \
                     union all \
                     select below.tag_id, branch.step + 1 \
                     from content_terms below join branch on below.parent_id = branch.tag_id \
                     join tags on tags.id = below.tag_id \
                     where branch.step < {last} and tags.type = {category}\
                 ) select tag_id from branch) branch"
            )
        };
        let mut below = db::table(branch).select(["branch.tag_id"]);
        if driver() == Some(Driver::MySql) {
            // In a derived table that is no union itself, so that no other part of the statement has the union right in it:
            // MySQL 8.0.19 ends at the next run of a statement in which such a part turned out empty before it was read
            // (Bug #30438038, mended in 8.0.20).
            below = db::table(db::sub(below.distinct(), "branch")).select(["branch.tag_id"]);
        }

        self.under(TermKind::Category, below)
    }

    /// Only the entries with the tag whose slug is `slug`. A slug that no tag has gives none.
    #[must_use]
    pub fn tagged(self, slug: &str) -> Self {
        if !slug::is_plain(slug) {
            return self.with_none();
        }
        let (kind, its_row) = (TermKind::Tag, col("tags.id").eq(col("content_terms.tag_id")));
        let tag = db::table(TERMS)
            .join(TAGS, its_row)
            .filter(col("content_terms.kind").eq(kind.name()) & col("content_terms.slug").eq(slug) & term::is_a(kind))
            .select(["content_terms.tag_id"]);

        self.under(kind, tag)
    }

    /// These entries for a count on SQLite, with what they are filed under asked first.
    ///
    /// It judges an entry in the order that is written, and this it knows by the key alone. A count has no order to keep
    /// either, so it may begin with those that are filed there, as it does with statistics where they are the least.
    pub(crate) fn filed_first(mut self) -> Builder<Entry> {
        let mut entries = Entry::query();
        for narrowed in std::mem::take(&mut self.narrowed) {
            match narrowed {
                Narrowed::Under(_, terms) => entries = entries.filter(Entry::id.is_in(carriers(terms))),
                Narrowed::By(_) => self.narrowed.push(narrowed),
            }
        }

        self.of(entries)
    }

    /// Only the entries that carry one of `terms`, a query for keys of Spatie's tags.
    fn under(mut self, kind: TermKind, terms: Builder) -> Self {
        self.narrowed.push(Narrowed::Under(kind, terms));
        self
    }

    fn with_none(self) -> Self {
        self.filter(Entry::id.is_in(Vec::<i64>::new()))
    }
}

/// The keys of the entries that carry one of `terms`, a query for keys of Spatie's tags.
pub(crate) fn carriers(terms: Builder) -> Builder {
    let pivot = term::pivot();
    let links = if driver() == Some(Driver::Sqlite) {
        // Without statistics it would begin with the index that names the type, and read what every entry carries.
        pivot.of_anything().filter(pivot.is_an_entrys_link())
    } else {
        pivot.of_entries()
    };

    links.filter(col(pivot.tag()).is_in(terms)).select([pivot.entry()])
}

/// Whether an entry carries one of `terms`, for a list.
pub(crate) fn carries(terms: Builder) -> Condition {
    let carriers = carriers(terms);
    if driver() == Some(Driver::Sqlite) {
        // With statistics it would read all of them and put them in order, for the ten that are the newest.
        return db::expr(db::raw!("+\"content_entries\".\"id\"")).is_in(carriers);
    }

    Entry::id.is_in(carriers)
}

/// The same, for a statement that stops at the first entry that does.
///
/// It is asked of each entry, by its key. Otherwise a server writes down all that the terms are on before it looks at
/// the first entry, and MariaDB begins with those: with an `exists` too, which it makes the same of. A single value it
/// has to ask for as it is written. PostgreSQL chooses well by itself, and is slower when it is told.
pub(crate) fn carries_one(terms: Builder) -> Condition {
    if driver() == Some(Driver::Postgres) {
        return carries(terms);
    }

    is_on_one(terms)
}

/// The same asked of each entry on every database, for a statement that has few to ask it of.
pub(crate) fn is_on_one(terms: Builder) -> Condition {
    let pivot = term::pivot();
    let its = pivot
        .of_entries()
        .filter(col("content_entries.id").eq(col(pivot.entry())));
    let one = its
        .filter(col(pivot.tag()).is_in(terms))
        .select([db::raw!("1")])
        .limit(1);

    db::expr(db::raw!("1")).eq(one)
}

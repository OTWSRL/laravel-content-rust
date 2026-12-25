//! The Categories and Tags screens, and the changes behind them.
//!
//! What a change of the tree of categories is judged by is the tree as it is while the change is
//! made. Every such change holds the default category's row, for itself, together with the rows it
//! changes and in the order of their keys (`term::rows_by_key`), and only then reads the tree: so
//! one change of the tree is made at a time, on every copy of the application, and what it was
//! judged by stands until it is kept. Two moves at once leave no loop, and no category is put
//! deeper than the tenth level. Only who may manage categories makes one, there are few, and each
//! is a few statements: they wait for each other, and nobody else's page does. (The pages have no
//! such row to hold, and a page is moved by whoever may edit it: see `form::line_above`.)
//!
//! A post that is put under a category, or taken from one, holds it with others. So a category
//! that is being deleted has every post it will ever have by the time the deletion asks which.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::marker::PhantomData;

use laravel::db::{self, Builder, Driver, Json, col};
use laravel::prelude::Request;
use otwdesign_admin::{
    Action, AdminUser, BulkAction, Column, Field, Invalid, ListQuery, Listing, Notice, Resource, Row, Values,
    fingerprint, seen, shown,
};
use serde_json::Value;
use spatie_tags::{Tag, Taggable};

use crate::actor::{self, Again, Door, Entered};
use crate::bulk::heir;
use crate::capability::MANAGE_CATEGORIES;
use crate::entry::{Kind, Loose, TABLE, driver, of_kind, public_at};
use crate::filing::{self, Kept, Made, same_name};
use crate::form::{entry_id, written};
use crate::slug;
use crate::term::{self, CARRIER, Category, MAX_DEPTH, MAX_NAME, MOST_ASKED, TAGS, TERMS, TermKind, Tree, called};
use crate::unfiled::{self, AT_ONCE};

pub(crate) const NAME: &str = "name";
const SLUG: &str = "slug";
pub(crate) const PARENT: &str = "parent";
const DESCRIPTION: &str = "description";

/// The key of "Delete".
const DELETE: &str = "delete";

/// The longest description, in characters.
const MAX_DESCRIPTION: usize = 5_000;

/// What stands before the name of a category that is under another: WordPress's own mark.
const UNDER: &str = "\u{2014} ";

/// What stands before a choice that is under another, in a list to choose from.
const INDENT: &str = "\u{a0}\u{a0}\u{a0}";

/// A category as a choice in a list: its key, and its name as far in as it is deep.
pub(crate) fn choice(category: &Category) -> (String, String) {
    (
        category.id.to_string(),
        format!("{}{}", INDENT.repeat(category.depth), category.name),
    )
}

/// The Categories screen or the Tags screen, for an application whose users are `U`.
///
/// The package's service provider registers both, under Posts. Each acts on its own kind and on
/// no other: a tag's key sent to the Categories screen names nothing there.
pub struct Terms<U> {
    kind: TermKind,
    user: PhantomData<fn() -> U>,
}

impl<U> std::fmt::Debug for Terms<U> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Terms").field("kind", &self.kind).finish()
    }
}

impl<U> Terms<U> {
    /// The Categories screen, at `{admin}/categories`.
    #[must_use]
    pub const fn categories() -> Self {
        Self::of(TermKind::Category)
    }

    /// The Tags screen, at `{admin}/tags`.
    #[must_use]
    pub const fn tags() -> Self {
        Self::of(TermKind::Tag)
    }

    const fn of(kind: TermKind) -> Self {
        Self {
            kind,
            user: PhantomData,
        }
    }
}

/// A category or a tag with all that is kept of it, as it is read: Spatie's row, and this
/// package's beside it when there is one.
#[derive(db::FromRow)]
struct Whole {
    id: i64,
    name: Loose<Json<Value>>,
    /// The slug Spatie's package made of the name: shown where this package has no row.
    made: Loose<Json<Value>>,
    slug: Loose<Option<String>>,
    parent_id: Loose<Option<i64>>,
    description: Loose<Option<String>>,
    default_of: Loose<Option<String>>,
}

impl Whole {
    fn name(&self, locale: &str) -> String {
        called(&self.name.0.0, locale)
    }

    fn slug(&self, locale: &str) -> String {
        self.slug
            .0
            .clone()
            .or_else(|| Some(self.made.0.0.get(locale)?.as_str()?.to_owned()))
            .unwrap_or_default()
    }
}

/// The tags of `kind` in Spatie's table, each with this package's row beside it: also those that
/// have none, which something else made.
///
/// Spatie's table has no index on the type, so this reads every tag there is. It is for the two
/// screens that list them; a post's form and the list of posts go by this package's own index
/// (`term::read_tree`).
fn whole(kind: TermKind) -> Builder {
    db::table(TAGS)
        .left_join(TERMS, col("content_terms.tag_id").eq(col("tags.id")))
        .filter(col("tags.type").eq(kind.name()))
}

fn columns_of(query: Builder) -> Builder {
    query.select([
        col("tags.id").alias("id"),
        col("tags.name").alias("name"),
        col("tags.slug").alias("made"),
        col("content_terms.slug").alias("slug"),
        col("content_terms.parent_id").alias("parent_id"),
        col("content_terms.description").alias("description"),
        col("content_terms.default_of").alias("default_of"),
    ])
}

/// The category or tag `id`, read once for a request.
#[laravel::once]
async fn loaded(kind: TermKind, id: i64) -> laravel::Result<std::sync::Arc<Vec<Whole>>> {
    Ok(std::sync::Arc::new(read(kind, id).await?))
}

async fn read(kind: TermKind, id: i64) -> laravel::Result<Vec<Whole>> {
    columns_of(whole(kind).filter(col("tags.id").eq(id))).get().await
}

/// How many published posts each of `ids` has: one statement, by Spatie's own index on the tag, and for
/// more than [`MOST_ASKED`] of them the count of every one there is.
/// One that has none has no place in the answer. A draft is not counted, as in WordPress, and
/// neither is a post whose date is still to come: a tag's number is shown to whoever writes.
pub(crate) async fn counted(ids: &[i64]) -> laravel::Result<BTreeMap<i64, i64>> {
    #[derive(db::FromRow)]
    struct Count {
        tag_id: i64,
        posts: i64,
    }

    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let pivot = term::pivot();
    let published = pivot
        .of_entries()
        .join(TABLE, col("content_entries.id").eq(col(pivot.entry())))
        .filter(of_kind(Kind::Post) & public_at(laravel::now().timestamp()));
    let asked: HashSet<i64> = ids.iter().copied().collect();
    let published = if asked.len() > MOST_ASKED {
        published
    } else {
        published.filter(col(pivot.tag()).is_in(ids.to_vec()))
    };
    let counts: Vec<Count> = published
        .group_by([pivot.tag()])
        .select((col(pivot.tag()).alias("tag_id"), col("*").count().alias("posts")))
        .get()
        .await?;

    Ok(counts
        .into_iter()
        .filter(|count| asked.contains(&count.tag_id))
        .map(|count| (count.tag_id, count.posts))
        .collect())
}

fn value<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map(String::as_str).unwrap_or_default()
}

/// The form of a category or a tag. `parents` are the categories it may be put under.
fn form_fields(kind: TermKind, parents: Vec<(String, String)>) -> Vec<Field> {
    let name = Field::text(NAME, "Name").required().max(MAX_NAME);
    let mut fields = vec![
        match kind {
            TermKind::Category => name.help("The name is how it appears on your site."),
            TermKind::Tag => name.help(
                "The name is how it appears on your site. It has no comma in it: commas separate tags where they \
                 are typed on a post.",
            ),
        },
        Field::text(SLUG, "Slug").max(slug::MAX).help(
            "The name in an address: lowercase letters, digits and hyphens. Leave it empty to make it from the name. \
             It stays as it is when the name changes.",
        ),
    ];
    if kind == TermKind::Category {
        fields.push(Field::select(PARENT, "Parent Category", parents).help(
            "Categories, unlike tags, can have a hierarchy. You might have a Jazz category, and under it have \
             categories for Bebop and Big Band. Totally optional.",
        ));
    }
    fields.push(
        Field::textarea(DESCRIPTION, "Description")
            .max(MAX_DESCRIPTION)
            .help("Kept for your site's own pages to show."),
    );

    fields
}

/// The categories that `moved` may be put under, or a new one: not itself, not one below it, none
/// of `foreign`, and none it would be too deep under, but for the one it is under already.
fn parents_for(tree: &Tree, moved: Option<i64>, foreign: &BTreeSet<i64>) -> Vec<(String, String)> {
    let is = moved.and_then(|moved| tree.get(moved));
    let below = is.map_or(&[][..], |is| tree.branch(is.id));
    let levels = is.map_or(1, |is| tree.levels(is.id));

    tree.0
        .iter()
        .filter(|category| is.and_then(|is| is.parent) == Some(category.id) || category.depth + 1 + levels <= MAX_DEPTH)
        .filter(|category| !below.iter().any(|under| under.id == category.id) && !foreign.contains(&category.id))
        .map(choice)
        .collect()
}

/// What the form shows of a category or a tag. `tree` says what a category is under.
fn values_of(kind: TermKind, whole: &Whole, tree: &Tree) -> Values {
    let locale = term::locale();
    let mut values = Values::from([
        (NAME.to_owned(), whole.name(&locale)),
        (SLUG.to_owned(), whole.slug(&locale)),
        (DESCRIPTION.to_owned(), whole.description.0.clone().unwrap_or_default()),
    ]);
    if kind == TermKind::Category {
        let parent = tree.get(whole.id).and_then(|category| category.parent);
        values.insert(
            PARENT.to_owned(),
            parent.map(|parent| parent.to_string()).unwrap_or_default(),
        );
    }

    values
}

/// The tree a form of `kind` needs, read once for a request: a tag's needs none.
async fn tree_for(kind: TermKind) -> laravel::Result<std::sync::Arc<Tree>> {
    match kind {
        TermKind::Category => term::tree().await,
        TermKind::Tag => Ok(std::sync::Arc::default()),
    }
}

/// What a form asks of a category or a tag.
struct Asked {
    name: String,
    /// The slug as it was typed: empty for one made of the name.
    slug: String,
    parent: Option<i64>,
    description: String,
}

fn no_such_parent() -> Invalid {
    Invalid::field(PARENT, "Choose one of the options for Parent Category.")
}

impl Asked {
    fn of(kind: TermKind, values: &Values) -> Result<Self, Invalid> {
        let parent = match value(values, PARENT) {
            _ if kind == TermKind::Tag => None,
            "" => None,
            typed => Some(entry_id(typed).ok_or_else(no_such_parent)?),
        };

        Ok(Self {
            name: value(values, NAME).to_owned(),
            slug: value(values, SLUG).to_owned(),
            parent,
            description: value(values, DESCRIPTION).to_owned(),
        })
    }

    /// Whether the name can be one of `kind`, by itself.
    fn named(&self, kind: TermKind) -> Result<(), Invalid> {
        if !self.name.chars().any(written) {
            return Err(Invalid::field(
                NAME,
                "A name needs at least one letter, digit, punctuation mark or symbol.",
            ));
        }
        if kind == TermKind::Tag && self.name.contains(',') {
            return Err(Invalid::field(
                NAME,
                "A tag's name has no comma in it: commas separate tags where they are typed on a post.",
            ));
        }

        Ok(())
    }
}

/// Whether `moved` (`None` for a new category), which takes `levels` levels, can be under
/// `parent` in the tree as it is while the change holds it.
fn placed(tree: &Tree, moved: Option<i64>, levels: usize, parent: Option<i64>) -> Result<(), Invalid> {
    let Some(parent) = parent else {
        return Ok(());
    };
    let Some(above) = tree.get(parent) else {
        return Err(no_such_parent());
    };
    if moved.is_some_and(|moved| tree.branch(moved).iter().any(|below| below.id == parent)) {
        return Err(Invalid::field(
            PARENT,
            "A category can't be under itself, or under one that is under it.",
        ));
    }
    if above.depth + 1 + levels > MAX_DEPTH {
        return Err(Invalid::field(
            PARENT,
            format!("Categories go {MAX_DEPTH} levels deep at most. Choose a parent nearer the top."),
        ));
    }

    Ok(())
}

/// Whether another of `kind` goes by the name `name` already: any other tag, or a category under
/// the same parent. Two of one name can't be told apart where they are chosen.
async fn name_taken(
    kind: TermKind,
    name: &str,
    tree: &Tree,
    parent: Option<i64>,
    own: Option<i64>,
) -> laravel::Result<Result<(), Invalid>> {
    let taken = match kind {
        TermKind::Category => tree
            .0
            .iter()
            .any(|other| other.parent == parent && Some(other.id) != own && same_name(&other.name, name)),
        TermKind::Tag => filing::tag_named(name, own).await?,
    };

    Ok(if taken {
        Err(Invalid::field(
            NAME,
            match (kind, parent) {
                (TermKind::Tag, _) => "There is a tag with that name already.",
                (TermKind::Category, None) => "There is a category with that name already.",
                (TermKind::Category, Some(_)) => "There is a category with that name under that parent already.",
            },
        ))
    } else {
        Ok(())
    })
}

/// The slug a category or a tag is kept under: the one that was typed, when no other has it, or
/// the first free one of those its name makes.
async fn slug_for(kind: TermKind, asked: &Asked, own: Option<i64>) -> laravel::Result<Result<String, Invalid>> {
    if asked.slug.is_empty() {
        return Ok(Ok(filing::free_slug(kind, &asked.name, own).await?));
    }
    let made = slug::made_from(&asked.slug, kind.noun().0, db::table(TERMS)).await?;
    if made.len() > slug::MAX {
        return Ok(Err(Invalid::field(
            SLUG,
            format!("A slug can be at most {} characters. Type a shorter one.", slug::MAX),
        )));
    }
    if filing::slugs_taken(kind, vec![made.clone()], own)
        .await?
        .contains(&made)
    {
        return Ok(Err(Invalid::field(
            SLUG,
            format!("Another {} has the slug “{made}”. Type another.", kind.noun().0),
        )));
    }

    Ok(Ok(made))
}

/// Holds, for this change alone, what a change of categories or tags rests on: the rows `ids`,
/// and for categories the default one, which every change of their tree holds. Returns the default
/// category and which of `ids` are there, each of `kind`.
///
/// `default` is the default category as it was read before the transaction began. MySQL and
/// MariaDB answer every plain read of a transaction as of its first, so the first statement has to
/// be the hold: what is read after it is what the hold keeps. A site's first change of the tree
/// finds no default category and makes it, and there the unique index stands in for the hold: any
/// other change of the tree that ended meanwhile made one too, and this one begins again.
async fn hold(
    kind: TermKind,
    ids: &BTreeSet<i64>,
    default: Option<i64>,
    made: &mut Vec<Made>,
) -> laravel::Result<BTreeSet<i64>> {
    if kind == TermKind::Tag && ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut rows = ids.clone();
    if kind == TermKind::Category {
        rows.insert(match default {
            Some(default) => default,
            None => {
                let (default, new) = filing::make_default().await?;
                made.extend(new);
                default
            }
        });
    }
    let held = term::held(term::rows_by_key(rows.clone()).lock_for_update()).await?;
    let of_kind: BTreeSet<i64> = held
        .into_iter()
        .filter(|(_, is)| *is == kind)
        .map(|(id, _)| id)
        .collect();
    // The default category was deleted since, by something else, or is one no more.
    if rows.difference(ids).any(|default| !of_kind.contains(default)) {
        return Err(Again.into());
    }

    Ok(of_kind)
}

/// The tree as it is behind the hold, and whether the default category is the one that is held:
/// another made in its place in between is not.
async fn tree_behind(kind: TermKind, held: &BTreeSet<i64>) -> laravel::Result<Tree> {
    if kind == TermKind::Tag {
        return Ok(Tree::default());
    }
    let tree = term::read_tree().await?;
    if !tree
        .0
        .iter()
        .any(|category| category.default && held.contains(&category.id))
    {
        return Err(Again.into());
    }

    Ok(tree)
}

/// The default category as it is now, for a change of categories to hold.
async fn default_now(kind: TermKind) -> laravel::Result<Option<i64>> {
    match kind {
        TermKind::Category => filing::default_category().await,
        TermKind::Tag => Ok(None),
    }
}

/// What a change of categories or tags did, for the log and for the person.
#[derive(Debug, Default)]
struct Done {
    actor: i64,
    made: Vec<Made>,
    /// The one that was changed.
    changed: Option<i64>,
    deleted: Vec<i64>,
    /// Whether the default category was among the ticked: it is left.
    kept: bool,
    /// The names of those that were left because something else than an entry has them too.
    shared: Vec<String>,
    /// Categories that were under a deleted one, and the posts that had no other.
    children: u64,
    posts: usize,
    /// Whether there were more such posts than one change files: they have no category yet.
    unfiled: bool,
}

impl Done {
    /// Said once the change is kept, and by the task that made it.
    fn told(&self, kind: TermKind) {
        for made in &self.made {
            made.told(self.actor);
        }
        if let Some(term) = self.changed {
            tracing::info!(
                actor = %self.actor,
                term = %term,
                kind = kind.name(),
                "Content: a category or a tag was changed"
            );
        }
        for term in &self.deleted {
            tracing::info!(
                actor = %self.actor,
                term = %term,
                kind = kind.name(),
                "Content: a category or a tag was deleted"
            );
        }
        if self.children > 0 || self.posts > 0 {
            tracing::info!(
                actor = %self.actor,
                children = %self.children,
                posts = %self.posts,
                "Content: what was under deleted categories was given another"
            );
        }
    }
}

/// Adds a category or a tag, inside a transaction. A refusal is an error, here and in [`save`]: the
/// default category may have been made by then, and goes with the transaction.
async fn add<U: AdminUser>(
    kind: TermKind,
    entered: &Entered,
    asked: &Asked,
    default: Option<i64>,
) -> laravel::Result<Done> {
    let mut done = Done::default();
    let held = hold(kind, &asked.parent.into_iter().collect(), default, &mut done.made).await?;
    done.actor = actor::now::<U>(entered, Kind::Post, Door::Terms).await?.id;
    let tree = tree_behind(kind, &held).await?;
    placed(&tree, None, 1, asked.parent)?;
    name_taken(kind, &asked.name, &tree, asked.parent, None).await??;
    let slug = slug_for(kind, asked, None).await??;
    let kept = Kept {
        slug: &slug,
        parent: asked.parent,
        description: &asked.description,
        default: false,
    };
    done.made
        .push(filing::make(kind, &asked.name, filing::next_place().await?, kept).await?);

    Ok(done)
}

/// Saves a category or a tag, inside a transaction. `None` when it isn't there.
async fn save<U: AdminUser>(
    kind: TermKind,
    id: i64,
    entered: &Entered,
    asked: &Asked,
    drawn: Option<&str>,
    default: Option<i64>,
) -> laravel::Result<Option<Done>> {
    let mut done = Done::default();
    let rows: BTreeSet<i64> = asked.parent.into_iter().chain([id]).collect();
    let held = hold(kind, &rows, default, &mut done.made).await?;
    done.actor = actor::now::<U>(entered, Kind::Post, Door::Terms).await?.id;
    let tree = tree_behind(kind, &held).await?;
    let Some(is) = read(kind, id).await?.into_iter().next() else {
        return Ok(None);
    };
    let shows = values_of(kind, &is, &tree);
    // Saved as drawn, the form would put back what someone else has since changed.
    if drawn.is_some_and(|drawn| drawn != fingerprint(&shown(&form_fields(kind, Vec::new()), &shows))) {
        return Err(Invalid::stale().into());
    }
    let parent = value(&shows, PARENT).parse().ok();
    if asked.parent != parent {
        placed(&tree, Some(id), tree.levels(id).max(1), asked.parent)?;
    }
    // One that has its name in other languages alone is given it in the site's own, as it is shown.
    let renamed = term::called_there(&is.name.0.0, &term::locale()).as_ref() != Some(&asked.name);
    if renamed || asked.parent != parent {
        name_taken(kind, &asked.name, &tree, asked.parent, Some(id)).await??;
    }
    // A slug that is sent as it is kept stays, whatever it is.
    let slug = if is.slug.0.as_deref() == Some(&*asked.slug) && !asked.slug.is_empty() {
        asked.slug.clone()
    } else {
        slug_for(kind, asked, Some(id)).await??
    };

    if renamed {
        let Some(mut tag) = Tag::query().filter(Tag::id.eq(id)).first().await? else {
            return Ok(None);
        };
        filing::rename(&mut tag, &asked.name).await?;
    }
    // It says nothing of which category is the default one, which stays as it is.
    let kept = Kept {
        slug: &slug,
        parent: asked.parent,
        description: &asked.description,
        default: false,
    };
    if is.slug.0.is_none() {
        // Something else made it: it has a row of this package's from now on.
        filing::keep(id, kind, &asked.name, kept).await?;
    } else if renamed
        || is.slug.0.as_deref() != Some(&*slug)
        || asked.parent != is.parent_id.0
        || is.description.0.as_deref() != Some(&*asked.description)
    {
        filing::keep_again(id, &asked.name, kept).await?;
    }
    done.changed = Some(id);

    Ok(Some(done))
}

/// Which of `ids` something else than an entry carries, each with its name. Spatie's table is the
/// application's too, and says nobody's name but the carrier's: what is on its own records it has put
/// there, and a deletion here would take it off them with nobody the wiser.
async fn on_other_records(ids: &[i64]) -> laravel::Result<BTreeMap<i64, String>> {
    #[derive(db::FromRow)]
    struct Shared {
        id: i64,
        name: Loose<Json<Value>>,
    }

    let (pivot, locale) = (term::pivot(), term::locale());
    let carried = pivot
        .of_anything()
        .filter(col(pivot.tag()).eq(col("tags.id")) & col(pivot.carrier()).ne(CARRIER));
    let shared: Vec<Shared> = db::table(TAGS)
        .filter(col("tags.id").is_in(ids.to_vec()) & db::exists(carried))
        .select(["tags.id", "tags.name"])
        .get()
        .await?;

    Ok(shared
        .into_iter()
        .map(|tag| (tag.id, called(&tag.name.0.0, &locale)))
        .collect())
}

/// The posts that are under some of the categories `deleted` and under no other, `most` of them at
/// most: what is asked is the row of each post, so an answer is no longer than their number.
async fn posts_of_no_other(deleted: &[i64], most: usize) -> laravel::Result<Vec<i64>> {
    #[derive(db::FromRow)]
    struct Post {
        entry: i64,
    }

    let pivot = term::pivot();
    let another = db::table(format!("{} as others", pivot.table))
        .join(TAGS, col("tags.id").eq(col("others.tag_id")))
        .filter(col(format!("others.{}", pivot.entry)).eq(col(pivot.entry())))
        .filter(col(format!("others.{}", pivot.carrier)).eq(CARRIER))
        .filter(col("tags.type").eq(TermKind::Category.name()))
        .filter(col("others.tag_id").is_not_in(deleted.to_vec()));
    let posts: Vec<Post> = pivot
        .of_entries()
        .join(TABLE, col("content_entries.id").eq(col(pivot.entry())))
        .filter(col(pivot.tag()).is_in(deleted.to_vec()))
        .filter(of_kind(Kind::Post))
        .filter(!db::exists(another))
        .distinct()
        .limit(most as u64)
        .select([col(pivot.entry()).alias("entry")])
        .get()
        .await?;

    Ok(posts.into_iter().map(|post| post.entry).collect())
}

/// Puts the categories that are under one of `from` under `to`, or at the top, and returns how
/// many there were. MySQL and MariaDB are told to go by the index on the parent, so that they hold
/// the rows they write and no others (as `bulk::give_children` is for pages).
async fn give_children(from: Vec<i64>, to: Option<i64>) -> laravel::Result<u64> {
    if matches!(driver(), Some(Driver::MySql | Driver::MariaDb)) {
        return db::query!(
            "update content_terms force index (content_terms_parent_id_index) \
             set parent_id = {to} where parent_id in ({...from})"
        )
        .update()
        .await;
    }

    db::table(TERMS)
        .filter(col("parent_id").is_in(from))
        .update(db::values! { parent_id: to })
        .await
}

/// Deletes the categories or tags `ids`, inside a transaction.
///
/// A category's children go to its own parent, or to that one's when it is deleted with it, and
/// so on up. A post that was under no other category is put under the default one: Spatie has no
/// call for more than one post, so it is a call for each. This change does it for a few posts alone,
/// since everyone who files a post without a category waits for it, each with a connection in hand;
/// where there are more it leaves them with none, which is what a post from before there were
/// categories has too, and they are filed when it has ended ([`unfiled::file_later`]). No post is
/// deleted, and a deleted tag is only taken off its posts, which the database does with Spatie's own
/// row.
///
/// One that something else in the application carries as well is left ([`on_other_records`]).
async fn delete<U: AdminUser>(
    kind: TermKind,
    ids: &BTreeSet<i64>,
    entered: &Entered,
    default: Option<i64>,
) -> laravel::Result<Done> {
    let mut done = Done::default();
    let held = hold(kind, ids, default, &mut done.made).await?;
    done.actor = actor::now::<U>(entered, Kind::Post, Door::Terms).await?.id;
    let tree = tree_behind(kind, &held).await?;
    let is_default = |id: &i64| tree.get(*id).is_some_and(|category| category.default);
    done.kept = ids.iter().any(is_default);
    done.deleted = ids
        .iter()
        .copied()
        .filter(|id| held.contains(id) && !is_default(id))
        .collect();
    if done.deleted.is_empty() {
        return Ok(done);
    }
    let shared = on_other_records(&done.deleted).await?;
    done.deleted.retain(|id| !shared.contains_key(id));
    done.shared = shared.into_values().collect();
    if done.deleted.is_empty() {
        return Ok(done);
    }
    if kind == TermKind::Category {
        let above = |id: &i64| tree.get(*id).and_then(|category| category.parent);
        let parents: BTreeMap<i64, Option<i64>> = done.deleted.iter().map(|id| (*id, above(id))).collect();
        let mut taken_by: BTreeMap<Option<i64>, Vec<i64>> = BTreeMap::new();
        for id in &done.deleted {
            if tree
                .0
                .iter()
                .any(|child| child.parent == Some(*id) && !parents.contains_key(&child.id))
            {
                taken_by.entry(heir(*id, &parents)).or_default().push(*id);
            }
        }
        for (to, from) in taken_by {
            done.children += give_children(from, to).await?;
        }
        let default = tree
            .0
            .iter()
            .find(|category| category.default)
            .map(|category| category.id);
        if let Some(default) = default {
            let posts = posts_of_no_other(&done.deleted, AT_ONCE + 1).await?;
            done.unfiled = posts.len() > AT_ONCE;
            if !done.unfiled {
                for post in &posts {
                    Taggable::<Tag>::for_model(CARRIER, *post).attach(&[default]).await?;
                }
                done.posts = posts.len();
            }
        }
    }
    for tag in Tag::query().filter(Tag::id.is_in(done.deleted.clone())).get().await? {
        tag.delete().await?;
    }

    Ok(done)
}

/// A change the database ended, or that met another on every try, as something to tell the person.
fn told<T>(ended: laravel::Result<T>) -> laravel::Result<Result<T, Invalid>> {
    match ended {
        Ok(done) => Ok(Ok(done)),
        Err(error) if actor::ended_by_the_database(&error) => Ok(Err(Invalid::form(actor::IN_THE_WAY))),
        Err(error) => Err(error),
    }
}

/// What the person is told a deletion did.
fn notice(kind: TermKind, done: &Done) -> Notice {
    let (one, many) = kind.noun();
    let mut more = String::new();
    if done.unfiled {
        more.push_str(" Its posts that had no other are being put under the default one.");
    }
    if done.kept {
        more.push_str(" The default category can't be deleted and was left: a post with no other is put under it.");
    }
    match &*done.shared {
        [] => {}
        [name] => more.push_str(&format!(
            " “{name}” was left: this application has it on records of its own too, and would lose it there."
        )),
        names => more.push_str(&format!(
            " {} were left: this application has them on records of its own too, and would lose them there.",
            names.len()
        )),
    }
    match done.deleted.len() {
        0 => Notice::error(format!("No {many} were deleted.{more}")),
        1 => Notice::success(format!("1 {one} deleted.{more}")),
        deleted => Notice::success(format!(
            "{deleted} {many} deleted.{}",
            more.replace(" Its posts that had", " Their posts that had")
        )),
    }
}

/// Every category with all that is kept of it.
#[derive(Default)]
struct Every {
    tree: Tree,
    descriptions: BTreeMap<i64, String>,
    /// Those that have no row of this package's: a category isn't put under one of them.
    foreign: BTreeSet<i64>,
}

/// Every category, read once for a request: the screen lists them, and the form beside the list
/// offers them to put a new one under.
#[laravel::once]
async fn every_category() -> laravel::Result<std::sync::Arc<Every>> {
    let locale = term::locale();
    let rows: Vec<Whole> = columns_of(whole(TermKind::Category)).get().await?;
    let mut descriptions = BTreeMap::new();
    let mut foreign = BTreeSet::new();
    let tree = Tree::of(
        rows.into_iter()
            .map(|row| {
                let category = Category {
                    id: row.id,
                    name: row.name(&locale),
                    slug: row.slug(&locale),
                    parent: row.parent_id.0,
                    depth: 0,
                    default: row.default_of.0.is_some(),
                };
                if row.slug.0.is_none() {
                    foreign.insert(row.id);
                }
                descriptions.insert(row.id, row.description.0.unwrap_or_default());
                category
            })
            .collect(),
    );

    Ok(std::sync::Arc::new(Every {
        tree,
        descriptions,
        foreign,
    }))
}

/// The rows of the Categories screen, one page of them, and how many there are.
///
/// Categories are read whole, as their tree is: on their own screen each is shown after the one it
/// is under, and a search or an order by a column shows them in a line, as WordPress does.
async fn categories_listed(query: &ListQuery) -> laravel::Result<(Vec<Shown>, u64)> {
    let every = every_category().await?;
    let mut categories = every.tree.0.clone();
    if let Some(search) = &query.search {
        let search = search.to_lowercase();
        categories.retain(|category| category.name.to_lowercase().contains(&search) || category.slug.contains(&search));
    }
    if query.search.is_some() || query.sort.is_some() {
        for category in &mut categories {
            category.depth = 0;
        }
    }
    if let Some(sort) = &query.sort {
        categories.sort_by_cached_key(|category| {
            let by = match sort.column.as_str() {
                SLUG => category.slug.clone(),
                _ => category.name.to_lowercase(),
            };
            (by, category.id)
        });
        if sort.descending {
            categories.reverse();
        }
    }
    let total = u64::try_from(categories.len())?;
    let page = |number: u64| usize::try_from(number).unwrap_or(usize::MAX);
    let rows = categories
        .into_iter()
        .skip(page(query.page.saturating_sub(1).saturating_mul(query.per_page)))
        .take(page(query.per_page))
        .map(|category| Shown {
            description: every.descriptions.get(&category.id).cloned().unwrap_or_default(),
            name: format!("{}{}", UNDER.repeat(category.depth), category.name),
            id: category.id,
            slug: category.slug,
            default: category.default,
        })
        .collect();

    Ok((rows, total))
}

/// One row of either screen.
struct Shown {
    id: i64,
    name: String,
    slug: String,
    description: String,
    /// Whether it is the default category, which is never deleted.
    default: bool,
}

/// The rows of the Tags screen, one page of them, by name, and how many there are.
async fn tags_listed(query: &ListQuery) -> laravel::Result<(Vec<Shown>, u64)> {
    let locale = term::locale();
    let mut tags = whole(TermKind::Tag);
    if let Some(search) = &query.search {
        tags = tags.filter(term::name_holds(search) | col("content_terms.slug").contains(search));
    }
    let total = tags.clone().count().await?;
    let name = term::name_in_small_letters();
    let (by, descending) = match &query.sort {
        Some(sort) if sort.column == SLUG => (col("content_terms.slug"), sort.descending),
        Some(sort) => (name, sort.descending),
        None => (name, false),
    };
    let id = col("tags.id");
    let tags = if descending {
        tags.order_by(by.desc()).order_by(id.desc())
    } else {
        tags.order_by(by.asc()).order_by(id.asc())
    };
    let rows: Vec<Whole> = columns_of(tags).for_page(query.page, query.per_page).get().await?;

    Ok((
        rows.into_iter()
            .map(|row| Shown {
                id: row.id,
                name: row.name(&locale),
                slug: row.slug(&locale),
                description: row.description.0.unwrap_or_default(),
                default: false,
            })
            .collect(),
        total,
    ))
}

impl<U: AdminUser> Resource for Terms<U> {
    fn slug(&self) -> &str {
        self.kind.noun().1
    }

    fn label(&self) -> &str {
        match self.kind {
            TermKind::Category => "Categories",
            TermKind::Tag => "Tags",
        }
    }

    fn noun(&self) -> (&str, &str) {
        self.kind.noun()
    }

    fn capability(&self, _: Action<'_>) -> &str {
        MANAGE_CATEGORIES
    }

    fn columns(&self) -> Vec<Column> {
        vec![
            Column::new(NAME, "Name").sortable(),
            Column::new(DESCRIPTION, "Description"),
            Column::new(SLUG, "Slug").sortable(),
            Column::new("count", "Count"),
        ]
    }

    fn searchable(&self) -> bool {
        true
    }

    fn bulk_actions(&self) -> Vec<BulkAction> {
        let ask = match self.kind {
            TermKind::Category => {
                "Delete permanently? No post is deleted: posts under no other category are put under the default one."
            }
            TermKind::Tag => "Delete permanently? No post is deleted: the tag is taken off its posts.",
        };

        vec![BulkAction::new(DELETE, "Delete").on_row().confirm(ask)]
    }

    fn creatable(&self) -> bool {
        true
    }

    fn editable(&self) -> bool {
        true
    }

    /// WordPress's own two screens have the form at the left of the list.
    fn adds_beside_list(&self) -> bool {
        true
    }

    async fn fields(&self, _: &Request, id: Option<&str>) -> laravel::Result<Vec<Field>> {
        let parents = match (self.kind, id) {
            (TermKind::Category, None) => {
                let every = every_category().await?;
                parents_for(&every.tree, None, &every.foreign)
            }
            (kind, id) => parents_for(&*tree_for(kind).await?, id.and_then(entry_id), &BTreeSet::new()),
        };

        Ok(form_fields(self.kind, parents))
    }

    async fn list(&self, _: &Request, query: &ListQuery) -> laravel::Result<Listing> {
        let (shown, total) = match self.kind {
            TermKind::Category => categories_listed(query).await?,
            TermKind::Tag => tags_listed(query).await?,
        };
        let ids: Vec<i64> = shown.iter().map(|row| row.id).collect();
        let counted = counted(&ids).await?;
        let rows = shown
            .into_iter()
            .map(|shown| {
                let row = Row::new(shown.id)
                    .cell(NAME, shown.name)
                    .cell(DESCRIPTION, shown.description)
                    .cell(SLUG, shown.slug)
                    .cell("count", counted.get(&shown.id).copied().unwrap_or(0));

                if shown.default { row.without(DELETE) } else { row }
            })
            .collect();

        Ok(Listing { rows, total })
    }

    async fn find(&self, _: &Request, id: &str) -> laravel::Result<Option<Values>> {
        let Some(id) = entry_id(id) else {
            return Ok(None);
        };
        let tree = tree_for(self.kind).await?;

        Ok(loaded(self.kind, id)
            .await?
            .first()
            .map(|whole| values_of(self.kind, whole, &tree)))
    }

    /// The default category stays, whoever asks: its form says so before anyone does.
    async fn withholds(&self, _: &Request, id: &str) -> laravel::Result<Vec<String>> {
        let Some(id) = entry_id(id) else {
            return Ok(Vec::new());
        };
        // What `find` read, and no statement more.
        let whole = loaded(self.kind, id).await?;
        let default = whole.first().is_some_and(|whole| whole.default_of.0.is_some());

        Ok(if default { vec![DELETE.to_owned()] } else { Vec::new() })
    }

    async fn create(&self, request: &Request, values: &Values) -> laravel::Result<Result<String, Invalid>> {
        let kind = self.kind;
        let asked = match Asked::of(kind, values).and_then(|asked| asked.named(kind).map(|()| asked)) {
            Ok(asked) => asked,
            Err(invalid) => return Ok(Err(invalid)),
        };
        let entered = actor::entered::<U>(request, None).await?;

        actor::to_the_end(async move {
            let (entered, asked) = (&entered, &asked);
            // Read again by every try, and before its transaction begins.
            let added = actor::change_from(
                || default_now(kind),
                |default| async move |_| Box::pin(add::<U>(kind, entered, asked, default)).await,
            )
            .await;
            let added = told(added)?;
            if let Ok(done) = &added {
                done.told(kind);
            }

            Ok(added.map(|done| done.made.last().map(|made| made.id.to_string()).unwrap_or_default()))
        })
        .await
    }

    async fn update(
        &self,
        request: &Request,
        id: &str,
        values: &Values,
    ) -> laravel::Result<Option<Result<(), Invalid>>> {
        let kind = self.kind;
        let Some(id) = entry_id(id) else {
            return Ok(None);
        };
        // With nothing held: a key that names none of this kind holds no row.
        if loaded(kind, id).await?.is_empty() {
            return Ok(None);
        }
        let asked = match Asked::of(kind, values).and_then(|asked| asked.named(kind).map(|()| asked)) {
            Ok(asked) => asked,
            Err(invalid) => return Ok(Some(Err(invalid))),
        };
        let entered = actor::entered::<U>(request, None).await?;
        let drawn = seen(request).map(str::to_owned);

        actor::to_the_end(async move {
            let (entered, asked, drawn) = (&entered, &asked, drawn.as_deref());
            let saved = actor::change_from(
                || default_now(kind),
                |default| async move |_| Box::pin(save::<U>(kind, id, entered, asked, drawn, default)).await,
            )
            .await;
            Ok(match told(saved)? {
                Ok(Some(done)) => {
                    done.told(kind);
                    Some(Ok(()))
                }
                Ok(None) => None,
                Err(invalid) => Some(Err(invalid)),
            })
        })
        .await
    }

    async fn bulk(&self, request: &Request, action: &str, ids: &[String]) -> laravel::Result<Notice> {
        if action != DELETE {
            laravel::abort!(403);
        }
        let kind = self.kind;
        // A key that is no key's own spelling names nothing, and one ticked twice is one.
        let ids: BTreeSet<i64> = ids.iter().filter_map(|id| entry_id(id)).collect();
        if ids.is_empty() {
            return Ok(notice(kind, &Done::default()));
        }
        let entered = actor::entered::<U>(request, None).await?;

        actor::to_the_end(async move {
            let (ids, entered) = (&ids, &entered);
            let deleted = actor::change_from(
                || default_now(kind),
                |default| async move |_| Box::pin(delete::<U>(kind, ids, entered, default)).await,
            )
            .await;
            Ok(match told(deleted)? {
                Ok(done) => {
                    done.told(kind);
                    if done.unfiled {
                        unfiled::file_later().await;
                    }
                    notice(kind, &done)
                }
                Err(_) => Notice::error(actor::IN_THE_WAY),
            })
        })
        .await
    }
}

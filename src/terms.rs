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
    Action, AdminUser, BeginAgain, Boxes, BulkAction, Column, Field, Invalid, ListQuery, Listing, Notice, Resource,
    Row, TreePage, Values, fingerprint, look_in_turn, seen, shown,
};
use serde_json::Value;
use spatie_tags::{Tag, Taggable};

use crate::actor::{self, Door, Entered};
use crate::bulk::heir;
use crate::capability::MANAGE_CATEGORIES;
use crate::changes::{self, Change, ContentChanged};
use crate::entry::{Kind, Loose, TABLE, driver, of_kind, public_at};
use crate::filing::{self, Kept, Made, Renamed, same_name};
use crate::form::{self, entry_id};
use crate::mending;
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
    kind: Loose<Option<String>>,
    name_key: Loose<Option<String>>,
    /// Beside each category, what is written down of posts that a deletion left without one ([`unfiled`]).
    unfiled_at: Loose<Option<i64>>,
}

impl Whole {
    fn name(&self, locale: &str) -> String {
        called(&self.name.0.0, locale)
    }

    /// Whether this package's row is there and says what the tag is, which is of `kind` and called `name`. One that isn't
    /// so was made or changed by something this package didn't hear of.
    fn is_kept(&self, kind: TermKind, name: &str) -> bool {
        self.kind.0.as_deref() == Some(kind.name()) && self.name_key.0.as_deref() == Some(&*filing::name_key(name))
    }

    /// Whether it has an address: this package's row, as one of `kind`.
    fn is_addressed(&self, kind: TermKind) -> bool {
        self.slug.0.is_some() && self.kind.0.as_deref() == Some(kind.name())
    }

    /// The slug it has, or the one Spatie's package made for it, which its form offers where it has none.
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
        .filter(term::is_a(kind))
}

fn columns_of(kind: TermKind, query: Builder) -> Builder {
    let (query, unfiled_at) = match kind {
        TermKind::Category => (
            query.left_join(unfiled::STATE, unfiled::the_row()),
            col("content_state.unfiled_at"),
        ),
        TermKind::Tag => (query, db::expr(db::raw!("null"))),
    };

    query.select([
        unfiled_at.alias("unfiled_at"),
        col("tags.id").alias("id"),
        col("tags.name").alias("name"),
        col("tags.slug").alias("made"),
        col("content_terms.slug").alias("slug"),
        col("content_terms.parent_id").alias("parent_id"),
        col("content_terms.description").alias("description"),
        col("content_terms.default_of").alias("default_of"),
        col("content_terms.kind").alias("kind"),
        col("content_terms.name_key").alias("name_key"),
    ])
}

/// The category or tag `id`, read once for a request.
#[laravel::once]
async fn loaded(kind: TermKind, id: i64) -> laravel::Result<std::sync::Arc<Vec<Whole>>> {
    Ok(std::sync::Arc::new(read(kind, id).await?))
}

async fn read(kind: TermKind, id: i64) -> laravel::Result<Vec<Whole>> {
    columns_of(kind, whole(kind).filter(col("tags.id").eq(id))).get().await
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
    let asked: HashSet<i64> = ids.iter().copied().collect();
    let counts: Vec<Count> = links_of_published(&pivot, &asked)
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

/// The links of published posts to the categories and tags `asked`, or to every one where that is more than
/// [`MOST_ASKED`] of them.
///
/// SQLite and PostgreSQL are told by the statement's form to go from the tags to their links, and from each of
/// those to its entry by the entry's key. Left to choose, they went through every published post for each tag:
/// SQLite as soon as a site had a few hundred categories, and PostgreSQL from the sixth time a connection ran
/// the statement, when it plans once for any values and takes a few hundred tags to be a handful. A question with an
/// offset is asked as it stands, and is made no part of a join.
fn links_of_published(pivot: &term::Pivot, asked: &HashSet<i64>) -> Builder {
    let published = of_kind(Kind::Post) & public_at(laravel::now().timestamp());
    let its_entry = || col("content_entries.id").eq(col(pivot.entry()));
    let joined = || pivot.of_entries().join(TABLE, its_entry());
    let ids: Vec<i64> = asked.iter().copied().collect();
    if ids.len() > MOST_ASKED {
        return joined().filter(published);
    }
    match driver() {
        Some(Driver::MySql | Driver::MariaDb) => joined().filter(published & col(pivot.tag()).is_in(ids)),
        Some(Driver::Postgres) => {
            // One value, however many there are: the statement is the same for one tag and for a thousand.
            let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
            let ids = ids.join(",");
            let asked = db::table(db::raw!("unnest(string_to_array({ids}, ',')::bigint[]) as asked (id)"));
            let its_entry = db::sub(db::table(TABLE).filter(its_entry()).offset(0), TABLE);

            pivot.of_entries().filter(
                col(pivot.tag()).is_in(asked.select(["id"])) & db::exists(db::table(its_entry).filter(published)),
            )
        }
        _ => {
            let published = db::table(TABLE).filter(its_entry() & published).offset(0);

            pivot
                .of_anything()
                .filter(pivot.is_an_entrys_link() & col(pivot.tag()).is_in(ids) & db::exists(published))
        }
    }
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
            name: filing::as_kept(value(values, NAME)),
            slug: value(values, SLUG).to_owned(),
            parent,
            description: value(values, DESCRIPTION).to_owned(),
        })
    }

    /// Whether the name can be one of `kind`, by itself.
    fn named(&self, kind: TermKind) -> Result<(), Invalid> {
        if !filing::says_something(&self.name) {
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
        // One that is there may share its name with another, and keeps it.
        let free = match (kind, own) {
            (TermKind::Tag, None) => filing::free_slug_of_one(&asked.name).await?,
            _ => filing::free_slug(kind, &asked.name, own).await?,
        };

        return Ok(Ok(free));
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

/// Holds, for this change alone, what a change of categories or tags rests on, and returns which of `ids`
/// are there, each of `kind`: those rows, and for categories first the one row that every change of
/// their tree holds. Nobody who files a post holds that one or waits for it.
///
/// MySQL and MariaDB answer every plain read of a transaction as of its first, so the first
/// statements have to be the holds: what is read after them is what they keep.
async fn hold(kind: TermKind, ids: &BTreeSet<i64>) -> laravel::Result<BTreeSet<i64>> {
    if kind == TermKind::Category {
        unfiled::hold_the_tree().await?;
    }
    if ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let held = term::held(term::rows_by_key(ids.clone()).lock_for_update()).await?;

    Ok(held
        .into_iter()
        .filter(|(_, is)| *is == kind)
        .map(|(id, _)| id)
        .collect())
}

/// The tree as it is behind the hold. A site's first change of it makes the default category, as it is `made`
/// for the first post that needs it.
async fn tree_behind(kind: TermKind, made: &mut Vec<Made>) -> laravel::Result<Tree> {
    if kind == TermKind::Tag {
        return Ok(Tree::default());
    }
    let tree = term::read_tree().await?;
    if tree.default_one().is_some() {
        return Ok(tree);
    }
    made.extend(filing::make_default().await?.1);

    term::read_tree().await
}

/// Puts `posts` under the default category `default`, which is held with everyone else who files posts.
async fn put_under(default: i64, posts: &BTreeSet<i64>) -> laravel::Result<()> {
    let held = term::held(term::rows_by_key([default].into()).shared_lock()).await?;
    if held.get(&default) != Some(&TermKind::Category) {
        return Err(BeginAgain.into());
    }
    for post in posts {
        Taggable::<Tag>::for_model(CARRIER, *post).attach(&[default]).await?;
    }

    Ok(())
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
    /// Said once the change is kept, or may be, and by the task that made it.
    fn told(&self, kind: TermKind, kept: Option<&str>) {
        for made in &self.made {
            made.told(self.actor, kept);
        }
        if let Some(term) = self.changed {
            tracing::info!(
                actor = %self.actor,
                term = %term,
                kind = kind.name(),
                kept,
                "Content: a category or a tag was changed"
            );
        }
        for term in &self.deleted {
            tracing::info!(
                actor = %self.actor,
                term = %term,
                kind = kind.name(),
                kept,
                "Content: a category or a tag was deleted"
            );
        }
        if self.children > 0 || self.posts > 0 {
            tracing::info!(
                actor = %self.actor,
                children = %self.children,
                posts = %self.posts,
                kept,
                "Content: what was under deleted categories was given another"
            );
        }
    }
}

/// Adds a category or a tag, inside a transaction. A refusal is an error, here and in [`save`]: the
/// default category may have been made by then, and goes with the transaction.
async fn add<U: AdminUser>(kind: TermKind, entered: &Entered, asked: &Asked) -> laravel::Result<Done> {
    let mut done = Done::default();
    hold(kind, &asked.parent.into_iter().collect()).await?;
    done.actor = actor::now::<U>(entered, Kind::Post, Door::Terms).await?.id;
    let tree = tree_behind(kind, &mut done.made).await?;
    placed(&tree, None, 1, asked.parent)?;
    name_taken(kind, &asked.name, &tree, asked.parent, None).await??;
    let slug = slug_for(kind, asked, None).await??;
    let kept = Kept {
        slug: &slug,
        parent: asked.parent,
        description: &asked.description,
        default: false,
    };
    let made = filing::make(kind, &asked.name, filing::next_place().await?, kept).await?;
    entered.boxes.save(made.id).await?;
    done.made.push(made);
    changes::terms_made(&done.made).await?;

    Ok(done)
}

/// Saves a category or a tag, inside a transaction. `None` when it isn't there.
async fn save<U: AdminUser>(
    kind: TermKind,
    id: i64,
    entered: &Entered,
    asked: &Asked,
    drawn: Option<&str>,
) -> laravel::Result<Option<Done>> {
    let mut done = Done::default();
    let rows: BTreeSet<i64> = asked.parent.into_iter().chain([id]).collect();
    hold(kind, &rows).await?;
    done.actor = actor::now::<U>(entered, Kind::Post, Door::Terms).await?.id;
    let tree = tree_behind(kind, &mut done.made).await?;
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
    // A slug that is sent as it is kept stays, whatever it is, but where it was one of the other kind.
    let slug = if is.is_addressed(kind) && is.slug.0.as_deref() == Some(&*asked.slug) && !asked.slug.is_empty() {
        asked.slug.clone()
    } else {
        slug_for(kind, asked, Some(id)).await??
    };

    if renamed {
        match filing::rename(id, &asked.name).await? {
            Renamed::Yes => {}
            Renamed::Gone => return Ok(None),
            Renamed::Unreadable => {
                let (one, _) = kind.noun();
                return Err(Invalid::field(
                    NAME,
                    format!(
                        "The names of this {one} are stored in a way that can't be read, so it can't be given another. \
                         Delete it and add it again."
                    ),
                )
                .into());
            }
        }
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
        || !is.is_addressed(kind)
        // It is kept as another's: a query renamed the tag, or the site's language was changed.
        || is.name_key.0.as_deref() != Some(&*filing::name_key(&asked.name))
        || is.slug.0.as_deref() != Some(&*slug)
        || asked.parent != is.parent_id.0
        || is.description.0.as_deref() != Some(&*asked.description)
    {
        filing::keep_again(id, kind, &asked.name, kept).await?;
    }
    entered.boxes.save(id).await?;
    done.changed = Some(id);
    changes::terms_made(&done.made).await?;
    ContentChanged::terms(kind, Change::Saved, [id]).tell().await?;

    Ok(Some(done))
}

/// Which of `ids` something else than a post carries, each with its name. Spatie's table is the
/// application's too, and says nobody's name but the carrier's: what is on its own records, or on a page, it has
/// put there, and a deletion here would take it off them with nobody the wiser.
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
    let on_a_page = pivot
        .of_entries()
        .join(TABLE, col("content_entries.id").eq(col(pivot.entry())))
        .filter(col(pivot.tag()).eq(col("tags.id")) & of_kind(Kind::Page));
    let shared: Vec<Shared> = db::table(TAGS)
        .filter(col("tags.id").is_in(ids.to_vec()) & (db::exists(carried) | db::exists(on_a_page)))
        .select(["tags.id", "tags.name"])
        .get()
        .await?;

    Ok(shared
        .into_iter()
        .map(|tag| (tag.id, called(&tag.name.0.0, &locale)))
        .collect())
}

/// The posts that are under some of the categories `deleted` and under no other, or `None` where more
/// than a few posts are under those at all: which of a great many have another category is asked when
/// nothing is held.
async fn few_of_no_other(deleted: &[i64]) -> laravel::Result<Option<BTreeSet<i64>>> {
    #[derive(db::FromRow)]
    struct Post {
        entry: i64,
    }

    let pivot = term::pivot();
    let links: Vec<Post> = pivot
        .of_entries()
        .join(TABLE, col("content_entries.id").eq(col(pivot.entry())))
        .filter(col(pivot.tag()).is_in(deleted.to_vec()))
        .filter(of_kind(Kind::Post))
        .limit(AT_ONCE as u64 + 1)
        .select([col(pivot.entry()).alias("entry")])
        .get()
        .await?;
    if links.len() > AT_ONCE {
        return Ok(None);
    }
    let mut posts: BTreeSet<i64> = links.into_iter().map(|link| link.entry).collect();
    for categorised in term::categorised(&posts, deleted).await? {
        posts.remove(&categorised);
    }

    Ok(Some(posts))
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
/// since whoever saves one of them waits for it with a connection in hand; where there are more it
/// leaves them with none, which is what a post from before there were categories has too, and they are
/// filed when it has ended ([`unfiled::file_later`]). No post is
/// deleted, and a deleted tag is only taken off its posts, which the database does with Spatie's own
/// row.
///
/// One that something else in the application carries as well is left ([`on_other_records`]).
async fn delete<U: AdminUser>(kind: TermKind, ids: &BTreeSet<i64>, entered: &Entered) -> laravel::Result<Done> {
    let mut done = Done::default();
    let held = hold(kind, ids).await?;
    done.actor = actor::now::<U>(entered, Kind::Post, Door::Terms).await?.id;
    let tree = tree_behind(kind, &mut done.made).await?;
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
        match few_of_no_other(&done.deleted).await? {
            Some(posts) if posts.is_empty() => {}
            Some(posts) => {
                let default = tree.default_one().ok_or(BeginAgain)?;
                put_under(default, &posts).await?;
                done.posts = posts.len();
            }
            None => {
                unfiled::are_left().await?;
                done.unfiled = true;
            }
        }
    }
    delete_tags(&done.deleted).await?;
    Boxes::gone(kind.noun().1, &done.deleted).await?;
    changes::terms_made(&done.made).await?;
    ContentChanged::terms(kind, Change::Deleted, done.deleted.iter().copied())
        .tell()
        .await?;

    Ok(done)
}

/// Deletes the tags `ids`, each through Spatie's model, so that the application hears of it. One that can't be read as
/// that model, since something else wrote the row, is no model to hand to anybody: it is deleted by its key.
async fn delete_tags(ids: &[i64]) -> laravel::Result<()> {
    let read = async |ids: &[i64]| match Tag::query().filter(Tag::id.is_in(ids.to_vec())).get().await {
        Ok(tags) => Ok(Some(tags)),
        Err(error) if filing::is_unreadable(&error) => Ok(None),
        Err(error) => Err(error),
    };
    if let Some(tags) = read(ids).await? {
        for tag in tags {
            filing::delete(tag).await?;
        }
        return Ok(());
    }
    for id in ids {
        match read(&[*id]).await? {
            Some(tags) => {
                for tag in tags {
                    filing::delete(tag).await?;
                }
            }
            None => {
                Tag::query().filter(Tag::id.eq(*id)).delete().await?;
            }
        }
    }

    Ok(())
}

/// Says in the log what a change of `kind` did.
fn told<T>(
    kind: TermKind,
    ended: laravel::Result<otwdesign_admin::Made<T>>,
    done: impl FnOnce(&T) -> Option<&Done>,
) -> laravel::Result<T> {
    ended?.said(|made, kept| {
        if let Some(done) = done(made) {
            done.told(kind, kept);
        }
    })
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
    /// Those that have no address yet: a category isn't put under one of them.
    foreign: BTreeSet<i64>,
}

/// Every category, read once for a request: the screen lists them, and the form beside the list
/// offers them to put a new one under.
#[laravel::once]
async fn every_category() -> laravel::Result<std::sync::Arc<Every>> {
    let (locale, kind) = (term::locale(), TermKind::Category);
    let rows: Vec<Whole> = columns_of(kind, whole(kind)).get().await?;
    unfiled::go_on(rows.first().map(|row| row.unfiled_at.0)).await?;
    if rows.iter().any(|row| !row.is_kept(kind, &row.name(&locale))) {
        mending::are_without().await?;
    }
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
                if !row.is_addressed(kind) {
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

/// The rows of one page of either screen, and the order they stand in.
struct Listed {
    rows: Vec<Shown>,
    order: Order,
}

enum Order {
    /// One after the other, and how many there are on every page together.
    InALine(u64),
    /// Each after the one it is under.
    InATree(TreePage<i64>),
}

/// The rows of the Categories screen, one page of them.
///
/// Categories are read whole, as their tree is: on their own screen each is shown after the one it
/// is under, and a search or an order by a column shows them in a line, as WordPress does.
async fn categories_listed(query: &ListQuery) -> laravel::Result<Listed> {
    let every = every_category().await?;
    let shown = |category: &Category| Shown {
        description: every.descriptions.get(&category.id).cloned().unwrap_or_default(),
        name: category.name.clone(),
        id: category.id,
        slug: shown_slug(category.slug.clone(), !every.foreign.contains(&category.id)),
        default: category.default,
    };
    if query.search.is_none() && query.sort.is_none() {
        let page = TreePage::of(every.tree.0.iter().map(|it| (it.id, it.parent)), query);
        let ids: BTreeSet<i64> = page.ids().into_iter().collect();

        return Ok(Listed {
            rows: every
                .tree
                .0
                .iter()
                .filter(|it| ids.contains(&it.id))
                .map(shown)
                .collect(),
            order: Order::InATree(page),
        });
    }
    let mut categories: Vec<&Category> = every.tree.0.iter().collect();
    if let Some(search) = &query.search {
        let search = search.to_lowercase();
        categories.retain(|category| category.name.to_lowercase().contains(&search) || category.slug.contains(&search));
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
    let page = |number: u64| usize::try_from(number).unwrap_or(usize::MAX);

    Ok(Listed {
        order: Order::InALine(u64::try_from(categories.len())?),
        rows: categories
            .into_iter()
            .skip(page(query.page.saturating_sub(1).saturating_mul(query.per_page)))
            .take(page(query.per_page))
            .map(shown)
            .collect(),
    })
}

/// What the list says of a slug. One that has no address yet, since something else made it, says how it is given one.
fn shown_slug(slug: String, is_addressed: bool) -> String {
    if is_addressed {
        slug
    } else {
        "None yet: open it and save".to_owned()
    }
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
///
/// With them is counted how many have a row of this package's that says they are tags. Where some haven't, or one of the
/// page is kept under another name, something changed them that this package didn't hear of, and the log is told.
async fn tags_listed(query: &ListQuery) -> laravel::Result<Listed> {
    #[derive(db::FromRow)]
    struct Total {
        there: i64,
        kept: i64,
    }

    let locale = term::locale();
    let mut tags = whole(TermKind::Tag);
    if let Some(search) = &query.search {
        tags = tags.filter(term::name_holds(search) | col("content_terms.slug").contains(search));
    }
    let kind = TermKind::Tag.name();
    let total: Option<Total> = tags
        .clone()
        .select((
            col("*").count().alias("there"),
            db::expr(db::raw!("case when content_terms.kind = {kind} then 1 end"))
                .count()
                .alias("kept"),
        ))
        .first()
        .await?;
    let Total { there, kept } = total.unwrap_or(Total { there: 0, kept: 0 });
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
    let rows: Vec<Whole> = columns_of(TermKind::Tag, tags)
        .for_page(query.page, query.per_page)
        .get()
        .await?;
    if there != kept || rows.iter().any(|row| !row.is_kept(TermKind::Tag, &row.name(&locale))) {
        mending::are_without().await?;
    }

    Ok(Listed {
        order: Order::InALine(u64::try_from(there)?),
        rows: rows
            .into_iter()
            .map(|row| Shown {
                id: row.id,
                name: row.name(&locale),
                slug: shown_slug(row.slug(&locale), row.is_addressed(TermKind::Tag)),
                description: row.description.0.unwrap_or_default(),
                default: false,
            })
            .collect(),
    })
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

    /// Yes, as Posts and Pages do.
    fn extendable(&self) -> bool {
        true
    }

    async fn fields(&self, request: &Request, id: Option<&str>) -> laravel::Result<Vec<Field>> {
        let parents = match (self.kind, id) {
            (TermKind::Category, None) => {
                let every = look_in_turn(request, every_category()).await?;
                parents_for(&every.tree, None, &every.foreign)
            }
            (kind, id) => parents_for(&*tree_for(kind).await?, id.and_then(entry_id), &BTreeSet::new()),
        };

        Ok(form_fields(self.kind, parents))
    }

    async fn list(&self, request: &Request, query: &ListQuery) -> laravel::Result<Listing> {
        // Spatie's table has an index on neither the type nor the names: each reads every tag there is.
        let (kind, query) = (self.kind, query.clone());
        let listed = look_in_turn(request, async move {
            match kind {
                TermKind::Category => categories_listed(&query).await,
                TermKind::Tag => tags_listed(&query).await,
            }
        })
        .await?;
        let ids: Vec<i64> = listed.rows.iter().map(|row| row.id).collect();
        let counted = counted(&ids).await?;
        let row_of = |shown: Shown| {
            let row = Row::new(shown.id)
                .cell(NAME, shown.name)
                .cell(DESCRIPTION, shown.description)
                .cell(SLUG, shown.slug)
                .cell("count", counted.get(&shown.id).copied().unwrap_or(0));

            if shown.default { row.without(DELETE) } else { row }
        };

        Ok(match listed.order {
            Order::InALine(total) => Listing {
                rows: listed.rows.into_iter().map(row_of).collect(),
                total,
            },
            Order::InATree(page) => {
                let mut read: BTreeMap<i64, Shown> = listed.rows.into_iter().map(|row| (row.id, row)).collect();
                page.listing(|id| read.remove(&id).map(row_of))
            }
        })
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
        let is_default = |whole: &Whole| self.kind == TermKind::Category && whole.default_of.0.is_some();
        let default = whole.first().is_some_and(is_default);

        Ok(if default { vec![DELETE.to_owned()] } else { Vec::new() })
    }

    async fn create(&self, request: &Request, values: &Values) -> laravel::Result<Result<String, Invalid>> {
        let kind = self.kind;
        let asked = match Asked::of(kind, values).and_then(|asked| asked.named(kind).map(|()| asked)) {
            Ok(asked) => asked,
            Err(invalid) => return Ok(Err(invalid)),
        };
        let entered = actor::entered(request, None).await?;

        actor::to_the_end(async move {
            let (entered, asked) = (&entered, &asked);
            let added = actor::change(Some(entered), async |_| Box::pin(add::<U>(kind, entered, asked)).await).await;

            let id = |done: Done| done.made.last().map(|made| made.id.to_string()).unwrap_or_default();
            form::or_not_now(told(kind, added, |done| Some(done)).map(|done| Ok(id(done))))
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
        let entered = actor::entered(request, None).await?;
        let drawn = seen(request).map(str::to_owned);

        actor::to_the_end(async move {
            let (entered, asked, drawn) = (&entered, &asked, drawn.as_deref());
            let saved = actor::change(Some(entered), async |_| {
                Box::pin(save::<U>(kind, id, entered, asked, drawn)).await
            })
            .await;

            let saved = form::or_not_now(told(kind, saved, Option::as_ref).map(Ok))?;

            Ok(saved.map(|done| done.map(drop)).transpose())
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
        let entered = actor::entered(request, None).await?;

        actor::to_the_end(async move {
            let (ids, entered) = (&ids, &entered);
            let deleted = actor::change(Some(entered), async |_| Box::pin(delete::<U>(kind, ids, entered)).await).await;

            let done = match told(kind, deleted, |done| Some(done)) {
                Ok(done) => done,
                Err(error) => return actor::on_the_list(error, entered.actor_id(), ids),
            };
            if done.unfiled {
                unfiled::file_later().await;
            }

            Ok(notice(kind, &done))
        })
        .await
    }
}

//! Filing a post: putting it under categories and giving it tags, inside the change that adds or
//! saves it, and taking all of them off a post that is deleted for good.
//!
//! What a post is filed under is in Spatie's table and is written through Spatie's calls alone.
//! They write a row at a time, so a save writes only what it changed: a post saved with its
//! categories and tags as they were asks that table for nothing but what it holds.
//!
//! What a change holds, and in which order, is said at [`term::rows_by_key`]: the post's own row
//! first, then the categories and tags. So a category that is deleted while a post is put under
//! it is deleted before the post is saved, and the save finds it gone, or after, and its deletion
//! finds the post.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db::{self, Condition, col};
use laravel::event::Event;
use laravel::model::{CreateBuilder, Created, Updated};
use otwdesign_admin::{Invalid, Values};
use serde_json::{Value, json};
use spatie_tags::{Tag, TagModel, Taggable, Tags};

use crate::actor::Again;
use crate::entry::Loose;
use crate::form::{entry_id, written};
use crate::slug;
use crate::term::{self, CARRIER, Filed, Label, MOST, TAGS, TERMS, TermKind, called};

/// The form's fields.
pub(crate) const CATEGORIES: &str = "categories";
pub(crate) const TAG_NAMES: &str = "tags";

/// What the default category is called until someone renames it: WordPress's own name for it.
const UNCATEGORIZED: &str = "Uncategorized";

/// What a form asks a post to be filed under: categories by their keys, and tags by the names
/// the box holds, which someone may have typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    categories: BTreeSet<i64>,
    tags: Vec<String>,
}

fn no_such_category() -> Invalid {
    Invalid::field(CATEGORIES, "Choose from the options for Categories.")
}

impl Asked {
    /// Reads what the form sent. The admin has held each part to its field's rules; a value that
    /// is no key was made by hand.
    pub(crate) fn of(values: &Values) -> Result<Self, Invalid> {
        let parts = |key: &str| {
            let value = values.get(key).cloned().unwrap_or_default();
            let parts: Vec<String> = value
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            parts
        };
        let categories: Option<BTreeSet<i64>> = parts(CATEGORIES).iter().map(|id| entry_id(id)).collect();

        Ok(Self {
            categories: categories.ok_or_else(no_such_category)?,
            tags: parts(TAG_NAMES),
        })
    }

    /// Whether a post that is filed under `was` may be filed as this asks, by what can be said
    /// before anything is looked up: how many there are, and that each name says something.
    ///
    /// A post that something else gave more than [`MOST`] may be saved with as many, so that they
    /// can be taken off a few at a time.
    fn judged(&self, was: &Filed) -> Result<(), Invalid> {
        // A post under no category is put under the default one.
        let many = |categories: usize, tags: usize| categories.max(1) + tags;
        let asked = many(self.categories.len(), self.tags.len());
        if asked > MOST.max(many(was.categories.len(), was.tags.len())) {
            // Said at the box that was changed: no tag more than there was, and it is a category.
            let field = if self.tags.len() > was.tags.len() {
                TAG_NAMES
            } else {
                CATEGORIES
            };
            return Err(Invalid::field(
                field,
                format!("A post takes {MOST} categories and tags at most, and this would be {asked}."),
            ));
        }
        let held = |name: &str| was.tags.iter().any(|tag| tag.name.trim() == name);
        if self.tags.iter().any(|name| !name.chars().any(written) && !held(name)) {
            return Err(Invalid::field(
                TAG_NAMES,
                "A tag needs at least one letter, digit, punctuation mark or symbol.",
            ));
        }

        Ok(())
    }
}

/// Whether a tag of this name can be in a box of names with commas between them. One that something
/// else made with a comma in its name can't: a form doesn't show it, and a save leaves it on its
/// post.
pub(crate) fn fits_the_box(tag: &Label) -> bool {
    !tag.name.contains(',')
}

/// The values of a post's form that say what it is filed under.
pub(crate) fn values_of(filed: &Filed) -> [(String, String); 2] {
    let ids: Vec<String> = filed.categories.iter().map(|label| label.id.to_string()).collect();
    let tags: Vec<&str> = filed
        .tags
        .iter()
        .filter(|tag| fits_the_box(tag))
        .map(|tag| tag.name.trim())
        .collect();

    [
        (CATEGORIES.to_owned(), ids.join(",")),
        (TAG_NAMES.to_owned(), tags.join(", ")),
    ]
}

/// What filing a post changed, for the log.
#[derive(Debug, Clone, Default)]
pub(crate) struct Changed {
    pub(crate) put: Vec<i64>,
    pub(crate) taken: Vec<i64>,
    /// The tags and the default category that were made for it.
    pub(crate) made: Vec<Made>,
}

impl Changed {
    /// The keys of what the post was given and of what was taken off it, as the line in the log
    /// about the post itself says them. A post carries [`MOST`] of them at most, so a line is no
    /// longer than that.
    pub(crate) fn keys(&self) -> [Option<String>; 2] {
        [&self.put, &self.taken].map(|ids| (!ids.is_empty()).then(|| listed(ids)))
    }

    /// Says in the log which categories and tags were made for the post, by whom.
    pub(crate) fn told(&self, actor: i64) {
        for made in &self.made {
            made.told(actor);
        }
    }
}

fn listed(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();

    ids.join(",")
}

/// A category or a tag that a change made.
#[derive(Debug, Clone)]
pub(crate) struct Made {
    pub(crate) id: i64,
    pub(crate) kind: TermKind,
    pub(crate) slug: String,
}

impl Made {
    pub(crate) fn told(&self, actor: i64) {
        tracing::info!(
            actor = %actor,
            term = %self.id,
            kind = self.kind.name(),
            slug = %self.slug,
            "Content: a category or a tag was added"
        );
    }
}

/// What this package keeps of a new category or tag beside its name.
pub(crate) struct Kept<'a> {
    pub(crate) slug: &'a str,
    pub(crate) parent: Option<i64>,
    pub(crate) description: &'a str,
    pub(crate) default: bool,
}

impl<'a> Kept<'a> {
    /// What is kept of a tag that has nothing but a name: its slug.
    const fn under(slug: &'a str) -> Self {
        Self {
            slug,
            parent: None,
            description: "",
            default: false,
        }
    }
}

/// `written`'s answer, with "another change has just taken that slug, or made the default
/// category" as a reason to begin again: the next try finds what the other made.
fn taken_meanwhile<T>(written: laravel::Result<T>) -> laravel::Result<T> {
    written.map_err(|error| {
        if db::is_unique_violation(&error) {
            Again.into()
        } else {
            error
        }
    })
}

/// This package's row for the category or tag `id`, which is called `name`.
fn row_of(id: i64, kind: TermKind, name: &str, kept: &Kept<'_>) -> db::Values {
    db::values! {
        tag_id: id,
        kind: kind.name(),
        slug: kept.slug,
        name_key: name_key(name),
        parent_id: kept.parent,
        description: kept.description,
        default_of: kept.default.then(|| kind.name()),
    }
}

/// Writes this package's row for the tag `id`, which is called `name` and has none.
pub(crate) async fn keep(id: i64, kind: TermKind, name: &str, kept: Kept<'_>) -> laravel::Result<()> {
    let row = db::table(TERMS).insert(row_of(id, kind, name, &kept));

    taken_meanwhile(row.await.map(|_| ()))
}

/// Writes this package's row for the category or tag `id`, which is called `name` now, again.
pub(crate) async fn keep_again(id: i64, name: &str, kept: Kept<'_>) -> laravel::Result<()> {
    let row = db::table(TERMS).filter(col("tag_id").eq(id)).update(db::values! {
        slug: kept.slug,
        name_key: name_key(name),
        parent_id: kept.parent,
        description: kept.description,
    });

    taken_meanwhile(row.await.map(|_| ()))
}

/// Which of `slugs` another of `kind` than `own` has.
pub(crate) async fn slugs_taken(
    kind: TermKind,
    slugs: Vec<String>,
    own: Option<i64>,
) -> laravel::Result<BTreeSet<String>> {
    #[derive(db::FromRow)]
    struct Taken {
        tag_id: i64,
        slug: Loose<String>,
    }

    let rows: Vec<Taken> = db::table(TERMS)
        .filter(col("kind").eq(kind.name()) & col("slug").is_in(slugs))
        .select(["tag_id", "slug"])
        .get()
        .await?;

    // MySQL and MariaDB hold a slug in capitals, which only something else writes, for the same.
    Ok(rows
        .into_iter()
        .filter(|row| Some(row.tag_id) != own)
        .map(|row| row.slug.0.to_ascii_lowercase())
        .collect())
}

/// What `name` is found by in this package's index on names: SHA-256 of its letters, whatever the
/// capitals and whatever stands around it. The names themselves are in Spatie's table, as JSON and
/// with no index, and that table may hold any number of tags: whoever writes posts makes them.
fn name_key(name: &str) -> String {
    let digest = <sha2::Sha256 as sha2::Digest>::digest(name.trim().to_lowercase().as_bytes());

    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The tags that go by one of `names`, whatever the capitals, each with what it is called: one
/// statement, by this package's own index.
async fn tags_named(names: &[&str]) -> laravel::Result<Vec<Found>> {
    let keys: Vec<String> = names.iter().map(|name| name_key(name)).collect();

    found(TermKind::Tag, col("content_terms.name_key").is_in(keys)).await
}

/// Whether another tag than `own` goes by the name `name`, whatever the capitals.
pub(crate) async fn tag_named(name: &str, own: Option<i64>) -> laravel::Result<bool> {
    let named = tags_named(&[name]).await?;

    Ok(named
        .iter()
        .any(|tag| Some(tag.id) != own && same_name(tag.name.trim(), name)))
}

/// The slug one of `kind` that is called `name` is given: the one its name makes, or that with a
/// number behind it where another than `own` has it.
pub(crate) async fn free_slug(kind: TermKind, name: &str, own: Option<i64>) -> laravel::Result<String> {
    let base = term::slug_of(kind, name).await?;
    let candidates = slug::candidates(&base);
    let there = slugs_taken(kind, candidates.to_vec(), own).await?;
    let taken = candidates.map(|candidate| there.contains(&candidate));

    Ok(slug::first_free(
        &base,
        &taken,
        &crate::form::last_resort(laravel::now().timestamp()),
    ))
}

/// The place behind the last one in Spatie's order, for the tags one change makes.
///
/// Spatie's own call looks for it at each tag it makes, through the whole table, and is an error once
/// a tag has the last place there is, which any of the application's may have been given. Tags in one
/// place are in the order they were made.
pub(crate) async fn next_place() -> laravel::Result<i32> {
    let last: Option<i32> = db::table(TAGS).max("order_column").await?;

    Ok(last.unwrap_or_default().saturating_add(1))
}

tokio::task_local! {
    /// Set while this package makes or renames a tag itself, and writes its row.
    static OURS: ();
}

/// Gives a category or a tag that something else in the application makes, through Spatie's package,
/// its row of this package's, in the change that makes it. It is then found by its name and has an
/// address, as one that was made here. Where another takes its slug in the same moment it is left
/// without a row, and is given one when it is saved on its screen: what the application makes is never
/// refused for it.
pub(crate) async fn tag_made(event: Event<Created<Tag>>) -> laravel::Result<()> {
    let Some(kind) = event.model.r#type.as_deref().and_then(TermKind::named) else {
        return Ok(());
    };
    if is_ours_to_write() {
        return Ok(());
    }
    let name = called(&event.model.name.0, &term::locale());
    let slug = free_slug(kind, &name, None).await?;
    db::table(TERMS)
        .insert_or_ignore(row_of(event.model.id, kind, &name, &Kept::under(&slug)))
        .await?;

    Ok(())
}

fn is_ours_to_write() -> bool {
    OURS.try_with(|()| ()).is_ok()
}

/// Gives the category or tag `tag` the name `name` in the site's language, through Spatie's own call,
/// which keeps those in other languages. Its row of this package's is the caller's to write again.
pub(crate) async fn rename(tag: &mut Tag, name: &str) -> laravel::Result<()> {
    OURS.scope((), Tags::new(term::locale())?.rename(tag, name)).await
}

/// Has a category or a tag that something else in the application renames, through Spatie's package,
/// found by its new name.
pub(crate) async fn tag_renamed(event: Event<Updated<Tag>>) -> laravel::Result<()> {
    let is_a_term = event.model.r#type.as_deref().and_then(TermKind::named).is_some();
    if !is_a_term || !event.changes.has(Tag::name) || is_ours_to_write() {
        return Ok(());
    }
    let name = called(&event.model.name.0, &term::locale());
    db::table(TERMS)
        .filter(col("tag_id").eq(event.model.id))
        .update(db::values! { name_key: name_key(&name) })
        .await?;

    Ok(())
}

/// Makes a category or a tag, at `place` in Spatie's order ([`next_place`]): Spatie's row, with the
/// name, and this package's, with the rest. Of two changes that make one with the same slug in the
/// same moment the second is run again ([`Again`]), and Spatie's row goes with the transaction.
pub(crate) async fn make(kind: TermKind, name: &str, place: i32, kept: Kept<'_>) -> laravel::Result<Made> {
    let slug = kept.slug.to_owned();
    // As Spatie's own call makes one (`TagModel::create_tag`), which has no word for the place.
    let made = CreateBuilder::<Tag>::new()
        .set(Tag::NAME, db::Json(json!({ term::locale(): name })))
        .set(Tag::SLUG, db::Json(json!({})))
        .set(Tag::TYPE, Some(kind.name().to_owned()))
        .set(Tag::ORDER, Some(place));
    let tag = OURS.scope((), made.into_future()).await?;
    keep(tag.id, kind, name, kept).await?;

    Ok(Made { id: tag.id, kind, slug })
}

#[derive(db::FromRow)]
struct Key {
    tag_id: i64,
}

/// The category a post is given when none was chosen for it, when there is one yet.
pub(crate) async fn default_category() -> laravel::Result<Option<i64>> {
    let found: Vec<Key> = db::table(TERMS)
        .filter(col("default_of").eq(TermKind::Category.name()))
        .select(["tag_id"])
        .get()
        .await?;

    Ok(found.first().map(|key| key.tag_id))
}

/// Makes the default category, of a site that has none: "Uncategorized". A category that has its
/// slug already, which someone made before any post needed one, is made the default instead.
pub(crate) async fn make_default() -> laravel::Result<(i64, Option<Made>)> {
    let category = TermKind::Category;
    let slug = term::slug_of(category, UNCATEGORIZED).await?;
    let there = with_slugs(category, std::slice::from_ref(&slug)).await?;
    if let Some(there) = there.first() {
        let row = db::table(TERMS)
            .filter(col("tag_id").eq(there.id))
            .update(db::values! { default_of: category.name() });
        taken_meanwhile(row.await)?;

        return Ok((there.id, None));
    }
    let kept = Kept {
        default: true,
        ..Kept::under(&slug)
    };
    let made = make(category, UNCATEGORIZED, next_place().await?, kept).await?;

    Ok((made.id, Some(made)))
}

/// A category or a tag found by its slug.
pub(crate) struct Found {
    pub(crate) id: i64,
    slug: String,
    name: String,
}

#[derive(db::FromRow)]
struct FoundRow {
    tag_id: i64,
    slug: Loose<String>,
    name: Loose<db::Json<Value>>,
}

/// Those of `kind` that have one of `slugs`: one statement, by the table's own index.
async fn with_slugs(kind: TermKind, slugs: &[String]) -> laravel::Result<Vec<Found>> {
    found(kind, col("content_terms.slug").is_in(slugs.to_vec())).await
}

/// Those of `kind` whose row of this package's is as `asked`.
async fn found(kind: TermKind, asked: Condition) -> laravel::Result<Vec<Found>> {
    let locale = term::locale();
    let rows: Vec<FoundRow> = db::table(TERMS)
        .join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("content_terms.kind").eq(kind.name()) & asked)
        .select(["content_terms.tag_id", "content_terms.slug", "tags.name"])
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| Found {
            id: row.tag_id,
            name: called(&row.name.0.0, &locale),
            slug: row.slug.0.to_ascii_lowercase(),
        })
        .collect())
}

/// Whether two names are one name: the letters, whatever the capitals.
pub(crate) fn same_name(one: &str, other: &str) -> bool {
    one == other || one.to_lowercase() == other.to_lowercase()
}

/// What typed names stand for.
#[derive(Debug, Default)]
struct Resolved {
    /// Tags that are there.
    there: BTreeSet<i64>,
    /// Names that stand for no tag yet, by slug: two changes that make the same tags make them
    /// in one order.
    new: BTreeMap<String, String>,
}

/// Finds the tags that `names` stand for.
///
/// A name stands for the tag with its slug, so `Rust`, `rust` and ` RUST ` are one tag on every
/// database, and a tag that was renamed is still found by the name its slug was made of. Where
/// no tag has the slug, or the one that has it goes by another name (`C`, for `C++`), the names
/// themselves are asked for, once for all of them ([`tags_named`]).
async fn resolved(names: &[&str]) -> laravel::Result<Resolved> {
    let mut asked: BTreeMap<String, &str> = BTreeMap::new();
    for name in names {
        asked.entry(term::slug_of(TermKind::Tag, name).await?).or_insert(name);
    }
    let slugs: Vec<String> = asked.keys().cloned().collect();
    let by_slug: BTreeMap<String, Found> = with_slugs(TermKind::Tag, &slugs)
        .await?
        .into_iter()
        .map(|found| (found.slug.clone(), found))
        .collect();
    let mut resolved = Resolved::default();
    let mut unsure: BTreeMap<String, &str> = BTreeMap::new();
    for (slug, name) in asked {
        match by_slug.get(&slug) {
            Some(found) if same_name(&found.name, name) => {
                resolved.there.insert(found.id);
            }
            _ => {
                unsure.insert(slug, name);
            }
        }
    }
    if unsure.is_empty() {
        return Ok(resolved);
    }

    let named = tags_named(&unsure.values().copied().collect::<Vec<_>>()).await?;
    for (slug, name) in unsure {
        let own = named
            .iter()
            .find(|tag| tag.name.trim() == name)
            .or_else(|| named.iter().find(|tag| same_name(tag.name.trim(), name)))
            .or_else(|| by_slug.get(&slug));
        match own {
            Some(tag) => {
                resolved.there.insert(tag.id);
            }
            None => {
                resolved.new.insert(slug, name.to_owned());
            }
        }
    }

    Ok(resolved)
}

/// Files the post `entry` as `asked`: `was` is what it is filed under now, read behind its row,
/// which the change holds. Nothing is written when nothing is asked to change.
///
/// Who may do this is who may edit the post, which the change has asked by the time it comes
/// here.
pub(crate) async fn file(entry: i64, was: &Filed, asked: &Asked) -> laravel::Result<Result<Changed, Invalid>> {
    if let Err(invalid) = asked.judged(was) {
        return Ok(Err(invalid));
    }
    // A tag the form still names is left alone, by the name the form was shown, and so is one the
    // form couldn't show.
    let names: BTreeSet<&str> = asked.tags.iter().map(String::as_str).collect();
    let stays = |tag: &&Label| !fits_the_box(tag) || names.contains(tag.name.trim());
    let had_by_name: BTreeSet<&str> = was.tags.iter().map(|tag| tag.name.trim()).collect();
    let typed: Vec<&str> = names.difference(&had_by_name).copied().collect();
    let resolved = if typed.is_empty() {
        Resolved::default()
    } else {
        resolved(&typed).await?
    };
    let had = Terms {
        categories: was.categories.iter().map(|label| label.id).collect(),
        tags: was.tags.iter().map(|label| label.id).collect(),
    };
    let mut wanted = Terms {
        categories: asked.categories.clone(),
        tags: was.tags.iter().filter(stays).map(|tag| tag.id).collect(),
    };
    wanted.tags.extend(&resolved.there);
    if wanted.categories.is_empty() {
        wanted.categories.extend(default_category().await?);
    }
    let unfiled = had.categories.is_empty() && asked.categories.is_empty();
    if let Err(gone) = stand(&had, &wanted, unfiled).await? {
        return Ok(Err(gone));
    }

    let mut changed = Changed::default();
    if wanted.categories.is_empty() {
        let (default, made) = make_default().await?;
        wanted.categories.insert(default);
        changed.made.extend(made);
    }
    let mut place = if resolved.new.is_empty() {
        0
    } else {
        next_place().await?
    };
    for (slug, name) in &resolved.new {
        let made = make(TermKind::Tag, name, place, Kept::under(slug)).await?;
        place = place.saturating_add(1);
        wanted.tags.insert(made.id);
        changed.made.push(made);
    }

    let (had, wanted) = (had.all(), wanted.all());
    let post = Taggable::<Tag>::for_model(CARRIER, entry);
    changed.taken = had.difference(&wanted).copied().collect();
    changed.put = wanted.difference(&had).copied().collect();
    if !changed.taken.is_empty() {
        post.detach(&changed.taken).await?;
    }
    if !changed.put.is_empty() {
        post.attach(&changed.put).await?;
    }

    Ok(Ok(changed))
}

/// The keys of a post's categories and tags.
struct Terms {
    categories: BTreeSet<i64>,
    tags: BTreeSet<i64>,
}

impl Terms {
    fn all(self) -> BTreeSet<i64> {
        self.categories.into_iter().chain(self.tags).collect()
    }
}

/// Holds, with the others who file posts, every category and tag that a post which `had` some is
/// to be given or to lose, and says whether those it is to have are still there. Where its
/// categories change, all of them are held, those that stay too: another change could be deleting
/// one of those, and would find this post under the one that is about to go.
///
/// A category the post had that is gone was deleted while this change waited for it, and that
/// deletion filed the post anew: the form is out of date. One the form asks for that isn't there,
/// or is a tag, is no choice. A tag that is gone was there when its name was looked up a moment
/// ago: the change is run again, and makes it.
///
/// A post that had no category and asked for none (`unfiled`), and is given the default one alone,
/// holds nothing here: the database holds that one row itself as it writes the link to it. (On a site
/// with no default category yet a single row to hold is a tag's, and is held.)
async fn stand(had: &Terms, wanted: &Terms, unfiled: bool) -> laravel::Result<Result<(), Invalid>> {
    let mut hold: BTreeSet<i64> = had.tags.symmetric_difference(&wanted.tags).copied().collect();
    let moved = had.categories != wanted.categories;
    if moved {
        hold.extend(had.categories.union(&wanted.categories));
    }
    if hold.is_empty() || (unfiled && hold == wanted.categories) {
        return Ok(Ok(()));
    }
    let held = term::held(term::rows_by_key(hold).shared_lock()).await?;
    let mut given = wanted.tags.difference(&had.tags);
    let are = |ids: &BTreeSet<i64>, kind| ids.iter().all(|id| held.get(id) == Some(&kind));
    if moved && !are(&had.categories, TermKind::Category) {
        return Ok(Err(Invalid::stale()));
    }
    if moved && !are(&wanted.categories, TermKind::Category) {
        return Ok(Err(no_such_category()));
    }
    if !given.all(|id| held.get(id) == Some(&TermKind::Tag)) {
        return Err(Again.into());
    }

    Ok(Ok(()))
}

/// Takes every category and tag off the posts `entries`, whose rows the change holds and which it
/// is about to delete: Spatie's table has no link to an entry that would do it. Spatie has no
/// call for more than one of them, so it is a statement for each, and a bulk action takes two
/// hundred at most.
///
/// What they carry is held first. A category that is being deleted in the same moment is giving
/// its posts another, and would give it to a post that is no longer there.
pub(crate) async fn take_off(entries: &[i64]) -> laravel::Result<()> {
    let filed = term::filed(entries).await?;
    let carried: BTreeSet<i64> = filed
        .values()
        .flat_map(|filed| filed.categories.iter().chain(&filed.tags))
        .map(|label| label.id)
        .collect();
    if !carried.is_empty() {
        term::held(term::rows_by_key(carried).shared_lock()).await?;
    }
    for entry in entries {
        Taggable::<Tag>::for_model(CARRIER, *entry).detach_all().await?;
    }

    Ok(())
}

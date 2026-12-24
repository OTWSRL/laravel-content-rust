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

use laravel::db::{self, col};
use otwdesign_admin::{Invalid, Values};
use serde_json::{Value, json};
use spatie_tags::{Tag, Taggable, Tags};

use crate::actor::Again;
use crate::entry::Loose;
use crate::form::{entry_id, written};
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

/// Writes this package's row for the tag `id`, which has none.
pub(crate) async fn keep(id: i64, kind: TermKind, kept: Kept<'_>) -> laravel::Result<()> {
    let row = db::table(TERMS).insert(db::values! {
        tag_id: id,
        kind: kind.name(),
        slug: kept.slug,
        parent_id: kept.parent,
        description: kept.description,
        default_of: kept.default.then(|| kind.name()),
    });

    taken_meanwhile(row.await.map(|_| ()))
}

/// Writes this package's row for the category or tag `id` again.
pub(crate) async fn keep_again(id: i64, slug: &str, parent: Option<i64>, description: &str) -> laravel::Result<()> {
    let row = db::table(TERMS).filter(col("tag_id").eq(id)).update(db::values! {
        slug: slug,
        parent_id: parent,
        description: description,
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

/// The tags whose name, or whose slug in Spatie's own table, is that of one of `names`, each with
/// what it is called. Spatie's lookup compares either as it stands, so it is asked for the slug
/// its package would make of each name too: `RUST` is then found as `Rust`.
async fn tags_like(names: &[&str], locale: &str) -> laravel::Result<Vec<(i64, String)>> {
    let slugger = laravel::config()
        .get::<spatie_tags::Config>()
        .map_or(spatie_tags::Config::default().slugger, |config| config.slugger);
    let slugs: Vec<String> = names
        .iter()
        .map(|name| slugger(name, locale))
        .filter(|slug| !slug.is_empty())
        .collect();
    let either: Vec<&str> = names.iter().copied().chain(slugs.iter().map(String::as_str)).collect();
    let found: Vec<Tag> = Tags::new(locale)?
        .matching_many(&either, Some(TermKind::Tag.name()))
        .get()
        .await?;

    Ok(found
        .into_iter()
        .map(|tag| (tag.id, called(&tag.name.0, locale)))
        .collect())
}

/// Whether another tag than `own` goes by the name `name`, whatever the capitals.
pub(crate) async fn tag_named(name: &str, own: Option<i64>) -> laravel::Result<bool> {
    let like = tags_like(&[name], &term::locale()).await?;

    Ok(like
        .iter()
        .any(|(id, called)| Some(*id) != own && same_name(called, name)))
}

/// Makes a category or a tag: Spatie's row, with the name, and this package's, with the rest. Of
/// two changes that make one with the same slug in the same moment the second is run again
/// ([`Again`]), and Spatie's row goes with the transaction.
pub(crate) async fn make(kind: TermKind, name: &str, kept: Kept<'_>) -> laravel::Result<Made> {
    let locale = term::locale();
    let slug = kept.slug.to_owned();
    let tag = Tags::new(&locale)?
        .create(json!({ &*locale: name }), Some(kind.name()))
        .await?;
    keep(tag.id, kind, kept).await?;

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
    let made = make(category, UNCATEGORIZED, kept).await?;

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
    let locale = term::locale();
    let rows: Vec<FoundRow> = db::table(TERMS)
        .join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("content_terms.kind").eq(kind.name()) & col("content_terms.slug").is_in(slugs.to_vec()))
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
    /// Those of them that something else made and that have no row of this package's: the slug
    /// each is given one under. By slug, as [`new`](Self::new) is.
    bare: BTreeMap<String, i64>,
    /// Names that stand for no tag yet, by slug: two changes that make the same tags make them
    /// in one order.
    new: BTreeMap<String, String>,
}

/// Finds the tags that `names` stand for.
///
/// A name stands for the tag with its slug, so `Rust`, `rust` and ` RUST ` are one tag on every
/// database, and a tag that was renamed is still found by the name its slug was made of. Where
/// no tag has the slug, or the one that has it goes by another name (`C`, for `C++`), the names
/// themselves are asked for, once for all of them: Spatie's own lookup reads every tag, and a
/// post whose tags are all found by their slugs doesn't run it.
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

    let locale = term::locale();
    let named = tags_like(&unsure.values().copied().collect::<Vec<_>>(), &locale).await?;
    let rows = with_rows(named.iter().map(|(id, _)| *id).collect()).await?;
    for (slug, name) in unsure {
        let own = named
            .iter()
            .find(|(_, called)| called == name)
            .or_else(|| named.iter().find(|(_, called)| same_name(called, name)))
            .map(|(id, _)| *id);
        match own.or_else(|| by_slug.get(&slug).map(|found| found.id)) {
            Some(id) => {
                resolved.there.insert(id);
                if !rows.contains(&id) && !by_slug.contains_key(&slug) {
                    resolved.bare.insert(slug, id);
                }
            }
            None => {
                resolved.new.insert(slug, name.to_owned());
            }
        }
    }

    Ok(resolved)
}

/// Which of the tags `ids` have a row of this package's.
async fn with_rows(ids: Vec<i64>) -> laravel::Result<BTreeSet<i64>> {
    if ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let rows: Vec<Key> = db::table(TERMS)
        .filter(col("tag_id").is_in(ids))
        .select(["tag_id"])
        .get()
        .await?;

    Ok(rows.into_iter().map(|row| row.tag_id).collect())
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
    for (slug, id) in &resolved.bare {
        keep(*id, TermKind::Tag, Kept::under(slug)).await?;
    }
    for (slug, name) in &resolved.new {
        let made = make(TermKind::Tag, name, Kept::under(slug)).await?;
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
/// holds nothing here: the database holds that one row itself as it writes the link to it.
async fn stand(had: &Terms, wanted: &Terms, unfiled: bool) -> laravel::Result<Result<(), Invalid>> {
    let mut hold: BTreeSet<i64> = had.tags.symmetric_difference(&wanted.tags).copied().collect();
    let moved = had.categories != wanted.categories;
    if moved {
        hold.extend(had.categories.union(&wanted.categories));
    }
    if hold.is_empty() || (unfiled && hold.len() == 1) {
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

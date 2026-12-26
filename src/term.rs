//! Categories and tags, as they are read: the tree, what a post carries, and what each is called.
//!
//! A category or a tag is one of Spatie's tags, of the type `content_category` or `content_tag`, in
//! Spatie's `tags` table, and which entry carries which is in Spatie's `taggables`. Both are written
//! through Spatie's package and nowhere else. What that package has no place for (a parent, a
//! description, a slug that is unique and stays when the name changes, which category is the
//! default) is a row of this package's own table for each, [`TERMS`], by the tag's key.
//!
//! The two tables are the application's as well. The types are named for this package's own tables,
//! and not `category` or `tag`, so that no tag it has there already is one of them: whoever manages
//! categories would then rename and delete what its products carry. A tag of one of the two types that
//! something else makes through Spatie's package is meant for here, and is given its row as it is
//! made ([`filing::tag_made`](crate::filing::tag_made)). One that was written past that package has
//! none: it is shown on the entries that carry it and on the screens, and is given its row when it is
//! first saved there.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use laravel::db::{self, AssertSqlSafe, Builder, Condition, Driver, Expr, Json, col};
use laravel::model::Model;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::{Entry, Loose, driver, to_the_letter};
use crate::filing;
use crate::slug::{self, Slug};
use crate::unfiled;

/// The package's own table, a row for each category and each tag.
pub(crate) const TERMS: &str = "content_terms";

/// Spatie's table of tags.
pub(crate) const TAGS: &str = "tags";

/// The name entries go by in Spatie's `taggables` table.
pub(crate) const CARRIER: &str = Entry::META.morph;

/// The longest name, in characters. WordPress's own.
pub(crate) const MAX_NAME: usize = 200;

/// The most categories and tags one post carries.
pub(crate) const MOST: usize = 50;

/// The most keys a statement is handed as a list. A page of the application's own may ask about any
/// number of posts and tags, and a statement takes 32,766 values on SQLite and 65,535 on the servers:
/// beyond this many, what is asked for is taken out of the whole answer here. (Asked in parts instead, a
/// hundred thousand tags took PostgreSQL five seconds and SQLite more than thirty.)
pub(crate) const MOST_ASKED: usize = 1_000;

/// How many levels deep categories go: a top category, and nine under it.
pub(crate) const MAX_DEPTH: usize = 10;

/// What a category or a tag that has no name in any language is called.
const UNNAMED: &str = "(no name)";

/// The two ways a post is filed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TermKind {
    /// Under a category. Categories are a tree, and every post is under at least one.
    Category,
    /// With a tag.
    Tag,
}

impl TermKind {
    /// The kind's name: the type of the tag in Spatie's table.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Category => "content_category",
            Self::Tag => "content_tag",
        }
    }

    /// What one of them and several of them are called.
    pub(crate) const fn noun(self) -> (&'static str, &'static str) {
        match self {
            Self::Category => ("category", "categories"),
            Self::Tag => ("tag", "tags"),
        }
    }

    /// The kind a stored type names, when it is one of the two.
    pub(crate) fn named(name: &str) -> Option<Self> {
        [Self::Category, Self::Tag].into_iter().find(|kind| kind.name() == name)
    }
}

/// Whether a row of Spatie's table is of `kind`, by its type, letter for letter. MySQL and MariaDB hold a type
/// in other capitals for the same one, and `Content_Tag` is an application's own.
pub(crate) fn is_a(kind: TermKind) -> Condition {
    let is = col("tags.type").eq(kind.name());
    if matches!(driver(), Some(Driver::MySql | Driver::MariaDb)) {
        return is & to_the_letter("tags.type", kind.name());
    }

    is
}

/// The language names are stored under. Checked when the application starts ([`speakable`]).
pub(crate) fn locale() -> String {
    laravel::config().section::<crate::ContentConfig>().locale.clone()
}

/// Whether `locale` can be the key of a name: what Spatie's package takes, and no more than a
/// language's name needs. It is written into statements as part of a path, so this is asked once,
/// when the application starts, and an application with any other doesn't.
pub(crate) fn speakable(locale: &str) -> bool {
    !locale.is_empty()
        && locale.len() <= 35
        && locale
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The text of a name, when it has one.
fn written(name: &Value) -> Option<String> {
    name.as_str().filter(|name| !name.trim().is_empty()).map(str::to_owned)
}

/// A tag's name under `locale`, when it has one there.
pub(crate) fn called_there(names: &Value, locale: &str) -> Option<String> {
    names.get(locale).and_then(written)
}

/// What a tag is called: its name under `locale`, or the first it has under any other.
pub(crate) fn called(names: &Value, locale: &str) -> String {
    called_there(names, locale)
        .or_else(|| names.as_object()?.values().find_map(written))
        .unwrap_or_else(|| UNNAMED.to_owned())
}

/// What names are sorted by: their letters, whatever the capitals.
pub(crate) fn in_order(name: &str) -> String {
    name.to_lowercase()
}

/// A tag's name under the application's language, as an expression of the database's own, in
/// small letters: what a list of tags is sorted by and searched in.
pub(crate) fn name_in_small_letters() -> Expr {
    let locale = locale();
    let name = match driver() {
        // It keeps a name as the text it was written as, and reads one that holds the character U+0000 or half of one
        // of the characters that JSON writes as two only to end the whole statement. Such a name is none here, and the
        // tag can be deleted. Two backslashes are one that somebody typed, and begin nothing.
        Some(Driver::Postgres) => {
            let written = "replace(tags.name::text, '\\\\', '__')";
            let half = "[0-9a-fA-F]{2}";
            format!(
                "case when strpos(tags.name::text, '\\u') = 0 \
                 or tags.name::text !~ '\\\\u([dD][89a-fA-F]|0000)' \
                 or (strpos({written}, '\\u0000') = 0 \
                 and regexp_replace({written}, '\\\\u[dD][89abAB]{half}\\\\u[dD][c-fC-F]{half}', '_', 'g') \
                 !~ '\\\\u[dD][89a-fA-F]') then tags.name->>'{locale}' end"
            )
        }
        Some(Driver::MySql | Driver::MariaDb) => format!("json_unquote(json_extract(tags.name, '$.\"{locale}\"'))"),
        // It keeps any text there, and ends the whole statement at one that isn't JSON.
        _ => format!("case when json_valid(tags.name) then json_extract(tags.name, '$.\"{locale}\"') end"),
    };

    // A language's name, held to letters, digits, `-` and `_` when the application started.
    db::expr(db::raw!(AssertSqlSafe(format!("lower({name})"))))
}

/// The tags whose name holds `typed`, whatever the capitals. SQLite makes small letters of the
/// Latin alphabet's alone, so it is asked for the letters as they were typed too, and finds `É`
/// where that was typed and not where `é` was.
pub(crate) fn name_holds(typed: &str) -> Condition {
    let name = name_in_small_letters();

    name.clone().contains(typed.to_lowercase()) | name.contains(typed)
}

/// The slug `name` makes. A name that leaves nothing of itself in Latin letters (three
/// exclamation marks) makes one of its characters' numbers, so that two such names are two tags.
///
/// What nobody sees of a name is no part of its address, and two names that are one make one slug.
pub(crate) async fn slug_of(kind: TermKind, name: &str) -> laravel::Result<Slug> {
    let seen = filing::as_addressed(name);
    let made = slug::made_from(&seen, "", db::table(TERMS)).await?;
    if !made.is_empty() {
        return Ok(Slug::of(&made));
    }
    let name = if seen.is_empty() { name } else { &seen };
    let numbers: Vec<String> = name
        .chars()
        .filter(|character| !character.is_whitespace())
        .map(|character| format!("{:x}", u32::from(character)))
        .collect();

    Ok(Slug::of(&format!("{}-{}", kind.noun().0, numbers.join("-"))))
}

/// A category as the tree holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Category {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) slug: String,
    /// The category it is under, when that is one of the tree's.
    pub(crate) parent: Option<i64>,
    /// How many categories are above it.
    pub(crate) depth: usize,
    /// Whether it is the one a post is given when none was chosen for it.
    pub(crate) default: bool,
}

/// One category as it is read.
#[derive(db::FromRow)]
struct Leaf {
    tag_id: i64,
    name: Loose<Json<Value>>,
    slug: Loose<String>,
    parent_id: Loose<Option<i64>>,
    default_of: Loose<Option<String>>,
    unfiled_at: Option<i64>,
}

/// Every category, each after the one it is under, and those under one category by name; and whether it was written down,
/// as they were read, that posts are left without one ([`unfiled`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct Tree(pub(crate) Vec<Category>, pub(crate) bool);

impl Tree {
    /// Puts the categories in order. Categories that are under one another in a loop, which only
    /// something else can have stored, are shown from the first of them as if it were at the top.
    pub(crate) fn of(mut read: Vec<Category>) -> Self {
        read.sort_by_cached_key(|category| (in_order(&category.name), category.id));
        let there: BTreeSet<i64> = read.iter().map(|category| category.id).collect();
        let mut under: BTreeMap<Option<i64>, Vec<usize>> = BTreeMap::new();
        for (at, category) in read.iter_mut().enumerate() {
            category.parent = category.parent.filter(|parent| there.contains(parent));
            under.entry(category.parent).or_default().push(at);
        }
        let tops = under.remove(&None).unwrap_or_default();
        let mut placed = vec![false; read.len()];
        let mut order: Vec<(usize, usize)> = Vec::with_capacity(read.len());
        // The tops first, and then whatever none of them led to.
        for start in tops.into_iter().chain(0..read.len()) {
            let mut waiting = vec![(start, 0)];
            while let Some((at, depth)) = waiting.pop() {
                if std::mem::replace(&mut placed[at], true) {
                    continue;
                }
                if depth == 0 {
                    read[at].parent = None;
                }
                order.push((at, depth));
                let children = under.get(&Some(read[at].id)).into_iter().flatten().rev();
                waiting.extend(children.map(|child| (*child, depth + 1)));
            }
        }

        let read = order.into_iter().map(|(at, depth)| Category {
            depth,
            ..read[at].clone()
        });

        Self(read.collect(), false)
    }

    pub(crate) fn get(&self, id: i64) -> Option<&Category> {
        self.0.iter().find(|category| category.id == id)
    }

    /// The category `id` and every category below it, in the tree's order.
    pub(crate) fn branch(&self, id: i64) -> &[Category] {
        let Some(at) = self.0.iter().position(|category| category.id == id) else {
            return &[];
        };
        let below = self.0[at + 1..]
            .iter()
            .take_while(|category| category.depth > self.0[at].depth)
            .count();

        &self.0[at..=at + below]
    }

    /// The category a post is given when none was chosen for it.
    pub(crate) fn default_one(&self) -> Option<i64> {
        self.0
            .iter()
            .find(|category| category.default)
            .map(|category| category.id)
    }

    /// How many levels the category `id` takes with what is below it: one for a category alone.
    pub(crate) fn levels(&self, id: i64) -> usize {
        let branch = self.branch(id);
        let top = branch.first().map_or(0, |category| category.depth);

        branch
            .iter()
            .map(|category| category.depth - top + 1)
            .max()
            .unwrap_or(0)
    }
}

/// Reads every category, now: two statements would be two answers, so the rows and their names
/// come in one, by the table's own index and Spatie's key.
pub(crate) async fn read_tree() -> laravel::Result<Tree> {
    Ok(read_whole().await?.0)
}

/// The same, and what is written down of posts that a deletion left without a category ([`unfiled`]).
/// Nothing says that where there is no category at all.
async fn read_whole() -> laravel::Result<(Tree, Option<Option<i64>>)> {
    let locale = locale();
    let rows: Vec<Leaf> = db::table(TERMS)
        .join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .left_join(unfiled::STATE, unfiled::the_row())
        .filter(col("content_terms.kind").eq(TermKind::Category.name()) & is_a(TermKind::Category))
        .select([
            "content_terms.tag_id",
            "tags.name",
            "content_terms.slug",
            "content_terms.parent_id",
            "content_terms.default_of",
            "content_state.unfiled_at",
        ])
        .get()
        .await?;
    let unfiled_at = rows.first().map(|row| row.unfiled_at);
    let tree = Tree::of(
        rows.into_iter()
            .map(|row| Category {
                id: row.tag_id,
                name: called(&row.name.0.0, &locale),
                slug: row.slug.0,
                parent: row.parent_id.0,
                depth: 0,
                default: row.default_of.0.is_some(),
            })
            .collect(),
    );

    Ok((tree, unfiled_at))
}

/// Every category, read once for a request however many parts of a page ask.
///
/// Whoever opens the posts, a post or a category finds out with it that a deletion's posts still wait and nobody
/// works on them any more, and has that go on.
#[laravel::once]
pub(crate) async fn tree() -> laravel::Result<Arc<Tree>> {
    let (mut tree, unfiled_at) = read_whole().await?;
    tree.1 = unfiled::go_on(unfiled_at).await?;

    Ok(Arc::new(tree))
}

/// A category or a tag on an entry: its key and what it is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Label {
    pub(crate) id: i64,
    pub(crate) name: String,
}

/// What an entry is filed under, each kind by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Filed {
    pub(crate) categories: Vec<Label>,
    pub(crate) tags: Vec<Label>,
}

/// The names of `labels`, as a list's cell shows them.
pub(crate) fn names_of(labels: &[Label]) -> String {
    let names: Vec<&str> = labels.iter().map(|label| label.name.as_str()).collect();
    if names.is_empty() {
        return "\u{2014}".to_owned();
    }

    names.join(", ")
}

/// One category or tag of an entry, as it is read.
#[derive(db::FromRow)]
struct Carried {
    entry: i64,
    id: i64,
    kind: Loose<String>,
    name: Loose<Json<Value>>,
}

/// Spatie's settings: the name of its second table, and of that table's two columns.
pub(crate) struct Pivot {
    pub(crate) table: String,
    pub(crate) entry: String,
    pub(crate) carrier: String,
}

pub(crate) fn pivot() -> Pivot {
    let config = laravel::config()
        .get::<spatie_tags::Config>()
        .cloned()
        .unwrap_or_default();

    Pivot {
        entry: format!("{}_id", config.morph_name),
        carrier: format!("{}_type", config.morph_name),
        table: config.table,
    }
}

impl Pivot {
    /// The rows that say what carries which tag, whatever it is. Read here; written by Spatie's
    /// package alone.
    pub(crate) fn of_anything(&self) -> Builder {
        db::table(&*self.table)
    }

    /// Those that say what entries carry.
    pub(crate) fn of_entries(&self) -> Builder {
        self.of_anything().filter(col(self.carrier()).eq(CARRIER))
    }

    /// The same as a condition by which SQLite looks for nothing: marked so, no index begins with it.
    pub(crate) fn is_an_entrys_link(&self) -> Condition {
        let quoted: Vec<String> = self
            .carrier()
            .split('.')
            .map(|part| format!("\"{}\"", part.replace('"', "\"\"")))
            .collect();

        // Spatie's own setting, quoted.
        db::expr(db::raw!(AssertSqlSafe(format!("+{}", quoted.join("."))))).eq(CARRIER)
    }

    /// The column that names the entry, with its table.
    pub(crate) fn entry(&self) -> String {
        format!("{}.{}", self.table, self.entry)
    }

    pub(crate) fn carrier(&self) -> String {
        format!("{}.{}", self.table, self.carrier)
    }

    pub(crate) fn tag(&self) -> String {
        format!("{}.tag_id", self.table)
    }
}

/// The keys of the entries that are filed under any of `terms`, as part of another query.
pub(crate) fn filed_under(terms: Vec<i64>) -> Builder {
    let pivot = pivot();

    pivot
        .of_entries()
        .filter(col(pivot.tag()).is_in(terms))
        .select([pivot.entry()])
}

/// Which of `entries` are under a category that isn't one of `but`: a few hundred entries at most.
///
/// It is asked of these entries by their keys, and what is left is taken from what was asked. Asked for
/// the ones that have none instead, a server may choose to read every link there is for each of them:
/// PostgreSQL did, and took minutes on a site of 200,000 posts.
pub(crate) async fn categorised(entries: &BTreeSet<i64>, but: &[i64]) -> laravel::Result<BTreeSet<i64>> {
    if entries.is_empty() {
        return Ok(BTreeSet::new());
    }
    let pivot = pivot();
    let mut links = pivot
        .of_entries()
        .join(TAGS, col("tags.id").eq(col(pivot.tag())))
        .filter(col(pivot.entry()).is_in(entries.iter().copied().collect::<Vec<_>>()))
        .filter(is_a(TermKind::Category));
    if !but.is_empty() {
        links = links.filter(col(pivot.tag()).is_not_in(but.to_vec()));
    }

    Ok(links
        .use_write_connection()
        .pluck::<i64>(pivot.entry())
        .await?
        .into_iter()
        .collect())
}

/// What each of `entries` is filed under: one statement, however many there are and however much
/// each carries. An entry that carries nothing has no place in the answer.
///
/// The names are taken out of Spatie's JSON here, so the database reads into none.
pub(crate) async fn filed(entries: &[i64]) -> laravel::Result<BTreeMap<i64, Filed>> {
    if entries.is_empty() {
        return Ok(BTreeMap::new());
    }
    let (pivot, locale) = (pivot(), locale());
    let rows: Vec<Carried> = pivot
        .of_entries()
        .join(TAGS, col("tags.id").eq(col(pivot.tag())))
        .filter(col(pivot.entry()).is_in(entries.to_vec()))
        .filter(col("tags.type").is_in([TermKind::Category.name(), TermKind::Tag.name()]))
        .select([
            col(pivot.entry()).alias("entry"),
            col("tags.id").alias("id"),
            col("tags.type").alias("kind"),
            col("tags.name").alias("name"),
        ])
        .get()
        .await?;
    let mut filed: BTreeMap<i64, Filed> = BTreeMap::new();
    for row in rows {
        let Some(kind) = TermKind::named(&row.kind.0) else {
            continue;
        };
        let label = Label {
            id: row.id,
            name: called(&row.name.0.0, &locale),
        };
        let filed = filed.entry(row.entry).or_default();
        match kind {
            TermKind::Category => filed.categories.push(label),
            TermKind::Tag => filed.tags.push(label),
        }
    }
    for filed in filed.values_mut() {
        for labels in [&mut filed.categories, &mut filed.tags] {
            labels.sort_by_cached_key(|label| (in_order(&label.name), label.id));
        }
    }

    Ok(filed)
}

/// What the entry `id` is filed under, read once for a request.
#[laravel::once]
pub(crate) async fn filed_once(id: i64) -> laravel::Result<Arc<Filed>> {
    Ok(Arc::new(filed(&[id]).await?.remove(&id).unwrap_or_default()))
}

/// The categories or tags `ids` as rows of Spatie's table, to be held: by their keys, in the order
/// of their keys, in one statement.
///
/// EVERY change that rests on a category or a tag staying what it is holds it through here, and
/// holds it on Spatie's row: that is the row Spatie's own deletion takes, and the one the database
/// itself holds for a moment when a post is given the tag. A change of categories or tags holds
/// what it changes for itself ([`Builder::lock_for_update`]); a post that is filed holds what it
/// is filed under with others ([`Builder::shared_lock`]). An entry's row comes before any of these,
/// and `content_terms` and `taggables` after: no change holds a row of an earlier table while it
/// has one of a later.
///
/// MySQL and MariaDB hold every row a statement passes, so they are told to go by the key, as for
/// entries (`bulk::by_key`). It reads the type also where nobody asks for it: MySQL reads the whole of a small table
/// for a statement that wants nothing but the keys, whatever it is told.
pub(crate) fn rows_by_key(ids: BTreeSet<i64>) -> Builder {
    let table = if matches!(driver(), Some(Driver::MySql | Driver::MariaDb)) {
        db::table(db::raw!("tags force index (primary)"))
    } else {
        db::table(TAGS)
    };

    table
        .filter(col("id").is_in(ids.into_iter().collect::<Vec<_>>()))
        .order_by(col("id").asc())
        .select(["id", "type"])
}

/// A row held by [`rows_by_key`].
#[derive(db::FromRow)]
struct Held {
    id: i64,
    r#type: Loose<Option<String>>,
}

/// Those of the tags `ids` that are there, the application's own as well, held with others.
pub(crate) async fn there(ids: BTreeSet<i64>) -> laravel::Result<BTreeSet<i64>> {
    let rows: Vec<Held> = rows_by_key(ids).shared_lock().get().await?;

    Ok(rows.into_iter().map(|row| row.id).collect())
}

/// Runs `rows`, a statement of [`rows_by_key`], and gives the kind each row it held has. What isn't
/// there, or is neither a category nor a tag, has no place in the answer.
pub(crate) async fn held(rows: Builder) -> laravel::Result<BTreeMap<i64, TermKind>> {
    let rows: Vec<Held> = rows.get().await?;

    Ok(rows
        .into_iter()
        .filter_map(|row| Some((row.id, TermKind::named(row.r#type.0.as_deref()?)?)))
        .collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn category(id: i64, name: &str, parent: Option<i64>) -> Category {
        Category {
            id,
            name: name.to_owned(),
            slug: name.to_lowercase(),
            parent,
            depth: 0,
            default: false,
        }
    }

    fn shown(tree: &Tree) -> Vec<(i64, usize)> {
        tree.0.iter().map(|category| (category.id, category.depth)).collect()
    }

    #[test]
    fn a_tree_is_read_from_the_top_and_by_name() {
        let tree = Tree::of(vec![
            category(1, "World", Some(4)),
            category(2, "science", None),
            category(3, "Local", Some(4)),
            category(4, "News", None),
            category(5, "Village", Some(3)),
            category(6, "Art", None),
        ]);

        assert_eq!(shown(&tree), [(6, 0), (4, 0), (3, 1), (5, 2), (1, 1), (2, 0)]);
        let ids = |categories: &[Category]| categories.iter().map(|category| category.id).collect::<Vec<_>>();
        assert_eq!(ids(tree.branch(4)), [4, 3, 5, 1]);
        assert_eq!(ids(tree.branch(5)), [5]);
        assert_eq!(ids(tree.branch(2)), [2]);
        assert!(tree.branch(99).is_empty());
        assert_eq!(
            [tree.levels(4), tree.levels(3), tree.levels(6), tree.levels(99)],
            [3, 2, 1, 0]
        );
    }

    #[test]
    fn a_category_under_what_is_not_there_is_at_the_top_and_a_loop_is_shown_once() {
        let tree = Tree::of(vec![
            category(1, "A", Some(77)),
            category(2, "B", Some(3)),
            category(3, "C", Some(2)),
            category(4, "D", Some(4)),
            category(5, "E", Some(3)),
        ]);

        assert_eq!(shown(&tree), [(1, 0), (2, 0), (3, 1), (5, 2), (4, 0)]);
        let parents: Vec<_> = tree.0.iter().map(|category| category.parent).collect();
        assert_eq!(parents, [None, None, Some(2), Some(3), None]);
        assert!(Tree::of(Vec::new()).0.is_empty());
    }

    #[test]
    fn a_deep_line_is_walked_without_an_end_of_the_stack() {
        let deep: Vec<Category> = (1..=200_000)
            .map(|id| category(id, "x", (id > 1).then(|| id - 1)))
            .collect();

        assert_eq!(Tree::of(deep).0.last().map(|category| category.depth), Some(199_999));
    }

    #[test]
    fn a_name_is_the_languages_own_or_the_first_there_is() {
        assert_eq!(called(&json!({ "en": "News", "it": "Notizie" }), "it"), "Notizie");
        assert_eq!(called(&json!({ "en": "News" }), "it"), "News");
        assert_eq!(called(&json!({ "it": " ", "nl": "Nieuws" }), "it"), "Nieuws");
        for nothing in [json!({}), json!(null), json!("News"), json!({ "en": 7 }), json!([])] {
            assert_eq!(called(&nothing, "en"), UNNAMED, "{nothing}");
        }
    }

    #[test]
    fn a_language_is_named_by_letters_digits_and_two_marks() {
        for language in ["en", "pt-BR", "zh_Hant", "x1"] {
            assert!(speakable(language), "{language}");
        }
        for other in ["", "e n", "en'", "en\"", "$.en", "é", &"a".repeat(36)] {
            assert!(!speakable(other), "{other:?}");
        }
    }

    #[test]
    fn a_kind_is_named_as_no_application_names_a_tag_of_its_own() {
        for kind in [TermKind::Category, TermKind::Tag] {
            assert_eq!(TermKind::named(kind.name()), Some(kind));
        }
        assert_eq!(TermKind::Category.name(), "content_category");
        assert_eq!(TermKind::Tag.name(), "content_tag");
        for theirs in ["category", "post_tag", "tag", "Content_Tag"] {
            assert_eq!(TermKind::named(theirs), None);
        }
    }
}

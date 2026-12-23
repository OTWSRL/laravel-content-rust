//! The add and edit screens of a post or a page, and the saves behind them.
//!
//! A save reads everything that decides it again, inside its transaction and once it holds the
//! entry's row: who is asking and what they hold now, what the entry is now, and whether it is
//! still what the form showed. What the request carried when it arrived, and what the admin
//! checked before calling in here, decide nothing by themselves.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use laravel::db::{self, Builder, Condition};
use laravel::model::{create, update};
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, Field, Invalid, Values, fingerprint, seen, shown};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::actor::{self, Actor, Door, Entered};
use crate::entry::{Entry, Kind, Loose, Status, TABLE, earliest, known_as, latest, of_kind, shown_to};
use crate::rules::{Editing, Sight, Standing, date_after_save};
use crate::slug;
use crate::when::Zone;

const TITLE: &str = "title";
const SLUG: &str = "slug";
const BODY: &str = "body";
const EXCERPT: &str = "excerpt";
const STATUS: &str = "status";
const DATE: &str = "published_at";
const PARENT: &str = "parent";
const ORDER: &str = "menu_order";
const AUTHOR: &str = "author";

/// The longest body, in characters of HTML. The column holds as much on every database.
const MAX_BODY: usize = 500_000;

/// How many levels deep pages go: a top page, and nine under it.
const MAX_DEPTH: usize = 10;

/// What stands in the Author field for an author who is gone, or isn't the admin's to show.
const NO_AUTHOR: &str = "—";

/// The entry an id in an address names, when the id is a key's own spelling: `7`, never ` 7`,
/// `07` or `+7`. Anything else names nothing, so no database is left to read it its own way.
pub(crate) fn entry_id(id: &str) -> Option<i64> {
    let key: i64 = id.parse().ok()?;

    (key > 0 && key.to_string() == id).then_some(key)
}

/// The entry `id`, when it is one of `kind`. A page's id names nothing on the Posts screen.
fn one_entry(kind: Kind, id: i64) -> Condition {
    Entry::id.eq(id) & of_kind(kind)
}

/// An entry as a form reads it. Each column is read loosely: a row that something else wrote,
/// with a date that can't be read or, on SQLite, a value of another kind, is an error on no
/// screen. It is a row this version doesn't know (`known` says so), and its form opens for
/// whoever may edit other people's entries, to be saved as one this version does.
#[derive(db::FromRow)]
struct Stored {
    id: i64,
    title: Loose<String>,
    slug: Loose<String>,
    public_slug: Loose<Option<String>>,
    body: Loose<String>,
    excerpt: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    parent_id: Loose<Option<i64>>,
    menu_order: Loose<i32>,
    published_at: Loose<Option<Timestamp>>,
    created_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
}

impl Stored {
    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }

    /// The entry's date, when it has one an entry carries.
    fn date(&self) -> Option<Timestamp> {
        dated(self.published_at.0)
    }
}

/// `read` when it is a date an entry carries.
fn dated(read: Option<Timestamp>) -> Option<Timestamp> {
    read.filter(|date| (earliest()..=latest()).contains(date))
}

/// The entry `id` of `kind`, as a form reads it.
fn stored(kind: Kind, id: i64) -> Builder {
    db::table(TABLE)
        .filter(one_entry(kind, id))
        .select([
            "id",
            "title",
            "slug",
            "public_slug",
            "body",
            "excerpt",
            "status",
            "trashed_status",
            "author_id",
            "parent_id",
            "menu_order",
            "published_at",
            "created_at",
        ])
        .add_select([known_as()])
}

/// The entry `id` of `kind`, for someone with `sight`, read once for a request however many
/// parts of a form ask. It is what the form is drawn from, and what a save looks at before it
/// holds anything. A save reads the entry again, behind its lock.
///
/// An entry the person isn't shown is not read at all: the database is asked for it with the
/// rule that hides it, so a hidden entry costs the time a missing one costs, however long its
/// body is. [`open_to`] asks the rule again of the entry in hand.
#[laravel::once]
async fn loaded(kind: Kind, id: i64, sight: Sight) -> laravel::Result<Option<Arc<Stored>>> {
    let mut entry = stored(kind, id);
    if let Some(theirs) = shown_to(sight, laravel::now().timestamp()) {
        entry = entry.filter(theirs);
    }
    let found: Vec<Stored> = entry.get().await?;

    Ok(found.into_iter().next().map(Arc::new))
}

/// Whether an entry that stands as `standing` has an edit screen for `editing`, and may be saved
/// through it: the one answer for the screen, for a save before it holds the entry, and for the
/// save once it does.
///
/// An entry the person isn't shown answers as one that isn't there. One they are shown and may
/// not edit is refused. One in the Trash has no edit screen: it is restored first.
fn open_to(editing: &Editing, standing: &Standing, now: Timestamp) -> laravel::Result<bool> {
    if !editing.sees(standing, now) {
        return Ok(false);
    }
    if !editing.may_edit(standing) {
        laravel::abort!(403);
    }

    Ok(!standing.in_trash())
}

/// One page of the tree of pages: what the parent picker and its check need of each, and
/// nothing of its body.
#[derive(db::FromRow)]
struct Node {
    id: i64,
    parent_id: Loose<Option<i64>>,
    title: Loose<String>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
}

impl Node {
    fn standing(&self) -> Standing {
        Standing::read(
            self.author_id.0,
            &self.status.0,
            self.trashed_status.0.as_deref(),
            self.published_at.0,
            self.known.0,
        )
    }
}

/// Why a page can't go under another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Misfit {
    /// The parent is the page itself, or is under it.
    Itself,
    /// The page, with what is under it, would reach below the tenth level.
    TooDeep,
}

/// Every entry of one kind with its parent: the tree a parent is chosen from.
///
/// Nothing holds the tree while it is read or changed, so two moves at the same moment can
/// leave a loop among the parents, or a chain deeper than [`MAX_DEPTH`], and so can whatever
/// else writes the table. Every walk here is therefore bounded whatever the rows say: it visits
/// a page once, and goes no further than the depth limit.
struct Tree {
    nodes: Vec<Node>,
    /// Where each page is in `nodes`, by its key.
    place: HashMap<i64, usize>,
    /// The pages directly under each page.
    children: HashMap<i64, Vec<i64>>,
}

impl Tree {
    fn of(nodes: Vec<Node>) -> Self {
        let place = nodes.iter().enumerate().map(|(place, node)| (node.id, place)).collect();
        let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
        for node in &nodes {
            if let Some(parent) = node.parent_id.0 {
                children.entry(parent).or_default().push(node.id);
            }
        }

        Self { nodes, place, children }
    }

    /// Reads the tree, and holds none of it.
    async fn read(kind: Kind) -> laravel::Result<Self> {
        let nodes = db::table(TABLE)
            .filter(of_kind(kind))
            .select([
                "id",
                "parent_id",
                "title",
                "status",
                "trashed_status",
                "author_id",
                "published_at",
            ])
            .add_select([known_as()])
            .order_by(Entry::id.asc())
            .get()
            .await?;

        Ok(Self::of(nodes))
    }

    /// `parent` when it is a page that is there. A parent that isn't there, or isn't a page, is
    /// no parent: its page is a top page.
    fn existing(&self, parent: Option<i64>) -> Option<i64> {
        parent.filter(|parent| self.place.contains_key(parent))
    }

    /// The page above `id`, when there is one.
    fn parent(&self, id: i64) -> Option<i64> {
        let node = self.nodes.get(*self.place.get(&id)?)?;

        self.existing(node.parent_id.0)
    }

    /// `id` and the pages above it, nearest first. The walk ends at a top page, at a page it
    /// has already passed, and after [`MAX_DEPTH`] steps: a line longer than `MAX_DEPTH` is one
    /// that is already too deep.
    fn line(&self, id: i64) -> Vec<i64> {
        let mut line = vec![id];
        let mut at = id;
        while line.len() <= MAX_DEPTH {
            match self.parent(at) {
                Some(parent) if !line.contains(&parent) => {
                    line.push(parent);
                    at = parent;
                }
                _ => break,
            }
        }

        line
    }

    /// How many levels `id` and the pages under it take: 1 for a page with none under it. The
    /// walk passes each page once and stops one level past [`MAX_DEPTH`], which is already more
    /// than any parent has room for.
    fn levels(&self, id: i64) -> usize {
        let mut passed = HashSet::from([id]);
        let mut level = vec![id];
        let mut levels = 1;
        while levels <= MAX_DEPTH {
            let below: Vec<i64> = level
                .iter()
                .filter_map(|page| self.children.get(page))
                .flatten()
                .copied()
                .filter(|child| passed.insert(*child))
                .collect();
            if below.is_empty() {
                break;
            }
            level = below;
            levels += 1;
        }

        levels
    }

    /// Whether a page that takes `levels` levels, the page `moved` or a new one, can go under
    /// `parent`. The check walks up from the new parent: it meets the page itself when the
    /// parent is under it, and counts the levels above.
    fn fits(&self, parent: i64, moved: Option<i64>, levels: usize) -> Result<(), Misfit> {
        let line = self.line(parent);
        if moved.is_some_and(|moved| line.contains(&moved)) {
            return Err(Misfit::Itself);
        }
        if line.len() + levels > MAX_DEPTH {
            return Err(Misfit::TooDeep);
        }

        Ok(())
    }

    /// The pages `editing` may put the entry `moved` under (`None` for a new one): pages they
    /// are shown, that aren't in the Trash, that aren't the entry itself or under it, and that
    /// have room under them for it.
    fn parents(&self, editing: &Editing, now: Timestamp, moved: Option<i64>) -> Vec<&Node> {
        let levels = moved.map_or(1, |moved| self.levels(moved));

        self.nodes
            .iter()
            .filter(|node| self.offered(node, editing, now) && self.fits(node.id, moved, levels).is_ok())
            .collect()
    }

    /// Whether `node` is a page `editing` could choose as a parent at all.
    fn offered(&self, node: &Node, editing: &Editing, now: Timestamp) -> bool {
        let standing = node.standing();

        !standing.in_trash() && editing.sees(&standing, now)
    }

    /// Whether `editing` may put the entry `moved` (`None` for a new one) under the page
    /// `parent`, as a save asks it.
    fn takes(&self, editing: &Editing, now: Timestamp, moved: Option<i64>, parent: i64) -> Result<(), Invalid> {
        let offered = self
            .place
            .get(&parent)
            .and_then(|place| self.nodes.get(*place))
            .is_some_and(|node| self.offered(node, editing, now));
        let levels = moved.map_or(1, |moved| self.levels(moved));
        match self.fits(parent, moved, levels) {
            Ok(()) if offered => Ok(()),
            Err(Misfit::TooDeep) if offered => Err(Invalid::field(
                PARENT,
                format!(
                    "Pages go {MAX_DEPTH} levels deep at most, and under that parent this page would go deeper. Choose a parent nearer the top."
                ),
            )),
            _ => Err(no_such_parent()),
        }
    }
}

fn no_such_parent() -> Invalid {
    Invalid::field(PARENT, "Choose one of the options for Parent.")
}

/// The tree of pages as it stands, read once for a request however many parts of a form ask:
/// the parent picker, and the check of a new page's parent. A save that moves a page reads the
/// tree again, once it holds the page.
#[laravel::once]
async fn tree_as_it_stands(kind: Kind) -> laravel::Result<Arc<Tree>> {
    Ok(Arc::new(Tree::read(kind).await?))
}

/// What the picker says of a parent the person isn't shown.
const HIDDEN_PARENT: &str = "(a page you are not shown)";

/// The parent picker's choices, by title. `under` is the parent the page has now.
///
/// The page's own parent is always among them, so that its form can be saved as it is shown.
/// A page can be under a parent that wouldn't be offered to it: one its author isn't shown (a
/// deleted page's children go to its parent, whoever they belong to), one in the Trash, or one
/// two moves at once left it too deep under. Such a parent is offered to that page alone, and
/// one the person isn't shown is offered without its title.
fn parent_options(
    tree: &Tree,
    editing: &Editing,
    now: Timestamp,
    moved: Option<i64>,
    under: Option<i64>,
) -> Vec<(String, String)> {
    let mut parents = tree.parents(editing, now, moved);
    parents.sort_by(|a, b| a.title.0.cmp(&b.title.0).then(a.id.cmp(&b.id)));
    let mut options: Vec<(String, String)> = parents
        .iter()
        .map(|node| (node.id.to_string(), node.title.0.clone()))
        .collect();
    let kept = under
        .filter(|under| !parents.iter().any(|node| node.id == *under))
        .and_then(|under| tree.place.get(&under))
        .and_then(|place| tree.nodes.get(*place));
    if let Some(node) = kept {
        let title = if editing.sees(&node.standing(), now) {
            node.title.0.clone()
        } else {
            HIDDEN_PARENT.to_owned()
        };
        options.push((node.id.to_string(), title));
    }

    options
}

/// The parent a page's form shows: the page's parent, when that is a page that is there.
async fn shown_parent(kind: Kind, entry: &Stored) -> laravel::Result<Option<i64>> {
    if kind != Kind::Page {
        return Ok(None);
    }

    Ok(tree_as_it_stands(kind).await?.existing(entry.parent_id.0))
}

/// The form's fields for someone who holds `editing`, for an entry that is `current` now
/// (`None` on the add screen). The same fields are built again by the save, for what the form
/// showed: so they depend on nothing but what is given here.
///
/// `address` is the slug a published entry is found under when that is not its slug, which only
/// something else can have stored: the slug field then says so. It is help, and no part of
/// what a form is held to have shown.
fn form_fields(
    kind: Kind,
    editing: &Editing,
    current: Option<Status>,
    parents: Vec<(String, String)>,
    address: Option<&str>,
) -> Vec<Field> {
    let config = laravel::config::config();
    let zone = &config.section::<crate::ContentConfig>().timezone;
    let statuses = editing
        .statuses(current)
        .into_iter()
        .map(|status| (status.name(), status.label()));
    let date = Field::date_time(DATE, "Publish on").side("Publish");
    let date = if editing.sets_date() {
        date.help(format!(
            "In the time zone {zone}. Left as it is, the entry is published when you publish it. A later time \
             schedules it: it is published then, by itself."
        ))
    } else {
        date.disabled().help("Chosen by whoever publishes the entry.")
    };
    let mut fields = vec![
        Field::text(TITLE, "Title").required().title(),
        Field::text(SLUG, "Slug")
            .max(slug::MAX)
            .under_title()
            .help(slug_help(address)),
        Field::rich_text(BODY, "Body").max(MAX_BODY),
        Field::textarea(EXCERPT, "Excerpt"),
        Field::select(STATUS, "Status", statuses)
            .required()
            .initial(Status::Draft.name())
            .side("Publish")
            .post_status(Status::Draft.name(), Status::Pending.name(), Status::Publish.name()),
        date,
    ];
    if kind == Kind::Page {
        fields.push(Field::select(PARENT, "Parent", parents).side("Page Attributes"));
        fields.push(
            Field::text(ORDER, "Order")
                .max(11)
                .initial("0")
                .side("Page Attributes")
                .help("Pages with a lower number come first."),
        );
    }
    fields.push(Field::text(AUTHOR, "Author").disabled());

    fields
}

/// What the slug field says under it.
fn slug_help(address: Option<&str>) -> String {
    let help = "The entry's name in its address: lowercase letters, digits and hyphens. Leave it empty to make it \
                from the title. When the entry is published and another published entry has the slug, it is given \
                a number.";
    let Some(address) = address else {
        return help.to_owned();
    };
    // Printed as text, and as it is stored: an import wrote it. SQLite keeps text of any length
    // in any column, so what is shown of it is as long as a slug may be, and no longer.
    let shown: String = address.chars().take(slug::MAX).collect();
    let cut = if shown.len() < address.len() { "…" } else { "" };

    format!(
        "{help} This entry is published under the slug {shown}{cut}, which something else stored for it. It stays \
         there until this slug is changed."
    )
}

/// The slug a published entry is found under, when that is not the slug its form shows.
fn other_address(entry: &Stored) -> Option<&str> {
    let published = entry.standing().status == Status::Publish;

    entry
        .public_slug
        .0
        .as_deref()
        .filter(|public| published && *public != entry.slug.0)
}

/// What the form shows of an entry. `parent` is the parent it shows for a page.
fn values_of(kind: Kind, entry: &Stored, author: Option<&str>, zone: &Zone, parent: Option<i64>) -> Values {
    let mut values = Values::from([
        (TITLE.to_owned(), entry.title.0.clone()),
        (SLUG.to_owned(), entry.slug.0.clone()),
        (BODY.to_owned(), entry.body.0.clone()),
        (EXCERPT.to_owned(), entry.excerpt.0.clone()),
        // As the rules read it: a row this version doesn't know is shown as a draft.
        (STATUS.to_owned(), entry.standing().status.name().to_owned()),
        // A date that can't be read is shown as none: saved so, the entry is dated now.
        (
            DATE.to_owned(),
            entry.date().map(|date| zone.typed(date)).unwrap_or_default(),
        ),
        (AUTHOR.to_owned(), author.unwrap_or(NO_AUTHOR).to_owned()),
    ]);
    if kind == Kind::Page {
        let parent = parent.map(|id| id.to_string()).unwrap_or_default();
        values.insert(PARENT.to_owned(), parent);
        values.insert(ORDER.to_owned(), entry.menu_order.0.to_string());
    }

    values
}

async fn author_of<U: AdminUser>(entry: &Stored) -> laravel::Result<Option<String>> {
    Ok(actor::names::<U>(&[entry.author_id.0])
        .await?
        .remove(&entry.author_id.0))
}

/// The fields of the add screen (`id` is `None`) or of an entry's edit screen.
pub(crate) async fn fields<U: AdminUser>(
    kind: Kind,
    request: &Request,
    id: Option<&str>,
) -> laravel::Result<Vec<Field>> {
    let editing = Actor::of(request)?.editing(kind).await?;
    let entry = match id.and_then(entry_id) {
        Some(id) => loaded(kind, id, editing.sight()).await?,
        None => None,
    };
    let parents = if kind == Kind::Page {
        let tree = tree_as_it_stands(kind).await?;
        parent_options(
            &tree,
            &editing,
            laravel::now().timestamp(),
            entry.as_ref().map(|entry| entry.id),
            entry.as_ref().and_then(|entry| tree.existing(entry.parent_id.0)),
        )
    } else {
        Vec::new()
    };
    let current = entry.as_ref().map(|entry| entry.standing().status);
    let address = entry.as_deref().and_then(other_address);
    let mut fields = form_fields(kind, &editing, current, parents, address);
    // The add screen says who the author will be: whoever is adding.
    if id.is_none() {
        let me: Option<U> = request.user().await?;
        let name = me.map(|me| me.admin_name()).unwrap_or_default();
        fields = fields
            .into_iter()
            .map(|field| {
                if field.key == AUTHOR {
                    field.initial(name.clone())
                } else {
                    field
                }
            })
            .collect();
    }

    Ok(fields)
}

/// The values of the entry `id`, for its edit screen.
///
/// An entry the person isn't shown answers as one that isn't there. One they are shown and may
/// not edit is refused. One in the Trash has no edit screen: it is restored first.
pub(crate) async fn find<U: AdminUser>(kind: Kind, request: &Request, id: &str) -> laravel::Result<Option<Values>> {
    let editing = Actor::of(request)?.editing(kind).await?;
    let Some(id) = entry_id(id) else {
        return Ok(None);
    };
    let Some(entry) = loaded(kind, id, editing.sight()).await? else {
        return Ok(None);
    };
    if !open_to(&editing, &entry.standing(), laravel::now().timestamp())? {
        return Ok(None);
    }
    let author = author_of::<U>(&entry).await?;
    let parent = shown_parent(kind, &entry).await?;

    Ok(Some(values_of(
        kind,
        &entry,
        author.as_deref(),
        &Zone::of_application(),
        parent,
    )))
}

fn value<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map(String::as_str).unwrap_or_default()
}

/// Whether `character` is one Unicode files as a letter, a number, a punctuation mark or a
/// symbol: the four groups of its general categories that are written to be read.
///
/// The others are refused as a title's only content: separators (spaces), marks that go on
/// another character, and control, format, unassigned and private-use characters, which is
/// where the zero-width space and joiners, the soft hyphen and the marks that change the
/// direction of text are filed.
///
/// The rule is Unicode's filing and nothing more. It says nothing of what a font draws:
/// Unicode files a few characters that draw as nothing among the letters and the symbols (the
/// Hangul fillers, the blank Braille pattern), and a title made of those is taken. No list of
/// such characters is kept here: one was, and the next review found two it didn't have.
fn written(character: char) -> bool {
    matches!(
        character.general_category_group(),
        GeneralCategoryGroup::Letter
            | GeneralCategoryGroup::Number
            | GeneralCategoryGroup::Punctuation
            | GeneralCategoryGroup::Symbol
    )
}

/// The title a form sends, when it holds something written. The admin asks for a title that
/// isn't empty; this asks for one that isn't only spaces and characters that say nothing.
fn titled(values: &Values) -> Result<(), Invalid> {
    if value(values, TITLE).chars().any(written) {
        return Ok(());
    }

    Err(Invalid::field(
        TITLE,
        "A title needs at least one letter, digit, punctuation mark or symbol.",
    ))
}

/// The status a form asks for. A form of the admin's sends one of the options it was given,
/// so anything else was made by hand, and is refused.
fn asked_status(values: &Values) -> laravel::Result<Status> {
    match Status::named(value(values, STATUS)) {
        Some(status) => Ok(status),
        None => laravel::abort!(403),
    }
}

/// The date the person chose, when they chose one: they may set the date, and typed another
/// than the form showed them. `stored` is the date the entry has now.
fn chosen_date(
    editing: &Editing,
    zone: &Zone,
    values: &Values,
    stored: Option<Timestamp>,
) -> Result<Option<Timestamp>, Invalid> {
    let typed = value(values, DATE);
    let unchanged = stored.is_some_and(|stored| zone.typed(stored) == typed);
    if !editing.sets_date() || typed.is_empty() || unchanged {
        return Ok(None);
    }

    // A date outside these would make the entry a row this version can't read. The last days
    // of the year 9999 are a date and a time, and name no moment the framework's clock reaches:
    // they are told the same.
    match zone.moment(typed) {
        Some(chosen) if (earliest()..=latest()).contains(&chosen) => Ok(Some(chosen)),
        None if !Zone::is_typed(typed) => Err(Invalid::field(DATE, "Enter a date and a time for Publish on.")),
        _ => Err(Invalid::field(
            DATE,
            "Publish on takes a date from 1 January 1000 to 30 December 9999, as the clock in UTC has it.",
        )),
    }
}

/// A few characters no other save has: the time, to the microsecond, in letters and digits.
fn last_resort(now: Timestamp) -> String {
    let mut left = now.as_microsecond().unsigned_abs();
    let mut text = Vec::new();
    while left > 0 {
        // A digit of base 36 is below 36, so it is one of these characters.
        let digit = u8::try_from(left % 36).unwrap_or_default();
        text.push(char::from(if digit < 10 { b'0' + digit } else { b'a' + digit - 10 }));
        left /= 36;
    }

    text.into_iter().rev().collect()
}

/// The two slugs a save writes: the entry's own, and the one the public finds it by, which is
/// nothing unless the entry is to be published or scheduled.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Slugs {
    slug: String,
    public: Option<String>,
}

impl Slugs {
    /// `slug`, which is also the entry's address when it is to be `public`.
    fn of(slug: String, public: bool) -> Self {
        Self {
            public: public.then(|| slug.clone()),
            slug,
        }
    }
}

/// The slugs the entry is saved under. `public` says that it is to be published or scheduled.
///
/// Only what is public needs an address of its own. A draft, an entry waiting for review and
/// one in the Trash keep the slug their author asked for, whoever else has it, and nothing is
/// asked of the database for them. An entry that is to be public is given the first of its
/// slug's candidates that no other public entry of the kind has: one query says which are
/// taken, however many entries share a title.
///
/// A published entry whose form sends the slug as it is stored stays where it is, slug and
/// address both: nothing is asked and nothing is made again. That holds for a row whose
/// address is not its slug, which an import can store. Mending such an entry's title used to
/// move it to its slug, and left its old address answering nothing.
///
/// Two saves at once may still choose the same slug. The table's unique index refuses the
/// second, and [`slug_taken`] says so to the person.
async fn slug_for(
    kind: Kind,
    current: Option<&Stored>,
    values: &Values,
    public: bool,
    now: Timestamp,
) -> laravel::Result<Result<Slugs, Invalid>> {
    let typed = value(values, SLUG);
    let kept = current.filter(|entry| typed == entry.slug.0);
    if let Some(entry) = kept {
        // Left as it is, by an entry that is not to be public: it needs no address.
        if !public {
            return Ok(Ok(Slugs::of(entry.slug.0.clone(), false)));
        }
        // Left as it is, by an entry that is published and stays so: it stays at its address.
        if let Some(address) = entry.public_slug.0.as_deref()
            && entry.standing().status == Status::Publish
        {
            return Ok(Ok(Slugs {
                slug: entry.slug.0.clone(),
                public: Some(address.to_owned()),
            }));
        }
    }
    // Asked as the table's unique index asks: on MySQL and MariaDB that takes in a row whose
    // kind is spelled in capitals, and a slug that only such a row has is taken all the same.
    let mut others = db::table(TABLE).filter(Entry::kind.eq(kind));
    if let Some(entry) = current {
        others = others.filter(Entry::id.ne(entry.id));
    }
    let base = match kept {
        Some(entry) => entry.slug.0.clone(),
        None if typed.is_empty() => {
            slug::cut(&slug::made_from(value(values, TITLE), kind.name(), others.clone()).await?)
        }
        None => {
            let made = slug::made_from(typed, kind.name(), others.clone()).await?;
            // What a person typed is taken whole or not at all.
            if made.len() > slug::MAX {
                return Ok(Err(Invalid::field(
                    SLUG,
                    format!("A slug can be at most {} characters. Type a shorter one.", slug::MAX),
                )));
            }
            made
        }
    };
    if !public {
        return Ok(Ok(Slugs::of(base, false)));
    }
    let taken = slug::taken(others, slug::candidates(&base)).await?;
    let free = slug::first_free(&base, &taken, &last_resort(now));
    if free.len() > slug::MAX {
        return Ok(Err(Invalid::field(
            SLUG,
            "Another published entry has that slug, and it is too long to be given a number. Type a shorter one.",
        )));
    }

    Ok(Ok(Slugs::of(free, true)))
}

/// A page's parent and its place among its siblings, as the form asks for them.
///
/// `tree` is the tree of pages, read when the page is to go under another page than it is
/// under. Without it, the parent stays what `current` has, or becomes none.
fn place(
    kind: Kind,
    editing: &Editing,
    current: Option<&Stored>,
    tree: Option<&Tree>,
    values: &Values,
    now: Timestamp,
) -> Result<(Option<i64>, i32), Invalid> {
    if kind != Kind::Page {
        return Ok((None, 0));
    }
    let order = match value(values, ORDER) {
        "" => 0,
        typed => typed
            .parse::<i32>()
            .map_err(|_| Invalid::field(ORDER, "Order is a whole number, such as 0 or 10."))?,
    };
    let stored = current.and_then(|entry| entry.parent_id.0);
    let asked = asked_parent(values);
    if asked == Ok(stored) {
        return Ok((stored, order));
    }
    let parent = match (asked.map_err(|()| no_such_parent())?, tree) {
        (None, _) => None,
        (Some(parent), Some(tree)) => {
            tree.takes(editing, now, current.map(|entry| entry.id), parent)?;
            Some(parent)
        }
        (Some(_), None) => return Err(no_such_parent()),
    };

    Ok((parent, order))
}

/// The parent a form asks for: `Ok(None)` for none, `Err` for what is no page's key.
fn asked_parent(values: &Values) -> Result<Option<i64>, ()> {
    match value(values, PARENT) {
        "" => Ok(None),
        typed => entry_id(typed).map(Some).ok_or(()),
    }
}

/// Whether a form asks to put a page under another page than `stored`: the one case the tree
/// of pages is read for.
fn goes_under_another(kind: Kind, values: &Values, stored: Option<i64>) -> bool {
    kind == Kind::Page && matches!(asked_parent(values), Ok(Some(asked)) if Some(asked) != stored)
}

/// A failed write, as a message beside the slug when another save took it in the same moment.
fn slug_taken<T>(result: laravel::Result<Result<T, Invalid>>) -> laravel::Result<Result<T, Invalid>> {
    match result {
        Err(error) if db::is_unique_violation(&error) => Ok(Err(Invalid::field(
            SLUG,
            "Another published entry has that slug. Save again to be given the next one that is free, or type another.",
        ))),
        other => other,
    }
}

/// Adds an entry, inside a transaction.
async fn add<U: AdminUser>(kind: Kind, entered: &Entered, values: &Values) -> laravel::Result<Result<Entry, Invalid>> {
    let actor = actor::now::<U>(entered, kind, Door::Add).await?;
    let editing = actor.editing(kind).await?;
    if !editing.own {
        laravel::abort!(403);
    }
    let asked = asked_status(values)?;
    if !editing.may_set(None, asked) {
        laravel::abort!(403);
    }
    if let Err(invalid) = titled(values) {
        return Ok(Err(invalid));
    }
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let chosen = match chosen_date(&editing, &zone, values, None) {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let date = date_after_save(now, None, chosen, false, asked == Status::Publish);
    let tree = if goes_under_another(kind, values, None) {
        Some(tree_as_it_stands(kind).await?)
    } else {
        None
    };
    let (parent_id, menu_order) = match place(kind, &editing, None, tree.as_deref(), values, now) {
        Ok(place) => place,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let slug = match slug_for(kind, None, values, asked == Status::Publish, now).await? {
        Ok(slugs) => slugs.slug,
        Err(invalid) => return Ok(Err(invalid)),
    };
    // The entry's public slug and its month are set as it is written: see `Hooks for Entry`.
    let entry = create!(Entry {
        kind: kind,
        title: value(values, TITLE),
        slug: slug,
        body: value(values, BODY),
        excerpt: value(values, EXCERPT),
        status: asked,
        // The author is whoever is signed in. Nothing the form sends names one.
        author_id: actor.id,
        parent_id: parent_id,
        menu_order: menu_order,
        published_at: date,
        month: zone.month(date),
    })
    .await?;

    Ok(Ok(entry))
}

/// `POST {admin}/posts`: adds an entry and returns its id.
pub(crate) async fn create<U: AdminUser>(
    kind: Kind,
    request: &Request,
    values: &Values,
) -> laravel::Result<Result<String, Invalid>> {
    let entered = actor::entered::<U>(request).await?;
    let values = values.clone();

    actor::to_the_end(async move {
        let added = slug_taken(actor::change(async |_| add::<U>(kind, &entered, &values).await).await)?;
        // Said once the entry is kept, and by the task that added it.
        if let Ok(entry) = &added {
            tracing::info!(
                actor = %entry.author_id,
                entry = %entry.id,
                kind = kind.name(),
                status = entry.status.name(),
                "Content: an entry was added"
            );
        }

        Ok(added.map(|entry| entry.id.to_string()))
    })
    .await
}

/// What a save found once it held the entry and had read everything again.
enum Saved {
    Done { actor: i64, entry: i64, status: Status },
    Gone,
    Refused(Invalid),
}

/// Saves an entry, inside a transaction.
///
/// The entry's own row is the one row a save holds, a save that moves a page included: the tree
/// of pages is read after that, and held by nothing.
async fn save<U: AdminUser>(
    kind: Kind,
    id: i64,
    entered: &Entered,
    values: &Values,
    drawn: Option<&str>,
) -> laravel::Result<Saved> {
    // One row, asked for as every held row is: in the order of the keys.
    let entry: Vec<Stored> = stored(kind, id)
        .order_by(Entry::id.asc())
        .lock_for_update()
        .get()
        .await?;
    let Some(entry) = entry.into_iter().next() else {
        return Ok(Saved::Gone);
    };
    // Who is asking, read again now that the entry is held.
    let actor = actor::now::<U>(entered, kind, Door::Save).await?;
    let editing = actor.editing(kind).await?;
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let standing = entry.standing();
    if !open_to(&editing, &standing, now)? {
        return Ok(Saved::Gone);
    }
    // The form was drawn from the entry as it was then. Saved as drawn, it would put back what
    // someone else has since changed.
    if let Some(drawn) = drawn {
        let author = author_of::<U>(&entry).await?;
        let fields = form_fields(kind, &editing, Some(standing.status), Vec::new(), None);
        let parent = shown_parent(kind, &entry).await?;
        if drawn
            != fingerprint(&shown(
                &fields,
                &values_of(kind, &entry, author.as_deref(), &zone, parent),
            ))
        {
            return Ok(Saved::Refused(Invalid::stale()));
        }
    }
    let asked = asked_status(values)?;
    if !editing.may_set(Some(standing.status), asked) {
        laravel::abort!(403);
    }
    if let Err(invalid) = titled(values) {
        return Ok(Saved::Refused(invalid));
    }
    let chosen = match chosen_date(&editing, &zone, values, entry.date()) {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let was_published = standing.status == Status::Publish;
    let date = date_after_save(now, entry.date(), chosen, was_published, asked == Status::Publish);
    let tree = if goes_under_another(kind, values, entry.parent_id.0) {
        Some(Tree::read(kind).await?)
    } else {
        None
    };
    let (parent_id, menu_order) = match place(kind, &editing, Some(&entry), tree.as_ref(), values, now) {
        Ok(place) => place,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let slugs = match slug_for(kind, Some(&entry), values, asked == Status::Publish, now).await? {
        Ok(slugs) => slugs,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    // The row is written by its key: it is held. Every column a row this version knows depends
    // on is written, so a row that something else wrote in some other shape is from here on one
    // this version knows: its public slug follows the status and the slug, or stays the address
    // a published entry already has, its month follows the date as it does when the model
    // writes it, an entry outside the Trash remembers no status, and a date or an author that
    // couldn't be read is written as it was read.
    let row = Entry::query().filter(Entry::id.eq(entry.id));
    update!(row {
        title: value(values, TITLE),
        public_slug: slugs.public,
        slug: slugs.slug,
        body: value(values, BODY),
        excerpt: value(values, EXCERPT),
        status: asked,
        trashed_status: None::<Status>,
        author_id: entry.author_id.0,
        parent_id: parent_id,
        menu_order: menu_order,
        published_at: date,
        month: zone.month(date),
        created_at: dated(entry.created_at.0).unwrap_or(now),
    })
    .await?;

    Ok(Saved::Done {
        actor: actor.id,
        entry: entry.id,
        status: asked,
    })
}

/// `PUT {admin}/posts/{id}/edit`: saves an entry.
pub(crate) async fn update<U: AdminUser>(
    kind: Kind,
    request: &Request,
    id: &str,
    values: &Values,
) -> laravel::Result<Option<Result<(), Invalid>>> {
    let Some(id) = entry_id(id) else {
        return Ok(None);
    };
    let entered = actor::entered::<U>(request).await?;
    // Before the entry's row is held: is it this person's to save at all? A save that held the
    // row first and asked afterwards would let anyone who has the screen hold anyone's row for
    // as long as the asking takes, as often as they like (review f2, F1). The entry is read here
    // as the edit screen reads it, with nothing held, by what the person held when the request
    // arrived; the save asks again once it holds the row.
    let editing = Actor::of(request)?.editing(kind).await?;
    let Some(entry) = loaded(kind, id, editing.sight()).await? else {
        return Ok(None);
    };
    if !open_to(&editing, &entry.standing(), laravel::now().timestamp())? {
        return Ok(None);
    }
    let (values, drawn) = (values.clone(), seen(request).map(str::to_owned));

    let saved = actor::to_the_end(async move {
        let saved = actor::change(async |_| {
            Ok(match save::<U>(kind, id, &entered, &values, drawn.as_deref()).await? {
                Saved::Refused(invalid) => Err(invalid),
                saved => Ok(saved),
            })
        })
        .await;
        let saved = slug_taken(saved)?;
        // Said once the change is kept, and by the task that made it.
        if let Ok(Saved::Done { actor, entry, status }) = &saved {
            tracing::info!(
                actor = %actor,
                entry = %entry,
                kind = kind.name(),
                status = status.name(),
                "Content: an entry was changed"
            );
        }

        Ok(saved)
    })
    .await?;

    Ok(match saved {
        Ok(Saved::Gone) => None,
        Ok(_) => Some(Ok(())),
        Err(invalid) => Some(Err(invalid)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slug_field_says_where_an_entry_is_published_in_a_line() {
        let plain = slug_help(None);
        assert!(!plain.contains("published under"), "{plain}");
        let said = slug_help(Some("given-address"));
        assert!(said.starts_with(&plain), "{said}");
        assert!(said.contains("published under the slug given-address, which"), "{said}");
        // An address of any length, which SQLite would keep, is shown as far as a slug goes.
        let long = slug_help(Some(&"é".repeat(3_000_000)));
        assert!(
            long.chars().count() < plain.chars().count() + slug::MAX + 200,
            "{}",
            long.len()
        );
        assert!(long.contains(&format!("{}…,", "é".repeat(slug::MAX))));
        let whole = slug_help(Some(&"é".repeat(slug::MAX)));
        assert!(!whole.contains('…'), "{whole}");
    }

    #[test]
    fn an_id_is_a_keys_own_spelling() {
        assert_eq!(entry_id("7"), Some(7));
        assert_eq!(entry_id("9223372036854775807"), Some(i64::MAX));
        for other in [
            "",
            " 7",
            "7 ",
            "07",
            "+7",
            "-7",
            "0",
            "7.0",
            "7abc",
            "0x7",
            "٧",
            "9223372036854775808",
            "7\n",
        ] {
            assert_eq!(entry_id(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_last_resort_is_plain_and_differs_from_one_moment_to_the_next() {
        let at = |micros: i64| Timestamp::from_microsecond(micros).unwrap();
        let (one, next) = (
            last_resort(at(1_798_000_000_000_000)),
            last_resort(at(1_798_000_000_000_001)),
        );

        assert_ne!(one, next);
        for made in [one, next, last_resort(at(-5)), last_resort(at(35)), last_resort(at(36))] {
            assert!(slug::is_plain(&made), "{made:?}");
            assert!(made.len() <= 13, "{made}");
        }
        assert_eq!(last_resort(at(35)), "z");
        assert_eq!(last_resort(at(36)), "10");
    }

    fn node(id: i64, parent_id: Option<i64>, status: &str, author_id: i64) -> Node {
        Node {
            id,
            parent_id: Loose(parent_id),
            title: Loose(format!("Page {id}")),
            status: Loose(status.to_owned()),
            trashed_status: Loose(None),
            author_id: Loose(author_id),
            published_at: Loose(Timestamp::from_second(100).ok()),
            known: Loose(true),
        }
    }

    /// A tree of drafts by one author, from `(page, parent)` pairs.
    fn tree_of(pages: &[(i64, Option<i64>)]) -> Tree {
        Tree::of(
            pages
                .iter()
                .map(|(id, parent)| node(*id, *parent, "draft", 1))
                .collect(),
        )
    }

    fn editor() -> Editing {
        Editing {
            me: 1,
            own: true,
            others: true,
            published: true,
            publish: true,
            bin: true,
        }
    }

    fn now() -> Timestamp {
        Timestamp::from_second(200).unwrap()
    }

    fn ids(nodes: Vec<&Node>) -> Vec<i64> {
        nodes.into_iter().map(|node| node.id).collect()
    }

    /// The parents offered to the page `moved`, by their keys.
    fn offered(tree: &Tree, moved: Option<i64>) -> Vec<i64> {
        ids(tree.parents(&editor(), now(), moved))
    }

    #[test]
    fn a_page_goes_under_any_page_but_itself_and_what_is_under_it() {
        // 1 ─ 2 ─ 3, and 4 beside them.
        let tree = tree_of(&[(1, None), (2, Some(1)), (3, Some(2)), (4, None)]);

        assert_eq!(offered(&tree, None), [1, 2, 3, 4]);
        assert_eq!(offered(&tree, Some(1)), [4]);
        assert_eq!(offered(&tree, Some(2)), [1, 4]);
        assert_eq!(offered(&tree, Some(4)), [1, 2, 3]);
        assert_eq!(tree.line(3), [3, 2, 1]);
        assert_eq!(tree.line(4), [4]);
        assert_eq!((tree.levels(1), tree.levels(2), tree.levels(4)), (3, 2, 1));
        assert_eq!(tree.fits(3, Some(1), 3), Err(Misfit::Itself));
        assert_eq!(tree.fits(1, Some(1), 3), Err(Misfit::Itself));
        assert_eq!(tree.fits(4, Some(1), 3), Ok(()));
    }

    #[test]
    fn a_parent_that_is_not_there_is_no_parent() {
        // 2 is under a page that is gone, and 3 under 2.
        let tree = tree_of(&[(2, Some(99)), (3, Some(2)), (4, None)]);

        assert_eq!(tree.parent(2), None);
        assert_eq!(tree.line(3), [3, 2]);
        assert_eq!(tree.existing(Some(99)), None);
        assert_eq!(tree.existing(Some(2)), Some(2));
        assert_eq!(tree.existing(None), None);
        // It is offered as any top page is, and takes pages under it.
        assert_eq!(offered(&tree, Some(4)), [2, 3]);
        assert!(tree.takes(&editor(), now(), Some(4), 2).is_ok());
        // A parent that is no page of the tree is refused.
        assert!(tree.takes(&editor(), now(), Some(4), 99).is_err());
    }

    #[test]
    fn a_loop_among_the_parents_ends_every_walk() {
        // Left by two moves at the same moment, or written by something else: 1 under 2, 2
        // under 3 and 3 under 1, with 4 under 3 and 5 beside them.
        let tree = tree_of(&[(1, Some(2)), (2, Some(3)), (3, Some(1)), (4, Some(3)), (5, None)]);

        assert_eq!(tree.line(1), [1, 2, 3]);
        assert_eq!(tree.line(4), [4, 3, 1, 2]);
        assert_eq!(tree.levels(1), 3);
        assert_eq!(tree.levels(5), 1);
        // The pages of the loop are offered as parents, and can each be moved out of it.
        assert_eq!(offered(&tree, Some(5)), [1, 2, 3, 4]);
        assert_eq!(offered(&tree, Some(1)), [5]);
        assert!(tree.takes(&editor(), now(), Some(1), 5).is_ok());
        assert!(tree.takes(&editor(), now(), Some(1), 3).is_err());
        // A page under itself, which only something else could have written.
        let alone = tree_of(&[(1, Some(1)), (2, None)]);
        assert_eq!((alone.line(1), alone.levels(1)), (vec![1], 1));
        assert_eq!(offered(&alone, Some(2)), [1]);
    }

    /// A chain of `length` pages, the first on top: 1 ─ 2 ─ 3 …
    fn chain(length: i64) -> Vec<(i64, Option<i64>)> {
        (1..=length).map(|id| (id, (id > 1).then_some(id - 1))).collect()
    }

    #[test]
    fn pages_go_ten_levels_deep_and_no_deeper() {
        let depth = i64::try_from(MAX_DEPTH).unwrap();
        // Ten pages one under the other, and two beside them: 100, and 200 with 201 under it.
        let mut pages = chain(depth);
        pages.extend([(100, None), (200, None), (201, Some(200))]);
        let tree = tree_of(&pages);

        assert_eq!(tree.line(depth).len(), MAX_DEPTH);
        assert_eq!(tree.levels(1), MAX_DEPTH);
        // A page with nothing under it goes under the ninth level and not under the tenth.
        assert_eq!(tree.fits(depth - 1, Some(100), 1), Ok(()));
        assert_eq!(tree.fits(depth, Some(100), 1), Err(Misfit::TooDeep));
        assert_eq!(tree.fits(depth, None, 1), Err(Misfit::TooDeep));
        // A page with one under it needs two levels.
        assert_eq!(tree.fits(depth - 2, Some(200), tree.levels(200)), Ok(()));
        assert_eq!(tree.fits(depth - 1, Some(200), tree.levels(200)), Err(Misfit::TooDeep));
        // The picker offers what the save takes.
        assert_eq!(offered(&tree, Some(100)).last(), Some(&201));
        assert!(!offered(&tree, Some(100)).contains(&depth));
        assert!(offered(&tree, Some(100)).contains(&(depth - 1)));
        assert!(!offered(&tree, Some(200)).contains(&(depth - 1)));
        let refused = tree.takes(&editor(), now(), Some(100), depth).unwrap_err();
        assert!(format!("{refused:?}").contains("levels deep"), "{refused:?}");
        // The whole chain can't go under anything, and its last page can go anywhere above.
        assert_eq!(tree.fits(100, Some(1), tree.levels(1)), Err(Misfit::TooDeep));
        assert_eq!(tree.fits(100, Some(depth), tree.levels(depth)), Ok(()));
    }

    #[test]
    fn a_chain_deeper_than_the_limit_is_walked_no_further_than_the_limit() {
        // Thirty levels, which only something else, or moves at the same moment, could leave.
        let tree = tree_of(&chain(30));

        assert_eq!(tree.line(30).len(), MAX_DEPTH + 1);
        assert_eq!(tree.levels(1), MAX_DEPTH + 1);
        // Nothing goes under a page that is already too deep.
        assert_eq!(tree.fits(30, None, 1), Err(Misfit::TooDeep));
        // A page near the bottom has few levels, and goes to a place that has room for them.
        assert_eq!(tree.levels(28), 3);
        assert_eq!(tree.fits(5, Some(28), 3), Ok(()));
    }

    /// The walks are in step with the number of pages, whatever shape the rows are in: the
    /// longest chain there can be, read against the order of its keys, was once walked a
    /// hundred million times for twenty thousand pages.
    #[test]
    fn a_walk_costs_no_more_for_the_worst_shape_of_tree() {
        let pages: Vec<(i64, Option<i64>)> = (1..=50_000_i64)
            .map(|id| (id, (id < 50_000).then_some(id + 1)))
            .collect();
        let tree = tree_of(&pages);
        let started = std::time::Instant::now();

        assert_eq!(tree.levels(50_000), MAX_DEPTH + 1);
        assert_eq!(tree.line(1).len(), MAX_DEPTH + 1);
        // The top page of the chain: every page is under it, and none is offered.
        assert!(offered(&tree, Some(50_000)).is_empty());
        // A page near the bottom is offered what has room for it.
        assert_eq!(offered(&tree, Some(1)).len(), MAX_DEPTH - 1);
        // Seconds would be a walk for each page; this is a fraction of one.
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn the_parents_offered_are_pages_the_person_is_shown_and_none_from_the_trash() {
        let tree = Tree::of(vec![
            node(1, None, "publish", 2),
            node(2, None, "draft", 2),
            node(3, None, "trash", 1),
            node(4, None, "draft", 1),
            node(5, None, "archived", 1),
        ]);
        let own_only = Editing {
            others: false,
            ..editor()
        };

        // An editor is shown every page, one under a status nobody knows included, as a draft.
        // The Trash is left out.
        assert_eq!(ids(tree.parents(&editor(), now(), None)), [1, 2, 4, 5]);
        // Someone who writes only their own is shown those and what is public.
        assert_eq!(ids(tree.parents(&own_only, now(), None)), [1, 4]);
        let options = parent_options(&tree, &own_only, now(), None, None);
        let shown = [
            ("1".to_owned(), "Page 1".to_owned()),
            ("4".to_owned(), "Page 4".to_owned()),
        ];
        assert_eq!(options, shown);
        // A page keeps the parent it has among its choices, whatever that parent is: one the
        // person isn't shown without its title, one in the Trash with it. Nobody else's page is
        // offered either.
        let under_hidden = parent_options(&tree, &own_only, now(), Some(4), Some(2));
        assert_eq!(
            under_hidden,
            [shown[0].clone(), ("2".to_owned(), HIDDEN_PARENT.to_owned())]
        );
        let under_trashed = parent_options(&tree, &own_only, now(), Some(4), Some(3));
        assert_eq!(under_trashed, [shown[0].clone(), ("3".to_owned(), "Page 3".to_owned())]);
        // A parent already among the choices is there once, and one that is no page adds nothing.
        assert_eq!(
            parent_options(&tree, &own_only, now(), Some(4), Some(1)),
            [shown[0].clone()]
        );
        assert_eq!(
            parent_options(&tree, &own_only, now(), Some(4), Some(99)),
            [shown[0].clone()]
        );
        assert!(tree.takes(&own_only, now(), None, 2).is_err());
        assert!(tree.takes(&own_only, now(), None, 3).is_err());
        assert!(tree.takes(&own_only, now(), None, 4).is_ok());
    }

    #[test]
    fn a_title_holds_a_character_that_shows() {
        let titled = |title: &str| titled(&Values::from([(TITLE.to_owned(), title.to_owned())]));

        for title in ["A", "é", "٧", "!!!", "🎉", " a ", "\u{200B}x", "日本", "$", "+", "½"] {
            assert!(titled(title).is_ok(), "{title:?}");
        }
        // Separators, controls, format characters, marks alone, and what is nobody's character.
        for nothing in [
            "",
            " ",
            "\t\n",
            "\u{A0}",
            "\u{2028}\u{2029}",
            "\u{3000}",
            "\u{200B}",
            "\u{200B}\u{200D}\u{FEFF}",
            "\u{AD}",
            "\u{202E}",
            "\u{2060}",
            "\u{1D173}",
            "\u{E0001}",
            "\u{0}",
            "\u{301}",
            "\u{17B4}",
            "\u{E000}",
            "\u{FFFF}",
            "\u{378}",
        ] {
            assert!(titled(nothing).is_err(), "{nothing:?}");
        }
        // The rule is Unicode's filing, and says nothing of what is drawn: these draw as nothing
        // and are filed as letters and symbols, so a title of them is taken. No list holds them.
        for filed_as_written in ["\u{3164}", "\u{115F}", "\u{2800}", "\u{1D159}", "\u{FFFC}"] {
            assert!(titled(filed_as_written).is_ok(), "{filed_as_written:?}");
        }
    }

    /// Every character there is, by its group: the four groups that are written pass, and no
    /// character of another group does. Nothing else decides.
    #[test]
    fn a_title_is_judged_by_unicodes_groups_and_nothing_else() {
        for character in (0..=0x0010_FFFF_u32).filter_map(char::from_u32) {
            let group = character.general_category_group();
            let wanted = matches!(
                group,
                GeneralCategoryGroup::Letter
                    | GeneralCategoryGroup::Number
                    | GeneralCategoryGroup::Punctuation
                    | GeneralCategoryGroup::Symbol
            );
            let title = Values::from([(TITLE.to_owned(), format!(" {character}\u{200B}"))]);
            assert_eq!(
                titled(&title).is_ok(),
                wanted,
                "U+{:04X} {group:?}",
                u32::from(character)
            );
        }
    }
}

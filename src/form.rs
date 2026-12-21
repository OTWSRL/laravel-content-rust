//! The add and edit screens of a post or a page, and the saves behind them.
//!
//! A save reads everything that decides it again, inside its transaction and once it holds the
//! entry's row: who is asking and what they hold now, what the entry is now, and whether it is
//! still what the form showed. What the request carried when it arrived, and what the admin
//! checked before calling in here, decide nothing by themselves.

use std::collections::BTreeSet;
use std::sync::Arc;

use laravel::db::{self, Condition};
use laravel::model::{create, update};
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, Field, Invalid, Values, fingerprint, seen, shown};

use crate::actor::{self, Actor, Entered};
use crate::entry::{Entry, Kind, Status, TABLE, of_kind, status_known};
use crate::rules::{Editing, Standing, date_after_save};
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

/// What stands in the Author field for an author who is gone, or isn't the admin's to show.
const NO_AUTHOR: &str = "—";

/// The entry an id in an address names, when the id is a key's own spelling: `7`, never ` 7`,
/// `07` or `+7`. Anything else names nothing, so no database is left to read it its own way.
pub(crate) fn entry_id(id: &str) -> Option<i64> {
    let key: i64 = id.parse().ok()?;

    (key > 0 && key.to_string() == id).then_some(key)
}

/// The entry `id`, when it is one of `kind` in a status there is. A page's id names nothing on
/// the Posts screen, and a row that something else wrote under a status of its own is nobody's
/// to open.
fn one_entry(kind: Kind, id: i64) -> Condition {
    Entry::id.eq(id) & of_kind(kind) & status_known()
}

/// The entry `id` of `kind`, read once for a request however many parts of a form ask. It is
/// what the form is drawn from. A save reads the entry again, behind its lock.
#[laravel::once]
async fn loaded(kind: Kind, id: i64) -> laravel::Result<Option<Arc<Entry>>> {
    let entry = Entry::query().filter(one_entry(kind, id)).first().await?;

    Ok(entry.map(Arc::new))
}

/// One page of the tree of pages: what the parent picker and its check need of each, and
/// nothing of its body.
#[derive(db::FromRow)]
struct Node {
    id: i64,
    parent_id: Option<i64>,
    title: String,
    status: String,
    trashed_status: Option<String>,
    author_id: i64,
    published_at: Timestamp,
}

impl Node {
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
}

/// Every entry of one kind with its parent: the tree a parent is chosen from.
struct Tree(Vec<Node>);

impl Tree {
    /// Reads the tree. With `hold`, every row of it is held until the transaction ends, in the
    /// order of the keys: two saves that each move a page under the other then come one after
    /// the other, and the second sees what the first did.
    async fn read(kind: Kind, hold: bool) -> laravel::Result<Self> {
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
            .order_by(Entry::id.asc());
        let nodes = if hold { nodes.lock_for_update() } else { nodes };

        Ok(Self(nodes.get().await?))
    }

    /// `id` and everything under it. A loop among the parents, which only something outside
    /// this package could have written, ends the walk where it closes.
    fn with_descendants(&self, id: i64) -> BTreeSet<i64> {
        let mut found = BTreeSet::from([id]);
        let mut grew = true;
        while grew {
            grew = false;
            for node in &self.0 {
                if node.parent_id.is_some_and(|parent| found.contains(&parent)) && found.insert(node.id) {
                    grew = true;
                }
            }
        }

        found
    }

    /// The pages `editing` may put the entry `moved` under (`None` for a new one): pages they
    /// are shown, that aren't in the Trash, and that aren't the entry itself or under it.
    fn parents(&self, editing: &Editing, now: Timestamp, moved: Option<i64>) -> Vec<&Node> {
        let below = moved.map(|id| self.with_descendants(id)).unwrap_or_default();

        self.0
            .iter()
            .filter(|node| !below.contains(&node.id))
            .filter(|node| {
                node.standing()
                    .is_some_and(|standing| !standing.in_trash() && editing.sees(&standing, now))
            })
            .collect()
    }
}

/// The tree of pages as it stands, read once for a request however many parts of a form ask:
/// the parent picker, and the check of a new page's parent. A save that moves a page reads the
/// tree again, and holds it.
#[laravel::once]
async fn tree_as_it_stands(kind: Kind) -> laravel::Result<Arc<Tree>> {
    Ok(Arc::new(Tree::read(kind, false).await?))
}

/// The parent picker's choices, by title.
fn parent_options(tree: &Tree, editing: &Editing, now: Timestamp, moved: Option<i64>) -> Vec<(String, String)> {
    let mut parents = tree.parents(editing, now, moved);
    parents.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));

    parents
        .into_iter()
        .map(|node| (node.id.to_string(), node.title.clone()))
        .collect()
}

/// The form's fields for someone who holds `editing`, for an entry that is `current` now
/// (`None` on the add screen). The same fields are built again by the save, for what the form
/// showed: so they depend on nothing but what is given here.
fn form_fields(kind: Kind, editing: &Editing, current: Option<Status>, parents: Vec<(String, String)>) -> Vec<Field> {
    let config = laravel::config::config();
    let zone = &config.section::<crate::ContentConfig>().timezone;
    let statuses = editing
        .statuses(current)
        .into_iter()
        .map(|status| (status.name(), status.label()));
    let date = Field::date_time(DATE, "Publish on");
    let date = if editing.sets_date() {
        date.help(format!(
            "In the time zone {zone}. Left as it is, the entry is published when you publish it. A later time \
             schedules it: it is published then, by itself."
        ))
    } else {
        date.disabled().help("Chosen by whoever publishes the entry.")
    };
    let mut fields = vec![
        Field::text(TITLE, "Title").required(),
        Field::text(SLUG, "Slug").max(slug::MAX).help(
            "The entry's name in its address: lowercase letters, digits and hyphens. Leave it empty to make it \
             from the title.",
        ),
        Field::rich_text(BODY, "Body").max(MAX_BODY),
        Field::textarea(EXCERPT, "Excerpt"),
        Field::select(STATUS, "Status", statuses)
            .required()
            .initial(Status::Draft.name()),
        date,
    ];
    if kind == Kind::Page {
        fields.push(Field::select(PARENT, "Parent", parents));
        fields.push(
            Field::text(ORDER, "Order")
                .max(11)
                .initial("0")
                .help("Pages with a lower number come first."),
        );
    }
    fields.push(Field::text(AUTHOR, "Author").disabled());

    fields
}

/// What the form shows of an entry.
fn values_of(entry: &Entry, author: Option<&str>, zone: &Zone) -> Values {
    let mut values = Values::from([
        (TITLE.to_owned(), entry.title.clone()),
        (SLUG.to_owned(), entry.slug.clone()),
        (BODY.to_owned(), entry.body.clone()),
        (EXCERPT.to_owned(), entry.excerpt.clone()),
        (STATUS.to_owned(), entry.status.name().to_owned()),
        (DATE.to_owned(), zone.typed(entry.published_at)),
        (AUTHOR.to_owned(), author.unwrap_or(NO_AUTHOR).to_owned()),
    ]);
    if entry.kind == Kind::Page {
        let parent = entry.parent_id.map(|id| id.to_string()).unwrap_or_default();
        values.insert(PARENT.to_owned(), parent);
        values.insert(ORDER.to_owned(), entry.menu_order.to_string());
    }

    values
}

async fn author_of<U: AdminUser>(entry: &Entry) -> laravel::Result<Option<String>> {
    Ok(actor::names::<U>(&[entry.author_id]).await?.remove(&entry.author_id))
}

/// The fields of the add screen (`id` is `None`) or of an entry's edit screen.
pub(crate) async fn fields<U: AdminUser>(
    kind: Kind,
    request: &Request,
    id: Option<&str>,
) -> laravel::Result<Vec<Field>> {
    let editing = Actor::of(request)?.editing(kind).await?;
    let entry = match id.and_then(entry_id) {
        Some(id) => loaded(kind, id).await?,
        None => None,
    };
    let parents = if kind == Kind::Page {
        let tree = tree_as_it_stands(kind).await?;
        parent_options(
            &tree,
            &editing,
            laravel::now().timestamp(),
            entry.as_ref().map(|entry| entry.id),
        )
    } else {
        Vec::new()
    };
    let mut fields = form_fields(kind, &editing, entry.as_ref().map(|entry| entry.status), parents);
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
    let Some(entry) = loaded(kind, id).await? else {
        return Ok(None);
    };
    let standing = entry.standing();
    if !editing.sees(&standing, laravel::now().timestamp()) {
        return Ok(None);
    }
    if !editing.may_edit(&standing) {
        laravel::abort!(403);
    }
    if standing.in_trash() {
        return Ok(None);
    }
    let author = author_of::<U>(&entry).await?;

    Ok(Some(values_of(&entry, author.as_deref(), &Zone::of_application())))
}

fn value<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map(String::as_str).unwrap_or_default()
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

    zone.moment(typed)
        .map(Some)
        .ok_or_else(|| Invalid::field(DATE, "Enter a date and a time for Publish on."))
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

/// The slug the entry is saved under: the one it has when the form left it alone, and
/// otherwise one made from what was typed, or from the title, that no other entry of the kind
/// has. One query says which of the candidates are taken, however many entries share a title.
///
/// Two saves at once may still choose the same slug. The table's unique index refuses the
/// second, and [`slug_taken`] says so to the person.
async fn free_slug(kind: Kind, current: Option<&Entry>, values: &Values, now: Timestamp) -> laravel::Result<String> {
    let typed = value(values, SLUG);
    if let Some(entry) = current
        && typed == entry.slug
    {
        return Ok(entry.slug.clone());
    }
    let text = if typed.is_empty() { value(values, TITLE) } else { typed };
    // Asked as the table's unique index asks: on MySQL and MariaDB that takes in a row whose
    // kind is spelled in capitals, and a slug that only such a row has is taken all the same.
    let mut others = db::table(TABLE).filter(Entry::kind.eq(kind));
    if let Some(entry) = current {
        others = others.filter(Entry::id.ne(entry.id));
    }
    let base = slug::made_from(text, kind.name(), others.clone()).await?;
    let taken: Vec<String> = others
        .filter(Entry::slug.is_in(slug::candidates(&base)))
        .pluck("slug")
        .await?;
    // MySQL and MariaDB hand back a slug that something else stored in capitals as a match.
    let taken: Vec<String> = taken.into_iter().map(|slug| slug.to_ascii_lowercase()).collect();

    Ok(slug::first_free(&base, &taken, &last_resort(now)))
}

/// A page's parent and its place among its siblings, as the form asks for them.
///
/// `tree` is the tree of pages, read when the parent is to change. Without it, the parent
/// stays what `current` has.
fn place(
    kind: Kind,
    editing: &Editing,
    current: Option<&Entry>,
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
    let stored = current.and_then(|entry| entry.parent_id);
    let asked = asked_parent(values);
    if asked == Ok(stored) {
        return Ok((stored, order));
    }
    let refused = || Invalid::field(PARENT, "Choose one of the options for Parent.");
    let parent = match (asked.map_err(|()| refused())?, tree) {
        (None, _) => None,
        (Some(parent), Some(tree)) => {
            let moved = current.map(|entry| entry.id);
            let offered = tree.parents(editing, now, moved).iter().any(|node| node.id == parent);
            if !offered {
                return Err(refused());
            }
            Some(parent)
        }
        (Some(_), None) => return Err(refused()),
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

/// A failed write, as a message beside the slug when another save took it in the same moment.
fn slug_taken<T>(result: laravel::Result<Result<T, Invalid>>) -> laravel::Result<Result<T, Invalid>> {
    match result {
        Err(error) if db::is_unique_violation(&error) => Ok(Err(Invalid::field(
            SLUG,
            "Another entry took that slug at the same moment. Save again, or type another.",
        ))),
        other => other,
    }
}

/// Adds an entry, inside a transaction.
async fn add<U: AdminUser>(kind: Kind, entered: &Entered, values: &Values) -> laravel::Result<Result<Entry, Invalid>> {
    let actor = actor::now::<U>(entered).await?;
    let editing = actor.editing(kind).await?;
    if !editing.own {
        laravel::abort!(403);
    }
    let asked = asked_status(values)?;
    if !editing.may_set(None, asked) {
        laravel::abort!(403);
    }
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let chosen = match chosen_date(&editing, &zone, values, None) {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let date = date_after_save(now, None, chosen, false, asked == Status::Publish);
    // A new page is nobody's parent yet, so the tree is read and not held.
    let tree = match (kind, asked_parent(values)) {
        (Kind::Page, Ok(Some(_))) => Some(tree_as_it_stands(kind).await?),
        _ => None,
    };
    let (parent_id, menu_order) = match place(kind, &editing, None, tree.as_deref(), values, now) {
        Ok(place) => place,
        Err(invalid) => return Ok(Err(invalid)),
    };
    let slug = free_slug(kind, None, values, now).await?;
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
        let added = slug_taken(db::transaction(async |_| add::<U>(kind, &entered, &values).await).await)?;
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
async fn save<U: AdminUser>(
    kind: Kind,
    id: i64,
    entered: &Entered,
    values: &Values,
    drawn: Option<&str>,
) -> laravel::Result<Saved> {
    // A save that moves a page holds the whole tree of pages first, so that two such saves
    // can't each put a page under the other. Whether this one moves a page is read before any
    // lock is taken; if that reading turns out old, the save is refused as any old form is.
    let moves = match (kind, asked_parent(values)) {
        (Kind::Page, Ok(asked)) => loaded(kind, id).await?.is_some_and(|entry| entry.parent_id != asked),
        _ => false,
    };
    let tree = if moves {
        Some(Tree::read(kind, true).await?)
    } else {
        None
    };
    let entry = Entry::query()
        .filter(one_entry(kind, id))
        .lock_for_update()
        .first()
        .await?;
    let Some(mut entry) = entry else {
        return Ok(Saved::Gone);
    };
    // Who is asking, read again now that the entry is held.
    let actor = actor::now::<U>(entered).await?;
    let editing = actor.editing(kind).await?;
    let (zone, now) = (Zone::of_application(), laravel::now().timestamp());
    let standing = entry.standing();
    if !editing.sees(&standing, now) {
        return Ok(Saved::Gone);
    }
    if !editing.may_edit(&standing) {
        laravel::abort!(403);
    }
    if standing.in_trash() {
        return Ok(Saved::Gone);
    }
    // The form was drawn from the entry as it was then. Saved as drawn, it would put back what
    // someone else has since changed.
    if let Some(drawn) = drawn {
        let author = author_of::<U>(&entry).await?;
        let fields = form_fields(kind, &editing, Some(entry.status), Vec::new());
        if drawn != fingerprint(&shown(&fields, &values_of(&entry, author.as_deref(), &zone))) {
            return Ok(Saved::Refused(Invalid::stale()));
        }
    }
    let asked = asked_status(values)?;
    if !editing.may_set(Some(entry.status), asked) {
        laravel::abort!(403);
    }
    let chosen = match chosen_date(&editing, &zone, values, Some(entry.published_at)) {
        Ok(chosen) => chosen,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let was_published = entry.status == Status::Publish;
    let date = date_after_save(
        now,
        Some(entry.published_at),
        chosen,
        was_published,
        asked == Status::Publish,
    );
    // The page is to move, and the tree isn't held: the reading that said it stays was old.
    if tree.is_none() && matches!(asked_parent(values), Ok(asked) if kind == Kind::Page && asked != entry.parent_id) {
        return Ok(Saved::Refused(Invalid::stale()));
    }
    let (parent_id, menu_order) = match place(kind, &editing, Some(&entry), tree.as_ref(), values, now) {
        Ok(place) => place,
        Err(invalid) => return Ok(Saved::Refused(invalid)),
    };
    let slug = free_slug(kind, Some(&entry), values, now).await?;
    update!(entry {
        title: value(values, TITLE),
        slug: slug,
        body: value(values, BODY),
        excerpt: value(values, EXCERPT),
        status: asked,
        parent_id: parent_id,
        menu_order: menu_order,
        published_at: date,
    })
    .await?;

    Ok(Saved::Done {
        actor: actor.id,
        entry: entry.id,
        status: entry.status,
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
    let (values, drawn) = (values.clone(), seen(request).map(str::to_owned));

    let saved = actor::to_the_end(async move {
        let saved = db::transaction(async |_| {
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
            parent_id,
            title: format!("Page {id}"),
            status: status.to_owned(),
            trashed_status: None,
            author_id,
            published_at: Timestamp::from_second(100).unwrap(),
        }
    }

    fn editor() -> Editing {
        Editing {
            me: 1,
            own: true,
            others: true,
            published: true,
            publish: true,
        }
    }

    fn ids(nodes: Vec<&Node>) -> Vec<i64> {
        nodes.into_iter().map(|node| node.id).collect()
    }

    #[test]
    fn a_page_goes_under_any_page_but_itself_and_what_is_under_it() {
        // 1 ─ 2 ─ 3, and 4 beside them.
        let tree = Tree(vec![
            node(1, None, "publish", 1),
            node(2, Some(1), "draft", 1),
            node(3, Some(2), "draft", 1),
            node(4, None, "draft", 1),
        ]);
        let now = Timestamp::from_second(200).unwrap();

        assert_eq!(ids(tree.parents(&editor(), now, None)), [1, 2, 3, 4]);
        assert_eq!(ids(tree.parents(&editor(), now, Some(1))), [4]);
        assert_eq!(ids(tree.parents(&editor(), now, Some(2))), [1, 4]);
        assert_eq!(ids(tree.parents(&editor(), now, Some(4))), [1, 2, 3]);
        assert_eq!(tree.with_descendants(1), BTreeSet::from([1, 2, 3]));
        assert_eq!(tree.with_descendants(9), BTreeSet::from([9]));
    }

    #[test]
    fn a_loop_among_the_parents_ends_the_walk() {
        // Written by something else: 1 under 2 and 2 under 1.
        let tree = Tree(vec![
            node(1, Some(2), "draft", 1),
            node(2, Some(1), "draft", 1),
            node(3, None, "draft", 1),
        ]);

        assert_eq!(tree.with_descendants(1), BTreeSet::from([1, 2]));
        assert_eq!(
            ids(tree.parents(&editor(), Timestamp::from_second(200).unwrap(), Some(1))),
            [3]
        );
    }

    #[test]
    fn the_parents_offered_are_pages_the_person_is_shown_and_none_from_the_trash() {
        let tree = Tree(vec![
            node(1, None, "publish", 2),
            node(2, None, "draft", 2),
            node(3, None, "trash", 1),
            node(4, None, "draft", 1),
            node(5, None, "archived", 1),
        ]);
        let now = Timestamp::from_second(200).unwrap();
        let own_only = Editing {
            others: false,
            ..editor()
        };

        // An editor is shown every page; the Trash and a status nobody knows are left out.
        assert_eq!(ids(tree.parents(&editor(), now, None)), [1, 2, 4]);
        // Someone who writes only their own is shown those and what is public.
        assert_eq!(ids(tree.parents(&own_only, now, None)), [1, 4]);
        let options = parent_options(&tree, &own_only, now, None);
        assert_eq!(
            options,
            [
                ("1".to_owned(), "Page 1".to_owned()),
                ("4".to_owned(), "Page 4".to_owned())
            ]
        );
    }
}

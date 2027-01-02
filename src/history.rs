//! What an entry said before, and what somebody typed into its form and hasn't saved.
//!
//! A save that changes the title, the text or the excerpt first copies what the entry held into
//! `content_revisions` ([`keep_what_was`]). What is typed is kept once a minute in `content_autosaves`, one row for
//! each person and entry ([`autosave`]), and nothing of the entry changes by it.
//!
//! Everything here is asked for by an entry's key, and answers for the person asking as the entry's form does
//! ([`form::opened`]): whoever may not edit the entry now is shown nothing of what it said.

use std::collections::BTreeSet;

use laravel::db::{self, Builder, Condition, Driver, Transaction, col};
use laravel::event::Event;
use laravel::model::Deleted;
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::{AdminUser, Autosaved, Invalid, KeptBeside, Values, Version, Versions, Which, stored_as_written};
use sha2::{Digest, Sha256};

use crate::actor::{self, Actor, Entered};
use crate::bulk::holds_what_it_passes;
use crate::entry::{Entry, Kind, Loose, TABLE, driver};
use crate::form::{self, BODY, BODY_LABEL, EXCERPT, Stored, TITLE, entry_id, value};
use crate::prune::Limit;
use crate::registry::Type;
use crate::when::Zone;

/// The table of earlier versions.
pub(crate) const REVISIONS: &str = "content_revisions";
/// The table of forms that were kept and not saved.
pub(crate) const AUTOSAVES: &str = "content_autosaves";

/// How far the revisions of an entry are counted, for one of which every version is kept.
const COUNTED: u64 = 10_000;

/// The three texts of an entry that have a history, in short: the first eight bytes of their SHA-256. Each goes in
/// behind its length, so that no text is taken for another that is divided elsewhere.
pub(crate) fn mark_of(title: &str, body: &str, excerpt: &str) -> i64 {
    let mut hash = Sha256::new();
    for text in [title, body, excerpt] {
        hash.update((text.len() as u64).to_be_bytes());
        hash.update(text);
    }
    let mut first = [0; 8];
    first.copy_from_slice(&hash.finalize()[..8]);

    i64::from_be_bytes(first)
}

/// Who wrote the words an entry has, and when, and the columns of its row that say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Written {
    /// Nothing where it isn't known.
    pub(crate) by: Option<i64>,
    pub(crate) at: Option<Timestamp>,
    pub(crate) mark: i64,
    columns: (Option<&'static str>, &'static str),
}

impl Written {
    /// What the row `entry` says of its words.
    ///
    /// A save notes who wrote them, with their mark. Where there is no note the entry has never been saved through
    /// its form since there are any: while nothing else has changed it either, its words are the ones it was added with, by
    /// its author. Where that was somebody else, since they added it for its author or were deleted and it was given away,
    /// it is noted who, without a mark. Where the mark isn't theirs, something other than a form has written them since, and what is
    /// known is when the row was last changed.
    pub(crate) fn of(entry: &Stored) -> Self {
        let mark = mark_of(&entry.title.0, &entry.body.0, &entry.excerpt.0);
        let untouched = entry.created_at.0.is_some() && entry.created_at.0 == entry.updated_at.0;
        let (by, at, columns) = match entry.written_mark.0 {
            Some(noted) if noted == mark => (
                entry.written_by.0,
                entry.written_at.0,
                (Some("written_by"), "written_at"),
            ),
            None if untouched => (
                Some(entry.written_by.0.unwrap_or(entry.author_id.0)),
                entry.created_at.0,
                (
                    Some(entry.written_by.0.map_or("author_id", |_| "written_by")),
                    "created_at",
                ),
            ),
            _ => (None, entry.updated_at.0, (None, "updated_at")),
        };

        Self { by, at, mark, columns }
    }

    /// The words `actor` writes now.
    pub(crate) fn now(actor: i64, now: Timestamp, (title, body, excerpt): (&str, &str, &str)) -> Self {
        Self {
            by: Some(actor),
            at: Some(now),
            mark: mark_of(title, body, excerpt),
            columns: (None, "updated_at"),
        }
    }
}

/// Copies the words the entry `id` has now, which are `was`, into its history. For a save that is about to change
/// them, inside its transaction and with the entry's row held: one statement, in which the texts don't leave the
/// database.
pub(crate) async fn keep_what_was(id: i64, was: &Written) -> laravel::Result<()> {
    let whole = match driver() {
        Some(Driver::MySql | Driver::MariaDb) => "signed",
        _ => "bigint",
    };
    let (by, at) = was.columns;
    let by = match (by, whole) {
        (Some(by), _) => db::Selection::from(by),
        (None, "signed") => db::raw!("cast(null as signed)").alias("written_by"),
        (None, _) => db::raw!("cast(null as bigint)").alias("written_by"),
    };
    let mark = was.mark;
    let mark = if whole == "signed" {
        db::raw!("cast({mark} as signed)")
    } else {
        db::raw!("cast({mark} as bigint)")
    };
    let held = db::table(TABLE)
        .filter(col("id").eq(id))
        .select(["id", "title", "body", "excerpt"])
        .add_select([by, at.into(), mark.alias("written_mark")]);
    db::table(REVISIONS)
        .insert_using(
            [
                "entry_id",
                "title",
                "body",
                "excerpt",
                "written_by",
                "written_at",
                "written_mark",
            ],
            held,
        )
        .await?;

    Ok(())
}

/// Keeps what `entry` says now among its earlier versions, as a save in the admin does before it changes the words of one.
/// It is for a program that writes over what a person may have written: whoever misses a line of theirs finds it under
/// "Revisions".
///
/// ```ignore
/// db::transaction(async |_| {
///     let mut guide = Entry::query().filter(Entry::id.eq(id)).lock_for_update().first_or_fail().await?;
///     keep_version(&guide).await?;
///     update!(guide { body: text }).await
/// })
/// .await?;
/// ```
///
/// It is what the database holds at that moment, so it comes before the change and inside its transaction. Where
/// `CONTENT_REVISIONS` is `none` nothing is kept, and what an entry has beyond that setting goes with its next save in
/// the admin, or by `content:prune-revisions`.
///
/// # Errors
///
/// Returns the database's error when a statement fails.
pub async fn keep_version(entry: &Entry) -> laravel::Result<()> {
    if Limit::of_application() == Limit::Newest(0) {
        return Ok(());
    }
    let held: Option<Stored> = form::stored(entry.kind, entry.id).first().await?;
    match held {
        Some(held) => keep_what_was(held.id, &Written::of(&held)).await,
        None => Ok(()),
    }
}

/// The key of the autosave that `user` has of the entry `id`.
pub(crate) fn key_of(id: i64, user: i64) -> String {
    format!("{id}-{user}")
}

/// The autosave that `user` has of the entry `id`.
fn own(id: i64, user: i64) -> Condition {
    col("id").eq(key_of(id, user))
}

#[derive(db::FromRow)]
struct Beside {
    revisions: i64,
    mark: Option<String>,
    saved_at: Loose<Option<Timestamp>>,
    written_mark: Loose<Option<i64>>,
}

/// Whether an autosave of `saved_at`, with words of this mark, is news to somebody who opens the entry with the words
/// `now`: it is newer than those, and doesn't say the same. One can come to say the same after it was kept, when it
/// arrives beside the save of its own window.
fn is_news(now: &Written, saved_at: Option<Timestamp>, mark: Option<i64>) -> bool {
    saved_at.is_some_and(|saved| Some(saved) > now.at) && mark != Some(now.mark)
}

/// What there is beside the entry `id` for its form: one statement.
pub(crate) async fn kept(kind: Kind, request: &Request, id: &str) -> laravel::Result<KeptBeside> {
    let Some(entry) = form::opened(kind, request, id).await? else {
        return Ok(KeptBeside::default());
    };
    let (id, own) = (entry.id, key_of(entry.id, Actor::of(request)?.id));
    // What is beyond the setting is deleted a moment after a save, and is counted by nobody until then.
    let most = i64::try_from(Limit::of_application().most().unwrap_or(COUNTED).min(COUNTED))?;
    let beside: Option<Beside> = db::table(db::raw!(
        "(select count(*) as revisions from (\
             select id from content_revisions where entry_id = {id} limit {most}\
         ) counted) beside \
         left join content_autosaves on content_autosaves.id = {own}"
    ))
    .select(["revisions", "mark", "saved_at", "written_mark"])
    .first()
    .await?;
    let Some(beside) = beside else {
        return Ok(KeptBeside::default());
    };
    let news = beside.mark.is_some() && is_news(&Written::of(&entry), beside.saved_at.0, beside.written_mark.0);

    Ok(KeptBeside::revisions(u64::try_from(beside.revisions)?).with_autosave(beside.mark.filter(|_| news)))
}

/// An earlier version as the list of them is read: without its words.
#[derive(db::FromRow)]
struct Listed {
    id: i64,
    entry_id: i64,
    written_by: Loose<Option<i64>>,
    written_at: Loose<Option<Timestamp>>,
}

/// An autosave without its words.
#[derive(db::FromRow)]
struct Kept {
    entry_id: i64,
    user_id: i64,
    saved_at: Loose<Option<Timestamp>>,
    written_mark: Loose<Option<i64>>,
    mark: String,
}

fn dated(version: Version, at: Option<Timestamp>) -> Version {
    match at {
        Some(at) => version.at(Zone::of_application().local(at)),
        None => version,
    }
}

impl Listed {
    fn version(&self) -> Version {
        dated(Version::revision(self.id, self.entry_id), self.written_at.0)
    }
}

impl Kept {
    fn version(&self) -> Version {
        dated(
            Version::autosave(self.entry_id, self.user_id, &self.mark),
            self.saved_at.0,
        )
    }
}

/// The versions of the entry `id`, the newest first and without their words: three statements.
pub(crate) async fn versions<U: AdminUser>(
    kind: Kind,
    request: &Request,
    id: &str,
    older_than: Option<&str>,
    limit: usize,
) -> laravel::Result<Versions> {
    let Some(entry) = form::opened(kind, request, id).await? else {
        laravel::abort!(404);
    };
    let me = Actor::of(request)?.id;
    let earlier = db::table(REVISIONS).filter(col("entry_id").eq(entry.id));
    let limit = u64::try_from(limit)?;
    let most = Limit::of_application().most().unwrap_or(u64::MAX);
    let earlier: Vec<Listed> = match older_than.map(entry_id) {
        None if most > 0 => listed(earlier, most.min(limit)).await?,
        // There are older ones than the first screen's where the setting keeps as many as that.
        Some(Some(older)) if most >= limit => listed(earlier.filter(col("id").lt(older)), limit).await?,
        // An id no version has, or more than the setting keeps.
        _ => Vec::new(),
    };
    let autosave: Option<Kept> = db::table(AUTOSAVES)
        .filter(own(entry.id, me))
        .select(["entry_id", "user_id", "saved_at", "written_mark", "mark"])
        .first()
        .await?;
    let now = Written::of(&entry);
    let autosave = autosave.filter(|kept| kept.written_mark.0 != Some(now.mark));
    let mut people: BTreeSet<i64> = earlier.iter().filter_map(|version| version.written_by.0).collect();
    people.extend(now.by);
    people.extend(autosave.as_ref().map(|kept| kept.user_id));
    let names = actor::names::<U>(&people.into_iter().collect::<Vec<_>>()).await?;
    let name = |by: Option<i64>| by.and_then(|by| names.get(&by).cloned());
    let at = now.at.unwrap_or_default();

    Ok(Versions::current(name(now.by), Zone::of_application().local(at))
        .autosave(autosave.map(|kept| kept.version().by(name(Some(kept.user_id)))))
        .earlier(
            earlier
                .iter()
                .map(|version| version.version().by(name(version.written_by.0)))
                .collect(),
        ))
}

async fn listed(revisions: Builder, limit: u64) -> laravel::Result<Vec<Listed>> {
    revisions
        .select(["id", "entry_id", "written_by", "written_at"])
        .order_by(col("id").desc())
        .limit(limit)
        .get()
        .await
}

/// An earlier version with its words.
#[derive(db::FromRow)]
struct Earlier {
    id: i64,
    entry_id: i64,
    written_at: Loose<Option<Timestamp>>,
    written_mark: Loose<Option<i64>>,
    title: Loose<String>,
    body: Loose<String>,
    excerpt: Loose<String>,
}

/// An autosave with its words.
#[derive(db::FromRow)]
struct Typed {
    entry_id: i64,
    user_id: i64,
    saved_at: Loose<Option<Timestamp>>,
    written_mark: Loose<Option<i64>>,
    mark: String,
    title: Loose<String>,
    body: Loose<String>,
    excerpt: Loose<String>,
}

/// The words of a row of `table` as they were kept there under `mark`, or nobody is shown them and nobody restores
/// them. A table whose columns somebody changed can hold less than was written into it, and a text that is cut inside a
/// tag leaves it open.
fn as_kept(
    (table, mark): (&str, Option<i64>),
    (Loose(title), Loose(body), Loose(excerpt)): (Loose<String>, Loose<String>, Loose<String>),
) -> laravel::Result<Values> {
    if mark != Some(mark_of(&title, &body, &excerpt)) {
        return Err(laravel::Error::msg(format!(
            "the words of a row of {table} are not the ones that were kept there"
        )));
    }

    Ok(Values::from([
        (TITLE.to_owned(), title),
        (BODY.to_owned(), body),
        (EXCERPT.to_owned(), excerpt),
    ]))
}

/// One version of the entry `id` with its words: one statement.
pub(crate) async fn version(
    kind: Kind,
    request: &Request,
    id: &str,
    which: Which<'_>,
) -> laravel::Result<Option<Version>> {
    let Some(entry) = form::opened(kind, request, id).await? else {
        return Ok(None);
    };
    let revision = match which {
        Which::Autosave => {
            let typed: Option<Typed> = db::table(AUTOSAVES)
                .filter(own(entry.id, Actor::of(request)?.id))
                .select([
                    "entry_id",
                    "user_id",
                    "saved_at",
                    "written_mark",
                    "mark",
                    "title",
                    "body",
                    "excerpt",
                ])
                .first()
                .await?;
            let Some(typed) = typed else {
                return Ok(None);
            };
            let version = Version::autosave(typed.entry_id, typed.user_id, typed.mark);
            let words = as_kept(
                (AUTOSAVES, typed.written_mark.0),
                (typed.title, typed.body, typed.excerpt),
            )?;

            return Ok(Some(dated(version, typed.saved_at.0).values(words)));
        }
        Which::Revision(asked) => entry_id(asked),
    };
    let Some(revision) = revision else {
        return Ok(None);
    };
    // This version, of this entry, in one condition: its key alone names a version of any entry there is.
    let found: Option<Earlier> = db::table(REVISIONS)
        .filter(col("id").eq(revision) & col("entry_id").eq(entry.id))
        .select([
            "id",
            "entry_id",
            "written_at",
            "written_mark",
            "title",
            "body",
            "excerpt",
        ])
        .first()
        .await?;
    let Some(found) = found else {
        return Ok(None);
    };
    let version = dated(Version::revision(found.id, found.entry_id), found.written_at.0);
    let words = as_kept(
        (REVISIONS, found.written_mark.0),
        (found.title, found.body, found.excerpt),
    )?;

    Ok(Some(version.values(words)))
}

/// Keeps what somebody typed into the form of the entry `id` beside it, for them, or what they typed into the form
/// that adds one as a draft.
pub(crate) async fn autosave<U: AdminUser>(
    of: &Type,
    request: &Request,
    id: Option<&str>,
    values: &Values,
) -> laravel::Result<Option<Result<Autosaved, Invalid>>> {
    let Some(id) = id else {
        let added = form::start::<U>(of, request, values).await?;
        return Ok(Some(added.map(Autosaved::added)));
    };
    let kind = of.kind;
    // Asked before anything is held, as a save asks it: whoever may not edit the entry holds nothing of it.
    let Some(entry) = form::opened(kind, request, id).await? else {
        return Ok(None);
    };
    let entered = actor::entered(request, Some(BODY)).await?;
    let (id, values) = (entry.id, values.clone());
    let kept = actor::to_the_end(async move {
        // Made here, where nothing is held.
        let (title, body, excerpt) = words_of(&values);
        let written = mark_of(title, body, excerpt);
        let kept = actor::change_of_what_is_typed::<U, _, _>(&entered, kind, async |tx, actor| {
            Box::pin(keep(tx, kind, id, (&entered, &actor), &values, written)).await
        })
        .await
        // It leaves no line in the log, kept or not: it is what somebody types.
        .and_then(|made| made.said(|_, _| {}));
        match kept {
            // The entry was deleted in the same moment: the database keeps nothing beside one that isn't there.
            Err(error) if db::is_foreign_key_violation(&error) => Ok(Ok(None)),
            kept => form::or_not_now(kept),
        }
    })
    .await?;

    Ok(kept.transpose())
}

/// Keeps `values` beside the entry `id`, inside a transaction. `None` when the entry is gone, or has no form for this
/// person any more.
///
/// It holds the person's own row until the autosave is there: a person who is being deleted takes with them what is
/// there by then ([`goes_with`]), and nothing is added after it. Of the entry it holds nothing, and no save waits for
/// what somebody types: nothing here writes the entry, and an autosave that meets a change of the entry is the same as
/// one that came a moment before it. What it keeps is judged again when it is read, and when it is restored.
async fn keep(
    tx: &mut Transaction<'_>,
    kind: Kind,
    id: i64,
    (entered, actor): (&Entered, &Actor),
    values: &Values,
    written: i64,
) -> laravel::Result<Result<Option<Autosaved>, Invalid>> {
    let editing = actor.editing(kind).await?;
    let entry: Option<Stored> = form::stored(kind, id).first().await?;
    let Some(entry) = entry else {
        return Ok(Ok(None));
    };
    let now = laravel::now().timestamp();
    if !form::open_to(&editing, &entry.standing(), now)? {
        return Ok(Ok(None));
    }
    let (title, body, excerpt) = words_of(values);
    if !entered.body_stands(actor, body, Some(&entry.body.0)).await? {
        return Ok(Err(Invalid::stale()));
    }
    if (title, body, excerpt) == (&entry.title.0, &entry.body.0, &entry.excerpt.0) {
        db::table(AUTOSAVES).filter(own(id, actor.id)).delete().await?;
        return Ok(Ok(Some(Autosaved::same())));
    }
    let (key, mark) = (key_of(id, actor.id), laravel::str::random(16));
    db::table(AUTOSAVES)
        .upsert(
            db::values! {
                id: key.as_str(),
                entry_id: id,
                user_id: actor.id,
                title: title,
                body: body,
                excerpt: excerpt,
                saved_at: now,
                written_mark: written,
                mark: mark.as_str(),
            },
            ["id"],
            ["title", "body", "excerpt", "saved_at", "written_mark", "mark"],
        )
        .await?;
    // Read back where it was written, as a save's is: see `Entered::body_is_as_written`. The error ends the
    // transaction, and what was kept before is there again; a table that undoes nothing keeps nothing.
    if !stored_as_written(tx, AUTOSAVES, "body", "id", key.as_str(), body).await? {
        db::table(AUTOSAVES).filter(own(id, actor.id)).delete().await?;
        return Err(Invalid::not_as_written(BODY, BODY_LABEL).into());
    }

    Ok(Ok(Some(Autosaved::beside(mark))))
}

/// The three texts of a form that have a history.
fn words_of(values: &Values) -> (&str, &str, &str) {
    (value(values, TITLE), value(values, BODY), value(values, EXCERPT))
}

/// Lets go of the autosave this person has of the entry `id`, when it is the one with this `mark`.
pub(crate) async fn forget(request: &Request, id: &str, mark: &str) -> laravel::Result<()> {
    if let Some(id) = entry_id(id) {
        db::table(AUTOSAVES)
            .filter(own(id, Actor::of(request)?.id) & col("mark").eq(mark))
            .delete()
            .await?;
    }

    Ok(())
}

/// A user who is deleted leaves none of what they typed and didn't save. What they saved stays, and so does their key on
/// it. It runs inside the transaction that deletes them, and once more when that is through.
///
/// That transaction is the application's, and may go on for as long as it likes. Where MySQL and MariaDB look for the
/// rows to delete they lock the place of what others type, so there the rows are looked for with nothing locked and
/// deleted by their keys. What was kept since the transaction first looked at the database isn't seen by it then: that
/// is what the second time is for.
pub(crate) async fn goes_with<U: AdminUser>(event: Event<Deleted<U>>) -> laravel::Result<()> {
    let Some(user) = actor::spelled(&event.model.auth_id().to_string()) else {
        return Ok(());
    };
    let typed = db::table(AUTOSAVES).filter(col("user_id").eq(user));
    if !holds_what_it_passes() {
        return typed.delete().await.map(drop);
    }
    for id in typed.use_write_connection().pluck::<String>("id").await? {
        // A statement for each: for one that names many, MySQL reads the whole of a small table and holds its end too.
        db::table(AUTOSAVES).filter(col("id").eq(id)).delete().await?;
    }

    Ok(())
}

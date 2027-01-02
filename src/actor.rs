//! Who is asking, and what they hold.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::time::Instant;

use laravel::db::{self, Transaction};
use laravel::prelude::Request;
use laravel::task::sleep;
use laravel::time::ToSpan;
use otwdesign_admin::{
    Access, Action, AdminUser, Boxes, Held, IntegerKey, Library, Made, Notice, Unmade, kept_as_stored,
    stored_as_written, tried_within,
};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::capability::{EDIT_THEME_OPTIONS, MANAGE_CATEGORIES};
use crate::entry::Kind;
use crate::filing::{self, LeftBehind};
use crate::rules::{Deleting, Editing};

/// The signed-in person: their key, and what Spatie says they may do.
#[derive(Debug, Clone)]
pub(crate) struct Actor {
    pub(crate) id: i64,
    access: Access,
}

/// The key `id` stands for in the application's user model, when that model's key can hold it.
pub(crate) fn key<U: AdminUser>(id: i64) -> Option<U::Key> {
    <U::Key as IntegerKey>::spelled(&id.to_string())
}

/// The number `id` is the spelling of: the digits it is written with, and nothing else. `07`
/// and `+7` are nobody's key, where a looser reading would make each of them user `7`.
pub(crate) fn spelled(id: &str) -> Option<i64> {
    <i64 as IntegerKey>::spelled(id)
}

/// The key of the user an [`Access`] is for. An entry keeps its author's key as a number, as
/// Spatie's own tables keep a user's, and the admin takes only users whose key is an integer.
fn id_of(access: &Access) -> laravel::Result<i64> {
    spelled(access.user_id()).ok_or_else(|| {
        laravel::Error::msg(format!(
            "the content screens need users with an integer key, and the signed-in user's is `{}`",
            access.user_id()
        ))
    })
}

impl Actor {
    /// The person this request was let in as. Their grants are the ones the admin read when
    /// the request arrived.
    pub(crate) fn of(request: &Request) -> laravel::Result<Self> {
        let Some(access) = Access::of(request) else {
            laravel::abort!(403);
        };

        Self::with(access)
    }

    /// The person whose `access` it is.
    pub(crate) fn with(access: Access) -> laravel::Result<Self> {
        Ok(Self {
            id: id_of(&access)?,
            access,
        })
    }

    /// The admin's library of files, when there is one and the person may choose from it.
    pub(crate) async fn library(&self) -> laravel::Result<Option<Library>> {
        Library::of(&self.access).await
    }

    /// Whether the person holds `capability`.
    pub(crate) async fn can(&self, capability: &'static str) -> laravel::Result<bool> {
        self.access.can(capability).await
    }

    /// What the person may do when writing entries of `kind`.
    pub(crate) async fn editing(&self, kind: Kind) -> laravel::Result<Editing> {
        let names = kind.capabilities();

        Ok(Editing {
            me: self.id,
            own: self.access.can(names.edit).await?,
            others: self.access.can(names.edit_others).await?,
            published: self.access.can(names.edit_published).await?,
            publish: self.access.can(names.publish).await?,
            bin: self.access.can(names.delete_others).await?,
        })
    }

    /// What the person may do when trashing, restoring and deleting entries of `kind`.
    pub(crate) async fn deleting(&self, kind: Kind) -> laravel::Result<Deleting> {
        let names = kind.capabilities();

        Ok(Deleting {
            me: self.id,
            own: self.access.can(names.delete).await?,
            others: self.access.can(names.delete_others).await?,
            published: self.access.can(names.delete_published).await?,
            sees_others: self.access.can(names.edit_others).await?,
        })
    }
}

/// How the admin handed a request's body on. It filters a formatted text, or passes it on, by
/// what was true when the request arrived, and hands over a finished body: there is nothing
/// left to filter inside a change. So a change asks again whether what let the body through
/// still holds ([`Entered::body_stands`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// The filter wrote it. Nothing to ask again.
    Filtered,
    /// As the person wrote it, because the account then held `unfiltered_html`.
    AsWritten,
    /// As the entry held it then, for someone whose own text is filtered: a text sent back
    /// exactly as it is stored is passed on unfiltered.
    AsStored,
}

/// The account a request was let in as: who it is, what it held then, and how its body came
/// through; and what else it sent.
#[derive(Debug, Clone)]
pub(crate) struct Entered {
    actor: Actor,
    body: Body,
    /// What was typed into the boxes other packages have on the form.
    pub(crate) boxes: Boxes,
}

impl Entered {
    /// The key of whoever sent the request.
    pub(crate) const fn actor_id(&self) -> i64 {
        self.actor.id
    }

    /// Whether the body this request sent may be stored now, by the account as `now` reads it
    /// and beside the body the entry holds (`held`; none at an add), with the entry's row held.
    ///
    /// Both ways a body comes through unfiltered are asked again here, in one place:
    ///
    /// - It came through as written, on `unfiltered_html`, and the account no longer holds
    ///   that: the change is refused outright. The same person sending it again is filtered.
    /// - It came through because it was the stored text, from someone whose own text is
    ///   filtered, and the entry no longer holds that text: someone cleaned it while this save
    ///   waited for the row. Stored now, the save would put back what was taken out, a script
    ///   among it, by the hand of someone who may write none. The answer is `false`, and the
    ///   save is refused as one whose form is out of date. (With the first of these asked again
    ///   and not this one, a cleaned script came back in 13 to 17 of 20 tries.)
    pub(crate) async fn body_stands(&self, now: &Actor, sent: &str, held: Option<&str>) -> laravel::Result<bool> {
        if self.body == Body::Filtered || now.access.writes_any_html().await? {
            return Ok(true);
        }
        match self.body {
            Body::AsWritten => laravel::abort!(403),
            _ => Ok(held == Some(sent)),
        }
    }

    /// Whether the entry `id` holds `body`, the body this request carried, as it was written:
    /// asked of `tx`, the change's own transaction, AFTER the row is written. `held` is the body
    /// the row held before, and `None` at an add and in a row this version doesn't know.
    ///
    /// A formatted text is safe to show only as it was written, whoever wrote it. A database
    /// can store something else. MySQL and MariaDB shorten a text that doesn't fit its column
    /// or its character set, outside strict mode and for some statements in it; a column in
    /// some character sets keeps another character in place of one it can't hold, and that
    /// character can be a `<`. A body cut inside a tag leaves it open, and whatever a page
    /// prints next is read as part of it. That is as true of a body an Editor saved as of one
    /// the filter wrote, and an Editor's change to a Contributor's post holds what the
    /// Contributor wrote. The column here holds every body the form takes, in `utf8mb4`; the
    /// table's owner may have changed it, and the connection is the application's. No setting
    /// of a server answers for one text, so the row is read back
    /// (`otwdesign_admin::stored_as_written`): one statement on MySQL, MariaDB and PostgreSQL,
    /// none on SQLite. It is read whenever this change wrote a body the row did not hold: at
    /// every add with a body, and at a save whose body differs from the one the row held. A
    /// save that leaves the body as the row holds it writes no body and reads nothing, and an
    /// empty body is nothing a database can cut. It is read on the transaction that wrote it,
    /// so no other connection's ways play a part; the screens tell the admin that they check
    /// ([`checks_what_it_stored`](otwdesign_admin::Resource::checks_what_it_stored)).
    pub(crate) async fn body_is_as_written(
        tx: &mut Transaction<'_>,
        id: i64,
        body: &str,
        held: Option<&str>,
    ) -> laravel::Result<bool> {
        if held == Some(body) {
            return Ok(true);
        }

        stored_as_written(tx, crate::TABLE, "body", "id", id, body).await
    }
}

/// The account behind this request, as it was when the request arrived. `body` is the key of
/// the formatted text the request's form carries, and `None` for a request that carries none.
pub(crate) async fn entered(request: &Request, body: Option<&str>) -> laravel::Result<Entered> {
    let actor = Actor::of(request)?;
    // The admin's own two answers, of what it read when the request arrived: the one it asked
    // before it handed the body on, and what it then did with a body it didn't filter.
    let body = match body {
        Some(_) if actor.access.writes_any_html().await? => Body::AsWritten,
        Some(body) if kept_as_stored(request, body) => Body::AsStored,
        _ => Body::Filtered,
    };

    Ok(Entered {
        actor,
        body,
        boxes: Boxes::of(request),
    })
}

/// The door a change came in by: what the admin asked of the request before it handed it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Door<'a> {
    /// An add.
    Add,
    /// A save of an entry's form, and what is typed into it and kept without one.
    Save,
    /// The bulk action with this key.
    Bulk(&'a str),
    /// Any change of the categories or of the tags.
    Terms,
    /// Any change of the menus.
    Menus,
}

impl Door<'_> {
    /// The capabilities that let a request of `kind` in by this door, beside the one for the admin
    /// itself: the screen's own, as [`let_in`] names them for the admin to ask. A bulk
    /// action's controls sit on the list, so the admin asks the list's capability of it too.
    fn asks(self, kind: Kind) -> Vec<&'static str> {
        match self {
            Self::Add => vec![let_in(kind, Action::Create)],
            Self::Save => vec![let_in(kind, Action::Edit)],
            Self::Bulk(action) => vec![let_in(kind, Action::List), let_in(kind, Action::Bulk(action))],
            Self::Terms => vec![MANAGE_CATEGORIES],
            Self::Menus => vec![EDIT_THEME_OPTIONS],
        }
    }
}

/// What lets a person onto a screen of `kind` at all: the capability the admin asks before it
/// hands a request on. Which entries they may then touch is asked of each entry, by the rules
/// in `rules`.
pub(crate) const fn let_in(kind: Kind, action: Action<'_>) -> &'static str {
    let names = kind.capabilities();
    match action {
        Action::List | Action::Create | Action::Edit => names.edit,
        Action::Bulk(_) => names.delete,
    }
}

/// The person as they are now, read again: themselves, and what they hold.
///
/// A request carries what was true when it arrived. A change asks again inside its transaction,
/// once it holds the rows it changes: while it waited for them, the person may have lost a
/// role, their session may have been ended, or the account may have been taken back from whoever
/// held one by a new password. Such a change is refused
/// ([`Access::now`](otwdesign_admin::Access::now) says where the admin can't see the second).
///
/// What is asked again is everything the request was asked on its way in by `door`: that the
/// account may enter the admin, which the admin's own look asks, and that it may use the screen. What the entry asks of its
/// writer is the caller's to ask next, of the same reading, and so is whether what let the body
/// through unfiltered still holds ([`Entered::body_stands`]), for a change that stores one.
pub(crate) async fn now<U: AdminUser>(entered: &Entered, kind: Kind, door: Door<'_>) -> laravel::Result<Actor> {
    let access = entered.actor.access.now::<U>().await?;

    let_in_now(entered, access, kind, door).await
}

/// The person as `access`, a look that was just taken, says they are: a `403` unless `door` lets them in still.
async fn let_in_now(entered: &Entered, access: Access, kind: Kind, door: Door<'_>) -> laravel::Result<Actor> {
    for capability in door.asks(kind) {
        if !access.can(capability).await? {
            laravel::abort!(403);
        }
    }
    Ok(Actor {
        id: entered.actor.id,
        access,
    })
}

/// The names the admin shows for the users `ids`, in one query however many there are. A user
/// who is gone, or who isn't the admin's to show, has no name here.
pub(crate) async fn names<U: AdminUser>(ids: &[i64]) -> laravel::Result<BTreeMap<i64, String>> {
    let keys: Vec<U::Key> = ids.iter().filter_map(|id| key::<U>(*id)).collect();
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let users: Vec<U> = U::admin_users().filter(U::META.key.is_in(keys)).get().await?;

    Ok(users
        .into_iter()
        .filter_map(|user| Some((spelled(&user.auth_id().to_string())?, user.admin_name())))
        .collect())
}

/// Runs a change in a transaction of its own, and runs it again from the start when the
/// database ends it to break a deadlock.
///
/// This is the second line. A change that holds more than one row holds them in one statement,
/// by their keys and in the order of their keys ([`rows_held_by_key`](crate::bulk::rows_held_by_key)):
/// a bulk action its ticked entries, a move its own page with the line above its new parent. So
/// two such changes never each wait for a row the other has. A save that moves nothing holds
/// one row, and an add holds none. Two things are left for the retry:
///
/// - what the database's own index does when several changes publish under one slug in the same
///   moment, on MySQL and MariaDB;
/// - a deletion of pages that have child pages. It holds the pages it deletes, and then each
///   child as it writes it, named by the page it is under: a page may have more children than a
///   statement takes keys, so they can't be held beforehand with the pages. Another change that
///   holds one of those children and asks next for a row the deletion has, a bulk action over
///   the child and the page, or a move of the child under the page, waits for the deletion, and
///   the deletion for it. It is the one place left where rows are held in a second order, and
///   what it costs is counted in the README ("What a change holds").
///
/// The database then ends one of them, having undone it whole. Tried again, it reads everything
/// that decides it again: the entry, who is asking, the slugs that are taken.
///
/// A change that says so itself is run again too: see [`BeginAgain`](otwdesign_admin::BeginAgain). How often, and for what else, is the admin's to say
/// ([`tried_within`]).
///
/// It has [`TAKES`] seconds for all its tries together, and what the application does in it, a listener at dispatch on an entry or a tag, has the
/// same ones: a change that never ended would hold its rows from everybody else, and on SQLite the only writer there
/// is, for as long as the process lives. The database server knows the limit too and ends it by itself, and nothing of
/// it is kept. One that is kept was made, whatever fails after it, such as a listener whose search index is away:
/// whoever asked is told so, and what follows it here follows. Both are the admin's `tried_within`.
///
/// `asked_by` is whose request it is made for: it has no longer than that request has left, so that nothing is made
/// after its answer. `None` is work of the application's own, which nobody waits for.
///
/// Where the database breaks off as it is asked to keep the change, nobody knows whether it did. Such a change is not
/// tried again, since it may be made; the lines it leaves in the log are written all the same, and say it
/// ([`Made::said`]).
pub(crate) async fn change<T, F>(asked_by: Option<&Entered>, change: F) -> laravel::Result<Made<T>>
where
    F: AsyncFnOnce(&mut Transaction<'_>) -> laravel::Result<T> + Clone,
{
    let settled = async |tx: &mut Transaction<'_>| filing::settled_after(change(tx)).await;
    let Some(entered) = asked_by else {
        return tried_within(TAKES, settled).await;
    };

    let began = Instant::now();
    loop {
        match entered.actor.access.tried_within(TAKES, settled.clone()).await {
            // Something else has the account of whoever the entry is given to, for a moment. No two wait for as long: they
            // would come back together.
            Err(error) if error.is::<Held>() && began.elapsed().as_secs() < WAITS => {
                let uneven = i64::from(began.elapsed().subsec_micros() % 120);
                sleep((40 + uneven).milliseconds()).await;
            }
            made => return made,
        }
    }
}

/// The same for what is typed into the form of an entry and kept without a save. It is deleted with whoever typed it, and one
/// that is written while they are being deleted would stay. So such a change holds the person's own row, from its first
/// statement to its end, and holds it alone: held with others, by the sixteen windows of one person at once, it would never
/// be free, since on PostgreSQL whoever has to hold it alone, to change the account or to delete it, is passed by everyone who
/// holds it with others. `change` is given who they are by then, as [`now`] says it.
pub(crate) async fn change_of_what_is_typed<U, T, F>(
    entered: &Entered,
    kind: Kind,
    change: F,
) -> laravel::Result<Made<T>>
where
    U: AdminUser,
    F: AsyncFnOnce(&mut Transaction<'_>, Actor) -> laravel::Result<T> + Clone,
{
    let typed = async |tx: &mut Transaction<'_>, now: Access| {
        let actor = let_in_now(entered, now, kind, Door::Save).await?;

        filing::settled_after(change(tx, actor)).await
    };

    entered.actor.access.tried_held_within::<U, _>(TAKES, typed).await
}

/// How long a change may take, in seconds, the wait for what others hold included: shorter than a writer on SQLite
/// waits for its turn. The largest there are take less than one.
const TAKES: u16 = 8;

/// How long a change is begun again while something else has the account of the entry's next author, in seconds.
const WAITS: u64 = 3;

pub(crate) fn server_error(error: &laravel::Error) -> Option<&db::ServerError> {
    error
        .downcast_ref::<db::DatabaseError>()
        .and_then(db::DatabaseError::as_server_error)
}

/// What a person is told of a change that ended with `error` and may be sent again. `None` for any other
/// error, which is one of the site's.
///
/// After the last try a refusal of the database's is still "not now", and the change was undone whole: the framework rolls
/// the transaction back on any error. So is a limit an operator set on a wait or on a statement (`lock_timeout`,
/// `statement_timeout`, `max_execution_time`, `max_statement_time`), and a statement an operator cancelled by hand. Each is
/// provoked by a test (`tests/again.rs`, and the round `a_change_the_database_ends_is_tried_again` of
/// `tests/concurrency.py` for a real deadlock).
pub(crate) fn not_now(error: &laravel::Error) -> Option<&'static str> {
    if error.is::<LeftBehind>() {
        return Some(LEFT_BEHIND);
    }
    if error.is::<Held>() {
        return Some(AUTHOR_HELD);
    }

    Some(match Unmade::of(error)? {
        Unmade::NotKnown => NOT_SAID,
        // At its own limit, or at the end of what its request had. An operator's limit is another matter: that ended a
        // statement which waited for others.
        Unmade::OutOfTime if error.status().as_u16() == 504 => TOO_LONG,
        _ => IN_THE_WAY,
    })
}

/// What a list answers with to a bulk action of `actor` on `ids` that ended with `error`. Where it may be sent again the
/// page says so as it stands, with all that is ticked. One that ran out of time is reported, once: that line says whose it
/// was, of what, and what ended it.
pub(crate) fn on_the_list(error: laravel::Error, actor: i64, ids: &impl Debug) -> laravel::Result<Notice> {
    match (Unmade::of(&error), not_now(&error)) {
        (Some(why), Some(words)) => Err(why.said(words).context(format!(
            "Content: a bulk action of {actor} on {ids:?} ended with: {error}"
        ))),
        (None, Some(words)) => Ok(Notice::error(words)),
        _ => Err(error),
    }
}

/// What a person is told whose new category or tag would have the number of one that is gone ([`LeftBehind`]).
const LEFT_BEHIND: &str = "What is left of a category or a tag that is gone is in the way of a new one, and nothing was \
     changed. If a backup is being put back, wait until that is through. Otherwise whoever runs the site takes it away \
     with `content:mend-tags --forget`.";

/// What a person is told whose entry was to be given to somebody whose account something else is changing.
const AUTHOR_HELD: &str = "Something else is changing the account of the author you chose. Nothing was changed: send it again \
     in a minute.";

/// What a person is told of a change that was given up after [`TAKES`] seconds.
const TOO_LONG: &str = "This took too long and was given up. Nothing was changed: send it again.";

/// What a person is told of a change that may have been made and may not.
const NOT_SAID: &str =
    "The database did not say whether this was made. Look how it stands now before you send it again.";

/// What a person is told when the database ended their change on every try.
const IN_THE_WAY: &str =
    "Other changes to the same entries were in the way, and this one was not made. Nothing was changed: send it again.";

/// Runs a change to its end, whatever becomes of the request that asked for it.
///
/// The framework stops a handler at its next wait once its client has gone. A change runs as a
/// task of its own, with the line it leaves in the log, and the handler waits for the task: a
/// client that hangs up takes the wait away and nothing else. So a change is made and logged,
/// or not made at all.
///
/// An application that is told to stop waits for the requests it is answering, and for
/// [background work](laravel::task::background), up to its own limit; it doesn't wait for a task
/// like this one. So while the change runs a piece of background work stands for it: a change
/// whose client has left is made and logged before the process ends. That piece of work ends
/// with the change, however it ends, and holds nothing but the process. At the limit it is let
/// go of, and it ends the change with it: one that got its row a moment later would be made while
/// its client is told that the server stopped.
pub(crate) async fn to_the_end<T, F>(change: F) -> laravel::Result<T>
where
    F: Future<Output = laravel::Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let (running, mut ended) = watch::channel(());
    let change = laravel::task::spawn(async move {
        // Dropped when the change has ended, has failed or has panicked.
        let _running = running;
        change.await
    });
    // Refused once the application is stopping. This request is one it is still answering then,
    // and it waits for that.
    let ending = change.abort_handle();
    let _ = laravel::task::background(async move {
        // Made here, in the work itself: work that is refused is dropped without having begun,
        // and ends nothing.
        let _ends = Ends(ending);
        while ended.changed().await.is_ok() {}

        Ok(())
    });
    match change.await {
        Ok(done) => done,
        Err(stopped) => Err(laravel::Error::msg(format!(
            "a change to content stopped before its end: {stopped}"
        ))),
    }
}

/// Ends a change when it is dropped. A change that has ended by itself is left as it is.
struct Ends(AbortHandle);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_keys_own_spelling_is_someones_key() {
        assert_eq!(spelled("7"), Some(7));
        for other in ["07", "+7", " 7", "7 ", "7.0", "", "abc"] {
            assert_eq!(spelled(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_bulk_action_that_came_to_nothing_is_told_where_the_page_stands_and_in_the_log_by_whose_it_was() {
        let of = |error: laravel::Error| on_the_list(error, 5, &[7, 9]);
        let says = |error: &laravel::Error| error.chain().map(ToString::to_string).collect::<Vec<_>>();
        let line = "Content: a bulk action of 5 on [7, 9] ended with: ";

        let unknown = of(laravel::Error::new(504, otwdesign_admin::NotKnown)).unwrap_err();
        assert_eq!(
            (unknown.status().as_u16(), Unmade::of(&unknown)),
            (504, Some(Unmade::NotKnown))
        );
        assert_eq!(
            says(&unknown),
            [format!("{line}{}", otwdesign_admin::NotKnown), NOT_SAID.to_owned()]
        );
        let late = of(laravel::abort(504)).unwrap_err();
        assert_eq!(
            (late.status().as_u16(), says(&late).pop().as_deref()),
            (504, Some(TOO_LONG))
        );
        let in_the_way = of(otwdesign_admin::BeginAgain.into()).unwrap_err();
        assert_eq!(
            (in_the_way.status().as_u16(), says(&in_the_way).pop().as_deref()),
            (409, Some(IN_THE_WAY))
        );

        // Not one to be sent again: the next page says what is to be done about it.
        assert!(of(LeftBehind.into()).is_ok());
        let other = of(laravel::Error::msg("the disk is full")).unwrap_err();
        assert_eq!(
            (other.status().as_u16(), says(&other)),
            (500, vec!["the disk is full".to_owned()])
        );
    }
}

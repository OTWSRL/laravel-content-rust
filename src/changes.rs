//! What is told when content changes: one event for every change, whatever made it.
//!
//! The screens of the admin write with statements of their own, many entries at once or one past the model. They tell of it
//! themselves, as the last thing inside the change, when the terms and the boxes of an entry are written too. What a
//! program writes through the model is heard of by the model's own events, which lead here.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use laravel::event::{self, Dispatcher, Event};
use laravel::model::{Created, Deleted, Updated};
use laravel::queue::Queueable;
use serde::{Deserialize, Serialize};

use crate::bulk;
use crate::entry::{Entry, Kind, Status};
use crate::filing::Made;
use crate::old_addresses;
use crate::term::TermKind;

/// Some content has changed: entries were added, saved, moved to the Trash, restored or deleted, or categories or tags were.
///
/// ```ignore
/// impl ServiceProvider for AppServiceProvider {
///     fn register(&self, app: &mut Registrar) {
///         app.events().listen(forget_what_was_drawn);
///     }
/// }
///
/// async fn forget_what_was_drawn(event: Event<ContentChanged>) -> laravel::Result<()> {
///     if event.public && event.about == About::Entries(Kind::own("docs")) {
///         // event.ids, event.change
///     }
///
///     Ok(())
/// }
/// ```
///
/// **One change is one event,** however many entries it is about: a bulk action on a thousand posts is one, with a thousand
/// keys. It is the same one for a save on the edit screen, a bulk action, a user's entries that are given to somebody else,
/// and a program that writes through the model ([`create!`](laravel::model::create), [`update!`](laravel::model::update),
/// `entry.delete()`).
///
/// **A listener hears of it inside the change or after it,** as it asks for. One that is registered with
/// [`listen_at_dispatch`](Dispatcher::listen_at_dispatch) runs inside: it finds everything as it will be, what it writes is
/// kept or undone with the change, and where it fails the change is undone. One that is registered with
/// [`listen`](Dispatcher::listen) runs once the change is kept, and never for one that wasn't. A
/// [queued](laravel::event::listener) one may take its time.
///
/// The forms and lists of the admin make each change in a transaction. A program that writes through the model has the same within a
/// [transaction](laravel::db::transaction) of its own. Outside of one its entry is written by the time that a listener inside the change
/// is told, and stays so where that one fails: the program is told of the error.
///
/// What changes along with what the event is about isn't named in it: the entries under a category that was renamed, and
/// those that stood under a deleted one, have no end of numbers. Autosaves and earlier versions are no content: nobody is
/// told of them.
///
/// **Nothing is heard of a query.** What is written past the model (`Entry::insert` for an import, `Entry::query().delete()`,
/// Spatie's calls that put an entry under a tag) raises nothing, as everywhere in the framework. Whoever writes so says it,
/// inside the same transaction where there is one:
///
/// ```ignore
/// ContentChanged::entries(Kind::Post, Change::Added, ids).dispatch().await?;
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Event, Queueable)]
#[non_exhaustive]
pub struct ContentChanged {
    /// What has changed: entries of a type, categories or tags.
    pub about: About,
    /// The keys of what has changed, each once, the lowest first.
    pub ids: Vec<i64>,
    /// What became of them.
    pub change: Change,
    /// Whether a visitor of the site may see a difference: one of the entries was published before the change, or is now. One
    /// that is published for a later date counts, since whatever is kept until then has to hear of it. `false` where drafts
    /// alone changed, entries that wait for a review or are in the Trash. A category and a tag are always for everybody.
    pub public: bool,
    /// Whether the entries say what they said, for whoever keeps something of their texts in this package.
    #[serde(default)]
    texts: Texts,
}

/// What became of the title, the excerpt and the text of the entries that a change is about.
///
/// It is this package's alone, so two changes that differ in nothing else are the same.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Texts {
    #[default]
    MayBeOthers,
    AreTheSame,
}

impl PartialEq for Texts {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Texts {}

/// What a [`ContentChanged`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum About {
    /// Entries of this type.
    Entries(Kind),
    /// Categories, or tags.
    Terms(TermKind),
}

/// What became of the content that a [`ContentChanged`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Change {
    /// It is new.
    Added,
    /// It was there and is something else now: its text, its address, its date, who wrote it, what it stands under, what another
    /// package keeps of it. An entry that is published, or taken back to a draft, is one of these.
    Saved,
    /// It went to the Trash.
    Trashed,
    /// It came back from the Trash.
    Restored,
    /// It is gone.
    Deleted,
}

impl ContentChanged {
    /// The change of entries that a program wrote past the model. Visitors may see a difference, unless the program says
    /// otherwise by [`public`](Self::public).
    #[must_use]
    pub fn entries(kind: Kind, change: Change, ids: impl IntoIterator<Item = i64>) -> Self {
        Self::about(About::Entries(kind), change, ids)
    }

    /// The change of categories or tags that a program wrote past Spatie's model.
    #[must_use]
    pub fn terms(kind: TermKind, change: Change, ids: impl IntoIterator<Item = i64>) -> Self {
        Self::about(About::Terms(kind), change, ids)
    }

    fn about(about: About, change: Change, ids: impl IntoIterator<Item = i64>) -> Self {
        let ids: BTreeSet<i64> = ids.into_iter().collect();

        Self {
            about,
            ids: ids.into_iter().collect(),
            change,
            public: true,
            texts: Texts::default(),
        }
    }

    /// Whether the title, the excerpt and the text of each of the entries are what they were.
    pub(crate) const fn leaves_the_texts(&self) -> bool {
        matches!(self.texts, Texts::AreTheSame)
    }

    /// Tells of it, inside the change. Of nothing there is nothing to tell.
    pub(crate) async fn tell(self) -> laravel::Result<()> {
        if self.ids.is_empty() {
            return Ok(());
        }
        // Inside what a door of the admin writes and tells of itself.
        let told = TOLD_LATER.try_with(|later| {
            later.lock().unwrap_or_else(PoisonError::into_inner).push(self.clone());
        });
        if told.is_ok() {
            return Ok(());
        }

        event::dispatch(self).await
    }
}

tokio::task_local! {
    /// Set while the admin adds an entry through the model: what is heard of meanwhile.
    static TOLD_LATER: Mutex<Vec<ContentChanged>>;
}

/// Adds an entry through the model, for a door of the admin that tells of it itself once its terms and boxes are written.
/// What a listener of the application's did meanwhile with other entries is told of right after it.
pub(crate) async fn told_by_the_door(make: impl Future<Output = laravel::Result<Entry>>) -> laravel::Result<Entry> {
    let (made, heard) = TOLD_LATER
        .scope(Mutex::default(), async {
            let made = make.await;
            let heard =
                TOLD_LATER.with(|later| std::mem::take(&mut *later.lock().unwrap_or_else(PoisonError::into_inner)));

            (made, heard)
        })
        .await;
    let made = made?;
    for other in heard.into_iter().filter(|told| told.ids != [made.id]) {
        other.tell().await?;
    }

    Ok(made)
}

/// Tells of entries of `kind` that a door of the admin wrote past the model, as the last thing inside the change. Visitors may
/// see a difference where one of them `was_or_is_published`.
pub(crate) async fn entries(
    kind: Kind,
    change: Change,
    ids: impl IntoIterator<Item = i64>,
    was_or_is_published: bool,
) -> laravel::Result<()> {
    ContentChanged {
        public: was_or_is_published,
        ..ContentChanged::entries(kind, change, ids)
    }
    .tell()
    .await
}

/// The same of a save that wrote nothing into a title, an excerpt or a text: who wrote the entries has changed, what they are
/// filed under, or what another package keeps of them.
pub(crate) async fn beside_the_texts(
    kind: Kind,
    ids: impl IntoIterator<Item = i64>,
    was_or_is_published: bool,
) -> laravel::Result<()> {
    ContentChanged {
        public: was_or_is_published,
        texts: Texts::AreTheSame,
        ..ContentChanged::entries(kind, Change::Saved, ids)
    }
    .tell()
    .await
}

/// Tells of the categories and tags that were made on the way of another change.
pub(crate) async fn terms_made(made: &[Made]) -> laravel::Result<()> {
    for kind in [TermKind::Category, TermKind::Tag] {
        let its = made.iter().filter(|made| made.kind == kind).map(|made| made.id);
        ContentChanged::terms(kind, Change::Added, its).tell().await?;
    }

    Ok(())
}

/// Hears of what a program writes through the model, inside its change.
pub(crate) fn listen(events: &mut Dispatcher) {
    events
        .listen_at_dispatch(entry_added)
        .listen_at_dispatch(entry_saved)
        .listen_at_dispatch(entry_deleted);
}

async fn entry_added(event: Event<Created<Entry>>) -> laravel::Result<()> {
    let entry = &event.model;

    entries(entry.kind, Change::Added, [entry.id], entry.status == Status::Publish).await
}

async fn entry_saved(event: Event<Updated<Entry>>) -> laravel::Result<()> {
    let (entry, changes) = (&event.model, &event.changes);
    old_addresses::keep_after(entry, changes).await?;
    let (was, is) = (*changes.old(Entry::status), entry.status);
    let (kind_was, public) = (*changes.old(Entry::kind), [was, is].contains(&Status::Publish));
    // Of another type now: for whoever keeps something of the one type it is gone, and for the other it is new.
    if kind_was != entry.kind {
        entries(kind_was, Change::Deleted, [entry.id], public).await?;

        return entries(entry.kind, Change::Added, [entry.id], public).await;
    }
    let change = match (was, is) {
        (Status::Trash, Status::Trash) => Change::Saved,
        (_, Status::Trash) => Change::Trashed,
        (Status::Trash, _) => Change::Restored,
        _ => Change::Saved,
    };

    entries(entry.kind, change, [entry.id], public).await
}

async fn entry_deleted(event: Event<Deleted<Entry>>) -> laravel::Result<()> {
    let entry = &event.model;
    // Before anybody hears of it: whoever reads what is there then finds what stood under it where it stands now.
    let handed_up = bulk::hand_up_after(entry).await?;
    let public = handed_up || entry.status == Status::Publish;

    entries(entry.kind, Change::Deleted, [entry.id], public).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_names_each_key_once_in_their_order() {
        let changed = ContentChanged::entries(Kind::Post, Change::Trashed, [7, 3, 7, 12]);

        assert_eq!(changed.ids, [3, 7, 12]);
        assert_eq!(changed.about, About::Entries(Kind::Post));
        assert!(changed.public);
        assert!(ContentChanged::terms(TermKind::Tag, Change::Added, []).ids.is_empty());
    }

    #[test]
    fn what_it_is_about_is_written_as_it_is_called_and_read_back() {
        for (about, written) in [
            (About::Entries(Kind::own("lessons")), r#"{"entries":"lessons"}"#),
            (About::Terms(TermKind::Category), r#"{"terms":"category"}"#),
        ] {
            assert_eq!(serde_json::to_string(&about).unwrap(), written);
            assert_eq!(serde_json::from_str::<About>(written).unwrap(), about);
        }
        assert_eq!(serde_json::to_string(&Change::Trashed).unwrap(), r#""trashed""#);
    }
}

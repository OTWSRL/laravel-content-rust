//! What a site asks of an entry before it is saved in the admin.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use laravel::time::Timestamp;
use otwdesign_admin::Invalid;

use crate::entry::{Kind, Status};

/// An entry as somebody is about to save it in the admin, for the function that says whether it may be: see
/// [`ContentType::checks`](crate::ContentType::checks).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Unsaved {
    /// The entry's key, and `None` for one that is being added.
    pub id: Option<i64>,
    /// What it is.
    pub kind: Kind,
    /// The title, as plain text. It is never empty.
    pub title: String,
    /// The slug as it was typed. It is empty where it is to be made from the title, and may be given a number yet.
    pub slug: String,
    /// The text as it will be stored: HTML, without what this person may not write.
    pub body: String,
    /// The excerpt, as plain text. It may be empty.
    pub excerpt: String,
    /// The one it is to stand under.
    pub parent_id: Option<i64>,
    /// Where it is to stand on the way to being published.
    pub status: Status,
    /// The date it will have where it is saved as published, which may be still to come, and `None` for one that isn't: a draft, or an
    /// entry that waits for review.
    pub published_at: Option<Timestamp>,
    /// The key of the user who is saving it.
    pub saved_by: i64,
}

type Answer = Pin<Box<dyn Future<Output = laravel::Result<Result<(), Invalid>>> + Send>>;

/// The function that was handed over with [`checks`](crate::ContentType::checks).
#[derive(Clone)]
pub(crate) struct Check(Arc<dyn Fn(Unsaved) -> Answer + Send + Sync>);

impl fmt::Debug for Check {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Check").finish_non_exhaustive()
    }
}

impl Check {
    pub(crate) fn of<F, Answers>(check: F) -> Self
    where
        F: Fn(Unsaved) -> Answers + Send + Sync + 'static,
        Answers: Future<Output = laravel::Result<Result<(), Invalid>>> + Send + 'static,
    {
        Self(Arc::new(move |entry| Box::pin(check(entry))))
    }

    /// What is wrong with `entry`, in the words of whoever wrote the function.
    pub(crate) async fn judges(&self, entry: Unsaved) -> laravel::Result<Result<(), Invalid>> {
        let (key, kind) = (entry.id, entry.kind.name());
        let judged = (self.0)(entry).await.map_err(|error| {
            tracing::error!(entry = key, kind, %error, "Content: what the site checks before a save failed, and nothing was saved");

            error
        })?;

        // Nothing is saved and nothing is said: the person would take it for saved.
        Ok(judged.map_err(|refused| {
            if refused == Invalid::default() {
                return Invalid::form("This was not saved: the site refused it and didn't say why.");
            }

            refused
        }))
    }
}

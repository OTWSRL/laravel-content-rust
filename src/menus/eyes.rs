//! What somebody is shown of what an item of a menu can lead to: the same as on the lists of the admin.

use std::collections::BTreeMap;

use laravel::time::Timestamp;

use crate::actor::Actor;
use crate::capability::MANAGE_CATEGORIES;
use crate::entry::Kind;
use crate::registry::Registry;
use crate::rules::{Editing, Standing};

/// What one person may know.
pub(super) struct Eyes {
    /// What they may do with the entries of each type that the application has.
    editing: BTreeMap<Kind, Editing>,
    /// Whether they are shown a tag that no published post has: where posts are written it is suggested to them.
    pub(super) every_tag: bool,
}

impl Eyes {
    pub(super) async fn of(actor: &Actor, registry: &Registry) -> laravel::Result<Self> {
        let mut editing = BTreeMap::new();
        for of_type in registry.types() {
            editing.insert(of_type.kind, actor.editing(of_type.kind).await?);
        }

        Ok(Self {
            editing,
            every_tag: actor.can(MANAGE_CATEGORIES).await? || actor.can(Kind::Post.capabilities().edit).await?,
        })
    }

    /// What they may do with entries of `kind`. `None` for a type that the application doesn't have.
    pub(super) fn editing(&self, kind: Kind) -> Option<&Editing> {
        self.editing.get(&kind)
    }

    /// Whether they are shown an entry of `kind` that stands as `standing`.
    pub(super) fn sees(&self, kind: Kind, standing: &Standing, now: Timestamp) -> bool {
        self.editing(kind).is_some_and(|editing| editing.sees(standing, now))
    }
}

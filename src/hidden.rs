//! Why an entry of a nested type that is published isn't on the site, for the admin to say: what stands under an entry that
//! isn't public is not on it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use laravel::db;
use laravel::time::Timestamp;

use crate::entry::{Kind, Loose, Status, is_in_its_place, its_own_part, known_as, of_kind};
use crate::form::{MAX_DEPTH, called};
use crate::path::{Step, upwards};
use crate::rules::{Editing, Standing};

/// The most of a title that a sentence has.
const MOST_OF_A_TITLE: usize = 100;

/// Why no visitor finds an entry that is published itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Hidden {
    /// It has no name that leads to where it stands, as something else may have stored it. A save gives it one.
    NoAddress,
    /// The nearest one above it that isn't public.
    Under { title: String, standing: Standing },
    /// What it stands under isn't there any more.
    UnderNothing,
    /// The nearest one above it that is public and that no address leads to, as something else may have stored it.
    Unaddressed { title: String, standing: Standing },
    /// More stand above it than entries go deep, as two who move at the same moment can leave it.
    TooDeep,
}

impl Hidden {
    /// Said to somebody who holds `editing`: one above the entry that they aren't shown is not named.
    pub(crate) fn said(&self, editing: &Editing, now: Timestamp) -> String {
        let (title, standing, is) = match self {
            Self::NoAddress => return "it has no address until it is saved".to_owned(),
            Self::UnderNothing => return "what it stands under is gone".to_owned(),
            Self::TooDeep => return format!("it is more than {MAX_DEPTH} levels deep"),
            Self::Unaddressed { title, standing } => (title, standing, "has no address"),
            Self::Under { title, standing } => (
                title,
                standing,
                match standing.status {
                    Status::Draft | Status::Unknown => "is a draft",
                    Status::Pending => "is pending review",
                    Status::Publish => "is scheduled for later",
                    Status::Trash => "is in the Trash",
                },
            ),
        };
        if !editing.sees(standing, now) {
            return "what it stands under isn't published".to_owned();
        }
        let title = called(title);
        let shown: String = title.chars().take(MOST_OF_A_TITLE).collect();
        let cut = if shown.len() < title.len() { "…" } else { "" };

        format!("“{shown}{cut}” {is}")
    }
}

/// Where a visitor finds an entry that is public itself, or why none does.
pub(crate) type Place = Result<String, Hidden>;

/// One above an entry, as any row may be.
#[derive(db::FromRow)]
struct Above {
    id: i64,
    parent_id: Loose<Option<i64>>,
    title: Loose<String>,
    public_slug: Loose<Option<String>>,
    status: Loose<String>,
    trashed_status: Loose<Option<String>>,
    author_id: Loose<i64>,
    published_at: Loose<Option<Timestamp>>,
    known: Loose<bool>,
}

impl Above {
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

/// Where `entry` is found under those `above` it, of which it has all.
fn place(kind: Kind, entry: &Step, above: &HashMap<i64, Above>, now: Timestamp) -> Place {
    if !is_in_its_place(kind, entry.parent_id, &entry.public_slug) {
        return Err(Hidden::NoAddress);
    }
    let mut path = vec![its_own_part(kind, &entry.public_slug)];
    let mut next = entry.parent_id;
    while let Some(higher) = next {
        let Some(higher) = above.get(&higher) else {
            return Err(Hidden::UnderNothing);
        };
        let (title, standing) = (higher.title.0.clone(), higher.standing());
        if !standing.is_public(now) {
            return Err(Hidden::Under { title, standing });
        }
        let slug = higher.public_slug.0.as_deref();
        let Some(slug) = slug.filter(|slug| is_in_its_place(kind, higher.parent_id.0, slug)) else {
            return Err(Hidden::Unaddressed { title, standing });
        };
        if path.len() == MAX_DEPTH {
            return Err(Hidden::TooDeep);
        }
        path.push(its_own_part(kind, slug));
        next = higher.parent_id.0;
    }
    path.reverse();

    Ok(path.join("/"))
}

/// Where visitors find `entries` of the nested `kind`, each of which is public itself, by their keys: one statement, and none
/// where nothing of it stands under anything.
pub(crate) async fn places(kind: Kind, entries: &[Step], now: Timestamp) -> laravel::Result<BTreeMap<i64, Place>> {
    let parents: BTreeSet<i64> = entries.iter().filter_map(|entry| entry.parent_id).collect();
    let above: Vec<Above> = if parents.is_empty() {
        Vec::new()
    } else {
        let parents: Vec<i64> = parents.into_iter().collect();

        upwards(db::raw!("id in ({...parents})"), MAX_DEPTH, of_kind(kind))?
            .select(
                [
                    "id",
                    "parent_id",
                    "title",
                    "public_slug",
                    "status",
                    "trashed_status",
                    "author_id",
                    "published_at",
                ]
                .map(|column| format!("content_entries.{column}")),
            )
            .add_select([known_as()])
            .get()
            .await?
    };
    let above = above.into_iter().map(|higher| (higher.id, higher)).collect();

    Ok(entries
        .iter()
        .map(|entry| (entry.id, place(kind, entry, &above, now)))
        .collect())
}

/// The same of one entry, asked once for a request however many parts of its form want to know.
#[laravel::once]
pub(crate) async fn place_of(
    kind: Kind,
    id: i64,
    parent_id: Option<i64>,
    public_slug: String,
) -> laravel::Result<Arc<Place>> {
    let entry = Step {
        id,
        parent_id,
        public_slug,
    };
    let place = places(kind, &[entry], laravel::now().timestamp()).await?.remove(&id);

    Ok(Arc::new(place.unwrap_or(Err(Hidden::UnderNothing))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: i64 = 7;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    fn standing(author_id: i64, status: Status) -> Standing {
        Standing::of(author_id, status, None, Some(at(1_000)), true)
    }

    fn editing(others: bool) -> Editing {
        Editing {
            me: ME,
            own: true,
            others,
            published: true,
            publish: true,
            bin: false,
        }
    }

    #[test]
    fn it_names_the_one_above_to_who_is_shown_it_and_to_nobody_else() {
        let said = |hidden: &Hidden, others: bool| hidden.said(&editing(others), at(2_000));
        let under = |author_id, status| Hidden::Under {
            title: "Guides".to_owned(),
            standing: standing(author_id, status),
        };

        for (status, is) in [
            (Status::Draft, "“Guides” is a draft"),
            (Status::Unknown, "“Guides” is a draft"),
            (Status::Pending, "“Guides” is pending review"),
            (Status::Publish, "“Guides” is scheduled for later"),
            (Status::Trash, "“Guides” is in the Trash"),
        ] {
            assert_eq!(said(&under(8, status), true), is);
        }
        // Their own is named, and somebody else's isn't.
        assert_eq!(said(&under(ME, Status::Draft), false), "“Guides” is a draft");
        assert_eq!(
            said(&under(8, Status::Draft), false),
            "what it stands under isn't published"
        );
        assert_eq!(said(&Hidden::NoAddress, false), "it has no address until it is saved");
        assert_eq!(said(&Hidden::UnderNothing, false), "what it stands under is gone");
        assert_eq!(said(&Hidden::TooDeep, false), "it is more than 10 levels deep");
        let long = Hidden::Unaddressed {
            title: "é".repeat(300),
            standing: standing(8, Status::Draft),
        };
        assert_eq!(said(&long, true), format!("“{}…” has no address", "é".repeat(100)));
        let none = Hidden::Under {
            title: String::new(),
            standing: standing(8, Status::Draft),
        };
        assert_eq!(said(&none, true), "“(no title)” is a draft");
    }
}

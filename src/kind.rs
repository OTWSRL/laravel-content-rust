//! What type of content an entry is: a post, a page, or of a type that an application or a package adds.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{PoisonError, RwLock};

use laravel::db::{Decode, JsonElement, Nullable, Row, Value};
use laravel::validation::{IntoRuleChoice, RuleValue};
use serde::de::{Error, Unexpected};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::capability::{Capabilities, PAGES, POSTS};

/// The most characters a type's key has: the `type` column holds no more, and WordPress takes no more either.
const LONGEST: usize = 20;

/// What a key is, for whoever wrote one that is none.
pub(crate) const A_KEY: &str = "a small letter, then small letters, digits and `_`, 20 characters at most";

/// What type of content an entry is. It is the `type` column of the table.
///
/// Posts and pages are in every application with this package. A type of one's own has the kind that [`own`](Self::own)
/// makes of its key:
///
/// ```ignore
/// let docs = published(Kind::own("docs")).limit(10).get().await?;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// A post.
    Post,
    /// A page.
    Page,
    /// An entry of a type that the application or a package adds: see [`ContentType`](crate::ContentType).
    Own(OwnKind),
}

impl Kind {
    /// The kind of the type whose key is `key`, such as `docs`: the key that [`ContentType::new`](crate::ContentType::new)
    /// was given.
    ///
    /// It says nothing of whether the application has such a type. Of one that it hasn't there are no entries, unless an
    /// application beside this one writes them into the same table.
    ///
    /// # Panics
    ///
    /// Panics when `key` is none: a small letter, then small letters, digits and `_`, 20 characters at most.
    #[must_use]
    pub fn own(key: &'static str) -> Self {
        if let Some(kind) = Self::named(key) {
            return kind;
        }
        assert!(is_key(key), "`{key}` is no key of a type of content, which is {A_KEY}");
        let mut made = MADE.write().unwrap_or_else(PoisonError::into_inner);

        Self::Own(*made.entry(key).or_insert_with(|| OwnKind::of(key)))
    }

    /// The kind that has the name `name` in the table: `post`, `page`, or the key of a type that this program knows, since
    /// it is among the application's types or [`own`](Self::own) was asked for it. `None` for any other name, whoever it
    /// comes from.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        [Self::Post, Self::Page]
            .into_iter()
            .find(|kind| kind.name() == name)
            .or_else(|| {
                let made = MADE.read().unwrap_or_else(PoisonError::into_inner);

                made.get(name).copied().map(Self::Own)
            })
    }

    /// The kind's name in the table and in a slug that has nothing else to be made of: `post`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Post => "post",
            Self::Page => "page",
            Self::Own(own) => own.0.key,
        }
    }

    /// The name of its screens in the admin, by which another package's
    /// [`Extension`](otwdesign_admin::Extension) names what it extends: `posts`.
    pub(crate) const fn screen(self) -> &'static str {
        match self {
            Self::Post => "posts",
            Self::Page => "pages",
            Self::Own(own) => own.0.key,
        }
    }

    /// The capabilities that guard this kind of content.
    #[must_use]
    pub const fn capabilities(self) -> &'static Capabilities {
        match self {
            Self::Post => &POSTS,
            Self::Page => &PAGES,
            Self::Own(own) => &own.0.capabilities,
        }
    }
}

/// Whether `key` can be the key of a type.
///
/// It names the type in the table, in the admin's addresses and in the names of its capabilities, and it stands in a
/// statement as it is (`Words::in_the_statement`, in `entry`): so nothing else makes a kind.
pub(crate) fn is_key(key: &str) -> bool {
    is_a_plain_name(key, LONGEST)
}

/// Whether `name` is a small letter, then small letters, digits and `_`, `longest` characters at most: what code, a file and
/// the table call something by.
pub(crate) fn is_a_plain_name(name: &str, longest: usize) -> bool {
    name.len() <= longest
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// The kind of a type that an application or a package adds. [`Kind::own`] makes it.
#[derive(Clone, Copy)]
pub struct OwnKind(&'static Named);

/// What follows from a type's key and from nothing else.
struct Named {
    key: &'static str,
    capabilities: Capabilities,
}

/// The kinds that were made in this process, each once, so that a kind is as small and as quick to hand around as the
/// number of one.
///
/// It holds no word of what an application says of its type: two applications in one process have the same `docs` here, and
/// may say different things of it. It is as long as there are keys written in the program, since nobody else makes one.
static MADE: RwLock<BTreeMap<&'static str, OwnKind>> = RwLock::new(BTreeMap::new());

impl OwnKind {
    fn of(key: &'static str) -> Self {
        let to = |what: &str| -> &'static str { format!("{what}_{key}").leak() };

        Self(Box::leak(Box::new(Named {
            key,
            capabilities: Capabilities {
                edit: to("edit"),
                edit_others: to("edit_others"),
                publish: to("publish"),
                edit_published: to("edit_published"),
                delete: to("delete"),
                delete_others: to("delete_others"),
                delete_published: to("delete_published"),
            },
        })))
    }
}

impl fmt::Debug for OwnKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.key)
    }
}

impl PartialEq for OwnKind {
    fn eq(&self, other: &Self) -> bool {
        self.0.key == other.0.key
    }
}

impl Eq for OwnKind {}

impl Hash for OwnKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.key.hash(state);
    }
}

impl PartialOrd for OwnKind {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OwnKind {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.key.cmp(other.0.key)
    }
}

/// The two kinds there are in every application. What types an application adds is known when it has started.
impl laravel::Enum for Kind {
    const VARIANTS: &'static [Self] = &[Self::Post, Self::Page];
}

impl Serialize for Kind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;

        Self::named(&name)
            .ok_or_else(|| D::Error::invalid_value(Unexpected::Str(&name), &"the name of a type of content"))
    }
}

impl Decode for Kind {
    fn decode(row: &Row, index: usize) -> laravel::Result<Self> {
        let name = String::decode(row, index)?;

        Self::named(&name).ok_or_else(|| {
            laravel::Error::msg(format!(
                "an entry is of the type {name:?}, which no type of content in this application has for its key"
            ))
        })
    }
}

impl Nullable for Kind {
    fn null() -> Value<'static> {
        String::null()
    }
}

impl JsonElement for Kind {}

impl From<Kind> for Value<'_> {
    fn from(kind: Kind) -> Self {
        kind.name().into()
    }
}

impl From<&Kind> for Value<'_> {
    fn from(kind: &Kind) -> Self {
        kind.name().into()
    }
}

impl From<&&Kind> for Value<'_> {
    fn from(kind: &&Kind) -> Self {
        kind.name().into()
    }
}

impl IntoRuleChoice for Kind {
    fn into_rule_choice(self) -> String {
        self.name().to_owned()
    }
}

impl From<Kind> for RuleValue {
    fn from(kind: Kind) -> Self {
        kind.name().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_begins_with_a_small_letter_and_has_small_letters_digits_and_underscores() {
        for key in ["docs", "d", "team_members", "h2o", "a_2", "abcdefghijklmnopqrst"] {
            assert!(is_key(key), "{key}");
        }
        for other in [
            "",
            "Docs",
            "dOcs",
            "2docs",
            "_docs",
            "my-docs",
            "my docs",
            "docs'",
            "docs*",
            "docs%",
            "docs\0",
            "d\u{f6}cs",
            "abcdefghijklmnopqrstu",
        ] {
            assert!(!is_key(other), "{other:?}");
            assert!(std::panic::catch_unwind(|| Kind::own(other)).is_err(), "{other:?}");
        }
        // Nothing of it stays behind, and what comes after is as before.
        assert_eq!(Kind::named("Docs"), None);
        assert_eq!(Kind::own("docs").name(), "docs");
    }

    #[test]
    fn a_kind_is_what_its_key_says_wherever_it_was_made() {
        let events = Kind::own("events");

        assert_eq!(events, Kind::own("events"));
        assert_eq!(Kind::named("events"), Some(events));
        assert_eq!((events.name(), events.screen()), ("events", "events"));
        assert_eq!(
            *events.capabilities(),
            Capabilities {
                edit: "edit_events",
                edit_others: "edit_others_events",
                publish: "publish_events",
                edit_published: "edit_published_events",
                delete: "delete_events",
                delete_others: "delete_others_events",
                delete_published: "delete_published_events",
            }
        );
        assert_ne!(events, Kind::own("recipes"));
        assert!(Kind::Post < Kind::Page && Kind::Page < events && events < Kind::own("recipes"));
        assert_eq!(format!("{events:?}"), "Own(events)");
        // A name of its own each, and posts and pages are never types of somebody's own.
        assert_eq!((Kind::own("post"), Kind::own("page")), (Kind::Post, Kind::Page));
    }

    #[test]
    fn a_name_that_nobody_wrote_in_the_program_is_no_kind_and_is_not_kept() {
        for name in ["nobody_says_this", "", "Post", "post ", "events'; drop table"] {
            assert_eq!(Kind::named(name), None, "{name:?}");
            assert!(serde_json::from_value::<Kind>(name.into()).is_err(), "{name:?}");
            assert_eq!(Kind::named(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_kind_is_written_as_its_name_and_read_back() {
        let talks = Kind::own("talks");
        for (kind, name) in [(Kind::Post, "post"), (Kind::Page, "page"), (talks, "talks")] {
            assert_eq!(serde_json::to_value(kind).unwrap(), name);
            assert_eq!(serde_json::from_value::<Kind>(name.into()).unwrap(), kind);
            let bound: Value<'_> = kind.into();
            assert!(matches!(bound, Value::Text(Some(text)) if text == name));
            assert_eq!(kind.into_rule_choice(), name);
        }
        let nothing: Value<'_> = None::<Kind>.into();
        assert!(matches!(nothing, Value::Text(None)));
    }
}

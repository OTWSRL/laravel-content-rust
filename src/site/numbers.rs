//! How many entries each list of the site has, counted once for all its pages.
//!
//! To count them the database goes through all that is in the list, which takes longer than everything else on a page of a big
//! site. So the number is kept beside the pages, and for as long as they are: until the site has seen another change, or the next
//! planned entry is public.

use laravel::time::Timestamp;

use crate::entry::{Kind, Published, published};
use crate::term::TermKind;

use super::facts::Facts;
use super::shelf::{Halves, Lasting};

/// The most lists whose number is kept. There are as many as the site has types, categories and tags, each takes a hundred bytes or
/// two, and the pages make no room for them.
const LISTS: usize = 4_000;

/// A list of the site, by what is in it: the same one in every language.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum List {
    /// The entries of a type.
    Of(Kind),
    /// The posts of a category, with those of the categories below it, or of a tag: by its slug.
    Under(TermKind, String),
}

impl List {
    /// What is in it now.
    pub(crate) fn entries(&self) -> Published {
        match self {
            Self::Of(kind) => published(*kind),
            Self::Under(TermKind::Category, slug) => published(Kind::Post).in_category(slug),
            Self::Under(TermKind::Tag, slug) => published(Kind::Post).tagged(slug),
        }
    }
}

/// How many entries a list has.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Number {
    pub(crate) entries: u64,
    /// How many changes the site had seen before they were counted.
    pub(crate) mark: i64,
    /// When it isn't right any more by itself.
    pub(crate) until: Timestamp,
}

impl Lasting for Number {
    fn mark(&self) -> i64 {
        self.mark
    }

    fn until(&self) -> Timestamp {
        self.until
    }
}

/// The numbers of the lists that were asked for.
pub(crate) type Numbers = Halves<List, Number>;

impl Default for Numbers {
    fn default() -> Self {
        Self::of(LISTS)
    }
}

impl Facts {
    /// How many entries `list` has, which are `all`: as they were counted for another of its pages, or else as they are counted now.
    pub(crate) async fn number_of(&self, list: &List, all: &Published) -> laravel::Result<Number> {
        match self.numbers.get(list, self.mark, all.now) {
            Some(number) => Ok(number),
            None => self.count(list, all).await,
        }
    }

    /// Counts the entries of `list`, which are `all`, and keeps their number for its other pages.
    pub(crate) async fn count(&self, list: &List, all: &Published) -> laravel::Result<Number> {
        let number = Number {
            entries: all.clone().count().await?,
            mark: self.mark,
            until: self.until,
        };
        self.numbers.put(list.clone(), number, all.now);

        Ok(number)
    }
}

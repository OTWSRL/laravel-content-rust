//! What is known, and what was asked for and isn't.

use std::collections::{BTreeMap, BTreeSet};

/// Answers by a key. Whoever asks for one that isn't there has it noted, and it is there the next time they ask.
#[derive(Debug)]
pub(crate) struct Answers<K, V> {
    known: BTreeMap<K, V>,
    asked: BTreeSet<K>,
}

impl<K, V> Default for Answers<K, V> {
    fn default() -> Self {
        Self {
            known: BTreeMap::new(),
            asked: BTreeSet::new(),
        }
    }
}

impl<K: Ord + Clone, V: Clone> Answers<K, V> {
    /// The answer to `key`, or nothing yet.
    pub(crate) fn to(&mut self, key: &K) -> Option<V> {
        let known = self.known.get(key).cloned();
        if known.is_none() {
            self.asked.insert(key.clone());
        }

        known
    }

    /// Whether somebody asked for what isn't there yet.
    pub(crate) fn is_waiting(&self) -> bool {
        !self.asked.is_empty()
    }

    /// What was asked for since the last time, for whoever finds the answers.
    pub(crate) fn asked(&mut self) -> Vec<K> {
        std::mem::take(&mut self.asked).into_iter().collect()
    }

    /// Every answer there is.
    pub(crate) fn all(&self) -> impl Iterator<Item = &V> {
        self.known.values()
    }

    /// Keeps an answer to each of `asked`, also that there is none: nothing is asked for twice.
    pub(crate) fn learn(&mut self, asked: Vec<K>, mut answer: impl FnMut(&K) -> V) {
        for key in asked {
            let value = answer(&key);
            self.known.insert(key, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_asked_for_is_known_the_next_time_even_when_there_is_nothing() {
        let mut names: Answers<i64, Option<&str>> = Answers::default();
        assert_eq!((names.to(&1), names.to(&2), names.to(&1)), (None, None, None));

        let asked = names.asked();
        assert_eq!(asked, [1, 2]);
        names.learn(asked, |id| (*id == 1).then_some("Ada"));

        assert_eq!((names.to(&1), names.to(&2)), (Some(Some("Ada")), Some(None)));
        assert!(names.asked().is_empty());
    }
}

//! What this copy of the site has in memory: the answers it has sent, ready to be sent again, what it knows of the site, and one
//! drawing for all who wait for the same page.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use laravel::time::Timestamp;
use tokio::sync::watch;

use super::facts::Facts;
use super::kept::Kept;

/// The most memory that answers take, in bytes: a thousand pages of the usual size.
const MOST: usize = 24 * 1024 * 1024;

/// What came of looking for what is at an address.
#[derive(Debug, Clone)]
pub(crate) enum Come {
    /// An answer, for everybody.
    Kept(Arc<Kept>),
    /// The page is at another address.
    There(String),
    /// It could not be drawn, and why.
    Failed(Arc<str>),
}

/// How many languages what is known of the site is kept in.
const LANGUAGES: usize = 16;

/// What is kept of one database's site.
#[derive(Debug, Default)]
pub(crate) struct Shelf {
    answers: Mutex<Answers>,
    flights: Mutex<HashMap<String, Flight>>,
    /// What is the same for every page, by its language.
    facts: Mutex<HashMap<String, Arc<Facts>>>,
}

/// The answers, in two halves. What is asked for moves to the new one. When that is full, the old one is let go with all that
/// nobody asked for meanwhile, and the new one is old.
#[derive(Debug, Default)]
struct Answers {
    new: HashMap<String, Arc<Kept>>,
    old: HashMap<String, Arc<Kept>>,
    /// How much the new ones take.
    weight: usize,
}

impl Answers {
    fn get(&mut self, address: &str) -> Option<Arc<Kept>> {
        if let Some(kept) = self.new.get(address) {
            return Some(Arc::clone(kept));
        }
        let (address, kept) = self.old.remove_entry(address)?;
        self.put(address, Arc::clone(&kept));

        Some(kept)
    }

    fn put(&mut self, address: String, kept: Arc<Kept>) {
        let weight = kept.weight();
        // One that takes the room of a hundred others isn't worth them.
        if weight > MOST / 8 {
            self.forget(&address);
            return;
        }
        if self.weight + weight > MOST / 2 {
            self.old = std::mem::take(&mut self.new);
            self.weight = 0;
        }
        self.forget(&address);
        self.weight += weight;
        self.new.insert(address, kept);
    }

    fn forget(&mut self, address: &str) {
        self.old.remove(address);
        if let Some(kept) = self.new.remove(address) {
            self.weight = self.weight.saturating_sub(kept.weight());
        }
    }
}

/// A page on its way: under which mark it is drawn, and where it comes out.
#[derive(Debug)]
struct Flight {
    mark: i64,
    out: watch::Receiver<Option<Come>>,
}

/// Who draws a page that is asked for, and who waits for it.
pub(crate) enum Turn {
    /// It is the asker's: they draw it, and say what came of it.
    Draws(Landing),
    /// Somebody is drawing it already.
    Waits(watch::Receiver<Option<Come>>),
}

/// The end of a drawing. Whoever has it says what came of it. Where they can't, since the work was broken off, those who wait
/// learn it by its being gone.
pub(crate) struct Landing {
    shelf: Arc<Shelf>,
    address: String,
    mark: i64,
    out: watch::Sender<Option<Come>>,
}

impl Landing {
    /// Where what comes of it is waited for.
    pub(crate) fn arrives(&self) -> watch::Receiver<Option<Come>> {
        self.out.subscribe()
    }

    pub(crate) fn lands(self, come: Come) {
        let _ = self.out.send(Some(come));
    }
}

impl Drop for Landing {
    fn drop(&mut self) {
        let mut flights = self.shelf.flights();
        // A later one may have begun under the same address, for somebody who knew of a newer change.
        if flights
            .get(&self.address)
            .is_some_and(|flight| flight.mark == self.mark)
        {
            flights.remove(&self.address);
        }
    }
}

impl Shelf {
    fn answers(&self) -> MutexGuard<'_, Answers> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn flights(&self) -> MutexGuard<'_, HashMap<String, Flight>> {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer that is kept for `address`, where it is still right.
    pub(crate) fn get(&self, address: &str, mark: i64, now: Timestamp) -> Option<Arc<Kept>> {
        self.answers().get(address).filter(|kept| kept.is_right(mark, now))
    }

    /// Keeps `kept` for `address`, unless what is there is of a later moment and still right at `now`.
    pub(crate) fn put(&self, address: String, kept: Arc<Kept>, now: Timestamp) {
        let mut answers = self.answers();
        // What isn't right any more gives way to what was drawn under a lower number too: the database was put back then, and has
        // seen fewer changes than it had.
        if answers
            .get(&address)
            .is_none_or(|there| there.mark <= kept.mark || !there.is_right(kept.mark, now))
        {
            answers.put(address, kept);
        }
    }

    /// What is known of the site in `locale`, where it is still right.
    pub(crate) fn facts(&self, locale: &str, mark: i64, now: Timestamp) -> Option<Arc<Facts>> {
        let facts = self.facts.lock().unwrap_or_else(PoisonError::into_inner);

        facts
            .get(locale)
            .filter(|facts| facts.mark >= mark && now < facts.until)
            .cloned()
    }

    /// Keeps what was `learned` of the site, as [`put`](Self::put) keeps an answer.
    pub(crate) fn learn(&self, learned: Arc<Facts>, now: Timestamp) {
        let mut facts = self.facts.lock().unwrap_or_else(PoisonError::into_inner);
        if facts.len() >= LANGUAGES && !facts.contains_key(&learned.locale) {
            facts.clear();
        }
        if facts
            .get(&learned.locale)
            .is_none_or(|there| there.mark <= learned.mark || now >= there.until)
        {
            facts.insert(learned.locale.clone(), learned);
        }
    }

    /// Who draws what is at `address`, for somebody who was told that the site has seen `mark` changes: the asker, or whoever
    /// began under the same mark or a later one.
    pub(crate) fn turn(self: &Arc<Self>, address: &str, mark: i64) -> Turn {
        let mut flights = self.flights();
        if let Some(flight) = flights.get(address)
            && flight.mark >= mark
            // One whose work was broken off brings nothing.
            && flight.out.has_changed().is_ok()
        {
            return Turn::Waits(flight.out.clone());
        }
        let (out, arrives) = watch::channel(None);
        flights.insert(address.to_owned(), Flight { mark, out: arrives });

        Turn::Draws(Landing {
            shelf: Arc::clone(self),
            address: address.to_owned(),
            mark,
            out,
        })
    }
}

/// What comes of the drawing that `arrives` is of. `None` where it was broken off.
pub(crate) async fn arrival(mut arrives: watch::Receiver<Option<Come>>) -> Option<Come> {
    arrives
        .wait_for(Option::is_some)
        .await
        .ok()
        .and_then(|come| come.clone())
}

#[cfg(test)]
mod tests {
    use laravel::http::StatusCode;

    use super::super::kept::HTML;
    use super::*;

    const LATER: Timestamp = Timestamp::MAX;

    fn page(size: usize, mark: i64) -> Arc<Kept> {
        Arc::new(Kept::new(StatusCode::OK, HTML, "x".repeat(size), mark, LATER))
    }

    fn weight(answers: &Answers) -> usize {
        answers
            .new
            .values()
            .chain(answers.old.values())
            .map(|kept| kept.weight())
            .sum()
    }

    #[test]
    fn the_shelf_takes_so_much_and_no_more_and_keeps_what_is_asked_for() {
        let shelf = Shelf::default();
        let now = Timestamp::UNIX_EPOCH;
        shelf.put("/asked".to_owned(), page(100_000, 1), now);
        for number in 0..1_000 {
            shelf.put(format!("/{number}"), page(100_000, 1), now);
            assert!(shelf.get("/asked", 1, now).is_some(), "{number}");
            assert!(weight(&shelf.answers()) <= MOST);
        }
        assert!(shelf.get("/0", 1, now).is_none());
        assert!(shelf.get("/999", 1, now).is_some());
        let answers = shelf.answers();
        assert_eq!(
            answers.weight,
            answers.new.values().map(|kept| kept.weight()).sum::<usize>()
        );
    }

    #[test]
    fn a_page_as_large_as_a_hundred_others_is_sent_and_not_kept() {
        let shelf = Shelf::default();
        let now = Timestamp::UNIX_EPOCH;
        shelf.put("/large".to_owned(), page(1_000, 1), now);
        shelf.put("/large".to_owned(), page(MOST / 8, 2), now);
        assert!(shelf.get("/large", 0, now).is_none());
        assert_eq!(shelf.answers().weight, 0);
    }

    #[test]
    fn what_was_drawn_before_a_change_never_takes_the_place_of_what_was_drawn_after_it() {
        let shelf = Shelf::default();
        let now = Timestamp::UNIX_EPOCH;
        shelf.put("/".to_owned(), page(2, 5), now);
        shelf.put("/".to_owned(), page(1, 4), now);
        assert_eq!(shelf.get("/", 5, now).unwrap().mark, 5);
        assert!(shelf.get("/", 6, now).is_none());
        shelf.put("/".to_owned(), page(3, 6), now);
        assert_eq!(shelf.get("/", 6, now).unwrap().mark, 6);
        assert_eq!(weight(&shelf.answers()), page(3, 6).weight());
        // Once its time is over it gives way: the database has seen fewer changes than it had, since it was put back.
        shelf.put("/".to_owned(), page(4, 1), LATER);
        assert_eq!(shelf.get("/", 1, now).unwrap().mark, 1);
        assert_eq!(weight(&shelf.answers()), page(4, 1).weight());
    }

    #[test]
    fn one_draws_and_the_others_wait_unless_they_know_of_a_later_change() {
        let shelf = Arc::new(Shelf::default());
        let Turn::Draws(first) = shelf.turn("/", 5) else {
            panic!("the first draws")
        };
        assert!(matches!(shelf.turn("/", 5), Turn::Waits(_)));
        assert!(
            matches!(shelf.turn("/", 4), Turn::Waits(_)),
            "told by a copy that is behind"
        );
        assert!(matches!(shelf.turn("/other", 5), Turn::Draws(_)));
        let Turn::Draws(second) = shelf.turn("/", 6) else {
            panic!("it may have been read before the change")
        };
        // The first one's end isn't the second one's.
        drop(first);
        assert!(matches!(shelf.turn("/", 6), Turn::Waits(_)));
        drop(second);
        assert!(matches!(shelf.turn("/", 6), Turn::Draws(_)));
        assert!(
            shelf.flights().is_empty(),
            "nothing is left of a drawing that has ended"
        );
    }

    /// Waits for what comes, in a runtime of its own.
    fn arrived(out: watch::Receiver<Option<Come>>) -> Option<Come> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(arrival(out))
    }

    #[test]
    fn who_waits_is_told_what_came_and_when_nothing_does() {
        let shelf = Arc::new(Shelf::default());
        let (Turn::Draws(landing), Turn::Waits(out)) = (shelf.turn("/", 5), shelf.turn("/", 5)) else {
            panic!("one draws and one waits")
        };
        landing.lands(Come::There("/blog/hello".to_owned()));
        assert!(matches!(arrived(out), Some(Come::There(address)) if address == "/blog/hello"));

        let (Turn::Draws(landing), Turn::Waits(out)) = (shelf.turn("/", 5), shelf.turn("/", 5)) else {
            panic!("one draws and one waits")
        };
        drop(landing);
        assert!(arrived(out).is_none());
    }
}

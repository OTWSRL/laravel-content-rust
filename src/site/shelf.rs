//! What this copy of the site has in memory: the answers it has sent, ready to be sent again, what it knows of the site, how many
//! entries its lists have, what the application has read for itself, and one drawing for all who wait for the same page.

use std::any::TypeId;
use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use laravel::time::Timestamp;
use tokio::sync::watch;

use super::facts::Facts;
use super::kept::Kept;
use super::numbers::Numbers;
use super::remembered::Remembered;

/// The most memory that answers take, in bytes: a thousand pages of the usual size.
const MOST: usize = 24 * 1024 * 1024;

/// How many languages what is known of the site is kept in.
const LANGUAGES: usize = 16;

/// How many values of the application's own are remembered: a few types, each in the languages that are asked for most. An
/// application may take the language from a request, and then whoever asks can think of any number.
const REMEMBERED: usize = 64;

/// What came of looking for what is at an address.
#[derive(Debug, Clone)]
pub(crate) enum Come {
    /// An answer, for everybody.
    Kept(Arc<Kept>),
    /// The page is at another address.
    There(String),
    /// Nothing is there. Of a page that says so one is kept for all of them, and this is for the answers that aren't a page.
    Nothing,
    /// It could not be drawn, and why.
    Failed(Arc<str>),
}

/// What is kept of one database's site.
#[derive(Debug)]
pub(crate) struct Shelf {
    answers: Halves<String, Arc<Kept>>,
    flights: Mutex<HashMap<String, Flight>>,
    /// What is the same for every page, by its language.
    facts: Halves<String, Arc<Facts>>,
    /// How many entries each list has, in every language.
    numbers: Arc<Numbers>,
    /// What the application has read for itself, by its language and its type.
    remembered: Halves<(String, TypeId), Remembered>,
}

impl Default for Shelf {
    fn default() -> Self {
        Self {
            answers: Halves::of(MOST),
            flights: Mutex::default(),
            facts: Halves::of(LANGUAGES),
            numbers: Arc::default(),
            remembered: Halves::of(REMEMBERED),
        }
    }
}

/// Something that was made of what the database said, and is kept for as long as it is right.
pub(crate) trait Lasting: Clone {
    /// How many changes the site had seen before anything was read for it.
    fn mark(&self) -> i64;

    /// When it isn't right any more by itself: a planned entry is public then, or it is old.
    fn until(&self) -> Timestamp;

    /// How much of the room it takes.
    fn weight(&self) -> usize {
        1
    }

    /// Whether it is still right at `now`, for somebody who was told that the site has seen `mark` changes.
    fn is_right(&self, mark: i64, now: Timestamp) -> bool {
        self.mark() >= mark && now < self.until()
    }
}

/// What is kept of one sort, by its name, in two halves. What is asked for moves to the new one. When that is full, the old one is
/// let go with all that nobody asked for meanwhile, and the new one is old.
#[derive(Debug)]
pub(crate) struct Halves<K, V>(Mutex<Both<K, V>>);

#[derive(Debug)]
struct Both<K, V> {
    /// How much they take together, at the most.
    room: usize,
    new: HashMap<K, V>,
    old: HashMap<K, V>,
    /// How much the new ones take.
    weight: usize,
}

impl<K: Eq + Hash, V: Lasting> Halves<K, V> {
    /// Nothing yet, and never more than takes `room`.
    pub(crate) fn of(room: usize) -> Self {
        Self(Mutex::new(Both {
            room,
            new: HashMap::new(),
            old: HashMap::new(),
            weight: 0,
        }))
    }

    fn both(&self) -> MutexGuard<'_, Both<K, V>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is kept under `name`, where it is still right.
    pub(crate) fn get<N>(&self, name: &N, mark: i64, now: Timestamp) -> Option<V>
    where
        K: Borrow<N>,
        N: Eq + Hash + ?Sized,
    {
        self.both().get(name).filter(|kept| kept.is_right(mark, now))
    }

    /// Keeps `kept` under `name`, unless what is there is of a later moment and still right at `now`.
    pub(crate) fn put(&self, name: K, kept: V, now: Timestamp) {
        let mut both = self.both();
        // What isn't right any more gives way to what was made under a lower number too: the database was put back then, and has
        // seen fewer changes than it had.
        if both
            .get(&name)
            .is_none_or(|there| there.mark() <= kept.mark() || !there.is_right(kept.mark(), now))
        {
            both.put(name, kept);
        }
    }
}

impl<K: Eq + Hash, V: Lasting> Both<K, V> {
    fn get<N>(&mut self, name: &N) -> Option<V>
    where
        K: Borrow<N>,
        N: Eq + Hash + ?Sized,
    {
        if let Some(kept) = self.new.get(name) {
            return Some(kept.clone());
        }
        let (name, kept) = self.old.remove_entry(name)?;
        self.put(name, kept.clone());

        Some(kept)
    }

    fn put(&mut self, name: K, kept: V) {
        let weight = kept.weight();
        // One that takes the room of a hundred others isn't worth them.
        if weight > self.room / 8 {
            self.forget(&name);
            return;
        }
        if self.weight + weight > self.room / 2 {
            self.old = std::mem::take(&mut self.new);
            self.weight = 0;
        }
        self.forget(&name);
        self.weight += weight;
        self.new.insert(name, kept);
    }

    fn forget(&mut self, name: &K) {
        self.old.remove(name);
        if let Some(kept) = self.new.remove(name) {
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
    fn flights(&self) -> MutexGuard<'_, HashMap<String, Flight>> {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer that is kept for `address`, where it is still right.
    pub(crate) fn get(&self, address: &str, mark: i64, now: Timestamp) -> Option<Arc<Kept>> {
        self.answers.get(address, mark, now)
    }

    /// Keeps `kept` for `address`.
    pub(crate) fn put(&self, address: String, kept: Arc<Kept>, now: Timestamp) {
        self.answers.put(address, kept, now);
    }

    /// What is known of the site in `locale`, where it is still right.
    pub(crate) fn facts(&self, locale: &str, mark: i64, now: Timestamp) -> Option<Arc<Facts>> {
        self.facts.get(locale, mark, now)
    }

    /// Keeps what was `learned` of the site.
    pub(crate) fn learn(&self, learned: Arc<Facts>, now: Timestamp) {
        self.facts.put(learned.locale.clone(), learned, now);
    }

    /// Where it is kept how many entries each list has.
    pub(crate) fn numbers(&self) -> Arc<Numbers> {
        Arc::clone(&self.numbers)
    }

    /// Where it is kept what the application has read for itself.
    pub(crate) const fn remembered(&self) -> &Halves<(String, TypeId), Remembered> {
        &self.remembered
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
    use super::super::numbers::{List, Number};
    use super::*;
    use crate::entry::Kind;
    use crate::term::TermKind;

    const LATER: Timestamp = Timestamp::MAX;

    fn page(size: usize, mark: i64) -> Arc<Kept> {
        Arc::new(Kept::new(StatusCode::OK, HTML, "x".repeat(size), mark, LATER))
    }

    fn weight<K: Eq + Hash, V: Lasting>(halves: &Halves<K, V>) -> usize {
        let both = halves.both();

        both.new.values().chain(both.old.values()).map(Lasting::weight).sum()
    }

    #[test]
    fn the_shelf_takes_so_much_and_no_more_and_keeps_what_is_asked_for() {
        let shelf = Shelf::default();
        let now = Timestamp::UNIX_EPOCH;
        shelf.put("/asked".to_owned(), page(100_000, 1), now);
        for number in 0..1_000 {
            shelf.put(format!("/{number}"), page(100_000, 1), now);
            assert!(shelf.get("/asked", 1, now).is_some(), "{number}");
            assert!(weight(&shelf.answers) <= MOST);
        }
        assert!(shelf.get("/0", 1, now).is_none());
        assert!(shelf.get("/999", 1, now).is_some());
        let both = shelf.answers.both();
        assert_eq!(both.weight, both.new.values().map(Lasting::weight).sum::<usize>());
    }

    #[test]
    fn a_page_as_large_as_a_hundred_others_is_sent_and_not_kept() {
        let shelf = Shelf::default();
        let now = Timestamp::UNIX_EPOCH;
        shelf.put("/large".to_owned(), page(1_000, 1), now);
        shelf.put("/large".to_owned(), page(MOST / 8, 2), now);
        assert!(shelf.get("/large", 0, now).is_none());
        assert_eq!(shelf.answers.both().weight, 0);
    }

    #[test]
    fn so_many_lists_have_their_number_kept_and_no_page_makes_room_for_them() {
        let shelf = Shelf::default();
        let numbers = shelf.numbers();
        let now = Timestamp::UNIX_EPOCH;
        // They fill one half.
        let pages: Vec<String> = (0..400).map(|number| format!("/blog/post-{number}")).collect();
        for address in &pages {
            shelf.put(address.clone(), page(1, 20_000), now);
        }
        let number = |entries| Number {
            entries,
            mark: 1,
            until: LATER,
        };
        let asked = List::Of(Kind::Post);
        numbers.put(asked.clone(), number(7), now);
        for tag in 0..10_000 {
            numbers.put(List::Under(TermKind::Tag, format!("tag-{tag}")), number(1), now);
            assert!(
                numbers.get(&asked, 1, now).is_some_and(|number| number.entries == 7),
                "{tag}"
            );
        }
        let kept = weight(&numbers);
        assert!((2_000..=4_000).contains(&kept), "{kept}");
        assert!(pages.iter().all(|address| shelf.get(address, 1, now).is_some()));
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
        assert_eq!(weight(&shelf.answers), page(3, 6).weight());
        // Once its time is over it gives way: the database has seen fewer changes than it had, since it was put back.
        shelf.put("/".to_owned(), page(4, 1), LATER);
        assert_eq!(shelf.get("/", 1, now).unwrap().mark, 1);
        assert_eq!(weight(&shelf.answers), page(4, 1).weight());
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

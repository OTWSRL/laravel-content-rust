//! What somebody typed, as the words that are looked for.
//!
//! Every word has to be there, and the last one may be the beginning of a word: somebody is still typing it. Nothing else of
//! what was typed means anything, neither to the program nor to a database: a word is letters and digits ([`words`](super::words)).

use std::ops::{ControlFlow, Range};

use laravel::db::Driver;

use super::spelling::{Mark, Spelling};
use super::words::{Read, each_word, is_written_without_spaces};

/// The most characters of a question that are looked at.
const LONGEST: usize = 120;

/// The most words of it. Each costs a database another look into its index.
const WORDS: usize = 8;

/// From so many letters on the last word may be the beginning of one. `go` and `ai` are whole words: as beginnings they would
/// find nearly everything, `good` and `air`, and cost the most. One character of a language without spaces says enough.
const BEGINS: usize = 3;

/// A word that nothing was found for is looked for without its ending once more, where it has so many letters.
const HAS_AN_ENDING: usize = 5;
/// So many letters an ending has at most, and so many of a word are left.
const ENDING: usize = 3;
const LEFT: usize = 4;

/// A word to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    word: String,
    /// Whether the words that begin with it are found as well.
    begins: bool,
}

/// What somebody typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Question {
    /// As it is shown again: on one line and no longer than is looked at.
    pub(crate) text: String,
    words: Vec<Asked>,
    /// The names in it that are put together, each in one: what has them so comes first.
    names: Vec<Asked>,
    /// Whether one of the words is enough.
    any: bool,
}

/// The sets of words that a database is asked for, in its own words: which entries have all that has to be there, and after
/// which of them those are put in order.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Asks {
    pub(crate) found: String,
    /// The first counts the most.
    pub(crate) first: Vec<String>,
}

impl Question {
    pub(crate) fn of(typed: &str) -> Self {
        let text = on_one_line(typed);
        let (mut words, mut names) = (Vec::<Asked>::new(), Vec::<Asked>::new());
        let add = |to: &mut Vec<Asked>, word: &str| {
            let word = Asked {
                word: word.to_owned(),
                begins: false,
            };
            if !to.contains(&word) {
                to.push(word);
            }
        };
        let mut more_than_enough = false;
        // Where the last word ends up, which may be one that was there before.
        let mut last = None;
        each_word(&text, |read, _| {
            let word = match read {
                // A name is looked for as it was typed. That it has parts is known from the text it is in.
                Read::Part(_) => return ControlFlow::Continue(()),
                Read::Joined(name, _) => {
                    add(&mut names, name);
                    last = last.take().map(|(word, _)| (word, Some(name.to_owned())));

                    return ControlFlow::Continue(());
                }
                // The last of a row is in the pair before it.
                Read::Last { alone: false, .. } => return ControlFlow::Continue(()),
                Read::Word(word) => word.to_owned(),
                Read::Pair(first, second, _) => String::from_iter([first, second]),
                Read::Last { character, .. } => character.to_string(),
            };
            if words.len() == WORDS && !words.iter().any(|one| one.word == word) {
                more_than_enough = true;

                return ControlFlow::Break(());
            }
            add(&mut words, &word);
            last = Some((word, None));

            ControlFlow::Continue(())
        });
        // One character of a row without spaces is the beginning of two wherever it stands: no text has it by itself but at the
        // end of a row.
        for asked in words.iter_mut().filter(|asked| is_one_of_a_row(&asked.word)) {
            asked.begins = true;
        }
        if let Some((word, name)) = last.filter(|_| !more_than_enough) {
            for (all, last) in [(&mut words, Some(word)), (&mut names, name)] {
                let last = last.filter(|last| may_begin(last));
                if let Some(asked) = last.and_then(|last| all.iter_mut().find(|asked| asked.word == last)) {
                    asked.begins = true;
                }
            }
        }

        Self {
            text,
            words,
            names,
            any: false,
        }
    }

    /// The same where one of the words is enough, each of which may be the beginning of one.
    pub(crate) fn any(mut self) -> Self {
        self.any = true;
        for asked in self.words.iter_mut().chain(&mut self.names) {
            asked.begins = may_begin(&asked.word);
        }

        self
    }

    /// Whether there is anything to look for.
    pub(crate) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// What is looked for where nothing was found for this, one after the other: the words without their endings, by one letter first
    /// (`menus` finds `menu`) and then by more (`menus` and `gardening` find `garden`).
    pub(crate) fn without_endings(&self) -> impl Iterator<Item = Self> {
        let mut last = self.clone();

        [1, ENDING].into_iter().filter_map(move |ending| {
            let mut shorter = self.clone();
            for asked in &mut shorter.words {
                asked.lose(ending);
            }
            // Written in one it isn't there, or it had been found.
            shorter.names.clear();
            if shorter.words == last.words {
                return None;
            }
            last = shorter.clone();

            Some(shorter)
        })
    }

    /// What `driver` is asked for this.
    pub(crate) fn asks(&self, driver: Driver) -> Asks {
        let spelling = Spelling::of(driver);
        let set = |words: &[Asked], mark: Mark, all: bool| {
            let mut set = String::new();
            for asked in words {
                let (before, behind) = match driver {
                    Driver::Postgres => ("'", if asked.begins { "':*" } else { "'" }),
                    Driver::Sqlite => ("\"", if asked.begins { "\"*" } else { "\"" }),
                    _ => (if all { "+" } else { "" }, if asked.begins { "*" } else { "" }),
                };
                if !set.is_empty() {
                    set.push_str(match (driver, all) {
                        (Driver::Postgres, true) => " & ",
                        (Driver::Postgres, false) => " | ",
                        (Driver::Sqlite, true) => " AND ",
                        (Driver::Sqlite, false) => " OR ",
                        _ => " ",
                    });
                }
                set.push_str(before);
                spelling.write(mark, &asked.word, &mut set);
                set.push_str(behind);
            }

            set
        };
        let several = self.words.len() > 1;
        let mut first = vec![set(&self.words, Mark::InTitle, true)];
        if !self.names.is_empty() {
            first.push(set(&self.names, Mark::IsThere, true));
        }
        if self.any && several {
            first.push(set(&self.words, Mark::IsThere, true));
        }
        if several {
            first.push(set(&self.words, Mark::InTitle, false));
        }
        first.push(set(&self.words, Mark::Often, !self.any));

        Asks {
            found: set(&self.words, Mark::IsThere, !self.any),
            first,
        }
    }

    /// How many there are that [`finds`](Self::finds) can find.
    pub(crate) fn words(&self) -> usize {
        self.words.len() + self.names.len()
    }

    /// Which of its words a word of a text is, where it is one of them, and how much of the text that is: what was `read` stands
    /// at `place`.
    pub(crate) fn finds(&self, read: Read<'_>, place: Range<usize>) -> Option<(usize, Range<usize>)> {
        let mut both = [0; 8];
        // What the first word of a name begins with was found in that, and the rest of the name has nothing to do with it.
        let mut longer_than = 0;
        let (word, second) = match read {
            Read::Word(word) | Read::Part(word) => (word, None),
            Read::Joined(name, first) => {
                longer_than = first;
                (name, None)
            }
            Read::Pair(first, second, at) => {
                let begins = first.encode_utf8(&mut both).len();
                let ends = begins + second.encode_utf8(&mut both[begins..]).len();
                (std::str::from_utf8(&both[..ends]).ok()?, Some(at))
            }
            Read::Last { character, .. } => (&*character.encode_utf8(&mut both), None),
        };
        let found = self.words.iter().chain(&self.names).position(|asked| {
            word == asked.word || asked.begins && asked.word.len() > longer_than && word.starts_with(&asked.word)
        })?;
        // One character was typed, and the one beside it wasn't.
        let ends = second.filter(|_| self.words.get(found).is_some_and(|asked| is_one_of_a_row(&asked.word)));

        Some((found, place.start..ends.unwrap_or(place.end)))
    }
}

impl Asked {
    /// Takes up to `ending` letters off its end and has it be the beginning of a word. A short word has no ending, and neither
    /// has one with a digit: `php8` is no kind of `php7`.
    fn lose(&mut self, ending: usize) {
        let letters = self.word.chars().count();
        if letters < HAS_AN_ENDING || is_of_a_row(&self.word) || self.word.chars().any(char::is_numeric) {
            return;
        }
        let left = (letters - ending.min(letters)).max(LEFT);
        self.word = self.word.chars().take(left).collect();
        self.begins = true;
    }
}

/// Whether the words that begin with `word` are worth looking for. Two characters of a row without spaces are all that is kept of
/// one, so nothing begins with them.
fn may_begin(word: &str) -> bool {
    is_one_of_a_row(word) || (!is_of_a_row(word) && word.chars().count() >= BEGINS)
}

/// Whether `word` is of a script that is written without spaces.
fn is_of_a_row(word: &str) -> bool {
    word.chars().next().is_some_and(is_written_without_spaces)
}

fn is_one_of_a_row(word: &str) -> bool {
    is_of_a_row(word) && word.chars().count() == 1
}

/// The beginning of `typed` with one space wherever something stood between two words that isn't shown. A word that it ends in the
/// middle of is the last one, and so the beginning of one.
fn on_one_line(typed: &str) -> String {
    let mut line = String::new();
    let (mut room, mut space) = (LONGEST, false);
    for character in typed.chars() {
        if character.is_whitespace() || character.is_control() {
            space = !line.is_empty();
            continue;
        }
        let takes = 1 + usize::from(space);
        if takes > room {
            break;
        }
        if std::mem::take(&mut space) {
            line.push(' ');
        }
        line.push(character);
        room -= takes;
    }

    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What PostgreSQL is asked for `typed`, and by which of it that is put in order.
    fn asks(typed: &str) -> (String, Vec<String>) {
        let Asks { found, first } = Question::of(typed).asks(Driver::Postgres);

        (found, first)
    }

    fn found(typed: &str) -> String {
        asks(typed).0
    }

    #[test]
    fn every_word_has_to_be_there_and_the_last_may_go_on() {
        assert_eq!(found("Water the GARDEN"), "'water' & 'the' & 'garden':*");
        // Too short to be the beginning of anything in particular.
        assert_eq!(found("learn go"), "'learn' & 'go'");
        assert_eq!(found("C++"), "'c'");
        // A word is looked for once, and the last one is the last wherever it stood before.
        assert_eq!(found("garden water Garden"), "'garden':* & 'water'");
        assert_eq!(found("?! - &"), "");
        assert!(Question::of(" ?! \0 ").is_empty());
    }

    #[test]
    fn what_has_the_words_in_its_title_comes_first() {
        let (_, first) = asks("water garden");
        assert_eq!(
            first,
            [
                "'+water' & '+garden':*",
                "'+water' | '+garden':*",
                "'=water' & '=garden':*"
            ]
        );
        assert_eq!(asks("garden").1, ["'+garden':*", "'=garden':*"]);
    }

    #[test]
    fn a_name_is_looked_for_by_its_words_and_as_it_is_written_comes_first() {
        let (found, first) = asks("content_menu_items");
        assert_eq!(found, "'content' & 'menu' & 'items':*");
        assert_eq!(first[1], "'contentmenuitems':*");
        let (found, first) = asks("Admin::menu wp_query x");
        assert_eq!(found, "'admin' & 'menu' & 'wp' & 'query' & 'x'");
        assert_eq!(first[1], "'adminmenu' & 'wpquery'");
        // A capital within it is no sign that somebody typed two words.
        assert_eq!(asks("WordPress").0, "'wordpress':*");
        assert_eq!(asks("WordPress").1.len(), 2);
    }

    #[test]
    fn a_language_without_spaces_is_looked_for_by_two_characters() {
        assert_eq!(found("東京都"), "'東京' & '京都'");
        assert_eq!(found("東"), "'東':*");
        // One by itself is the beginning of two, wherever it was typed.
        assert_eq!(found("東 京都"), "'東':* & '京都'");
    }

    #[test]
    fn a_question_has_an_end() {
        let question = Question::of(&"é".repeat(400));
        assert_eq!(question.text.chars().count(), 120);
        assert_eq!(found(&"é".repeat(400)), format!("'{}':*", "e".repeat(40)));
        let words: Vec<String> = ('a'..='z').map(|letter| letter.to_string().repeat(4)).collect();
        // The eighth isn't the last that was typed.
        assert!(found(&words.join(" ")).ends_with(" & 'hhhh'"));
        assert!(found(&words[..8].join(" ")).ends_with(" & 'hhhh':*"));
        assert!(found(&format!("{} aaaa", words[..8].join(" "))).starts_with("'aaaa':* & "));
    }

    #[test]
    fn it_is_shown_as_it_was_typed_on_one_line() {
        let text = |typed: &str| Question::of(typed).text;
        assert_eq!(
            text("  Water\t\n the \u{0}\u{1b}<b>garden</b> "),
            "Water the <b>garden</b>"
        );
        assert_eq!(text(""), "");
        // No space at its end, and no letter more than are looked at.
        assert_eq!(text(&"ab ".repeat(100)).chars().count(), 119);
    }

    #[test]
    fn a_word_that_nothing_has_is_looked_for_without_its_ending() {
        let tries = |typed: &str| {
            let question = Question::of(typed);

            question
                .without_endings()
                .map(|shorter| shorter.asks(Driver::Postgres).found)
                .collect::<Vec<_>>()
        };
        assert_eq!(tries("the menus"), ["'the' & 'menu':*"]);
        assert_eq!(
            tries("gardening berries"),
            ["'gardenin':* & 'berrie':*", "'garden':* & 'berr':*"]
        );
        // A short word has none, and a number is another number without its end.
        assert_eq!(tries("roses are 2027 php82"), ["'rose':* & 'are' & '2027' & 'php82':*"]);
        assert_eq!(tries("go"), Vec::<String>::new());
        assert_eq!(tries("東京都"), Vec::<String>::new());
    }

    #[test]
    fn one_of_the_words_is_enough_where_that_is_asked_for() {
        let asks = Question::of("water garden go").any().asks(Driver::Postgres);
        assert_eq!(asks.found, "'water':* | 'garden':* | 'go'");
        assert_eq!(asks.first[0], "'+water':* & '+garden':* & '+go'");
        assert_eq!(asks.first[1], "'water':* & 'garden':* & 'go'");
        assert_eq!(asks.first[2], "'+water':* | '+garden':* | '+go'");
    }

    #[test]
    fn each_database_is_asked_in_its_own_words() {
        let question = Question::of("Élan garden");
        let asks = question.asks(Driver::Sqlite);
        assert_eq!(asks.found, "\"elan\" AND \"garden\"*");
        assert_eq!(asks.first[1], "\"+elan\" OR \"+garden\"*");
        for driver in [Driver::MySql, Driver::MariaDb] {
            let asks = question.asks(driver);
            assert_eq!(asks.found, "+zzelan +zzgarden*");
            assert_eq!(
                asks.first,
                ["+ztelan +ztgarden*", "ztelan ztgarden*", "+zmelan +zmgarden*"]
            );
        }
        assert_eq!(Question::of("東").asks(Driver::MySql).found, "+zzGT7*");
    }

    /// Whatever somebody types, a database reads words in it and nothing of its own language.
    #[test]
    fn no_sign_reaches_a_database() {
        let typed =
            "'; drop table x; -- \" OR \"*\" NEAR(a b) title:x a:* <-> !b @> ~c (d) | {e} ^f \\ % _ \u{FF07} \u{2019}";
        for driver in [Driver::Postgres, Driver::MySql, Driver::MariaDb, Driver::Sqlite] {
            let asks = Question::of(typed).asks(driver);
            for set in [asks.found].into_iter().chain(asks.first) {
                let rest: String = match driver {
                    Driver::Postgres => set.replace(":*", "").split(['\'', '&', '|', ' ', '+', '=']).collect(),
                    Driver::Sqlite => set.replace("\"*", "\"").split(['"', ' ', '+', '=']).collect(),
                    _ => set.split(['+', '*', ' ']).collect(),
                };
                assert!(rest.chars().all(char::is_alphanumeric), "{driver:?}: {set}");
            }
        }
    }
}

//! What is kept of an entry for the search: each of its words once, and with it whether the title has it and whether the text
//! says it often.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use sha2::{Digest, Sha256};

use crate::site::Plain;

use super::spelling::{Mark, Spelling};
use super::words::{Read, each_word};

/// So often a text says a word that it says often. What stands in a heading or in the excerpt counts for that at once.
const OFTEN: u8 = 3;

/// The most bytes that the words of one entry take. PostgreSQL has room for 1,048,575 of them in a row, and a save must not
/// fail for what somebody wrote. Words that come after as many others aren't found.
const MOST: usize = 1_000_000;

/// By which rules the words are made. It is raised with every change of them: each row is another one then, and
/// `content:search` writes it anew.
const RULES: u8 = 1;

/// The words of an entry as its row in the table has them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) words: String,
    /// What the words come to, in 32 digits: another number wherever a word is another one.
    pub(crate) checksum: String,
}

impl Kept {
    /// What is kept of an entry with this title and this excerpt, which are text, and this body, which is HTML.
    pub(crate) fn of(spelling: Spelling, title: &str, excerpt: &str, body: &str) -> Self {
        let mut words = Words::default();
        words.read(title, |_| Place::Title);
        words.read(excerpt, |_| Place::Lead);
        let body = Plain::of(body);
        let mut headings = body.headings.iter().peekable();
        words.read(&body.text, |at| {
            while headings.next_if(|heading| heading.place.end <= at).is_some() {}
            let is_in_one = headings.peek().is_some_and(|heading| heading.place.start <= at);

            if is_in_one { Place::Lead } else { Place::Text }
        });
        let words = words.written(spelling);
        let digest = Sha256::new().chain_update([RULES]).chain_update(&words).finalize();

        Self {
            checksum: digest.iter().take(16).map(|byte| format!("{byte:02x}")).collect(),
            words,
        }
    }
}

/// Where a word stands in an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Title,
    /// What says what the text is about: its headings and the excerpt.
    Lead,
    Text,
}

/// What is known of a word.
#[derive(Debug, Default)]
struct Said {
    times: u8,
    often: bool,
    in_title: bool,
}

#[derive(Debug)]
struct Words {
    all: BTreeMap<String, Said>,
    /// How many bytes there is room for still.
    room: usize,
}

impl Default for Words {
    fn default() -> Self {
        Self {
            all: BTreeMap::new(),
            room: MOST,
        }
    }
}

impl Words {
    /// Takes the words of `text`. `place` says where one stands that begins at a byte of it.
    fn read(&mut self, text: &str, mut place: impl FnMut(usize) -> Place) {
        let mut pair = String::new();
        each_word(text, |word, at| {
            let word = match word {
                Read::Word(word) | Read::Part(word) | Read::Joined(word, _) => word,
                Read::Pair(first, second, _) => {
                    pair.clear();
                    pair.extend([first, second]);
                    &pair
                }
                Read::Last { character, .. } => {
                    pair.clear();
                    pair.push(character);
                    &pair
                }
            };
            self.take(word, place(at.start));

            ControlFlow::Continue(())
        });
    }

    fn take(&mut self, word: &str, place: Place) {
        // With what stands in front of it, and a space behind.
        let takes = word.len() + 2;
        let mut fits = || {
            let left = self.room.checked_sub(takes);
            self.room = left.unwrap_or(self.room);

            left.is_some()
        };
        if !self.all.contains_key(word) {
            if !fits() {
                return;
            }
            self.all.insert(word.to_owned(), Said::default());
        }
        let Some(said) = self.all.get_mut(word) else {
            return;
        };
        if place == Place::Title {
            said.in_title = said.in_title || fits();
            return;
        }
        said.times = said.times.saturating_add(1);
        if !said.often && (place == Place::Lead || said.times >= OFTEN) {
            said.often = fits();
        }
    }

    /// All of them, in the order of their letters, with a space between two.
    fn written(&self, spelling: Spelling) -> String {
        let mut written = String::with_capacity(MOST - self.room);
        for (word, said) in &self.all {
            let marks = [
                (Mark::IsThere, true),
                (Mark::InTitle, said.in_title),
                (Mark::Often, said.often),
            ];
            for (mark, _) in marks.into_iter().filter(|(_, is_so)| *is_so) {
                if !written.is_empty() {
                    written.push(' ');
                }
                spelling.write(mark, word, &mut written);
            }
        }

        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(title: &str, excerpt: &str, body: &str) -> String {
        Kept::of(Spelling::Letters, title, excerpt, body).words
    }

    #[test]
    fn a_word_is_kept_once_with_what_is_said_of_it() {
        assert_eq!(
            words("Hello World", "", "<p>world, a world</p>"),
            "a hello +hello world +world"
        );
        // Three times, in a heading, in the excerpt.
        assert_eq!(words("", "", "a b a b a"), "a =a b");
        assert_eq!(
            words("", "", "<p>a</p><h2>b c</h2><p>d</p><h3>e</h3>f"),
            "a b =b c =c d e =e f"
        );
        assert_eq!(words("", "Lead", "text"), "lead =lead text");
        assert_eq!(words("東京都", "", ""), "京都 +京都 東京 +東京 都 +都");
        assert_eq!(words("wp_query", "", ""), "query +query wp +wp wpquery +wpquery");
        assert_eq!(words("", "", ""), "");
    }

    #[test]
    fn what_no_visitor_reads_is_not_kept() {
        assert_eq!(
            words(
                "",
                "",
                "<!-- one --><script>two</script><style>three</style><img alt='four' src='/five'><p>six</p>"
            ),
            "six"
        );
    }

    #[test]
    fn the_checksum_is_another_where_a_word_is_and_the_same_where_none_is() {
        let of = |title: &str, body: &str| Kept::of(Spelling::Letters, title, "", body).checksum;
        let one = of("Title", "<p>one two</p>");

        assert_eq!(one.len(), 32);
        assert_eq!(one, of("TITLE", "<p class='lead'>two, <b>one</b></p>"));
        for other in [
            of("Title", "one two three"),
            of("", "title one two"),
            of("Title one", "one two"),
        ] {
            assert_ne!(one, other);
        }
    }

    #[test]
    fn a_text_of_nothing_but_new_words_fits_into_a_row() {
        // Two characters of four bytes each are a word, and no two of them are the same.
        let letters: Vec<char> = ('\u{20000}'..='\u{2A6DF}').collect();
        let mut text = String::new();
        for step in 1..13 {
            text.extend((0..letters.len()).map(|at| letters[at * step % letters.len()]));
        }
        assert!(text.chars().count() > 500_000);
        for spelling in [Spelling::Letters, Spelling::Ascii] {
            let kept = Kept::of(spelling, "東京", "", &format!("<h2>{text}</h2>"));
            let words = kept.words.split(' ');
            let letters: usize = words.map(str::len).sum();
            // In ASCII each of these letters takes five characters in place of four bytes.
            let most = if spelling == Spelling::Letters {
                MOST
            } else {
                MOST * 3 / 2
            };
            assert!((MOST / 2..=most).contains(&letters), "{spelling:?}: {letters}");
        }
    }
}

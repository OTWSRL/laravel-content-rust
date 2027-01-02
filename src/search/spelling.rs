//! How a word is written for a database, where it is kept and where it is looked for.

use laravel::db::Driver;

/// What is said of a word: that it is there, and beside that where. It stands in front of the word, and the word with it is
/// one by itself to the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    IsThere,
    /// The title has it.
    InTitle,
    /// The text says it often.
    Often,
}

/// How words are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spelling {
    /// In their own letters, for SQLite and PostgreSQL.
    Letters,
    /// In ASCII, for MySQL and MariaDB. Their index cuts a text into words by a list of letters of its own, in which the
    /// vowels of Hindi are none and nothing beyond the first 65,536 characters is one. And a connection may speak a character
    /// set that doesn't have a word's letters.
    Ascii,
}

/// The longest word that an index of MySQL's or MariaDB's takes has 84 characters, and the mark is two of them.
const LONGEST: usize = 82;

/// The digits of a letter's number. The column has a collation that holds `A` and `a` apart.
const DIGITS: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

impl Spelling {
    pub(crate) const fn of(driver: Driver) -> Self {
        match driver {
            Driver::MySql | Driver::MariaDb => Self::Ascii,
            _ => Self::Letters,
        }
    }

    /// Writes `word`, one that [`each_word`](super::words::each_word) has read, behind what is in `to`.
    ///
    /// Where a word begins with another in its own letters it does so as it is written, and nowhere else.
    pub(crate) fn write(self, mark: Mark, word: &str, to: &mut String) {
        to.push_str(match (self, mark) {
            (Self::Letters, Mark::IsThere) => "",
            (Self::Letters, Mark::InTitle) => "+",
            (Self::Letters, Mark::Often) => "=",
            // Two letters make the shortest word long enough for those servers, and the commonest one of none that they
            // leave out.
            (Self::Ascii, Mark::IsThere) => "zz",
            (Self::Ascii, Mark::InTitle) => "zt",
            (Self::Ascii, Mark::Often) => "zm",
        });
        match self {
            Self::Letters => to.push_str(word),
            Self::Ascii => in_ascii(word, to),
        }
    }
}

/// Writes `word` with the small letters and digits of ASCII as they are and any other letter by its number: three characters
/// that begin with a capital, or behind a `_` four where the number is a large one.
fn in_ascii(word: &str, to: &mut String) {
    let end = to.len() + LONGEST;
    for letter in word.chars() {
        let number = u32::from(letter);
        let (first, digits) = match number {
            ..=0x7F => (letter, 0),
            0x80..=0xFFFF => (char::from(b'A' + digit(number, 2)), 2),
            _ => ('_', 4),
        };
        if to.len() + 1 + digits as usize > end {
            break;
        }
        to.push(first);
        for place in (0..digits).rev() {
            to.push(char::from(DIGITS[usize::from(digit(number, place))]));
        }
    }
}

/// The digit of `number` at `place`, the last one being at 0.
const fn digit(number: u32, place: u32) -> u8 {
    (number / 62_u32.pow(place) % 62) as u8
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn ascii(word: &str) -> String {
        let mut written = String::new();
        Spelling::Ascii.write(Mark::IsThere, word, &mut written);

        written
    }

    #[test]
    fn a_word_has_its_mark_in_front_of_it() {
        let all = |spelling: Spelling| {
            [Mark::IsThere, Mark::InTitle, Mark::Often].map(|mark| {
                let mut written = "before ".to_owned();
                spelling.write(mark, "élan2", &mut written);
                written
            })
        };

        assert_eq!(
            all(Spelling::Letters),
            ["before élan2", "before +élan2", "before =élan2"]
        );
        assert_eq!(
            all(Spelling::Ascii),
            ["before zzA3Llan2", "before ztA3Llan2", "before zmA3Llan2"]
        );
    }

    #[test]
    fn every_letter_is_written_in_ascii_by_itself() {
        let mut all = HashSet::new();
        for letter in char::MIN..=char::MAX {
            if !letter.is_alphanumeric() || letter.is_ascii_uppercase() {
                continue;
            }
            let written = ascii(letter.encode_utf8(&mut [0; 4])).split_off(2);
            assert!(
                written.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
                "{letter}: {written}"
            );
            assert!(all.insert(written.clone()), "{letter}: {written} is another's");
        }
        // None begins with another's, so a word begins with the same letters as it did.
        for written in &all {
            for end in 1..written.len() {
                assert!(!all.contains(&written[..end]), "{written}");
            }
        }
        assert!(all.len() > 130_000, "{}", all.len());
    }

    #[test]
    fn a_word_is_no_longer_than_an_index_takes_and_ends_with_a_whole_letter() {
        for (letter, fit) in [("a", 82), ("ж", 27), ("𐐨", 16), ("東", 27)] {
            let written = ascii(&letter.repeat(200));
            let one = ascii(letter).len() - 2;
            assert_eq!(written.len(), 2 + fit * one, "{letter}");
            assert_eq!(written, format!("zz{}", ascii(letter)[2..].repeat(fit)));
        }
    }
}

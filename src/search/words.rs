//! The words of a text, as they are kept and as somebody asks for them.
//!
//! Each database would cut a text into words by rules of its own, leave out those it finds too short or too common, and
//! read signs in a question as a language. Here the program makes the words, of a text and of a question by the same rules,
//! and a database has nothing to do but find one again. So every database finds the same, and a word is letters and digits
//! and nothing else.
//!
//! - Capitals, accents and the points of Hebrew and Arabic make no difference, and neither do two ways of writing one letter:
//!   `Élan`, `elan` and `ÉLAN` are one word, and so are `Straße` and `strasse`.
//! - A name that is put together is found however somebody types it: by each of its words and as a whole. `content_menu_items`
//!   is `content`, `menu`, `items` and `contentmenuitems`, and `HttpClient` is `httpclient`, `http` and `client`.
//! - What is written without spaces has no words that a program could see without a dictionary. Of Chinese, Japanese, Korean,
//!   Thai, Lao, Khmer and Burmese every two characters that stand side by side are one.

use std::ops::{ControlFlow, Range};

use unicode_normalization::char::{compose, decompose_compatible};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

/// How many letters of a word count. Two that begin with as many of the same are one.
pub(crate) const LETTERS: usize = 40;

/// So many signs stand between two words of one name at most: `db::table`, `and/or`, `O'Brien`.
const SIGNS: usize = 2;

/// A word of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read<'a> {
    /// A word with something between it and the next.
    Word(&'a str),
    /// A part of the word that was handed out before it: a capital within a word begins another.
    Part(&'a str),
    /// The words that were handed out before it in one, where nothing but signs stands between them, and how long the first of
    /// them is.
    Joined(&'a str, usize),
    /// Two characters side by side, and where the second of them begins.
    Pair(char, char, usize),
    /// The last character of a row without spaces, by itself: nothing stands behind it. `alone` where nothing stands before
    /// it either.
    Last { character: char, alone: bool },
}

/// Hands each word of `text` to `take` with the place where it stands, as it comes to its end, until `take` has enough.
pub(crate) fn each_word(text: &str, take: impl FnMut(Read<'_>, Range<usize>) -> ControlFlow<()>) {
    let mut reader = Reader {
        take,
        word: Word::default(),
        name: Name::default(),
        row: None,
    };
    for (at, character) in text.char_indices() {
        let place = at..at + character.len_utf8();
        if reader.character(character, &place).is_break() {
            return;
        }
    }
    let _ = reader.end_of_name();
}

/// A word as far as it was read.
#[derive(Default)]
struct Word {
    /// Those of its letters that count, and how many they are.
    text: String,
    letters: usize,
    place: Range<usize>,
    /// Where another part begins, in `text` and in the text that is read.
    parts: Vec<(usize, usize)>,
    /// Whether a small letter or a digit stands at its end. A capital behind it begins another part.
    ends_small: bool,
    /// Where the last of several capitals stands. It begins another part where a word goes on with it: the `C` of `HTTPClient`,
    /// and not the `F` of `PDFs`.
    last_capital: Option<(usize, usize)>,
}

/// The words of a name as far as it was read.
#[derive(Default)]
struct Name {
    text: String,
    /// How many letters have room in it still.
    room: usize,
    place: Range<usize>,
    words: usize,
    /// How long the first of them is, in bytes.
    first: usize,
    /// The signs behind the last of them.
    signs: usize,
}

/// A row without spaces as far as it was read: its last character and the one before that, each with its place. A character
/// may come in parts, so the two are a word only once something else begins.
struct Row {
    before: Option<(char, Range<usize>)>,
    last: char,
    place: Range<usize>,
}

struct Reader<T> {
    take: T,
    word: Word,
    name: Name,
    row: Option<Row>,
}

impl<T: FnMut(Read<'_>, Range<usize>) -> ControlFlow<()>> Reader<T> {
    fn character(&mut self, character: char, place: &Range<usize>) -> ControlFlow<()> {
        if character.is_ascii() {
            return if character.is_ascii_alphanumeric() {
                self.letter(character.to_ascii_lowercase(), character.is_ascii_uppercase(), place)
            } else if character.is_ascii_punctuation() {
                self.sign()
            } else {
                self.end_of_name()
            };
        }
        let mut flow = ControlFlow::Continue(());
        // One character may be several letters: `ﬁ` is `fi`, and `é` is an `e` and its accent.
        decompose_compatible(character, |part| {
            if flow.is_continue() {
                flow = self.part(part, place);
            }
        });

        flow
    }

    fn part(&mut self, part: char, place: &Range<usize>) -> ControlFlow<()> {
        if is_an_accent(part) || is_layout(part) {
            self.belongs_to_the_last(place);
            return ControlFlow::Continue(());
        }
        let group = part.general_category_group();
        // A mark belongs to the letter before it. By itself it is none.
        let stands_alone = self.word.letters == 0 && self.row.is_none();
        if group == GeneralCategoryGroup::Mark && stands_alone {
            return self.end_of_name();
        }
        if group != GeneralCategoryGroup::Mark && !part.is_alphanumeric() {
            return match group {
                // The line in `½`: 1 and 2 are not 12.
                _ if part == '\u{2044}' => self.end_of_name(),
                GeneralCategoryGroup::Punctuation | GeneralCategoryGroup::Symbol => self.sign(),
                _ => self.end_of_name(),
            };
        }
        let is_a_capital = part.is_uppercase();
        for letter in part.to_lowercase() {
            match written_as(letter) {
                Some(letters) => {
                    for letter in letters.chars() {
                        self.letter(letter, is_a_capital, place)?;
                    }
                }
                None => self.letter(letter, is_a_capital, place)?,
            }
        }

        ControlFlow::Continue(())
    }

    /// What makes no difference is marked with the letter that it stands behind.
    fn belongs_to_the_last(&mut self, place: &Range<usize>) {
        if let Some(row) = &mut self.row {
            row.place.end = place.end;
        } else if self.word.letters > 0 {
            self.word.place.end = place.end;
        }
    }

    fn letter(&mut self, letter: char, is_a_capital: bool, place: &Range<usize>) -> ControlFlow<()> {
        if is_written_without_spaces(letter) {
            return self.in_a_row(letter, place);
        }
        if self.row.is_some() {
            self.end_of_name()?;
        }
        let word = &mut self.word;
        if word.letters == 0 {
            word.place.start = place.start;
        }
        word.place.end = place.end;
        if word.letters < LETTERS {
            let here = Some((word.text.len(), place.start));
            let begins = if is_a_capital {
                let begins = here.filter(|_| word.ends_small);
                word.last_capital = here.filter(|_| begins.is_none() && word.letters > 0);

                begins
            } else if letter.is_numeric() {
                word.last_capital = None;

                None
            } else {
                // One small letter behind it is an ending, and two are a word.
                word.last_capital.take_if(|_| word.ends_small)
            };
            word.parts.extend(begins);
            word.ends_small = !is_a_capital;
            word.text.push(letter);
            word.letters += 1;
        }

        ControlFlow::Continue(())
    }

    fn in_a_row(&mut self, character: char, place: &Range<usize>) -> ControlFlow<()> {
        if self.row.is_none() {
            self.end_of_name()?;
        }
        let Some(row) = &mut self.row else {
            self.row = Some(Row {
                before: None,
                last: character,
                place: place.clone(),
            });
            return ControlFlow::Continue(());
        };
        // A sound mark of a kana, or the next part of a Korean syllable: it is one character with the last.
        if let Some(one) = compose(row.last, character) {
            row.last = one;
            row.place.end = place.end;
            return ControlFlow::Continue(());
        }
        let last = (
            std::mem::replace(&mut row.last, character),
            std::mem::replace(&mut row.place, place.clone()),
        );
        let before = row.before.replace(last.clone());

        self.pair(before, &last)
    }

    /// Hands out the two that stand side by side, where there is one before the last.
    fn pair(&mut self, before: Option<(char, Range<usize>)>, (last, place): &(char, Range<usize>)) -> ControlFlow<()> {
        match before {
            Some((before, its)) => (self.take)(Read::Pair(before, *last, place.start), its.start..place.end),
            None => ControlFlow::Continue(()),
        }
    }

    /// What is neither a letter nor a space. The next word belongs to the same name when it follows at once.
    fn sign(&mut self) -> ControlFlow<()> {
        if self.row.is_some() {
            return self.end_of_name();
        }
        self.end_of_word(true)?;
        if self.name.words > 0 {
            self.name.signs += 1;
            if self.name.signs > SIGNS {
                return self.end_of_name();
            }
        }

        ControlFlow::Continue(())
    }

    /// Hands out the word and its parts, and keeps it where more of its name may follow.
    fn end_of_word(&mut self, may_go_on: bool) -> ControlFlow<()> {
        let Word {
            text,
            letters,
            place,
            parts,
            ..
        } = &self.word;
        if *letters == 0 {
            return ControlFlow::Continue(());
        }
        (self.take)(Read::Word(text), place.clone())?;
        let (mut from, mut start) = (0, place.start);
        let ends = (text.len(), place.end);
        for &(to, end) in parts.iter().chain((!parts.is_empty()).then_some(&ends)) {
            (self.take)(Read::Part(&text[from..to]), start..end)?;
            (from, start) = (to, end);
        }
        if may_go_on || self.name.words > 0 {
            self.name.add(text, *letters, place);
        }
        self.word.clear();

        ControlFlow::Continue(())
    }

    /// The end of a word, and of the name it is in, or of a row.
    fn end_of_name(&mut self) -> ControlFlow<()> {
        if let Some(Row { before, last, place }) = self.row.take() {
            let alone = before.is_none();
            self.pair(before, &(last, place.clone()))?;

            return (self.take)(Read::Last { character: last, alone }, place);
        }
        self.end_of_word(false)?;
        let is_one = self.name.words > 1;
        let flow = if is_one {
            (self.take)(Read::Joined(&self.name.text, self.name.first), self.name.place.clone())
        } else {
            ControlFlow::Continue(())
        };
        self.name.words = 0;

        flow
    }
}

impl Word {
    fn clear(&mut self) {
        self.text.clear();
        self.letters = 0;
        self.parts.clear();
        self.ends_small = false;
        self.last_capital = None;
    }
}

impl Name {
    fn add(&mut self, word: &str, letters: usize, place: &Range<usize>) {
        if self.words == 0 {
            self.text.clear();
            self.room = LETTERS;
            self.place.start = place.start;
        }
        if letters <= self.room {
            self.text.push_str(word);
        } else {
            self.text.extend(word.chars().take(self.room));
        }
        self.room = self.room.saturating_sub(letters);
        if self.words == 0 {
            self.first = self.text.len();
        }
        self.place.end = place.end;
        self.words += 1;
        self.signs = 0;
    }
}

/// Whether `part` is put on a letter, or says how it is read: with it and without it is one word.
///
/// Those of other scripts stay. In Hindi and in Thai such a mark is a vowel, and another word without it.
const fn is_an_accent(part: char) -> bool {
    matches!(part,
        '\u{0300}'..='\u{036F}' | '\u{0483}'..='\u{0489}'
        // Hebrew.
        | '\u{0591}'..='\u{05BD}' | '\u{05BF}' | '\u{05C1}' | '\u{05C2}' | '\u{05C4}' | '\u{05C5}' | '\u{05C7}'
        // Arabic, with the line that makes a word longer.
        | '\u{0610}'..='\u{061A}' | '\u{0640}' | '\u{064B}'..='\u{065F}' | '\u{0670}'
        | '\u{06D6}'..='\u{06DC}' | '\u{06DF}'..='\u{06E4}' | '\u{06E7}' | '\u{06E8}' | '\u{06EA}'..='\u{06ED}'
        | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}'
        // Which of its pictures a character is shown with.
        | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// Whether `part` is there for the layout alone, as the place where a long word may be broken: no word ends at it.
const fn is_layout(part: char) -> bool {
    matches!(part, '\u{00AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}')
}

/// The letters that stand for `letter` where it has no accent to take off: what people write who don't have it on their
/// keyboard, and one of two letters that are used for each other.
const fn written_as(letter: char) -> Option<&'static str> {
    Some(match letter {
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'ø' => "o",
        'đ' | 'ð' => "d",
        'þ' => "th",
        'ħ' => "h",
        'ı' => "i",
        'ł' => "l",
        'ŧ' => "t",
        // The one at the end of a Greek word.
        'ς' => "σ",
        // Arabic and Persian.
        'ى' | 'ی' => "ي",
        'ة' => "ه",
        'ک' => "ك",
        _ => return None,
    })
}

/// Whether `letter` is of a script that puts no space between its words, or glues to a word what belongs to it, as Korean does.
pub(super) const fn is_written_without_spaces(letter: char) -> bool {
    matches!(letter,
        // Thai and Lao, Burmese, Khmer, and their neighbours.
        '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{1950}'..='\u{19DF}'
        | '\u{1A20}'..='\u{1AAD}' | '\u{A980}'..='\u{A9FF}' | '\u{AA60}'..='\u{AADF}'
        // Korean.
        | '\u{1100}'..='\u{11FF}' | '\u{A960}'..='\u{A97F}' | '\u{AC00}'..='\u{D7FF}'
        // Chinese and Japanese.
        | '\u{3005}'..='\u{3007}' | '\u{3031}'..='\u{3035}' | '\u{3040}'..='\u{312F}' | '\u{31A0}'..='\u{31BF}'
        | '\u{31F0}'..='\u{31FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
        | '\u{20000}'..='\u{3FFFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of `text` as they are written down, each with the part of the text it was read from.
    fn read(text: &str) -> Vec<(String, &str)> {
        let mut all = Vec::new();
        each_word(text, |word, place| {
            let word = match word {
                Read::Word(word) | Read::Part(word) | Read::Joined(word, _) => word.to_owned(),
                Read::Pair(first, second, _) => format!("{first}{second}"),
                Read::Last { character, .. } => character.to_string(),
            };
            all.push((word, &text[place]));
            ControlFlow::Continue(())
        });

        all
    }

    fn words(text: &str) -> Vec<String> {
        read(text).into_iter().map(|(word, _)| word).collect()
    }

    #[test]
    fn a_word_is_letters_and_digits_alone() {
        assert_eq!(
            words("db::after_commit, \"don't\" (0.7.0) *NEAR/2* a&b|c <-> title:x;--"),
            [
                "db",
                "after",
                "commit",
                "dbaftercommit",
                "don",
                "t",
                "dont",
                "0",
                "7",
                "0",
                "070",
                "near",
                "2",
                "near2",
                "a",
                "b",
                "c",
                "abc",
                "title",
                "x",
                "titlex"
            ]
        );
        for nothing in [
            "",
            " \t\n",
            "!?&|:*'\"\\%_(){}[]<>^~@#$+-=",
            "\0\0",
            "\u{1F600}\u{2764}",
            "\u{301}\u{94D}",
        ] {
            assert!(words(nothing).is_empty(), "{nothing:?}: {:?}", words(nothing));
        }
    }

    #[test]
    fn capitals_and_accents_make_no_difference() {
        for (written, same) in [
            ("Élan ÉLAN élan e\u{301}lan", "elan"),
            ("Straße STRASSE strasse STRAẞE", "strasse"),
            ("ŒUVRE œuvre Oeuvre", "oeuvre"),
            ("Ørsted ørsted Orsted", "orsted"),
            ("İstanbul ISTANBUL ıstanbul", "istanbul"),
            ("ΟΔΟΣ οδός Οδος", "οδοσ"),
            ("ёлка ЕЛКА", "елка"),
            ("Đường đường duong", "duong"),
            ("ﬁnal ﬁnal final", "final"),
            ("שָׁלוֹם שלום", "שלום"),
            ("مُحَمَّد محمد محـمد", "محمد"),
            ("أحمد احمد", "احمد"),
            ("کتاب كتاب", "كتاب"),
        ] {
            for word in words(written) {
                assert_eq!(word, same, "of {written}");
            }
        }
    }

    #[test]
    fn a_vowel_of_hindi_is_no_accent() {
        assert_eq!(words("कुल कल हिन्दी"), ["कुल", "कल", "हिन्दी"]);
    }

    #[test]
    fn what_is_written_without_spaces_is_read_by_pairs() {
        assert_eq!(words("東京都"), ["東京", "京都", "都"]);
        assert_eq!(words("iPhone手机 猫"), ["iphone", "i", "phone", "手机", "机", "猫"]);
        assert_eq!(words("학교에서"), ["학교", "교에", "에서", "서"]);
        assert_eq!(words("ภาษา"), ["ภา", "าษ", "ษา", "า"]);
        // The same syllables in parts, and a kana whose sound mark is a character of its own, as a Mac writes file names.
        assert_eq!(words("\u{1112}\u{1161}\u{11AB}\u{1100}\u{116E}\u{11A8}"), words("한국"));
        assert_eq!(words("か\u{3099}き"), words("がき"));
        assert_eq!(words("ｶﾞｷ"), words("ガキ"));
        // Beyond the first 65,536.
        assert_eq!(words("𠮷野家"), ["𠮷野", "野家", "家"]);
    }

    #[test]
    fn a_word_knows_where_it_stands() {
        assert_eq!(
            read("Die Straße, ﬁx. 東京 x"),
            [
                ("die".to_owned(), "Die"),
                ("strasse".to_owned(), "Straße"),
                ("fix".to_owned(), "ﬁx"),
                ("東京".to_owned(), "東京"),
                ("京".to_owned(), "京"),
                ("x".to_owned(), "x"),
            ]
        );
        // The accent is a part of what is marked.
        assert_eq!(read("e\u{301}lan"), [("elan".to_owned(), "e\u{301}lan")]);
        assert_eq!(read("cafe\u{301}, "), [("cafe".to_owned(), "cafe\u{301}")]);
        assert_eq!(
            read("か\u{3099}き"),
            [("がき".to_owned(), "か\u{3099}き"), ("き".to_owned(), "き")]
        );
    }

    #[test]
    fn a_word_ends_where_a_person_sees_its_end() {
        assert_eq!(words("Donau\u{AD}dampf zero\u{200B}width"), ["donaudampf", "zerowidth"]);
        assert_eq!(words("m² ½ Nº5"), ["m2", "1", "2", "no5"]);
        assert_eq!(
            words("rock’n’roll l’été"),
            ["rock", "n", "roll", "rocknroll", "l", "ete", "lete"]
        );
    }

    #[test]
    fn a_name_is_there_as_one_word_and_by_each_of_its_parts() {
        for (written, same) in [
            (
                "content_menu_items",
                &["content", "menu", "items", "contentmenuitems"][..],
            ),
            ("Admin::menu", &["admin", "menu", "adminmenu"]),
            ("--no-restart", &["no", "restart", "norestart"]),
            ("$wpdb->prepare()", &["wpdb", "prepare", "wpdbprepare"]),
            ("WordPress", &["wordpress", "word", "press"]),
            ("Utf8Path", &["utf8path", "utf8", "path"]),
            ("ÉlanVital", &["elanvital", "elan", "vital"]),
            (
                "App\\Models\\BlogPost",
                &["app", "models", "blogpost", "blog", "post", "appmodelsblogpost"],
            ),
            ("HTTP", &["http"]),
            ("XMLHttpRequest", &["xmlhttprequest", "xml", "http", "request"]),
            ("OAuth2Token", &["oauth2token", "o", "auth2", "token"]),
            // An ending is no word.
            ("PDFs", &["pdfs"]),
            ("IPv6", &["ipv6"]),
            // Four of them are a line between two sentences and no name.
            ("one....two", &["one", "two"]),
            ("one... two", &["one", "two"]),
            ("one, two", &["one", "two"]),
            ("(one) two", &["one", "two"]),
        ] {
            assert_eq!(words(written), same, "of {written}");
        }
        assert_eq!(
            read("see WordPress-Plugins."),
            [
                ("see".to_owned(), "see"),
                ("wordpress".to_owned(), "WordPress"),
                ("word".to_owned(), "Word"),
                ("press".to_owned(), "Press"),
                ("plugins".to_owned(), "Plugins"),
                ("wordpressplugins".to_owned(), "WordPress-Plugins"),
            ]
        );
        // No more letters of it count than of any other word, and a name without an end is one.
        let long = "ab-".repeat(50_000);
        let last = read(&long).pop().unwrap();
        assert_eq!(last, ("ab".repeat(LETTERS / 2), long.trim_end_matches('-')));
        assert_eq!(words(&"Ab".repeat(50_000)).len(), 1 + LETTERS / 2);
    }

    #[test]
    fn a_word_without_an_end_counts_by_its_beginning() {
        let long = "a".repeat(100_000);

        assert_eq!(read(&long), [("a".repeat(LETTERS), long.as_str())]);
        assert_eq!(words(&"ß".repeat(100)), ["s".repeat(LETTERS)]);
    }

    #[test]
    fn whoever_has_enough_reads_no_further() {
        let mut read = 0;
        each_word("one two three 東京都 four", |_, _| {
            read += 1;

            if read == 4 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });

        assert_eq!(read, 4);
    }
}

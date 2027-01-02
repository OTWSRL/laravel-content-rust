//! The piece of a text that is shown of an entry that was found: the words that were looked for, marked, and what stands
//! around them.

use std::collections::VecDeque;
use std::ops::{ControlFlow, Range};

use serde::Serialize;

use crate::site::{Body, PARAGRAPH, Plain, escaped};

use super::question::Question;
use super::words::each_word;

/// How many characters of a text a piece has at most.
const LONG: usize = 300;
/// So many of them stand in front of the first word that was found, at most.
const BEFORE: usize = 60;
/// How far from where it is cut a piece begins and ends with a whole word. Where a word is longer than this it is cut.
const A_WORD: usize = 40;
/// The words that are found stand in so many of its characters. So each of them is in the piece whole.
const WITHIN: usize = LONG - BEFORE - A_WORD;

/// What is shown between two parts of a text, a heading and what stands under it say, where the first has no sign at its end.
const BETWEEN: char = '\u{b7}';
/// The signs at the end of a part that needs none of ours, in the scripts that have some.
const ENDS: [char; 26] = [
    '.', '!', '?', ':', ';', ',', '\u{2026}', '\u{2013}', '\u{2014}', BETWEEN, '\u{3002}', '\u{3001}', '\u{ff01}',
    '\u{ff0c}', '\u{ff0e}', '\u{ff1a}', '\u{ff1b}', '\u{ff1f}', '\u{589}', '\u{60c}', '\u{61b}', '\u{61f}', '\u{964}',
    '\u{965}', '\u{104b}', '\u{17d4}',
];
/// What may stand behind such a sign.
const CLOSES: [char; 9] = [
    '"', '\'', ')', ']', '\u{bb}', '\u{2019}', '\u{201d}', '\u{300d}', '\u{ff09}',
];

/// A piece of a text around the words that were looked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Piece {
    /// As text, with a `…` where more of it stands.
    pub text: String,
    /// The same as HTML, with each of the words in a `<mark>`. There is no other tag in it, whatever the text says: a `<` in
    /// it is `&lt;`.
    pub marked: String,
    /// The heading that the first of the words stands in or under, of the second level to the fourth. `None` where there is
    /// none above it, and where the text has none of the words.
    pub heading: Option<PieceHeading>,
}

/// A heading of a text, which an address leads to: `/docs/install#requirements`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct PieceHeading {
    /// Its `id`, as a page of a theme has it.
    pub id: String,
    /// What it says, as text.
    pub text: String,
}

/// The piece of a text in HTML around the words of `question`. `None` where it has none of them.
pub(super) fn piece_of(question: &Question, html: &str) -> Option<Piece> {
    let plain = Plain::of(html);
    let text = Gathered::of(&plain);
    let (piece, first) = around(question, &text.text)?;
    let above = text.headings.iter().take_while(|(at, _)| *at <= first).last();

    Some(Piece {
        heading: above.and_then(|(_, tag)| heading(html, *tag)),
        ..piece
    })
}

/// The same of a text that is no HTML.
pub(super) fn piece_of_text(question: &Question, text: &str) -> Option<Piece> {
    around(question, &gathered(text)).map(|(piece, _)| piece)
}

/// What a text in HTML begins with, where none of the words is in it.
pub(super) fn beginning(html: &str) -> Piece {
    begins_with(&Gathered::of(&Plain::of(html)).text)
}

/// The same of a text that is no HTML.
pub(super) fn beginning_of_text(text: &str) -> Piece {
    begins_with(&gathered(text))
}

/// The last heading up to the one whose tag stands at `tag`, as the page of an entry has it: one that says nothing has no `id`.
fn heading(html: &str, tag: usize) -> Option<PieceHeading> {
    let all = Body::of(html).headings;
    let last = all.into_iter().take_while(|heading| heading.tag <= tag).last()?;

    Some(PieceHeading {
        id: last.id,
        text: last.text,
    })
}

/// The words of a text with one space between two of them, and a `·` where a part ends that says so by no sign of its own.
#[derive(Debug, Default, PartialEq, Eq)]
struct Gathered {
    text: String,
    /// Where each heading begins in it, and the place of its tag in the HTML.
    headings: Vec<(usize, usize)>,
}

impl Gathered {
    fn of(plain: &Plain) -> Self {
        let mut it = Self {
            text: String::with_capacity(plain.text.len()),
            headings: Vec::with_capacity(plain.headings.len()),
        };
        let mut headings = plain.headings.iter().peekable();
        let mut end = 0;
        for word in plain.text.split_whitespace() {
            let at = word.as_ptr() as usize - plain.text.as_ptr() as usize;
            if !it.text.is_empty() {
                if plain.text[end..at].contains(PARAGRAPH) && !has_an_end(&it.text) {
                    it.text.extend([' ', BETWEEN]);
                }
                it.text.push(' ');
            }
            end = at + word.len();
            while let Some(heading) = headings.next_if(|heading| heading.place.start <= at) {
                it.headings.push((it.text.len(), heading.tag));
            }
            it.text.push_str(word);
        }

        it
    }
}

/// Whether the last word of `text` has a sign behind it that ends what it says.
fn has_an_end(text: &str) -> bool {
    text.trim_end_matches(CLOSES).ends_with(ENDS)
}

fn gathered(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The piece of `text` that has the most of the words, the first one of those, and where the first of the words in it stands.
///
/// It goes through the text once, and remembers no more of it than what stands within a piece.
fn around(question: &Question, text: &str) -> Option<(Piece, usize)> {
    let mut near = Near::new(question.words());
    each_word(text, |read, place| {
        if let Some((word, place)) = question.finds(read, place) {
            near.comes(text, word, place);
        }
        if near.has_them_all() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    let first = near.best?.1;

    Some((cut(question, text, first), first))
}

/// The words that were found last and stand near to each other, and the best that there was of them.
struct Near {
    /// Which word, and where it stands.
    found: VecDeque<(usize, Range<usize>)>,
    /// How often each is among them.
    times: Vec<usize>,
    /// How many different ones are.
    different: usize,
    /// The most of those there were, and where the first of them stood.
    best: Option<(usize, usize)>,
}

impl Near {
    fn new(words: usize) -> Self {
        Self {
            found: VecDeque::new(),
            times: vec![0; words],
            different: 0,
            best: None,
        }
    }

    fn comes(&mut self, text: &str, word: usize, place: Range<usize>) {
        let end = place.end;
        self.times[word] += 1;
        self.different += usize::from(self.times[word] == 1);
        self.found.push_back((word, place));
        while let Some((word, place)) = self.found.front().filter(|_| self.found.len() > 1) {
            if !is_longer(&text[place.start.min(end)..end], WITHIN) {
                break;
            }
            self.times[*word] -= 1;
            self.different -= usize::from(self.times[*word] == 0);
            self.found.pop_front();
        }
        if self.best.is_none_or(|(most, _)| self.different > most) {
            self.best = self.found.front().map(|(_, place)| (self.different, place.start));
        }
    }

    fn has_them_all(&self) -> bool {
        self.different == self.times.len()
    }
}

/// Whether `text` has more than so many characters.
fn is_longer(text: &str, characters: usize) -> bool {
    text.len() > characters && text.chars().nth(characters).is_some()
}

/// The piece of `text` that has in it what stands at `first`.
fn cut(question: &Question, text: &str, first: usize) -> Piece {
    let begin = begin_of_piece(text, first);
    let end = begin + end_of_piece(&text[begin..]);
    let dots = |more: bool| if more { "\u{2026}" } else { "" };
    let piece = text[begin..end].trim_matches([' ', BETWEEN]);
    let (before, behind) = (dots(begin > 0), dots(end < text.len()));

    Piece {
        text: format!("{before}{piece}{behind}"),
        marked: format!("{before}{}{behind}", marked(question, piece)),
        heading: None,
    }
}

fn begins_with(text: &str) -> Piece {
    let end = end_of_piece(text);
    let more = if end < text.len() { "\u{2026}" } else { "" };
    let text = format!("{}{more}", text[..end].trim_end_matches([' ', BETWEEN]));

    Piece {
        marked: escaped(&text),
        text,
        heading: None,
    }
}

/// Where a piece begins that has `first` in it: so many characters before that at most, and with a whole word where one begins
/// soon.
fn begin_of_piece(text: &str, first: usize) -> usize {
    let Some((from, character)) = text[..first].char_indices().rev().nth(BEFORE) else {
        return 0;
    };
    let mut soon = text[from..first].char_indices().take(A_WORD);

    soon.find(|(_, character)| *character == ' ')
        .map_or(from + character.len_utf8(), |(space, _)| from + space + 1)
}

/// Where a piece ends that begins where `text` does: behind a whole word, unless that is a long one.
fn end_of_piece(text: &str) -> usize {
    let Some((end, next)) = text.char_indices().nth(LONG) else {
        return text.len();
    };
    if next == ' ' {
        return end;
    }
    let from = text[..end].char_indices().rev().nth(A_WORD - 1).map_or(0, |(at, _)| at);

    text[from..end].rfind(' ').map_or(end, |space| from + space)
}

/// `text` as HTML with the words of `question` marked, and nothing else in it that is a tag.
pub(super) fn marked(question: &Question, text: &str) -> String {
    let mut places: Vec<Range<usize>> = Vec::new();
    each_word(text, |read, place| {
        places.extend(question.finds(read, place).map(|(_, place)| place));

        ControlFlow::Continue(())
    });
    // A name comes behind the words it is made of, and begins before them.
    places.sort_by_key(|place| place.start);
    let mut html = String::with_capacity(text.len());
    let (mut from, mut places) = (0, places.into_iter().peekable());
    while let Some(mut place) = places.next() {
        // What touches is one: two characters side by side, and a word within its name.
        while let Some(next) = places.next_if(|next| next.start <= place.end) {
            place.end = place.end.max(next.end);
        }
        html.push_str(&escaped(&text[from..place.start]));
        html.push_str("<mark>");
        html.push_str(&escaped(&text[place.clone()]));
        html.push_str("</mark>");
        from = place.end;
    }
    html.push_str(&escaped(&text[from..]));

    html
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn piece(typed: &str, html: &str) -> String {
        piece_of(&Question::of(typed), html).map_or_else(|| "none".to_owned(), |piece| piece.marked)
    }

    fn marks(typed: &str, text: &str) -> String {
        marked(&Question::of(typed), text)
    }

    #[test]
    fn the_words_are_marked_as_they_stand_in_the_text() {
        for (typed, text, shown) in [
            (
                "garden",
                "The GARDENS, a garden.",
                "The <mark>GARDENS</mark>, a <mark>garden</mark>.",
            ),
            ("go", "go good GO", "<mark>go</mark> good <mark>GO</mark>"),
            ("strasse", "Die Straße", "Die <mark>Straße</mark>"),
            ("fix", "ﬁx it", "<mark>ﬁx</mark> it"),
            ("istanbul", "in İstanbul.", "in <mark>İstanbul</mark>."),
            ("elan", "e\u{301}lan!", "<mark>e\u{301}lan</mark>!"),
            // A name by a part of it, by all of them and in one.
            ("press", "WordPress", "Word<mark>Press</mark>"),
            (
                "menu_items",
                "a content_menu_items b",
                "a content_<mark>menu</mark>_<mark>items</mark> b",
            ),
            ("menu_items", "a menu_items b", "a <mark>menu_items</mark> b"),
            ("menu_it", "a menu_items b", "a <mark>menu_items</mark> b"),
            ("menuit", "a menu_items b", "a <mark>menu_items</mark> b"),
            ("menu", "a menu_items b", "a <mark>menu</mark>_items b"),
            ("men", "a menu_items b", "a <mark>menu</mark>_items b"),
            ("wpquery", "new WP_Query()", "new <mark>WP_Query</mark>()"),
            // By two characters, and by one that stands where it does.
            ("京都", "東京都庁", "東<mark>京都</mark>庁"),
            ("東京都", "東京都庁", "<mark>東京都</mark>庁"),
            ("京", "東京都庁", "東<mark>京</mark>都庁"),
            ("庁", "東京都庁", "東京都<mark>庁</mark>"),
            ("nothing", "a < b", "a &lt; b"),
        ] {
            assert_eq!(marks(typed, text), shown, "of {typed}");
        }
    }

    #[test]
    fn nothing_but_the_marks_is_html() {
        let html = "<p title=\"garden\">A <b>gar</b>den<br>&lt;script&gt;garden&lt;/script&gt; <mark>x</mark> &amp;amp; \"it's\" \
                    &lt;mark&gt;garden&lt;/mark&gt;</p><script>garden()</script><!-- garden -->";
        assert_eq!(
            piece("garden", html),
            "A <mark>garden</mark> &lt;script&gt;<mark>garden</mark>&lt;/script&gt; x &amp;amp; &quot;it&#39;s&quot; \
             &lt;mark&gt;<mark>garden</mark>&lt;/mark&gt;"
        );
        let plain = piece_of(&Question::of("garden"), html).unwrap();
        assert!(
            plain
                .text
                .starts_with("A garden <script>garden</script> x &amp; \"it's\""),
            "{}",
            plain.text
        );
        // What isn't finished is read as a browser does.
        for html in ["garden <a href=\"garden", "garden <!-- garden", "garden <script>garden"] {
            assert_eq!(piece("garden", html), "<mark>garden</mark>", "{html}");
        }
        assert_eq!(beginning("<p>1 &lt; 2 <i>\"").marked, "1 &lt; 2 &quot;");
        assert_eq!(beginning_of_text("<b>1</b>\n 2").marked, "&lt;b&gt;1&lt;/b&gt; 2");
    }

    #[test]
    fn what_ends_without_a_sign_is_set_apart_from_what_comes_behind_it() {
        for (html, shown) in [
            (
                "<h2>Opening hours</h2>\n<p>We are open. <b>All</b> day</p><p>Not on Sunday</p>",
                "Opening hours · We are open. All day · Not on Sunday",
            ),
            (
                "<ul>\n<li>Bread</li>\n<li>Salt</li>\n</ul><table><tr><td>1</td><td>2</td></tr></table>",
                "Bread · Salt · 1 · 2",
            ),
            (
                "<DIV><DIV><P>Open?</P></DIV></DIV><p>Yes!</p><p>Hours:</p><p>all</p>",
                "Open? Yes! Hours: all",
            ),
            (
                "<p>(Here.)</p><p>\u{201c}There\u{201d}</p><p>1, \u{2026}</p><p>x</p>",
                "(Here.) \u{201c}There\u{201d} · 1, \u{2026} x",
            ),
            (
                "<p>\u{6771}\u{4eac}\u{3002}</p><p>\u{6771}</p><p>a</p>",
                "\u{6771}\u{4eac}\u{3002} \u{6771} · a",
            ),
            // Nothing ends with a new line, a picture or an element that a browser doesn't know.
            (
                "<p>every<br>day <img src=\"/a\"> of <my-word>the</my-word> week</p>",
                "every day of the week",
            ),
            ("<p></p><p> </p><p>a</p><p></p>", "a"),
            // What is typed as text has no such parts.
            ("one\n\ntwo", "one two"),
        ] {
            assert_eq!(beginning(html).text, shown, "{html}");
        }
        assert_eq!(beginning_of_text("one\n\ntwo").text, "one two");
        // The words are found across it, and it is no word.
        assert_eq!(
            piece("hours open", "<h2>Hours</h2><p>open</p>"),
            "<mark>Hours</mark> · <mark>open</mark>"
        );
    }

    #[test]
    fn no_piece_begins_or_ends_with_what_sets_two_parts_apart() {
        let parts = "<p>lorem</p><p>ipsum dolor</p>".repeat(40);
        for before in 0..20 {
            let html = format!("{}{parts}<p>garden</p>{parts}", "<p>x</p>".repeat(before));
            let Piece { text, .. } = piece_of(&Question::of("garden"), &html).unwrap();
            let inner = text.trim_matches('\u{2026}');
            assert!(text.contains(" · garden · "), "{text}");
            assert!(!inner.starts_with(['·', ' ']) && !inner.ends_with(['·', ' ']), "{text}");
        }
    }

    #[test]
    fn a_piece_has_the_words_and_ends_with_whole_ones() {
        let filler = "lorem ipsum dolor ".repeat(40);
        let html = |before: &str, behind: &str| format!("<p>{before}garden{behind}</p>");
        for (html, begins, ends) in [
            (html("", ""), "garden", "garden"),
            (html("", &format!(" {filler}")), "garden lorem", "\u{2026}"),
            (html(&filler, ""), "\u{2026}", "garden"),
            (html(&filler, &format!(" {filler}")), "\u{2026}", "\u{2026}"),
        ] {
            let Piece { text, .. } = piece_of(&Question::of("garden"), &html).unwrap();
            assert!(text.starts_with(begins) && text.ends_with(ends), "{text}");
            assert!(text.contains("garden") && text.chars().count() <= LONG + 2, "{text}");
            let words = text.trim_matches('\u{2026}').split(' ');
            assert!(
                words
                    .into_iter()
                    .all(|word| ["lorem", "ipsum", "dolor", "garden"].contains(&word)),
                "{text}"
            );
        }
        assert_eq!(piece("garden", "<p>nothing</p>"), "none");
        assert_eq!(piece("garden", ""), "none");
        assert!(
            beginning(&filler).text.ends_with(" ipsum\u{2026}"),
            "{}",
            beginning(&filler).text
        );
        assert_eq!(beginning("").text, "");
    }

    #[test]
    fn where_most_of_the_words_stand_near_to_each_other_is_shown() {
        let far = "lorem ipsum ".repeat(60);
        let html = format!("<p>water here</p><p>{far}</p><p>the water of a garden</p><p>{far}</p><p>garden water</p>");
        let shown = piece("water garden", &html);
        assert!(
            shown.contains("the <mark>water</mark> of a <mark>garden</mark>"),
            "{shown}"
        );
        // Where no piece has them all it is the first with the most.
        let html = format!("<p>one water</p><p>{far}</p><p>two garden</p>");
        assert!(piece("water garden", &html).starts_with("one <mark>water</mark>"));
        // The two that stand as far from each other as they may are both in it.
        for between in 150..=WITHIN - "water  garden".len() {
            let html = format!("{far} water {} garden {far}", "x".repeat(between));
            let marks = piece("water garden", &html).matches("<mark>").count();
            assert_eq!(marks, 2, "{between}");
        }
    }

    #[test]
    fn a_word_without_an_end_is_cut() {
        for letter in ["a", "ж", "東", "𠮷"] {
            let endless = letter.repeat(5_000);
            let Piece { text, .. } = piece_of(&Question::of(&letter.repeat(3)), &format!("garden {endless}"))
                .unwrap_or_else(|| beginning(&endless));
            assert!(text.chars().count() <= LONG + 2, "{letter}");
        }
        let html = format!("{} garden", "東".repeat(5_000));
        let shown = piece("garden", &html);
        assert!(
            shown.ends_with("東 <mark>garden</mark>") && shown.chars().count() < 100,
            "{shown}"
        );
        let long = format!("x{}", "-ab".repeat(20_000));
        assert!(piece("ab", &long).chars().count() < 2_000);
    }

    #[test]
    fn it_says_which_heading_the_words_stand_under() {
        let html = "<p>before garden</p><h2>Install it</h2><p>one</p><h5>Small</h5><p>two water</p><h3></h3><h2>Install it</h2>\
                    <p>three</p><h3 id=\"own\">A <i>rose</i></h3><p>four tulip</p>";
        let heading = |typed: &str| {
            let heading = piece_of(&Question::of(typed), html)?.heading?;

            Some((heading.id, heading.text))
        };
        let said = |id: &str, text: &str| Some((id.to_owned(), text.to_owned()));
        assert_eq!(heading("garden"), None);
        assert_eq!(heading("water"), said("install-it", "Install it"));
        assert_eq!(heading("three"), said("install-it-2", "Install it"));
        assert_eq!(heading("rose"), said("own", "A rose"));
        assert_eq!(heading("tulip"), said("own", "A rose"));
        // They are the ids that the page has.
        let page = Body::of(html).html;
        assert!(page.contains("id=\"install-it-2\""), "{page}");
    }

    /// Whatever is in the longest text, a piece of it takes as long as the text is, and no longer for what is in it.
    #[test]
    fn the_work_grows_with_the_length_and_nothing_else() {
        let shapes = |length: usize| {
            let fill = |unit: &str| unit.repeat(length / unit.len() + 1);
            [
                ("one of the words all over", fill("water ")),
                ("letters", fill("a ")),
                ("a name without an end", fill("water-")),
                ("parts of a name", fill("Wa ")),
                ("characters without spaces", fill("東")),
                ("two characters", fill("東京")),
                ("headings", fill("<h2>water</h2>")),
                ("headings in one", fill("<h2>water")),
                ("spaces", fill(" \u{a0}")),
                ("accents", fill("e\u{301}")),
            ]
        };
        let typed = ["water garden a wa 東 東京 京東 e", "never", "water", "東 京"].map(Question::of);
        let time = |text: &str| {
            let started = Instant::now();
            for question in &typed {
                let _ = piece_of(question, text).unwrap_or_else(|| beginning(text));
                let _ = marked(question, text);
            }
            started.elapsed()
        };
        let fits = |quick: Duration, slow: Duration| slow <= quick.max(Duration::from_micros(500)) * 64;
        for ((name, small), (_, large)) in shapes(5_000).into_iter().zip(shapes(80_000)) {
            let (mut quick, mut slow) = (Duration::MAX, Duration::MAX);
            let begun = Instant::now();
            let fitted = (0..20)
                .take_while(|_| begun.elapsed() < Duration::from_secs(10))
                .any(|_| {
                    quick = quick.min(time(&small));
                    slow = slow.min(time(&large));
                    fits(quick, slow)
                });
            assert!(
                fitted,
                "{name}: at best {quick:?} for 5,000 characters and {slow:?} for 80,000, unoptimised"
            );
        }
    }
}

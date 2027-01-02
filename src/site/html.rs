//! What the site's pages and its search need of a text in HTML: its headings with an `id` each, what it says, its first words,
//! and its addresses with the name of the site in front of them.
//!
//! All of it reads the text with the admin's own reader, so that a `<h2` in a comment, in a script or in the `alt` of a
//! picture is none.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::ops::Range;

use otwdesign_admin::{HtmlPiece, filter_html, read_html};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

/// How many words an entry without a summary of its own is summed up in: as many as WordPress takes.
const WORDS: usize = 55;
/// The most characters of such a summary, for a language that writes without spaces.
const CHARACTERS: usize = 400;
/// The longest `id` that is made of a heading, in characters.
const LONGEST_ID: usize = 80;

/// What stands in a text without tags where a part of it begins or ends that stands by itself: see [`between`]. It is a space as any
/// other, for whoever looks for words.
const PARAGRAPH: char = '\u{2029}';
/// What is shown between two parts of such a text, a heading and what stands under it say, where the first has no sign at its end.
pub(crate) const BETWEEN: char = '\u{b7}';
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

/// Elements whose content no visitor reads: code, and what stands there for a browser that knows no frames or runs no scripts.
const UNREAD: [&str; 6] = ["script", "style", "iframe", "noscript", "noembed", "noframes"];

/// A heading of a text, as a page of the theme has it: see [`headings`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Heading {
    /// From 2, a chapter of the page, to 4.
    pub level: u8,
    /// Its `id` on the page: what stands behind the `#` of a link to it.
    pub id: String,
    /// What it says, as text.
    pub text: String,
    /// The place of its tag's name in the text.
    pub(crate) tag: usize,
}

/// The headings of `html`, the body of an entry, from the second level to the fourth: each with the `id` that it has on the
/// pages of a [theme](crate::Theme), which is its own where the text gives it one and is made of its words where it doesn't.
///
/// A site that checks its links asks whether there is one of that `id`, and one that draws its pages itself makes a list of
/// them:
///
/// ```ignore
/// let leads_somewhere = headings(&guide.body).iter().any(|heading| heading.id == anchor);
/// ```
#[must_use]
pub fn headings(html: &str) -> Vec<Heading> {
    read_headings(html, usize::MAX).0
}

/// The last of them up to the one whose tag stands at `tag`, with the `id` that it has on the page. What stands behind it is read for
/// no more than the ids it has.
pub(crate) fn heading_up_to(html: &str, tag: usize) -> Option<Heading> {
    read_headings(html, tag).0.pop()
}

/// A text as a page prints it, and its headings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Body {
    pub(crate) html: String,
    pub(crate) headings: Vec<Heading>,
}

impl Body {
    /// `html` with an `id` on each heading from the second level to the fourth. One that has an `id` keeps it.
    pub(crate) fn of(html: &str) -> Self {
        let (headings, written) = read_headings(html, usize::MAX);
        let mut out = String::with_capacity(html.len() + written.iter().map(|(_, id)| id.len() + 6).sum::<usize>());
        let mut from = 0;
        for (at, id) in written {
            out.push_str(&html[from..at]);
            out.push_str(" id=\"");
            out.push_str(&id);
            out.push('"');
            from = at;
        }
        out.push_str(&html[from..]);

        Self { html: out, headings }
    }
}

/// The headings of `html` up to the one whose tag stands at `last`. Besides, where an `id` is written into the text for one that has
/// none, and which.
fn read_headings(html: &str, last: usize) -> (Vec<Heading>, Vec<(usize, String)>) {
    let mut headings = Vec::new();
    let mut written: Vec<(usize, String)> = Vec::new();
    let mut ids = Ids {
        taken: read_html(html)
            .filter_map(|piece| match piece {
                HtmlPiece::Start(tag) => tag.attribute("id").map(str::to_owned),
                _ => None,
            })
            .collect(),
        counted: BTreeMap::new(),
    };
    let mut open: Option<Open> = None;
    for piece in read_html(html) {
        match piece {
            HtmlPiece::Start(tag) => {
                if let Some(level) = level(tag.name()) {
                    let begins = place(html, tag.name());
                    if begins > last {
                        break;
                    }
                    open = Some(Open {
                        level,
                        id: tag.attribute("id").filter(|id| !id.is_empty()).map(str::to_owned),
                        name: begins..begins + tag.name().len(),
                        text: String::new(),
                    });
                } else if let Some(open) = &mut open
                    && between(tag.name()).is_some()
                {
                    open.text.push(' ');
                }
            }
            HtmlPiece::Text(text) => {
                if let Some(open) = &mut open {
                    open.text.push_str(text);
                }
            }
            HtmlPiece::End(name) => {
                if level(name).is_none() {
                    continue;
                }
                let Some(heading) = open.take() else { continue };
                let text = plain(&heading.text).split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() {
                    continue;
                }
                let id = match heading.id {
                    Some(id) => plain(&id),
                    None => {
                        let id = ids.free(an_id(&text));
                        written.push((heading.name.end, id.clone()));
                        id
                    }
                };
                headings.push(Heading {
                    level: heading.level,
                    id,
                    text,
                    tag: heading.name.start,
                });
            }
        }
    }

    (headings, written)
}

/// A heading that has begun and hasn't ended yet.
struct Open {
    level: u8,
    id: Option<String>,
    /// Where the name of its tag stands.
    name: Range<usize>,
    text: String,
}

/// Where `part`, a piece of `html`, begins in it.
fn place(html: &str, part: &str) -> usize {
    part.as_ptr() as usize - html.as_ptr() as usize
}

fn level(name: &str) -> Option<u8> {
    match name.as_bytes() {
        [b'h' | b'H', level @ b'2'..=b'4'] => Some(level - b'0'),
        _ => None,
    }
}

/// What stands between two words in the place of a tag of the element `name`. `None` where it stands within a line: no word ends
/// where such a one begins or ends.
fn between(name: &str) -> Option<char> {
    // The longest of these names has ten letters.
    let mut small = [0; 10];
    let Some(small) = small.get_mut(..name.len()) else {
        return Some(' ');
    };
    small.copy_from_slice(name.as_bytes());
    small.make_ascii_lowercase();

    match &*small {
        b"a" | b"abbr" | b"b" | b"bdi" | b"bdo" | b"cite" | b"code" | b"data" | b"del" | b"dfn" | b"em" | b"font"
        | b"i" | b"ins" | b"kbd" | b"mark" | b"q" | b"s" | b"samp" | b"small" | b"span" | b"strike" | b"strong"
        | b"sub" | b"sup" | b"time" | b"tt" | b"u" | b"wbr" => None,
        // What one of these says goes on in no other. A cell of a table and a button are such, and a new line within a text and
        // a picture are not.
        b"address" | b"article" | b"aside" | b"blockquote" | b"button" | b"caption" | b"dd" | b"details" | b"div"
        | b"dt" | b"figcaption" | b"figure" | b"footer" | b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" | b"header"
        | b"hr" | b"legend" | b"li" | b"main" | b"nav" | b"p" | b"pre" | b"section" | b"td" | b"th" => Some(PARAGRAPH),
        _ => Some(' '),
    }
}

/// An `id` for a heading that says `text`: its letters and digits, whatever the language, small and with a `-` between the
/// words. Nothing in it means something in HTML or in an address but the letters themselves.
fn an_id(text: &str) -> String {
    let mut id = String::new();
    for letter in text.chars().flat_map(char::to_lowercase) {
        if id.chars().count() == LONGEST_ID {
            break;
        }
        match letter.general_category_group() {
            GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number | GeneralCategoryGroup::Mark => id.push(letter),
            _ if letter == '\'' || letter == '\u{2019}' => {}
            _ if !id.is_empty() && !id.ends_with('-') => id.push('-'),
            _ => {}
        }
    }
    let id = id.trim_end_matches('-');

    if id.is_empty() {
        "section".to_owned()
    } else {
        id.to_owned()
    }
}

/// The ids of a text.
struct Ids {
    taken: BTreeSet<String>,
    /// The last number that was tried behind each one that was taken already. Counting from the start each time takes as long as
    /// there are headings that say the same, for each of them.
    counted: BTreeMap<String, usize>,
}

impl Ids {
    /// `id`, or with a number behind it where there is one such on the page.
    fn free(&mut self, id: String) -> String {
        if self.taken.insert(id.clone()) {
            return id;
        }
        let number = self.counted.entry(id.clone()).or_insert(1);
        loop {
            *number += 1;
            let free = format!("{id}-{number}");
            if self.taken.insert(free.clone()) {
                return free;
            }
        }
    }
}

/// What a text says, without its tags: a space stands where something begins that isn't within a line, and a [`PARAGRAPH`] where that
/// is a part of its own.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plain {
    pub(crate) text: String,
    /// Its headings, from the first level to the last, one behind the other.
    pub(crate) headings: Vec<Headed>,
}

/// Where a heading stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Headed {
    /// In the words.
    pub(crate) place: Range<usize>,
    /// The place of its tag's name in the HTML, by which [`Body`] knows it too.
    pub(crate) tag: usize,
}

impl Plain {
    pub(crate) fn of(html: &str) -> Self {
        let is_a_heading = |name: &str| matches!(name.as_bytes(), [b'h' | b'H', b'1'..=b'6']);
        let mut plain = Self {
            text: String::with_capacity(html.len()),
            headings: Vec::new(),
        };
        let mut heading = None;
        for piece in read_html(html) {
            match piece {
                HtmlPiece::Text(text) => add_plain(text, &mut plain.text),
                HtmlPiece::Start(tag) => {
                    plain.text.extend(between(tag.name()));
                    if is_a_heading(tag.name()) {
                        heading = Some((plain.text.len(), place(html, tag.name())));
                    }
                }
                HtmlPiece::End(name) => {
                    if is_a_heading(name) {
                        plain.headings.extend(heading.take().map(|(from, tag)| Headed {
                            place: from..plain.text.len(),
                            tag,
                        }));
                    }
                    plain.text.extend(between(name));
                }
            }
        }

        plain
    }
}

/// Some words of a text without tags, for whoever writes its words one behind the other: one, or several with a space between two
/// of them.
pub(crate) struct Words<'a> {
    pub(crate) words: &'a str,
    /// Where they stand in the text.
    pub(crate) at: usize,
    /// What is written in front of them: nothing before the first, a space, and ` \u{b7} ` where a part has ended that says so by no
    /// sign of its own.
    pub(crate) between: &'static str,
}

/// The words of `text`. A space that doesn't break a line is between two of them as well.
///
/// As many as stand in one row come together, since most of them do, and one copy of ten words takes as long as one of a word.
pub(crate) fn words(text: &str) -> impl Iterator<Item = Words<'_>> {
    let (mut at, mut before) = (0, "");
    iter::from_fn(move || {
        let words = text[at..].trim_start();
        let (gap, begins) = (&text[at..text.len() - words.len()], text.len() - words.len());
        let words = &words[..end_of_row(words)];
        if words.is_empty() {
            return None;
        }
        let between = if before.is_empty() {
            ""
        } else if gap.contains(PARAGRAPH) && !has_an_end(before) {
            " \u{b7} "
        } else {
            " "
        };
        (at, before) = (begins + words.len(), words);

        Some(Words {
            words,
            at: begins,
            between,
        })
    })
}

/// Where the first words of `text` end that have one plain space between two of them.
fn end_of_row(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        at += match byte {
            b' ' if bytes.get(at + 1).is_some_and(u8::is_ascii_graphic) => 1,
            b' ' | b'\t'..=b'\r' => break,
            0x80.. => match text[at..].chars().next() {
                Some(character) if !character.is_whitespace() => character.len_utf8(),
                _ => break,
            },
            _ => 1,
        };
    }

    at
}

/// Whether `words`, the last of a part, have a sign behind them that ends what the part says.
fn has_an_end(words: &str) -> bool {
    words.trim_end_matches(CLOSES).ends_with(ENDS)
}

/// What `html` says in its first words, as text. `None` where it says nothing.
pub(crate) fn first_words(html: &str) -> Option<String> {
    let mut text = String::new();
    for piece in read_html(html) {
        match piece {
            HtmlPiece::Text(piece) => text.push_str(piece),
            HtmlPiece::Start(tag) => text.extend(between(tag.name())),
            HtmlPiece::End(name) => text.extend(between(name)),
        }
        // Enough for the longest summary, however its characters are written: a text of a megabyte isn't read for it.
        if text.len() > CHARACTERS * 40 {
            break;
        }
    }
    let text = plain(&text);
    let mut all = words(&text).flat_map(|Words { words, between, .. }| {
        let between = iter::once(between).chain(iter::repeat(" "));

        between.zip(words.split(' '))
    });
    let mut first = String::new();
    for (between, word) in all.by_ref().take(WORDS) {
        let room = CHARACTERS.saturating_sub(first.chars().count());
        if between.chars().count() + word.chars().count() > room {
            if first.is_empty() {
                // One word without an end: a language without spaces, or an address.
                first.extend(word.chars().take(CHARACTERS));
            }
            first.push('\u{2026}');
            return Some(first);
        }
        first.push_str(between);
        first.push_str(word);
    }
    if first.is_empty() {
        return None;
    }
    if all.next().is_some() {
        first.push('\u{2026}');
    }

    Some(first)
}

/// `text`, which stood between tags, as it is read: `&amp;` is `&`. A name that isn't known stays as it is written.
pub(crate) fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    add_plain(text, &mut plain);

    plain
}

/// The same behind what is in `plain` already.
fn add_plain(text: &str, plain: &mut String) {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        // The longest name there is in the list has eight letters, and a number of a character seven digits.
        let end = rest.bytes().take(12).position(|byte| byte == b';');
        match end.and_then(|end| Some((end, character(&rest[1..end])?))) {
            Some((end, character)) => {
                plain.push(character);
                rest = &rest[end + 1..];
            }
            None => {
                plain.push('&');
                rest = &rest[1..];
            }
        }
    }
    plain.push_str(rest);
}

/// The character that `name` stands for between `&` and `;`.
fn character(name: &str) -> Option<char> {
    let Some(number) = name.strip_prefix('#') else {
        return NAMED
            .binary_search_by(|(known, _)| (*known).cmp(name))
            .ok()
            .map(|at| NAMED[at].1);
    };
    let number = match number.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => number.parse(),
    };

    number.ok().filter(|number| *number != 0).and_then(char::from_u32)
}

/// `html` with `origin` in front of each address that begins at the top of this site, for whoever reads the text elsewhere.
pub(crate) fn with_whole_addresses(html: &str, origin: &str) -> String {
    let mut places: Vec<usize> = Vec::new();
    for piece in read_html(html) {
        let HtmlPiece::Start(tag) = piece else { continue };
        for (name, value) in tag.attributes() {
            let is = |known: &str| name.eq_ignore_ascii_case(known);
            if ["href", "src", "poster"].into_iter().any(is) {
                places.extend(begins_at_the_top(value).then(|| place(html, value)));
            } else if is("srcset") {
                // Addresses with a width each, and a `,` in between.
                let addresses = value.split(',').map(str::trim_start);
                let of_this_site = addresses.filter(|address| begins_at_the_top(address));
                places.extend(of_this_site.map(|address| place(html, address)));
            }
        }
    }
    let mut whole = String::with_capacity(html.len() + places.len() * origin.len());
    let mut from = 0;
    for at in places {
        whole.push_str(&html[from..at]);
        whole.push_str(origin);
        from = at;
    }
    whole.push_str(&html[from..]);

    whole
}

/// `html` as the admin's filter leaves it, which keeps no script, no frame and no form. The filter shows the text inside a tag
/// that it takes out. For [these](UNREAD) that would be the source of a script, so they go with all that is in them.
pub(crate) fn without_scripts(html: &str) -> String {
    let mut kept = String::with_capacity(html.len());
    let mut from = 0;
    // Where one begins that hasn't ended yet. What is in it is no piece, so the next one is its end.
    let mut begins = None;
    for piece in read_html(html) {
        match piece {
            HtmlPiece::Start(tag) if UNREAD.iter().any(|name| tag.is(name)) => {
                begins = Some(place(html, tag.name()) - "<".len());
            }
            HtmlPiece::End(name) => {
                if let Some(begins) = begins.take() {
                    kept.push_str(&html[from..begins]);
                    from = place(html, name) - "</".len();
                }
            }
            _ => {}
        }
    }
    kept.push_str(&html[from..begins.unwrap_or(html.len())]);

    filter_html(&kept)
}

fn begins_at_the_top(address: &str) -> bool {
    address.starts_with('/') && !address.starts_with("//")
}

/// The names of characters that an editor or another system writes into a text, in the order of their letters: those of HTML 4.
static NAMED: [(&str, char); 253] = [
    ("AElig", 'Æ'),
    ("Aacute", 'Á'),
    ("Acirc", 'Â'),
    ("Agrave", 'À'),
    ("Alpha", 'Α'),
    ("Aring", 'Å'),
    ("Atilde", 'Ã'),
    ("Auml", 'Ä'),
    ("Beta", 'Β'),
    ("Ccedil", 'Ç'),
    ("Chi", 'Χ'),
    ("Dagger", '‡'),
    ("Delta", 'Δ'),
    ("ETH", 'Ð'),
    ("Eacute", 'É'),
    ("Ecirc", 'Ê'),
    ("Egrave", 'È'),
    ("Epsilon", 'Ε'),
    ("Eta", 'Η'),
    ("Euml", 'Ë'),
    ("Gamma", 'Γ'),
    ("Iacute", 'Í'),
    ("Icirc", 'Î'),
    ("Igrave", 'Ì'),
    ("Iota", 'Ι'),
    ("Iuml", 'Ï'),
    ("Kappa", 'Κ'),
    ("Lambda", 'Λ'),
    ("Mu", 'Μ'),
    ("Ntilde", 'Ñ'),
    ("Nu", 'Ν'),
    ("OElig", 'Œ'),
    ("Oacute", 'Ó'),
    ("Ocirc", 'Ô'),
    ("Ograve", 'Ò'),
    ("Omega", 'Ω'),
    ("Omicron", 'Ο'),
    ("Oslash", 'Ø'),
    ("Otilde", 'Õ'),
    ("Ouml", 'Ö'),
    ("Phi", 'Φ'),
    ("Pi", 'Π'),
    ("Prime", '″'),
    ("Psi", 'Ψ'),
    ("Rho", 'Ρ'),
    ("Scaron", 'Š'),
    ("Sigma", 'Σ'),
    ("THORN", 'Þ'),
    ("Tau", 'Τ'),
    ("Theta", 'Θ'),
    ("Uacute", 'Ú'),
    ("Ucirc", 'Û'),
    ("Ugrave", 'Ù'),
    ("Upsilon", 'Υ'),
    ("Uuml", 'Ü'),
    ("Xi", 'Ξ'),
    ("Yacute", 'Ý'),
    ("Yuml", 'Ÿ'),
    ("Zeta", 'Ζ'),
    ("aacute", 'á'),
    ("acirc", 'â'),
    ("acute", '´'),
    ("aelig", 'æ'),
    ("agrave", 'à'),
    ("alefsym", 'ℵ'),
    ("alpha", 'α'),
    ("amp", '&'),
    ("and", '∧'),
    ("ang", '∠'),
    ("apos", '\''),
    ("aring", 'å'),
    ("asymp", '≈'),
    ("atilde", 'ã'),
    ("auml", 'ä'),
    ("bdquo", '„'),
    ("beta", 'β'),
    ("brvbar", '¦'),
    ("bull", '•'),
    ("cap", '∩'),
    ("ccedil", 'ç'),
    ("cedil", '¸'),
    ("cent", '¢'),
    ("chi", 'χ'),
    ("circ", 'ˆ'),
    ("clubs", '♣'),
    ("cong", '≅'),
    ("copy", '©'),
    ("crarr", '↵'),
    ("cup", '∪'),
    ("curren", '¤'),
    ("dArr", '⇓'),
    ("dagger", '†'),
    ("darr", '↓'),
    ("deg", '°'),
    ("delta", 'δ'),
    ("diams", '♦'),
    ("divide", '÷'),
    ("eacute", 'é'),
    ("ecirc", 'ê'),
    ("egrave", 'è'),
    ("empty", '∅'),
    ("emsp", '\u{2003}'),
    ("ensp", '\u{2002}'),
    ("epsilon", 'ε'),
    ("equiv", '≡'),
    ("eta", 'η'),
    ("eth", 'ð'),
    ("euml", 'ë'),
    ("euro", '€'),
    ("exist", '∃'),
    ("fnof", 'ƒ'),
    ("forall", '∀'),
    ("frac12", '½'),
    ("frac14", '¼'),
    ("frac34", '¾'),
    ("frasl", '⁄'),
    ("gamma", 'γ'),
    ("ge", '≥'),
    ("gt", '>'),
    ("hArr", '⇔'),
    ("harr", '↔'),
    ("hearts", '♥'),
    ("hellip", '…'),
    ("iacute", 'í'),
    ("icirc", 'î'),
    ("iexcl", '¡'),
    ("igrave", 'ì'),
    ("image", 'ℑ'),
    ("infin", '∞'),
    ("int", '∫'),
    ("iota", 'ι'),
    ("iquest", '¿'),
    ("isin", '∈'),
    ("iuml", 'ï'),
    ("kappa", 'κ'),
    ("lArr", '⇐'),
    ("lambda", 'λ'),
    ("lang", '〈'),
    ("laquo", '«'),
    ("larr", '←'),
    ("lceil", '⌈'),
    ("ldquo", '“'),
    ("le", '≤'),
    ("lfloor", '⌊'),
    ("lowast", '∗'),
    ("loz", '◊'),
    ("lrm", '\u{200e}'),
    ("lsaquo", '‹'),
    ("lsquo", '‘'),
    ("lt", '<'),
    ("macr", '¯'),
    ("mdash", '—'),
    ("micro", 'µ'),
    ("middot", '·'),
    ("minus", '−'),
    ("mu", 'μ'),
    ("nabla", '∇'),
    ("nbsp", '\u{a0}'),
    ("ndash", '–'),
    ("ne", '≠'),
    ("ni", '∋'),
    ("not", '¬'),
    ("notin", '∉'),
    ("nsub", '⊄'),
    ("ntilde", 'ñ'),
    ("nu", 'ν'),
    ("oacute", 'ó'),
    ("ocirc", 'ô'),
    ("oelig", 'œ'),
    ("ograve", 'ò'),
    ("oline", '‾'),
    ("omega", 'ω'),
    ("omicron", 'ο'),
    ("oplus", '⊕'),
    ("or", '∨'),
    ("ordf", 'ª'),
    ("ordm", 'º'),
    ("oslash", 'ø'),
    ("otilde", 'õ'),
    ("otimes", '⊗'),
    ("ouml", 'ö'),
    ("para", '¶'),
    ("part", '∂'),
    ("permil", '‰'),
    ("perp", '⊥'),
    ("phi", 'φ'),
    ("pi", 'π'),
    ("piv", 'ϖ'),
    ("plusmn", '±'),
    ("pound", '£'),
    ("prime", '′'),
    ("prod", '∏'),
    ("prop", '∝'),
    ("psi", 'ψ'),
    ("quot", '"'),
    ("rArr", '⇒'),
    ("radic", '√'),
    ("rang", '〉'),
    ("raquo", '»'),
    ("rarr", '→'),
    ("rceil", '⌉'),
    ("rdquo", '”'),
    ("real", 'ℜ'),
    ("reg", '®'),
    ("rfloor", '⌋'),
    ("rho", 'ρ'),
    ("rlm", '\u{200f}'),
    ("rsaquo", '›'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("scaron", 'š'),
    ("sdot", '⋅'),
    ("sect", '§'),
    ("shy", '\u{ad}'),
    ("sigma", 'σ'),
    ("sigmaf", 'ς'),
    ("sim", '∼'),
    ("spades", '♠'),
    ("sub", '⊂'),
    ("sube", '⊆'),
    ("sum", '∑'),
    ("sup", '⊃'),
    ("sup1", '¹'),
    ("sup2", '²'),
    ("sup3", '³'),
    ("supe", '⊇'),
    ("szlig", 'ß'),
    ("tau", 'τ'),
    ("there4", '∴'),
    ("theta", 'θ'),
    ("thetasym", 'ϑ'),
    ("thinsp", '\u{2009}'),
    ("thorn", 'þ'),
    ("tilde", '˜'),
    ("times", '×'),
    ("trade", '™'),
    ("uArr", '⇑'),
    ("uacute", 'ú'),
    ("uarr", '↑'),
    ("ucirc", 'û'),
    ("ugrave", 'ù'),
    ("uml", '¨'),
    ("upsih", 'ϒ'),
    ("upsilon", 'υ'),
    ("uuml", 'ü'),
    ("weierp", '℘'),
    ("xi", 'ξ'),
    ("yacute", 'ý'),
    ("yen", '¥'),
    ("yuml", 'ÿ'),
    ("zeta", 'ζ'),
    ("zwj", '\u{200d}'),
    ("zwnj", '\u{200c}'),
];

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn headings(html: &str) -> Vec<(u8, String, String)> {
        let body = Body::of(html);

        body.headings
            .into_iter()
            .map(|heading| (heading.level, heading.id, heading.text))
            .collect()
    }

    #[test]
    fn a_text_says_what_a_visitor_reads_of_it_and_where_its_headings_are() {
        let said = Plain::of(
            "<h1>One</h1><p>wa<b>ter</b> &amp; l&eacute;s<br>two</p><!-- no --><h6 class=x>Th<i>r</i>ee</H6>\
             <script>var no</script><style>no</style><img alt=\"no\"><ul><li>a</li><li>b",
        );
        let words: Vec<&str> = said.text.split_whitespace().collect();
        let headings: Vec<&str> = said
            .headings
            .iter()
            .map(|heading| &said.text[heading.place.clone()])
            .collect();

        assert_eq!(words, ["One", "water", "&", "l\u{e9}s", "two", "Three", "a", "b"]);
        assert_eq!(headings, ["One", "Three"]);
        // One that never ends would be all of the rest, and one that ends twice ends once.
        assert!(Plain::of("<h2>a<p>b").headings.is_empty());
        assert_eq!(Plain::of("<h2>a</h2>b</h2>").headings.len(), 1);
        assert_eq!(Plain::of(""), Plain::default());
        // What a text ends in the middle of says nothing.
        assert_eq!(Plain::of("a <a href=\"/b").text.trim(), "a");
    }

    #[test]
    fn the_words_come_as_they_stand_whatever_is_between_them() {
        let spaces = [
            " ",
            "  ",
            "\n",
            "\t ",
            "\u{b}",
            "\u{a0}",
            "\u{2003}",
            "\u{2029}",
            " \u{2029}\n",
        ];
        let written = [
            "a",
            "be.",
            "l\u{e9}s",
            "\u{6771}\u{4eac}",
            "\u{1c}x",
            "\u{7f}",
            "\u{b7}",
            "\u{200b}",
        ];
        for space in spaces {
            for (number, word) in written.iter().enumerate() {
                let next = written[(number + 1) % written.len()];
                let text = format!("{space}one {word}{space}{next} {word}{space}");
                let said: Vec<_> = words(&text).collect();
                let together: Vec<&str> = said.iter().flat_map(|said| said.words.split(' ')).collect();
                assert_eq!(together, text.split_whitespace().collect::<Vec<_>>(), "{text:?}");
                for Words { words, at, .. } in &said {
                    assert!(text[*at..].starts_with(words), "{text:?}");
                }
            }
        }
        assert_eq!(words(" \u{a0}\n").count(), 0);
        assert_eq!(
            words("one two  three").map(|said| said.words).collect::<Vec<_>>(),
            ["one two", "three"]
        );
    }

    #[test]
    fn one_heading_by_itself_is_the_one_that_the_page_has() {
        let html = "<h2>A</h2><h2></h2><h3>B<h4>A</h4><h5>c</h5><h2 id=own>D</h2><h2>A</h2><p id=a-2>x</p><h2>E";
        let all = Body::of(html).headings;
        assert_eq!(all.len(), 4);
        for tag in 0..html.len() {
            let last = all.iter().rfind(|heading| heading.tag <= tag);
            assert_eq!(heading_up_to(html, tag).as_ref(), last, "{tag}");
        }
    }

    #[test]
    fn each_heading_gets_an_id_that_a_link_can_lead_to() {
        let body = Body::of(
            "<h1>Title</h1><h2>Who we <em>are</em></h2><p>x</p><H3 class=\"lead\">It's caf\u{e9} n\u{ba} 5 &amp; more!</H3>\
             <h2 id=\"own\">Mine</h2><h2>Who we are</h2><h4></h4><h5>Small</h5>",
        );

        assert_eq!(
            body.html,
            "<h1>Title</h1><h2 id=\"who-we-are\">Who we <em>are</em></h2><p>x</p>\
             <H3 id=\"its-caf\u{e9}-n\u{ba}-5-more\" class=\"lead\">It's caf\u{e9} n\u{ba} 5 &amp; more!</H3>\
             <h2 id=\"own\">Mine</h2><h2 id=\"who-we-are-2\">Who we are</h2><h4></h4><h5>Small</h5>"
        );
        assert_eq!(
            body.headings
                .iter()
                .map(|heading| (heading.level, heading.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (2, "Who we are"),
                (3, "It's caf\u{e9} n\u{ba} 5 & more!"),
                (2, "Mine"),
                (2, "Who we are")
            ]
        );
    }

    #[test]
    fn what_only_looks_like_a_heading_is_left_as_it_is() {
        for html in [
            "<!-- <h2>No</h2> -->",
            "<img alt=\"<h2 onerror=alert(1)>No</h2>\" src=x>",
            "<script>write('<h2>No</h2>')</script>",
            "<style>h2::after { content: '<h2>No</h2>' }</style>",
            "<textarea><h2>No</h2></textarea>",
            "<h2>never ends",
            "a <h2",
            "&lt;h2&gt;No&lt;/h2&gt;",
        ] {
            let body = Body::of(html);
            assert_eq!((body.html.as_str(), body.headings.len()), (html, 0), "{html}");
        }
    }

    #[test]
    fn an_id_has_nothing_in_it_that_ends_an_attribute() {
        let evil = "<h2>\" onclick=&quot;alert(1)&quot; x=\"<b>'&gt;</b></h2>";
        let body = Body::of(evil);

        assert_eq!(body.headings[0].id, "onclick-alert-1-x");
        assert!(body.html.starts_with("<h2 id=\"onclick-alert-1-x\">"), "{}", body.html);
        assert_eq!(
            headings("<h2>&#x1f44b;</h2>"),
            [(2, "section".to_owned(), "\u{1f44b}".to_owned())]
        );
        // One that stands further down is taken as well, on whatever it stands.
        assert_eq!(headings("<h2>Plans</h2><p id=plans></p>")[0].1, "plans-2");
        assert_eq!(
            headings("<h2>A</h2><h2>A</h2><h2>A 3</h2><h2>A</h2><h2>A 3</h2>")
                .into_iter()
                .map(|(_, id, _)| id)
                .collect::<Vec<_>>(),
            ["a", "a-2", "a-3", "a-4", "a-3-2"]
        );
        // A word of a megabyte makes no `id` of one.
        assert_eq!(
            headings(&format!("<h2>{}</h2>", "a".repeat(100_000)))[0].1.len(),
            LONGEST_ID
        );
    }

    #[test]
    fn a_summary_is_the_first_words_without_any_tag() {
        for (html, expected) in [
            ("<p>One</p><p>two <b>thr</b>ee</p>", Some("One \u{b7} two three")),
            (
                "<p>Fish &amp; chips&nbsp;&hellip; &eacute;t&eacute; &unknown; AT&T</p>",
                Some("Fish & chips \u{2026} \u{e9}t\u{e9} &unknown; AT&T"),
            ),
            (
                "<p>a<br>b</p><ul><li>c</li><li>d</li></ul>",
                Some("a b \u{b7} c \u{b7} d"),
            ),
            ("<script>alert(1)</script><style>p {}</style><p>Text</p>", Some("Text")),
            ("<p>1 < 2</p>", Some("1 < 2")),
            ("<p> &nbsp; </p><img src=x alt=y>", None),
            ("", None),
        ] {
            assert_eq!(first_words(html).as_deref(), expected, "{html}");
        }
    }

    #[test]
    fn a_part_without_a_sign_at_its_end_is_set_apart_from_the_next() {
        for (html, said) in [
            (
                "<h2>Opening hours</h2>\n<p>We are open. <b>All</b> day</p><p>Not on Sunday</p>",
                "Opening hours \u{b7} We are open. All day \u{b7} Not on Sunday",
            ),
            (
                "<ul>\n<li>Bread</li>\n<li>Salt</li>\n</ul><table><tr><td>1</td><td>2</td></tr></table>",
                "Bread \u{b7} Salt \u{b7} 1 \u{b7} 2",
            ),
            (
                "<DIV><DIV><P>Open?</P></DIV></DIV><p>Yes!</p><p>Hours:</p><p>all</p>",
                "Open? Yes! Hours: all",
            ),
            (
                "<p>(Here.)</p><p>\u{201c}There\u{201d}</p><p>1, \u{2026}</p><p>x</p>",
                "(Here.) \u{201c}There\u{201d} \u{b7} 1, \u{2026} x",
            ),
            (
                "<p>\u{6771}\u{4eac}\u{3002}</p><p>\u{6771}</p><p>a</p>",
                "\u{6771}\u{4eac}\u{3002} \u{6771} \u{b7} a",
            ),
            // Nothing ends with a new line, a picture or an element that a browser doesn't know.
            (
                "<p>every<br>day <img src=\"/a\"> of <my-word>the</my-word> week</p>",
                "every day of the week",
            ),
            ("<p></p><p> </p><p>a</p><p></p>", "a"),
            // What is typed without a tag has no such parts.
            ("one\n\ntwo", "one two"),
        ] {
            assert_eq!(first_words(html).as_deref(), Some(said), "{html}");
        }
        assert_eq!(first_words("<h2></h2><p> </p>"), None);
    }

    #[test]
    fn what_sets_two_parts_apart_counts_for_the_length_and_ends_no_summary() {
        // Ten letters and three signs each: 400 characters hold thirty-one of them, and 55 words do not come to it.
        let said = first_words(&"<li>1234567890</li>".repeat(60)).unwrap();
        assert_eq!(said.matches("1234567890").count(), 31, "{said}");
        assert!(said.chars().count() <= CHARACTERS + 1, "{said}");
        assert!(said.ends_with("1234567890\u{2026}"), "{said}");
        // It is no word.
        let said = first_words(&"<li>ab</li>".repeat(WORDS + 1)).unwrap();
        assert_eq!(said.matches("ab").count(), WORDS);
        assert!(said.ends_with("ab\u{2026}"), "{said}");
        // The second one is as long as the room behind the first is, and one letter longer.
        for (length, ends) in [(CHARACTERS - 4, "b"), (CHARACTERS - 3, "a\u{2026}")] {
            let said = first_words(&format!("<p>a</p><p>{}</p>", "b".repeat(length))).unwrap();
            assert!(said.ends_with(ends), "{length}: {said}");
        }
    }

    #[test]
    fn a_long_text_is_cut_behind_a_word() {
        let said = first_words(&format!("<p>{}</p>", "word ".repeat(100))).unwrap();
        assert_eq!(said.split(' ').count(), WORDS);
        assert!(said.ends_with("word\u{2026}"), "{said}");
        // Exactly as many as fit: nothing was cut.
        assert!(first_words(&"word ".repeat(WORDS)).unwrap().ends_with("word"));

        // No spaces at all: cut behind a character, and never inside one.
        let said = first_words(&"\u{6f22}".repeat(10_000)).unwrap();
        assert_eq!(said.chars().count(), CHARACTERS + 1);
        // Long words: as many as there is room for.
        let said = first_words(&format!("{} ", "a".repeat(150)).repeat(10)).unwrap();
        assert_eq!(said.chars().count(), 2 * 150 + 1 + 1);
    }

    #[test]
    fn a_summary_that_is_printed_as_text_can_hold_no_tag() {
        // What was written as text stays text: it is escaped where it is printed.
        assert_eq!(
            first_words("&lt;script&gt;alert(1)&lt;/script&gt;").as_deref(),
            Some("<script>alert(1)</script>")
        );
        assert_eq!(first_words("<<b>script>x").as_deref(), Some("<script>x"));
    }

    #[test]
    fn the_names_of_characters_are_in_order_and_known() {
        assert!(NAMED.is_sorted_by(|one, next| one.0 < next.0));
        for (written, expected) in [
            ("&Agrave;&zwnj;&yen;", "\u{c0}\u{200c}\u{a5}"),
            ("&#233;&#xe9;&#xE9;", "\u{e9}\u{e9}\u{e9}"),
            ("&#0;&#xffffffff;&#xd800;", "&#0;&#xffffffff;&#xd800;"),
            ("&;&&amp", "&;&&amp"),
            ("&amp;amp;", "&amp;"),
        ] {
            assert_eq!(plain(written), expected, "{written}");
        }
    }

    #[test]
    fn an_address_of_this_site_is_whole_for_whoever_reads_the_text_elsewhere() {
        let html = "<a href=\"/about\">a</a><a href='//cdn.example/x'>b</a><a href=\"#top\">c</a><a href=\"https://x.example/\">d</a>\
                    <img src=/media/1.jpg srcset=\"/media/1-300.jpg 300w, /media/1-600.jpg 600w,https://x.example/1.jpg 900w\">\
                    <!-- <a href=\"/no\"> --><p title='href=\"/no\"'>/no</p>";

        assert_eq!(
            with_whole_addresses(html, "https://www.example.com"),
            "<a href=\"https://www.example.com/about\">a</a><a href='//cdn.example/x'>b</a><a href=\"#top\">c</a>\
             <a href=\"https://x.example/\">d</a><img src=https://www.example.com/media/1.jpg \
             srcset=\"https://www.example.com/media/1-300.jpg 300w, https://www.example.com/media/1-600.jpg 600w,\
             https://x.example/1.jpg 900w\"><!-- <a href=\"/no\"> --><p title='href=\"/no\"'>/no</p>"
        );
    }

    #[test]
    fn an_attribute_without_a_value_has_no_address_in_it() {
        let whole = |html| with_whole_addresses(html, "https://www.example.com");
        for html in [
            "<ol reversed><li>One</li></ol>",
            "<video controls src poster></video>",
            "<img alt=\"\" src= srcset>",
            "<a href>One</a> <a href=\"\">Two</a>",
            "<img srcset=\"\"><img srcset=\", ,\">",
        ] {
            assert_eq!(whole(html), html);
        }
        assert_eq!(
            whole("<video controls src=\"/film.mp4\" muted></video>"),
            "<video controls src=\"https://www.example.com/film.mp4\" muted></video>"
        );
    }

    #[test]
    fn nothing_is_left_of_a_script() {
        for (html, left) in [
            (
                "<p>One</p><script>if (a < b) { alert(\"</p>\") }</script><p>Two</p>",
                "<p>One</p><p>Two</p>",
            ),
            (
                "<p>One</p><SCRIPT src=\"/a.js\" async></SCRIPT ><p>Two</p>",
                "<p>One</p><p>Two</p>",
            ),
            ("<p>One</p><style>p { color: red }</style>", "<p>One</p>"),
            (
                "<iframe src=\"https://www.example.com\">Your browser knows no frames</iframe><p>One</p>",
                "<p>One</p>",
            ),
            ("<noscript><p>Switch it on</p></noscript><p>One</p>", "<p>One</p>"),
            // What stands in a video is for a browser that can't show it, and now none does.
            (
                "<video src=\"/a.mp4\"><a href=\"/a.mp4\">The film</a></video>",
                "<a href=\"/a.mp4\" rel=\"noopener noreferrer\">The film</a>",
            ),
            ("<p onclick=\"alert(1)\">One</p>", "<p>One</p>"),
            // A browser takes all that follows for the script.
            ("<p>One</p><script>alert(1)<p>Two</p>", "<p>One</p>"),
            // What is put together when something between is gone is no tag.
            ("<scr<script></script>ipt>alert(1)</script>", "ipt&gt;alert(1)"),
            ("<p>One</p><!-- <script>alert(1)</script> -->", "<p>One</p>"),
        ] {
            assert_eq!(without_scripts(html), left, "{html}");
        }
    }

    /// The longest texts there are, of the kinds that make a reader of texts slow: what is done with each takes as long as the
    /// text is, and no longer for what is in it.
    #[test]
    fn the_work_grows_with_the_length_and_nothing_else() {
        fn shapes(length: usize) -> Vec<(&'static str, String)> {
            let fill = |unit: &str| unit.repeat(length / unit.len() + 1);
            vec![
                ("plain words", fill("word ")),
                ("one word", fill("a")),
                ("marks that are no letters", format!("<h2>{}</h2>", fill("-"))),
                ("headings that say the same", fill("<h2>a</h2>")),
                ("headings that say a number", fill("<h2>a 2</h2><h2>a</h2>")),
                ("headings with an id", fill("<h2 id=a>a</h2>")),
                ("headings that never end", fill("<h2>a")),
                ("headings in a heading", format!("<h2>{}", fill("<b>a"))),
                ("ends of headings", fill("</h2>")),
                ("ampersands", fill("&")),
                ("names that never end", fill("&amp")),
                ("numbers that are none", fill("&#x;")),
                ("no-break spaces", fill("&nbsp;")),
                ("tags", fill("<p>")),
                ("a tag that never ends", format!("<a {}", fill("href=/ "))),
                ("attributes", format!("<a {}>", fill("href=/ "))),
                ("links", fill("<a href=/>")),
                ("sizes of a picture", format!("<img srcset=\"{}\">", fill("/a 1w,"))),
                ("commas", format!("<img srcset=\"{}\">", fill(","))),
                ("comments that never end", fill("<!--a")),
                ("scripts", fill("<script>a</script>")),
                ("scripts that never end", fill("<script>a")),
                ("ends of scripts", fill("</script>")),
                ("characters that no text needs", fill("\u{fdd0}")),
            ]
        }
        let time = |text: &str| {
            let started = Instant::now();
            let _ = Body::of(text);
            let _ = first_words(text);
            let _ = Plain::of(text);
            let _ = with_whole_addresses(text, "https://www.example.com");
            let _ = without_scripts(text);
            let _ = plain(text);
            started.elapsed()
        };
        // Sixteen times the text, and four times that for a clock that counts the work of other programs too. The best of a
        // few readings is taken. Work that grew by the square would take 256 times as long, however often it is read.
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

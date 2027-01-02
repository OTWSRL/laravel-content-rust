//! What a template says, read without drawing it: the names it asks for, the files it names, and what it gives a name to.
//!
//! A page shows what it gets to. What stands behind an `if` that no page takes isn't drawn, and a mistake in it would show on
//! the day on which one does.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

use otwdesign_admin::{HtmlPiece, HtmlTag, read_html};

/// A template, cut into its tags and the HTML between them.
#[derive(Debug)]
pub(super) struct Template {
    /// Its file, as a message names it: `parts/entry.html`.
    pub(super) path: String,
    source: String,
    tags: Vec<Tag>,
    /// The HTML alone, with a space for each letter of a tag: everything in it stands where it stands in the source.
    html: String,
}

/// `{{ … }}`, `{% … %}` or `{# … #}`.
#[derive(Debug)]
struct Tag {
    at: Range<usize>,
    /// What stands in it. A note has nothing.
    tokens: Vec<Token>,
    /// Whether it does something, and doesn't print: `{% … %}`.
    does: bool,
}

#[derive(Debug, Clone)]
struct Token {
    sort: Sort,
    /// Where it stands. Of a text it is what stands between the quotes.
    at: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Text,
    Number,
    Sign,
}

/// A name that a template gives something: with `set`, in a `for`, as the argument of a macro.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Gives<'a> {
    pub(super) name: &'a str,
    /// Whether what it has is an entry of a list, as in `for entry in entries`.
    pub(super) is_an_entry: bool,
}

/// A name that stands in a template, such as that of another file, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Word<'a> {
    pub(super) says: Cow<'a, str>,
    pub(super) line: usize,
}

/// The other templates that one names.
#[derive(Debug, Default)]
pub(super) struct Others<'a> {
    /// The one whose blocks it fills.
    pub(super) extends: Option<Word<'a>>,
    /// Those that it puts in its own place, or takes a macro from.
    pub(super) takes: Vec<Taken<'a>>,
    /// Whether it makes the name of one as it is drawn.
    pub(super) makes_a_name: bool,
}

/// A template that another one takes: the first of these names that there is.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Taken<'a> {
    pub(super) names: Vec<Word<'a>>,
    /// Whether it says that there may be none: `{% include "parts/note.html" ignore missing %}`.
    pub(super) may_be_missing: bool,
}

/// What stands between the brackets of a function: each argument, and the name before its `=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Call<'a> {
    pub(super) line: usize,
    /// The name that an argument is given by, and the argument where it is a text and nothing else.
    pub(super) given: Vec<(Option<&'a str>, Option<Cow<'a, str>>)>,
}

impl Call<'_> {
    /// The argument at `place`, where it is a text that stands there.
    pub(super) fn text(&self, place: usize) -> Option<&str> {
        let mut by_place = self.given.iter().filter(|(name, _)| name.is_none());

        by_place.nth(place)?.1.as_deref()
    }

    /// The argument `name`, where it is a text that stands there.
    pub(super) fn named(&self, name: &str) -> Option<&str> {
        self.given.iter().find(|(there, _)| *there == Some(name))?.1.as_deref()
    }

    /// Whether something is given as `name`, whatever it is.
    pub(super) fn has(&self, name: &str) -> bool {
        self.given.iter().any(|(there, _)| *there == Some(name))
    }
}

impl Template {
    pub(super) fn read(path: impl Into<String>, source: impl Into<String>) -> Self {
        let source = source.into();
        let tags = tags(&source);
        let mut html = source.clone().into_bytes();
        for byte in tags.iter().flat_map(|tag| tag.at.clone()) {
            if html[byte] != b'\n' {
                html[byte] = b' ';
            }
        }

        Self {
            path: path.into(),
            html: String::from_utf8_lossy(&html).into_owned(),
            tags,
            source,
        }
    }

    pub(super) fn source(&self) -> &str {
        &self.source
    }

    fn line(&self, at: usize) -> usize {
        1 + self.source.as_bytes()[..at]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
    }

    fn text(&self, token: &Token) -> &str {
        &self.source[token.at.clone()]
    }

    fn is(&self, token: Option<&Token>, sort: Sort, text: &str) -> bool {
        token.is_some_and(|token| token.sort == sort && self.text(token) == text)
    }

    fn is_sign(&self, token: Option<&Token>, sign: &str) -> bool {
        self.is(token, Sort::Sign, sign)
    }

    fn is_name(&self, token: Option<&Token>, name: &str) -> bool {
        self.is(token, Sort::Name, name)
    }

    /// What a text between quotes says.
    fn word(&self, token: &Token) -> Word<'_> {
        Word {
            says: unescaped(self.text(token)),
            line: self.line(token.at.start),
        }
    }

    /// Where it asks for `chain`, such as `entry.image.url`, or for a name alone.
    pub(super) fn line_of(&self, chain: &str) -> Option<usize> {
        let parts: Vec<&str> = chain.split('.').collect();

        self.tags.iter().find_map(|tag| {
            let found = (0..tag.tokens.len()).find(|&at| {
                let is_there = parts.iter().enumerate().all(|(nth, part)| {
                    self.is_name(tag.tokens.get(at + 2 * nth), part)
                        && (nth == 0 || self.is_sign(tag.tokens.get(at + 2 * nth - 1), "."))
                });

                is_there && self.is_asked_for(&tag.tokens, at)
            })?;

            Some(self.line(tag.tokens[found].at.start))
        })
    }

    /// The names that are asked for on `line`.
    pub(super) fn names_on(&self, line: usize) -> Vec<&str> {
        let mut names = Vec::new();
        for tag in &self.tags {
            for (at, token) in tag.tokens.iter().enumerate() {
                let is_asked = token.sort == Sort::Name && self.is_asked_for(&tag.tokens, at);
                if is_asked && self.line(token.at.start) == line {
                    names.push(self.text(token));
                }
            }
        }

        names
    }

    /// Whether the name at `at` is one that is looked for: no part of something, no filter, no test, no name of an argument.
    fn is_asked_for(&self, tokens: &[Token], at: usize) -> bool {
        let before = at.checked_sub(1).and_then(|before| tokens.get(before));
        let is_a_part = self.is_sign(before, ".") || self.is_sign(before, "|");
        let is_a_test = self.is_name(before, "is") || self.is_name(before, "not") && self.is_test_before(tokens, at);

        !is_a_part && !is_a_test && !self.is_sign(tokens.get(at + 1), "=")
    }

    /// Whether `is not` stands before `at`.
    fn is_test_before(&self, tokens: &[Token], at: usize) -> bool {
        at.checked_sub(2)
            .is_some_and(|before| self.is_name(tokens.get(before), "is"))
    }

    /// Whether it calls `name`, as in `name(3)`.
    pub(super) fn is_called(&self, name: &str) -> bool {
        !self.calls(name).is_empty()
    }

    /// Where the function `name` stands without its brackets: `{{ head }}`.
    pub(super) fn line_without_brackets(&self, name: &str) -> Option<usize> {
        self.tags.iter().find_map(|tag| {
            let at = (0..tag.tokens.len()).find(|&at| {
                self.is_name(tag.tokens.get(at), name)
                    && self.is_asked_for(&tag.tokens, at)
                    && !self.is_sign(tag.tokens.get(at + 1), "(")
                    // `{% block head %}` is the name of a block.
                    && !(tag.does && at == 1 && ["block", "endblock", "macro"].contains(&self.text(&tag.tokens[0])))
            })?;

            Some(self.line(tag.tokens[at].at.start))
        })
    }

    /// The filters it uses: `{{ title|upper }}`.
    pub(super) fn filters(&self) -> Vec<Word<'_>> {
        self.behind(|before| self.is_sign(before.last(), "|"))
    }

    /// The tests it uses: `{% if number is odd %}`.
    pub(super) fn tests(&self) -> Vec<Word<'_>> {
        self.behind(|before| {
            self.is_name(before.last(), "is")
                || self.is_name(before.last(), "not") && self.is_name(before.iter().rev().nth(1), "is")
        })
        .into_iter()
        .filter(|test| test.says != "not")
        .collect()
    }

    /// The names that stand behind what `follows` is right of.
    fn behind(&self, follows: impl Fn(&[Token]) -> bool) -> Vec<Word<'_>> {
        let mut found = Vec::new();
        for tag in &self.tags {
            for (at, token) in tag.tokens.iter().enumerate() {
                if token.sort == Sort::Name && follows(&tag.tokens[..at]) {
                    found.push(self.word(token));
                }
            }
        }

        found
    }

    /// The names of which it asks whether they are there: `{% if topics is defined %}`, `{{ topics|default("") }}`.
    pub(super) fn asks_whether_there_is(&self) -> BTreeSet<&str> {
        let mut asked = BTreeSet::new();
        for tag in &self.tags {
            for at in 1..tag.tokens.len() {
                let behind = &tag.tokens[at..];
                let negated = usize::from(self.is_name(behind.get(1), "not"));
                let is_asked = self.is_name(behind.first(), "is")
                    && ["defined", "undefined"]
                        .iter()
                        .any(|test| self.is_name(behind.get(1 + negated), test));
                let has_another = self.is_sign(behind.first(), "|")
                    && ["default", "d"]
                        .iter()
                        .any(|filter| self.is_name(behind.get(1), filter));
                if (is_asked || has_another) && tag.tokens[at - 1].sort == Sort::Name {
                    asked.insert(self.text(&tag.tokens[at - 1]));
                }
            }
        }

        asked
    }

    /// Where it prints something as it is, which `part` stands beside: `{{ entry.title|safe }}`. Without one, where it does so
    /// at all.
    pub(super) fn line_printed_as_it_is(&self, part: Option<&str>) -> Option<usize> {
        let tag = self.tags.iter().find(|tag| {
            let is_safe = tag
                .tokens
                .iter()
                .enumerate()
                .any(|(at, token)| self.is_name(Some(token), "safe") && self.is_sign(tag.tokens[..at].last(), "|"));

            is_safe && part.is_none_or(|part| tag.tokens.iter().any(|token| self.is_name(Some(token), part)))
        })?;

        Some(self.line(tag.at.start))
    }

    /// Where it prints something into an attribute that has no quotes, which `part` stands beside: `alt={{ entry.title }}`.
    pub(super) fn line_without_quotes(&self, part: &str) -> Option<usize> {
        let tag = self.tags.iter().find(|tag| {
            self.source[..tag.at.start].ends_with('=') && tag.tokens.iter().any(|token| self.is_name(Some(token), part))
        })?;

        Some(self.line(tag.at.start))
    }

    /// Where it prints the address of an item of a menu, and no `if` around it asks for one.
    pub(super) fn line_linking_an_item(&self) -> Option<usize> {
        let items = self.items_of_menus();
        // Whether each `if` that isn't over yet asks for the address of an item.
        let mut asked: Vec<bool> = Vec::new();
        for tag in &self.tags {
            let has_an_address = tag.tokens.windows(3).any(|part| {
                items.contains(self.text(&part[0]))
                    && self.is_sign(part.get(1), ".")
                    && self.is_name(part.get(2), "url")
            });
            let does = tag.tokens.first().filter(|_| tag.does).map(|first| self.text(first));
            match does {
                Some("if") => asked.push(has_an_address),
                Some("endif") => drop(asked.pop()),
                None if has_an_address && !asked.contains(&true) => return Some(self.line(tag.at.start)),
                _ => {}
            }
        }

        None
    }

    /// What it calls the items of a menu: `link` in `{% for link in menus.top %}`, and in `{% for link in link.children %}`.
    /// A macro is given them under any name, and there it is taken to be `item`.
    fn items_of_menus(&self) -> BTreeSet<&str> {
        let named = self.tags.iter().filter(|tag| tag.does).filter_map(|tag| {
            let [does, name, _, list @ ..] = &tag.tokens[..] else {
                return None;
            };
            let is_a_menu = ["menus", "children"]
                .iter()
                .any(|part| list.iter().any(|token| self.is_name(Some(token), part)));

            (self.text(does) == "for" && is_a_menu).then(|| self.text(name))
        });

        named.chain(["item"]).collect()
    }

    /// Every use of the function `name`.
    pub(super) fn calls(&self, name: &str) -> Vec<Call<'_>> {
        let mut calls = Vec::new();
        for tag in &self.tags {
            for at in 0..tag.tokens.len() {
                let is_a_call = self.is_name(tag.tokens.get(at), name)
                    && self.is_asked_for(&tag.tokens, at)
                    && self.is_sign(tag.tokens.get(at + 1), "(");
                if is_a_call {
                    calls.push(Call {
                        line: self.line(tag.tokens[at].at.start),
                        given: self.given(&tag.tokens[at + 2..]),
                    });
                }
            }
        }

        calls
    }

    /// The arguments that begin `tokens`, up to the bracket that closes them.
    fn given(&self, tokens: &[Token]) -> Vec<(Option<&str>, Option<Cow<'_, str>>)> {
        self.parts(tokens)
            .into_iter()
            .map(|part| {
                let (name, value) = match part {
                    [name, sign, value @ ..] if name.sort == Sort::Name && self.is_sign(Some(sign), "=") => {
                        (Some(self.text(name)), value)
                    }
                    value => (None, value),
                };
                let text = match value {
                    [text] if text.sort == Sort::Text => Some(self.word(text).says),
                    _ => None,
                };

                (name, text)
            })
            .collect()
    }

    /// `tokens` up to the bracket that closes what they stand in, cut at each comma that stands in no other bracket.
    fn parts<'t>(&self, tokens: &'t [Token]) -> Vec<&'t [Token]> {
        let (mut parts, mut from, mut deep) = (Vec::new(), 0, 0_usize);
        let mut end = tokens.len();
        for (at, token) in tokens.iter().enumerate().filter(|(_, token)| token.sort == Sort::Sign) {
            match self.text(token) {
                "(" | "[" | "{" => deep += 1,
                ")" | "]" | "}" if deep == 0 => {
                    end = at;
                    break;
                }
                ")" | "]" | "}" => deep -= 1,
                "," if deep == 0 => {
                    parts.push(&tokens[from..at]);
                    from = at + 1;
                }
                _ => {}
            }
        }
        parts.push(&tokens[from..end]);
        parts.retain(|part| !part.is_empty());

        parts
    }

    /// The names that it gives something.
    pub(super) fn gives(&self) -> BTreeSet<Gives<'_>> {
        let mut gives = BTreeSet::new();
        for tag in self.tags.iter().filter(|tag| tag.does) {
            let Some((first, rest)) = tag.tokens.split_first() else {
                continue;
            };
            let up_to = |ends: &dyn Fn(&Token) -> bool| {
                let end = rest.iter().position(ends).unwrap_or(rest.len());

                rest.split_at(end)
            };
            let (names, is_an_entry): (Vec<&Token>, bool) = match self.text(first) {
                "for" => {
                    let (names, behind) = up_to(&|token| self.is_name(Some(token), "in"));
                    let list = behind.get(1);
                    let is_an_entry =
                        names.len() == 1 && (self.is_name(list, "entries") || self.is_name(list, "latest"));

                    (names.iter().collect(), is_an_entry)
                }
                "set" => {
                    let (names, _) = up_to(&|token| self.is_sign(Some(token), "=") || self.is_sign(Some(token), "|"));

                    (names.iter().collect(), false)
                }
                "with" => {
                    let pairs = self.parts(rest);
                    let names = pairs.iter().flat_map(|pair| {
                        let end = pair.iter().position(|token| self.is_sign(Some(token), "="));

                        pair[..end.unwrap_or(0)].iter()
                    });

                    (names.collect(), false)
                }
                "macro" | "call" => {
                    let (name, behind) = up_to(&|token| self.is_sign(Some(token), "("));
                    let arguments = self.parts(behind.get(1..).unwrap_or_default());

                    // `{% call(row) table(rows) %}` names what it is given; `{% call table(rows) %}` names nothing.
                    let named = self.text(first) == "macro" || name.is_empty();
                    let arguments = arguments.iter().filter_map(|argument| argument.first());

                    (name.iter().chain(arguments).filter(|_| named).collect(), false)
                }
                "import" | "from" => {
                    let (_, behind) =
                        up_to(&|token| self.is_name(Some(token), "as") || self.is_name(Some(token), "import"));
                    let names = self.parts(behind.get(1..).unwrap_or_default());

                    (names.iter().filter_map(|name| name.last()).collect(), false)
                }
                _ => continue,
            };
            gives.extend(
                names
                    .into_iter()
                    .filter(|token| token.sort == Sort::Name)
                    .map(|token| Gives {
                        name: self.text(token),
                        is_an_entry,
                    }),
            );
        }

        gives
    }

    /// The other templates that it names.
    pub(super) fn others(&self) -> Others<'_> {
        let mut others = Others::default();
        for tag in self.tags.iter().filter(|tag| tag.does) {
            let Some((first, rest)) = tag.tokens.split_first() else {
                continue;
            };
            let does = self.text(first);
            if !["extends", "include", "import", "from"].contains(&does) {
                continue;
            }
            let ends = ["ignore", "with", "without", "as", "import"];
            let end = |token: &Token| ends.iter().any(|word| self.is_name(Some(token), word));
            let named = &rest[..rest.iter().position(end).unwrap_or(rest.len())];
            // One name, or several between brackets.
            let names = match named {
                [open, names @ .., _] if self.is_sign(Some(open), "[") => self.parts(names),
                name => vec![name],
            };
            let words: Option<Vec<Word<'_>>> = names
                .into_iter()
                .map(|name| match name {
                    [text] if text.sort == Sort::Text => Some(self.word(text)),
                    _ => None,
                })
                .collect();
            match words {
                None => others.makes_a_name = true,
                Some(words) if does == "extends" => others.extends = words.into_iter().next(),
                Some(names) => others.takes.push(Taken {
                    names,
                    may_be_missing: rest.iter().any(|token| self.is_name(Some(token), "ignore")),
                }),
            }
        }

        others
    }

    /// The tags of the HTML that it has itself, each with its line.
    pub(super) fn elements(&self) -> impl Iterator<Item = (usize, HtmlTag<'_>)> {
        read_html(&self.html).filter_map(|piece| match piece {
            HtmlPiece::Start(tag) => Some((self.line(place(&self.html, tag.name())), tag)),
            _ => None,
        })
    }

    /// Whether `value`, the value of an attribute of [`elements`](Self::elements), is all there is: nothing in it is printed by
    /// a tag.
    pub(super) fn is_as_written(&self, value: &str) -> bool {
        let at = place(&self.html, value);

        self.source.get(at..at + value.len()) == Some(value)
    }
}

/// Where `part`, a piece of `text`, begins in it.
fn place(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

/// The tags of `source`, in their order.
fn tags(source: &str) -> Vec<Tag> {
    let mut tags = Vec::new();
    let mut from = 0;
    while let Some(at) = source[from..].find('{').map(|at| from + at) {
        from = match source.as_bytes().get(at + 1) {
            Some(b'#') => {
                let end = source[at..].find("#}").map_or(source.len(), |end| at + end + 2);
                tags.push(Tag {
                    at: at..end,
                    tokens: Vec::new(),
                    does: false,
                });

                end
            }
            Some(opens @ (b'{' | b'%')) => {
                let does = *opens == b'%';
                let (tokens, end) = tokens(source, at + 2, if does { b'%' } else { b'}' });
                let is_raw = does && matches!(&*tokens, [token] if &source[token.at.clone()] == "raw");
                tags.push(Tag {
                    at: at..end,
                    tokens,
                    does,
                });

                if is_raw { end_of_raw(source, end) } else { end }
            }
            _ => at + 1,
        };
    }

    tags
}

/// Where the text ends that begins at `from` and in which no tag is one: at `{% endraw %}`.
fn end_of_raw(source: &str, from: usize) -> usize {
    let mut at = from;
    while let Some(next) = source[at..].find("{%") {
        let begins = at + next;
        let says = source[begins + 2..].trim_start_matches(['-', '+']).trim_start();
        if says.starts_with("endraw") {
            return begins;
        }
        at = begins + 2;
    }

    source.len()
}

/// What stands from `at` on to the end of a tag that `closes` and a `}` close, and where the tag is over.
fn tokens(source: &str, mut at: usize, closes: u8) -> (Vec<Token>, usize) {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    // A `}` may close what stands within the tag.
    let mut open = 0_usize;
    // `{{-` and `-}}` say what happens to the spaces around a tag.
    if matches!(bytes.get(at), Some(b'-' | b'+')) {
        at += 1;
    }
    while let Some(&byte) = bytes.get(at) {
        let rest = &bytes[at..];
        if open == 0 {
            let end = usize::from(matches!(byte, b'-' | b'+'));
            if rest.get(end..end + 2) == Some(&[closes, b'}']) {
                return (tokens, at + end + 2);
            }
        }
        let (sort, within, end) = match byte {
            b'"' | b'\'' => {
                let length = end_of_text(&rest[1..], byte);
                let end = (at + 1 + length + 1).min(bytes.len());

                (Sort::Text, at + 1..at + 1 + length, end)
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let length = rest.iter().take_while(|byte| is_of_a_name(**byte)).count();

                (Sort::Name, at..at + length, at + length)
            }
            b'0'..=b'9' => {
                let length = rest
                    .iter()
                    .zip(rest[1..].iter().chain([&b' ']))
                    .take_while(|(byte, next)| is_of_a_name(**byte) || **byte == b'.' && next.is_ascii_digit())
                    .count();

                (Sort::Number, at..at + length, at + length)
            }
            _ if byte.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            _ => {
                match byte {
                    b'(' | b'[' | b'{' => open += 1,
                    b')' | b']' | b'}' => open = open.saturating_sub(1),
                    _ => {}
                }
                let is_double = matches!(
                    rest,
                    [b'=' | b'!' | b'<' | b'>', b'=', ..] | [b'/', b'/', ..] | [b'*', b'*', ..]
                );
                let length = if is_double {
                    2
                } else {
                    source[at..].chars().next().map_or(1, char::len_utf8)
                };

                (Sort::Sign, at..at + length, at + length)
            }
        };
        tokens.push(Token { sort, at: within });
        at = end;
    }

    (tokens, bytes.len())
}

const fn is_of_a_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// How long the text is that begins `bytes` and that `quote` ends.
fn end_of_text(bytes: &[u8], quote: u8) -> usize {
    let mut is_escaped = false;
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            _ if is_escaped => is_escaped = false,
            b'\\' => is_escaped = true,
            _ if *byte == quote => return at,
            _ => {}
        }
    }

    bytes.len()
}

/// `text`, which stood between quotes, as it is meant: `\"` is a quote.
fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match (letter, letters.as_str().chars().next()) {
            ('\\', Some(next)) => {
                letters.next();
                plain.push(match next {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
            }
            _ => plain.push(letter),
        }
    }

    Cow::Owned(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> Template {
        Template::read("page.html", source)
    }

    fn says<'a>(words: &'a [Word<'_>]) -> Vec<(&'a str, usize)> {
        words.iter().map(|word| (&*word.says, word.line)).collect()
    }

    #[test]
    fn a_link_of_an_item_of_a_menu_asks_first_whether_there_is_an_address() {
        for (source, line) in [
            ("{% for item in menus.top %}\n<a href=\"{{ item.url }}\">", Some(2)),
            // Whatever it is called, wherever it stands.
            (
                "{% for link in menus.foot recursive %}\n\n<a href=\"{{ link.url }}\">",
                Some(3),
            ),
            (
                "{% for page in page.children %}{% if page.title %}<a href=\"{{ page.url }}\">{% endif %}",
                Some(1),
            ),
            (
                "{% macro list(items) %}{% for item in items %}<a href=\"{{ item.url }}\">",
                Some(1),
            ),
            // The one on the second line has asked, and the one on the third hasn't.
            (
                "{% for item in menus.top %}\n<a {% if item.url %}href=\"{{ item.url }}\"{% endif %}>\n<a href=\"{{ item.url }}\">",
                Some(3),
            ),
            (
                "{% for item in menus.top %}<a {% if item.url %}href=\"{{ item.url }}\"{% endif %}>",
                None,
            ),
            (
                "{% for item in menus.top %}{% if not item.url %}{{ item.title }}{% else %}<a href=\"{{ item.url }}\">{% endif %}",
                None,
            ),
            (
                "{% for item in menus.top %}{% if item.url and item.title %}{% if site.logo %}{% endif %}<a href=\"{{ item.url }}\">{% endif %}",
                None,
            ),
            ("{% for entry in entries %}<a href=\"{{ entry.url }}\">", None),
        ] {
            assert_eq!(read(source).line_linking_an_item(), line, "{source}");
        }
    }

    #[test]
    fn a_name_is_found_where_it_is_asked_for() {
        let page = read(
            "{# entry.titel #}\n{{ \"entry.titel\" }} entry.titel\n{{ x.entry.titel }}{{ x|entry }}\n\
             {{ link(entry=1, to=entry.title) }}\n{% if here.kind is entry %}{% endif %}\n{%- if not entry . titel -%}{% endif %}",
        );

        assert_eq!(page.line_of("entry.titel"), Some(6));
        assert_eq!(page.line_of("entry.title"), Some(4));
        assert_eq!(page.line_of("entry"), Some(4));
        assert_eq!(page.line_of("here.kind"), Some(5));
        assert_eq!(page.line_of("titel"), None);
        // What isn't read as a tag isn't one.
        let raw = read("{% raw %}{{ entry }}{% endraw %}\n{{ {\"a\": {\"b\": entry}} }}{{ here }}");
        assert_eq!((raw.line_of("entry"), raw.line_of("here")), (Some(2), Some(2)));
        assert_eq!(read("{{ entry").line_of("entry"), Some(1));
        assert_eq!(
            read("{{ 'it\\'s }} entry' }}{{ 1.5.x }}{{ here").line_of("here"),
            Some(1)
        );
    }

    #[test]
    fn what_a_template_gives_a_name_to_is_known() {
        let gives = |source: &str| -> Vec<(String, bool)> {
            let page = read(source);

            page.gives()
                .into_iter()
                .map(|gives| (gives.name.to_owned(), gives.is_an_entry))
                .collect()
        };
        let names = |source: &str| {
            gives(source)
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>()
                .join(" ")
        };

        assert_eq!(
            gives("{% for entry in entries %}{% endfor %}"),
            [("entry".to_owned(), true)]
        );
        assert_eq!(gives("{% for post in latest(3) %}"), [("post".to_owned(), true)]);
        assert_eq!(gives("{% for entry in here.tree %}"), [("entry".to_owned(), false)]);
        for (source, expected) in [
            ("{% for name, value in pairs if value %}", "name value"),
            ("{%- set picture = entry.image %}", "picture"),
            ("{% set a, b = pair %}", "a b"),
            ("{% set text %}{% endset %}{% set more | upper %}", "more text"),
            ("{% with one = entry.title, two = f(x, y=z) %}", "one two"),
            ("{% macro item(link, deep=1, last=here.url) %}", "deep item last link"),
            ("{% call(row) table(rows) %}", "row"),
            ("{% call table(rows) %}", ""),
            ("{% import \"parts/macros.html\" as forms %}", "forms"),
            (
                "{% from \"parts/macros.html\" import field, label as words %}",
                "field words",
            ),
            ("{{ set }}{% if for %}", ""),
        ] {
            assert_eq!(names(source), expected, "{source}");
        }
    }

    #[test]
    fn the_templates_that_one_names_are_known() {
        let page = read(
            "{% extends \"layout.html\" %}\n{% include 'parts/entry.html' %}\n{% include \"parts/note.html\" ignore missing %}\n\
             {% include [\"parts/a.html\", \"parts/b.html\"] %}{% from \"parts/macros.html\" import field %}",
        );
        let others = page.others();

        let extends = others.extends.unwrap();
        assert_eq!((&*extends.says, extends.line), ("layout.html", 1));
        let taken: Vec<_> = others
            .takes
            .iter()
            .map(|taken| (says(&taken.names), taken.may_be_missing))
            .collect();
        assert_eq!(
            taken,
            [
                (vec![("parts/entry.html", 2)], false),
                (vec![("parts/note.html", 3)], true),
                (vec![("parts/a.html", 4), ("parts/b.html", 4)], false),
                (vec![("parts/macros.html", 4)], false),
            ]
        );
        assert!(!others.makes_a_name);
        for source in [
            "{% include \"parts/\" ~ entry.type ~ \".html\" %}",
            "{% extends frame %}",
            "{% include [\"parts/a.html\", other] %}",
        ] {
            assert!(read(source).others().makes_a_name, "{source}");
        }
    }

    #[test]
    fn what_a_function_is_given_is_read_where_it_is_a_text() {
        let page = read(
            "{{ __(\"Older \\\"posts\\\"\") }}\n{{ trans_choice(pagination.total, \"one\", \"many\", name=f(1, 2)) }}\n\
             {% for post in latest(3, type='docs', parent=entry) %}{{ x.__(\"no\") }}{{ __ }}{{ __(words) }}{% endfor %}",
        );

        let words = page.calls("__");
        assert_eq!(words.len(), 2);
        assert_eq!((words[0].text(0), words[0].line), (Some("Older \"posts\""), 1));
        assert_eq!(words[1].text(0), None);
        let counted = &page.calls("trans_choice")[0];
        assert_eq!(
            (counted.text(0), counted.text(2), counted.line),
            (None, Some("many"), 2)
        );
        assert_eq!(counted.named("name"), None);
        let latest = &page.calls("latest")[0];
        assert_eq!(latest.named("type"), Some("docs"));
        assert!(latest.has("type") && latest.has("parent") && !latest.has("tag"));
        assert_eq!(latest.named("parent"), None, "it is no text");
    }

    #[test]
    fn filters_tests_and_what_is_printed_as_it_is_are_found() {
        let page = read(
            "{{ entry.title|upper }}{% if 3 is not odd and x is defined %}\n{{ entry.excerpt | safe }}{{ y|default(\"\") }}\
             {{ z is not undefined }}",
        );

        assert_eq!(says(&page.filters()), [("upper", 1), ("safe", 2), ("default", 2)]);
        assert_eq!(says(&page.tests()), [("odd", 1), ("defined", 1), ("undefined", 2)]);
        assert_eq!(page.asks_whether_there_is(), BTreeSet::from(["x", "y", "z"]));
        assert_eq!(page.line_printed_as_it_is(Some("excerpt")), Some(2));
        assert_eq!(page.line_printed_as_it_is(Some("title")), None);
        assert_eq!(page.line_printed_as_it_is(None), Some(2));
    }

    #[test]
    fn the_html_of_a_template_stands_at_its_lines() {
        let page = read(
            "<p>{{ \"<b>\" }}</p>\n<img src=\"{{ asset('a.png') }}\" alt=\"\">\n<!-- <img> -->\n\
             <link href=\"theme.css\" {% if x %}media=\"print\"{% endif %}>",
        );
        let elements: Vec<_> = page.elements().collect();
        let names: Vec<_> = elements.iter().map(|(line, tag)| (*line, tag.name())).collect();

        assert_eq!(names, [(1, "p"), (2, "img"), (4, "link")]);
        let value = |at: usize, name: &str| elements[at].1.attribute(name).unwrap();
        assert!(!page.is_as_written(value(1, "src")));
        assert!(page.is_as_written(value(2, "href")));
        assert_eq!(value(2, "media"), "print");
    }
}

//! What the site has to know of a style sheet to send it: where a text, an address and a name in it end, and what a comment is.

use std::borrow::Cow;

/// What white space is in a style sheet.
const WHITE: [char; 5] = [' ', '\t', '\n', '\r', '\u{c}'];

/// `style` as visitors are sent it: without its comments, which are for whoever reads the file in the folder of the theme. To a
/// browser it says the same. A comment that begins with `/*!` stays, since a licence is written so.
pub(super) fn without_comments(style: &str) -> Cow<'_, str> {
    let mut written = String::new();
    // What stands before it is written, or left out.
    let mut from = 0;
    let mut at = 0;
    // The end of a letter that is written by its number: white space there belongs to the number, and keeps nothing apart.
    let mut behind_a_number = None;
    while let Some(next) = style[at..].find(['/', '\\', '"', '\'', 'u', 'U']) {
        at += next;
        let rest = &style[at..];
        if let Some(comment) = rest.strip_prefix("/*") {
            // One that nothing ends goes on to the end of the style.
            let Some(length) = comment.find("*/") else { break };
            let ends = at + length + 4;
            if !comment.starts_with('!') {
                let behind = &style[ends..];
                let is_apart = at == from
                    || behind_a_number != Some(at)
                        && (style[..at].ends_with(keeps_to_itself)
                            || behind.is_empty()
                            || behind.starts_with(keeps_to_itself));
                written.push_str(&style[from..at]);
                // Without it, two words would be one.
                if !is_apart {
                    written.push_str("/**/");
                }
                from = ends;
            }
            at = ends;
        } else if rest.starts_with('\\') {
            at += end_of_letter(rest);
            behind_a_number = Some(at);
            // `\url(` is another way to write `url(`. Nobody does, and so nothing is made of a style that has the like.
            if style[at..].trim_start_matches(is_in_a_name).starts_with('(') {
                return Cow::Borrowed(style);
            }
        } else if rest.starts_with(['"', '\'']) {
            at += 1 + end_of_text(&rest[1..], rest.as_bytes()[0]);
        } else if starts_with(rest, "url(") && !is_a_letter_before(style, at) && !is_in_quotes(&rest[4..]) {
            at += end_of_address(rest);
        } else {
            at += 1;
        }
    }
    if from == 0 {
        return Cow::Borrowed(style);
    }
    written.push_str(&style[from..]);

    Cow::Owned(written)
}

/// Whether `letter` is no part of a longer word, whatever stands beside it.
fn keeps_to_itself(letter: char) -> bool {
    WHITE.contains(&letter) || matches!(letter, '{' | '}' | ';' | ',')
}

/// Whether the address that begins with `text`, which stands behind `url(`, has quotes around it.
fn is_in_quotes(text: &str) -> bool {
    text.trim_start_matches(WHITE).starts_with(['"', '\''])
}

/// How much of `text` belongs to an address without quotes that begins in it: all to the bracket that ends it.
fn end_of_address(text: &str) -> usize {
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b')' => return at + 1,
            _ => {}
        }
    }

    text.len()
}

/// How much of `text` belongs to a text that `quote` ends, with the quote.
pub(super) fn end_of_text(text: &str, quote: u8) -> usize {
    let mut at = 0;
    while let Some(&byte) = text.as_bytes().get(at) {
        match byte {
            b'\\' => at += end_of_letter(&text[at..]),
            b'\n' | b'\r' | b'\x0c' => return at,
            _ if byte == quote => return at + 1,
            _ => at += 1,
        }
    }

    text.len()
}

/// How much of `text`, which begins with a backslash, writes one letter: itself, or its number with the white space that ends it.
/// In front of the end of a line, the line goes on.
fn end_of_letter(text: &str) -> usize {
    let text = &text[1..];
    let digits = text.bytes().take(6).take_while(u8::is_ascii_hexdigit).count();
    let behind = &text[digits..];
    let more = if behind.starts_with("\r\n") {
        2
    } else if digits == 0 || behind.starts_with(WHITE) {
        behind.chars().next().map_or(0, char::len_utf8)
    } else {
        0
    };

    1 + digits + more
}

pub(super) fn starts_with(text: &str, with: &str) -> bool {
    text.get(..with.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(with))
}

pub(super) fn is_a_letter_before(style: &str, at: usize) -> bool {
    style[..at].ends_with(is_in_a_name)
}

/// Whether the name of a property, a class or a function may have `letter` in it as it is.
fn is_in_a_name(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || !letter.is_ascii() || letter == '-' || letter == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_says_the_same_without_its_comments() {
        for (written, sent) in [
            ("a { b: c }\n/* why */\nd { e: f }\n", "a { b: c }\n\nd { e: f }\n"),
            ("a { b: c; /* and\nwhy */ }", "a { b: c;  }"),
            ("/* first */a {}/* last */", "a {}"),
            // Two words stay two, and what has nothing between it still has nothing.
            ("a/* x */b {}", "a/**/b {}"),
            ("a/* x *//* y */b {}", "a/**/b {}"),
            ("div/* x */.note {}", "div/**/.note {}"),
            ("div /* x */.note {}", "div .note {}"),
            ("div/* x */ .note {}", "div .note {}"),
            ("a{b:1/* x */.5;c:d/* x */}", "a{b:1/**/.5;c:d}"),
            ("a{/* x */b:c;/* x */d:e}", "a{b:c;d:e}"),
            ("ä/* x */ö {}", "ä/**/ö {}"),
            // The space behind a number ends the number.
            (".\\26 /* x */b {}", ".\\26 /**/b {}"),
            (".\\26\r\n/* x */b {}", ".\\26\r\n/**/b {}"),
            (".\\26/* x */ b {}", ".\\26/**/ b {}"),
        ] {
            assert_eq!(without_comments(written), sent, "{written}");
        }
    }

    #[test]
    fn what_only_looks_like_a_comment_stays() {
        for style in [
            "a { b: c }",
            "a {}\n/*! Somebody's licence */\nb {}",
            "a::before { content: \"/* text */\" }",
            "a::before { content: '\\'/* text */' }",
            "a::before { content: \"to the next line\\\n/* text */\" }",
            "a::before { content: \"to the next line\\\r\n/* text */\" }",
            "a::before { content: \"\\26\r\n/* text */\" }",
            "a { background: url(/pictures/*.png) } b { background: url( a\\)/*b*/c ) }",
            "a { background: URL(//cdn.example/*/a.png) }",
            ".a\\/*b*/ {}",
            "a { b: \\url(/* text */) } /* x */",
            "a { b: u\\72 l(/* text */) } /* x */",
            "a {} /* nothing ends it",
            "a { b: url(/* nor this */",
            "",
        ] {
            assert!(matches!(without_comments(style), Cow::Borrowed(_)), "{style}");
        }
    }

    #[test]
    fn a_comment_is_found_behind_what_looked_like_one() {
        for (written, sent) in [
            ("a { b: url(\"/*.png\" /* x */) }", "a { b: url(\"/*.png\" ) }"),
            ("a { b: url(/*.png) } /* x */", "a { b: url(/*.png) } "),
            ("a { b: my-url(/* x */ c) }", "a { b: my-url( c) }"),
            ("a { content: \"\\\\\" } /* x */", "a { content: \"\\\\\" } "),
            // A text that nothing ends, ends with its line.
            ("a { content: \"b\n/* x */}", "a { content: \"b\n}"),
            ("a { content: \"b\r/* x */}", "a { content: \"b\r}"),
            ("/*! stays */ /* x */a {}", "/*! stays */ a {}"),
            ("a {} /* x */ /* nothing ends it", "a {}  /* nothing ends it"),
        ] {
            assert_eq!(without_comments(written), sent, "{written}");
        }
    }
}

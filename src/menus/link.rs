//! The address of an item that somebody types: which ones a menu takes, and how they are kept.
//!
//! What an address may begin with is named here, and everything else is refused. So nothing that runs as a script gets into a
//! menu, however it is written. It is asked when a menu is saved, and again of what is stored before a page is given it.

use std::borrow::Cow;

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::filing::is_unseen;

/// The most characters an address has.
pub(crate) const LONGEST: usize = 2_000;

/// What is never in an address as it is: a browser writes it so itself, and a template may print an address anywhere.
const WRITTEN_OTHERWISE: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b'<').add(b'>').add(b'`');

/// What one may write in place of what was refused, for somebody who forgot the beginning of an address.
const BEGINS: &str =
    "An address begins with `https://`, `http://`, `mailto:` or `tel:`, or on this site with `/`, `#` or `?`.";

/// `typed` as a menu keeps it: empty where nothing was typed.
///
/// What is kept stays as it is when it is asked about again.
///
/// # Errors
///
/// Why it isn't taken, in words for whoever typed it.
pub(crate) fn kept(typed: &str) -> Result<String, Cow<'static, str>> {
    let typed = typed.trim();
    if typed.chars().any(char::is_control) {
        return Err(
            "There is a line break or a character that nobody sees in this address. Type it again in one line.".into(),
        );
    }
    let kept = if typed.is_empty() {
        String::new()
    } else if let Some((scheme, rest)) = ["https://", "http://"].iter().find_map(|scheme| after(typed, scheme)) {
        if !names_a_site(rest) {
            return Err(format!("There is no name of a site behind `{scheme}`.").into());
        }
        format!("{scheme}{}", written(rest))
    } else if let Some((scheme, rest)) = after(typed, "mailto:").filter(|(_, rest)| !rest.is_empty()) {
        format!("{scheme}{}", written(rest))
    } else if let Some((scheme, rest)) = after(typed, "tel:").filter(|(_, rest)| !rest.is_empty()) {
        // People write the number of a telephone in groups.
        let number: String = rest.chars().filter(|one| !one.is_whitespace()).collect();
        format!("{scheme}{}", written(&number))
    } else if is_on_this_site(typed) {
        written(typed)
    } else {
        return Err(what_to_write(typed));
    };
    if kept.chars().count() > LONGEST {
        return Err("An address has 2,000 characters at most.".into());
    }

    Ok(kept)
}

/// The rest of `typed` behind `scheme`, in whatever capitals it is written, and the scheme as it is kept.
fn after<'a>(typed: &'a str, scheme: &'static str) -> Option<(&'static str, &'a str)> {
    let begins = typed.get(..scheme.len())?;

    begins
        .eq_ignore_ascii_case(scheme)
        .then(|| (scheme, typed[scheme.len()..].trim_start()))
}

/// Whether what stands behind `https://` begins with the name of a site. A browser leaves out a `/` or a `\` too many there and
/// goes to what is behind it.
fn names_a_site(rest: &str) -> bool {
    let site = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();

    site.contains(char::is_alphanumeric) && !site.contains(char::is_whitespace)
}

/// Whether it is a path, a place on the page or a question. Two slashes begin the name of another site, and a browser takes a
/// `\` for one.
fn is_on_this_site(typed: &str) -> bool {
    match typed.strip_prefix('/') {
        Some(rest) => !rest.starts_with(['/', '\\']),
        None => typed.starts_with(['#', '?']),
    }
}

/// `address` with what nobody sees in it, and what no address has, written by its bytes.
fn written(address: &str) -> String {
    let mut written = String::with_capacity(address.len());
    for character in address.chars() {
        let mut bytes = [0; 4];
        let as_it_is = character.encode_utf8(&mut bytes);
        if character.is_ascii() || character.is_whitespace() || is_unseen(character) {
            written.extend(utf8_percent_encode(as_it_is, WRITTEN_OTHERWISE));
        } else {
            written.push(character);
        }
    }

    written
}

/// What to write in place of `typed`, which begins with nothing that an address begins with.
fn what_to_write(typed: &str) -> Cow<'static, str> {
    // An example is for somebody who reads it.
    let is_short = typed.chars().count() <= 100;
    let scheme = typed.split_once(':').map(|(scheme, _)| scheme);
    let has_a_scheme = scheme.is_some_and(|scheme| {
        !scheme.is_empty()
            && scheme
                .chars()
                .all(|one| one.is_ascii_alphanumeric() || matches!(one, '+' | '-'))
    });
    if !is_short || has_a_scheme || typed.contains(char::is_whitespace) {
        return BEGINS.into();
    }
    let first = typed.split(['/', '?', '#']).next().unwrap_or_default();
    let meant = if typed.starts_with("//") {
        format!("https:{typed}")
    } else if first.contains('@') {
        format!("mailto:{typed}")
    } else if first.contains('.') {
        format!("https://{typed}")
    } else {
        format!("/{typed}")
    };
    if kept(&meant).is_err() {
        return BEGINS.into();
    }

    format!("{BEGINS} Did you mean `{meant}`?").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_address_begins_with_is_kept_and_written_as_an_address_is() {
        for (typed, is_kept) in [
            ("", ""),
            ("  \u{a0} ", ""),
            ("https://example.com", "https://example.com"),
            ("  HTTPS://Example.com/A?b=c#d ", "https://Example.com/A?b=c#d"),
            ("http://example.com:8080/a", "http://example.com:8080/a"),
            ("https://example.com?a=b", "https://example.com?a=b"),
            (
                "https://example.com/a b/\"c\"/<d>/`e`",
                "https://example.com/a%20b/%22c%22/%3Cd%3E/%60e%60",
            ),
            (
                "https://de.example.org/wiki/K\u{f6}ln",
                "https://de.example.org/wiki/K\u{f6}ln",
            ),
            // A joiner of Persian letters is a part of the word, and is there to be seen in the address.
            (
                "/\u{645}\u{6cc}\u{200c}\u{634}\u{648}\u{62f}",
                "/\u{645}\u{6cc}%E2%80%8C\u{634}\u{648}\u{62f}",
            ),
            ("/shop\u{200b}", "/shop%E2%80%8B"),
            ("/a%20b", "/a%20b"),
            ("mailto:me@example.com", "mailto:me@example.com"),
            (
                "MailTo: me@example.com?subject=A b",
                "mailto:me@example.com?subject=A%20b",
            ),
            ("tel:+39 02 1234 567", "tel:+39021234567"),
            ("Tel:+39\u{a0}02", "tel:+3902"),
            ("/", "/"),
            ("/about", "/about"),
            ("/a\\b", "/a\\b"),
            ("#", "#"),
            ("#team", "#team"),
            ("?page=2", "?page=2"),
        ] {
            assert_eq!(kept(typed).as_deref(), Ok(is_kept), "{typed:?}");
            assert_eq!(
                kept(is_kept).as_deref(),
                Ok(is_kept),
                "what is kept is asked about again: {is_kept:?}"
            );
        }
    }

    #[test]
    fn nothing_else_is_taken_however_it_is_written() {
        for typed in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            " javascript:alert(1)",
            "\u{a0}javascript:alert(1)",
            "\u{1}javascript:alert(1)",
            "java\nscript:alert(1)",
            "java\tscript:alert(1)",
            "javascript\u{200b}:alert(1)",
            "javascript&colon;alert(1)",
            "&#106;avascript:alert(1)",
            "%6Aavascript:alert(1)",
            "java\u{17f}cript:alert(1)",
            "\u{feff}javascript:alert(1)",
            "//javascript:alert(1)",
            "vbscript:msgbox(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "blob:https://example.com/1",
            "ftp://example.com",
            "view-source:https://example.com",
            "//example.com",
            "/\\example.com",
            "\\\\example.com",
            "\\/example.com",
            "/\t/example.com",
            "https:example.com",
            "https:/example.com",
            "https://",
            "https:///example.com",
            "https://\\example.com",
            "https://?a",
            "https:// /",
            "https://../admin",
            "https://exam ple.com",
            "https://exam\u{a0}ple.com/",
            "http://",
            "mailto:",
            "tel:",
            "tel: ",
            "mailto:a@example.com\nbcc:b@example.com",
            "about",
            "example.com",
            ".",
            "../admin",
        ] {
            assert!(kept(typed).is_err(), "{typed:?} is kept as {:?}", kept(typed));
        }
    }

    #[test]
    fn an_address_is_as_long_as_the_table_holds_it_with_what_is_written_otherwise() {
        let long = format!("/{}", "a".repeat(LONGEST - 1));
        assert_eq!(kept(&long).as_deref(), Ok(&*long));
        assert_eq!(
            kept(&format!("{long}a")).unwrap_err(),
            "An address has 2,000 characters at most."
        );
        // Each of these spaces is three characters in the table.
        assert!(kept(&format!("/{}", " a".repeat(LONGEST / 4 - 1))).is_ok());
        assert!(kept(&format!("/{}", " a".repeat(LONGEST / 4))).is_err());
        // Letters are counted, and not their bytes.
        assert!(kept(&format!("/{}", "\u{6f22}".repeat(LONGEST - 1))).is_ok());
    }

    #[test]
    fn whoever_forgot_the_beginning_is_told_what_to_write() {
        for (typed, meant) in [
            ("example.com/a", "`https://example.com/a`"),
            ("www.example.com", "`https://www.example.com`"),
            ("//example.com/a", "`https://example.com/a`"),
            ("me@example.com", "`mailto:me@example.com`"),
            ("about", "`/about`"),
            ("about/team?a=b", "`/about/team?a=b`"),
        ] {
            let said = kept(typed).unwrap_err();
            assert!(
                said.starts_with(BEGINS) && said.contains(&format!("Did you mean {meant}?")),
                "{typed}: {said}"
            );
        }
        for typed in [
            "javascript:alert(1)",
            "two words",
            "//",
            "//\\example.com",
            "../admin",
            "ftp://example.com/a",
            &"a".repeat(101),
        ] {
            assert_eq!(kept(typed).unwrap_err(), BEGINS, "{typed}");
        }
        assert_eq!(
            kept("https://").unwrap_err(),
            "There is no name of a site behind `https://`."
        );
        assert!(kept("/a\nb").unwrap_err().starts_with("There is a line break"));
    }
}

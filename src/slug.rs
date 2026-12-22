//! Slugs: the name an entry has in an address.
//!
//! A slug is lowercase letters, digits and hyphens, and nothing else. Those are the characters
//! every database compares the same way: MySQL and MariaDB read `Café` and `cafe` as one text,
//! PostgreSQL and SQLite as two, and a slug that is one entry on one server and two on another
//! would be no key at all.
//!
//! Spatie's sluggable package turns the text into a slug, with its language maps, so a title in
//! another script is written out in Latin letters as it would be anywhere else in the
//! application. Which slugs are taken is asked here, in one query: Spatie's own check asks once
//! for each candidate, and a hundred posts called "Hello" would cost the next one a hundred
//! queries.

use laravel::db::Builder;
use spatie_sluggable::{Generation, Rules};

/// The longest slug, in characters. The column holds as many.
pub(crate) const MAX: usize = 200;

/// The room kept at the end of a slug for what makes it unique: a hyphen and a number.
const ROOM: usize = 14;

/// How many numbered slugs are tried for one that is free: `hello`, `hello-2` … `hello-21`.
const TRIED: u64 = 20;

/// `text` held to a slug's characters: lowercase letters, digits, and single hyphens between
/// them. Anything else is a break between words. Nothing is cut: see [`cut`].
pub(crate) fn plain(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    for character in text.chars() {
        let character = character.to_ascii_lowercase();
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            slug.push(character);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }

    slug.trim_end_matches('-').to_owned()
}

/// A slug made from a title, cut to leave room for the number that may have to make it unique.
/// A slug that a person typed is never cut: one that is too long is refused.
pub(crate) fn cut(slug: &str) -> String {
    // A slug is ASCII, so a character is a byte.
    let end = slug.len().min(MAX - ROOM);

    slug[..end].trim_end_matches('-').to_owned()
}

/// Whether `slug` is one this package stores: lowercase letters, digits and hyphens, of a slug's
/// length.
pub(crate) fn is_plain(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The most of a text that is read to make a slug from. A slug of 200 characters is never made
/// of more: the scripts Spatie writes out in Latin letters make a slug longer than its text,
/// never shorter than a tenth of it.
const READ: usize = 10 * MAX;

/// The slug `text` makes: Spatie's reading of it, held to a slug's characters and not cut. Text
/// that leaves nothing, such as a title of symbols alone, gives `fallback`.
///
/// `others` is the query Spatie's generator is handed: the entries a slug must differ from. Its
/// own check is switched off; an application that replaced the generator may still read it.
pub(crate) async fn made_from(text: &str, fallback: &str, others: Builder) -> laravel::Result<String> {
    let config = laravel::config::config();
    let generator = &config.section::<spatie_sluggable::Config>().generator;
    let made = generator
        .generate(Generation {
            source: text.chars().take(READ).collect(),
            custom_slug: None,
            query: others,
            column: "slug".to_owned(),
            rules: Rules {
                unique: false,
                ..Rules::default()
            },
        })
        .await?;
    let slug = plain(&made);

    Ok(if slug.is_empty() { plain(fallback) } else { slug })
}

/// The slugs tried for `base`, in the order they are taken: the slug itself, then with a number
/// from 2, as WordPress counts.
pub(crate) fn candidates(base: &str) -> Vec<String> {
    std::iter::once(base.to_owned())
        .chain((2..=TRIED + 1).map(|number| format!("{base}-{number}")))
        .collect()
}

/// The first of `base`'s candidates that isn't `taken`. When every one is, `last_resort` is
/// added to the slug instead: something no other entry has.
///
/// Capitals are not told apart: MySQL and MariaDB hold a slug that something else stored as
/// `Hello` against `hello`, and their unique index would refuse the second.
pub(crate) fn first_free(base: &str, taken: &[String], last_resort: &str) -> String {
    candidates(base)
        .into_iter()
        .find(|candidate| !taken.iter().any(|slug| slug.eq_ignore_ascii_case(candidate)))
        .unwrap_or_else(|| format!("{base}-{last_resort}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_lowercase_letters_digits_and_single_hyphens() {
        for (text, slug) in [
            ("hello-world", "hello-world"),
            ("Hello World", "hello-world"),
            ("  Hello,   World!  ", "hello-world"),
            ("a--b__c", "a-b-c"),
            ("-leading and trailing-", "leading-and-trailing"),
            ("2026 in review", "2026-in-review"),
            ("../../etc/passwd", "etc-passwd"),
            ("a/b?c#d&e=f", "a-b-c-d-e-f"),
            ("<script>alert(1)</script>", "script-alert-1-script"),
            ("tab\there\nnewline", "tab-here-newline"),
            ("a\u{0}b", "a-b"),
            ("café", "caf"),
            ("ＡＢＣ", ""),
            ("!!!", ""),
            ("", ""),
        ] {
            assert_eq!(plain(text), slug, "{text:?}");
        }
    }

    #[test]
    fn a_slug_made_from_a_title_leaves_room_for_the_number_that_makes_it_unique() {
        // Held to a slug's characters, a text keeps its length.
        assert_eq!(plain(&"a".repeat(500)).len(), 500);
        let long = cut(&plain(&"a".repeat(500)));

        assert_eq!(long.len(), MAX - ROOM);
        assert!(candidates(&long).iter().all(|candidate| candidate.len() <= MAX));
        assert!(first_free(&long, &candidates(&long), "zzzzzzzzzzzzz").len() <= MAX);
        // Cut at a break between words, it doesn't end in a hyphen.
        let at_a_break = cut(&plain(&format!("{} b", "a".repeat(MAX - ROOM - 1))));
        assert_eq!(at_a_break, "a".repeat(MAX - ROOM - 1));
        assert_eq!(cut("short"), "short");
    }

    #[test]
    fn a_stored_slug_is_told_from_anything_else() {
        let longest = "a".repeat(MAX);
        for slug in ["hello", "hello-world-2", "2026", "a", longest.as_str()] {
            assert!(is_plain(slug), "{slug}");
        }
        let too_long = "a".repeat(MAX + 1);
        for other in [
            "",
            "Hello",
            "héllo",
            "hello world",
            "hello_world",
            "a/b",
            "a%20b",
            "a\u{0}",
            too_long.as_str(),
        ] {
            assert!(!is_plain(other), "{other:?}");
        }
    }

    #[test]
    fn the_first_free_slug_is_taken() {
        let taken = |slugs: &[&str]| slugs.iter().map(|slug| (*slug).to_owned()).collect::<Vec<_>>();

        assert_eq!(first_free("hello", &[], "x"), "hello");
        assert_eq!(first_free("hello", &taken(&["hello"]), "x"), "hello-2");
        assert_eq!(
            first_free("hello", &taken(&["hello", "hello-2", "hello-3"]), "x"),
            "hello-4"
        );
        // A gap is filled, and another entry's slug that only starts the same is no obstacle.
        assert_eq!(first_free("hello", &taken(&["hello", "hello-3"]), "x"), "hello-2");
        assert_eq!(first_free("hello", &taken(&["hello-world", "hello-2"]), "x"), "hello");
        // A slug that a database holds in capitals is taken all the same.
        assert_eq!(first_free("hello", &taken(&["Hello", "HELLO-2"]), "x"), "hello-3");
        // With every numbered slug taken, the last resort is used: no further query is made.
        assert_eq!(first_free("hello", &candidates("hello"), "k3x9"), "hello-k3x9");
        assert_eq!(candidates("hello").len(), 21);
        assert_eq!(candidates("hello").last().map(String::as_str), Some("hello-21"));
    }
}

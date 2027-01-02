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

use laravel::db::{self, Builder};
use spatie_sluggable::{Generation, Rules};

use crate::entry::Entry;
use crate::kind::Kind;

/// The longest slug, in characters. The column holds as many.
pub(crate) const MAX: usize = 200;

/// The longest slug of an entry of `kind`. The column that an entry is found by holds the key of the one above it too, for one
/// of an added type: nineteen digits at most, and a `/`.
pub(crate) const fn longest(kind: Kind) -> usize {
    match kind {
        Kind::Post | Kind::Page => MAX,
        Kind::Own(_) => MAX - 20,
    }
}

/// The room kept at the end of a slug for what makes it unique: a hyphen and a number, or something longer where the
/// numbers are used up.
const ROOM: usize = 1 + BEHIND;
pub(crate) const BEHIND: usize = 13;

/// How many slugs are tried for one that is free: `hello`, then `hello-2` … `hello-21`.
pub(crate) const TRIED: usize = 21;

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

/// The slug a name of a category or a tag makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slug {
    pub(crate) text: String,
    /// Whether it stands for all of the name: one as long as a slug is cut to may be the beginning of another.
    pub(crate) whole: bool,
}

impl Slug {
    /// `made`, cut as any other ([`cut`]).
    pub(crate) fn of(made: &str) -> Self {
        Self {
            text: cut(made),
            whole: made.len() < MAX - ROOM,
        }
    }
}

/// A slug made from a title, cut to leave room for the number that may have to make it unique.
/// A slug that a person typed is never cut: one that is too long is refused.
pub(crate) fn cut(slug: &str) -> String {
    cut_to(slug, MAX - ROOM)
}

/// The same of an entry of `kind`.
pub(crate) fn cut_for(kind: Kind, slug: &str) -> String {
    cut_to(slug, longest(kind) - ROOM)
}

pub(crate) fn cut_to(slug: &str, most: usize) -> String {
    // A slug is ASCII, so a character is a byte.
    let end = slug.len().min(most);

    slug[..end].trim_end_matches('-').to_owned()
}

/// Whether `slug` is one this package makes: lowercase letters, digits and hyphens, of a slug's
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
pub(crate) fn candidates(base: &str) -> [String; TRIED] {
    std::array::from_fn(|tried| match tried {
        0 => base.to_owned(),
        tried => format!("{base}-{}", tried + 1),
    })
}

/// Which of `candidates` one of the entries `others` has as its public slug, as the place each
/// has among them.
///
/// The database says which, comparing each candidate with the stored slugs its own way, which
/// is the way its unique index will hold them apart. MySQL and MariaDB hold `Hello`, `héllo`
/// and `hello` for one slug, PostgreSQL and SQLite for three, and a comparison made here in
/// Rust would be neither: a slug stored as `accént` would pass for free against `accent`, the
/// index would refuse the save, and the person be told to save again for as long as they cared
/// to. One query, however many entries share a slug.
///
/// A stored slug the database matched to no candidate is answered as every candidate taken:
/// nothing is then called free on a guess.
pub(crate) async fn taken(others: Builder, candidates: [String; TRIED]) -> laravel::Result<[bool; TRIED]> {
    let found = others.filter(Entry::public_slug.is_in(candidates.clone()));
    let [
        c0,
        c1,
        c2,
        c3,
        c4,
        c5,
        c6,
        c7,
        c8,
        c9,
        c10,
        c11,
        c12,
        c13,
        c14,
        c15,
        c16,
        c17,
        c18,
        c19,
        c20,
    ] = candidates;
    let places: Vec<i64> = found
        .select([db::raw!(
            "case when public_slug = {c0} then 0 when public_slug = {c1} then 1 when public_slug = {c2} then 2 \
             when public_slug = {c3} then 3 when public_slug = {c4} then 4 when public_slug = {c5} then 5 \
             when public_slug = {c6} then 6 when public_slug = {c7} then 7 when public_slug = {c8} then 8 \
             when public_slug = {c9} then 9 when public_slug = {c10} then 10 when public_slug = {c11} then 11 \
             when public_slug = {c12} then 12 when public_slug = {c13} then 13 when public_slug = {c14} then 14 \
             when public_slug = {c15} then 15 when public_slug = {c16} then 16 when public_slug = {c17} then 17 \
             when public_slug = {c18} then 18 when public_slug = {c19} then 19 when public_slug = {c20} then 20 \
             else -1 end"
        )
        .alias("place")])
        .get()
        .await?;
    let mut taken = [false; TRIED];
    for place in places {
        match usize::try_from(place).ok().and_then(|place| taken.get_mut(place)) {
            Some(taken) => *taken = true,
            None => return Ok([true; TRIED]),
        }
    }

    Ok(taken)
}

/// The first of `base`'s candidates that isn't `taken`. When every one is, `last_resort` is
/// added to the slug instead: something no other entry has.
pub(crate) fn first_free(base: &str, taken: &[bool; TRIED], last_resort: &str) -> String {
    candidates(base)
        .into_iter()
        .zip(taken)
        .find(|(_, taken)| !**taken)
        .map_or_else(|| format!("{base}-{last_resort}"), |(candidate, _)| candidate)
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
        assert!(first_free(&long, &[true; TRIED], "zzzzzzzzzzzzz").len() <= MAX);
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
        // Which of the candidates are taken, by their places: 0 is the slug itself, 1 is `-2`.
        let taken = |places: &[usize]| std::array::from_fn::<bool, TRIED, _>(|place| places.contains(&place));

        assert_eq!(first_free("hello", &taken(&[]), "x"), "hello");
        assert_eq!(first_free("hello", &taken(&[0]), "x"), "hello-2");
        assert_eq!(first_free("hello", &taken(&[0, 1, 2]), "x"), "hello-4");
        // A gap is filled.
        assert_eq!(first_free("hello", &taken(&[0, 2]), "x"), "hello-2");
        assert_eq!(first_free("hello", &taken(&[1]), "x"), "hello");
        // With every numbered slug taken, the last resort is used: no further query is made.
        assert_eq!(first_free("hello", &[true; TRIED], "k3x9"), "hello-k3x9");
        assert_eq!(
            first_free(
                "hello",
                &taken(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]),
                "x"
            ),
            "hello-21"
        );
        assert_eq!(candidates("hello").len(), 21);
        assert_eq!(candidates("hello")[0], "hello");
        assert_eq!(candidates("hello")[1], "hello-2");
        assert_eq!(candidates("hello").last().map(String::as_str), Some("hello-21"));
    }
}

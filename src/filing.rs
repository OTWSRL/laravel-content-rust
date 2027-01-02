//! Filing a post: putting it under categories and giving it tags, inside the change that adds or
//! saves it, and taking all of them off a post that is deleted for good.
//!
//! What a post is filed under is in Spatie's table and is written through Spatie's calls alone.
//! They write a row at a time, so a save writes only what it changed: a post saved with its
//! categories and tags as they were asks that table for nothing but what it holds.
//!
//! What a change holds, and in which order, is said at [`term::rows_by_key`]: the post's own row
//! first, then the categories and tags. So a category that is deleted while a post is put under
//! it is deleted before the post is saved, and the save finds it gone, or after, and its deletion
//! finds the post.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use laravel::db::{self, Builder, Condition, Driver, col};
use laravel::event::{Dispatcher, Event};
use laravel::model::{CreateBuilder, Created, Deleted, Updated};
use otwdesign_admin::{BeginAgain, Boxes, Invalid, Unmade, Values, change_within};
use serde_json::{Value, json};
use spatie_tags::{Tag, TagModel, Taggable, Tags};
use unicode_normalization::UnicodeNormalization;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

use crate::actor;
use crate::bulk::holds_what_it_passes;
use crate::changes::{Change, ContentChanged};
use crate::entry::{Entry, Kind, Loose, TABLE, driver, of_kind};
use crate::form::{entry_id, written};
use crate::on_each;
use crate::slug::{self, Slug};
use crate::term::{self, CARRIER, Filed, Label, MOST, TAGS, TERMS, TermKind, called};
use crate::unfiled;

/// The form's fields.
pub(crate) const CATEGORIES: &str = "categories";
pub(crate) const TAG_NAMES: &str = "tags";

/// What the default category is called until someone renames it: WordPress's own name for it.
const UNCATEGORIZED: &str = "Uncategorized";

/// What a form asks a post to be filed under: categories by their keys, and tags by the names
/// the box holds, which someone may have typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    categories: BTreeSet<i64>,
    tags: Vec<String>,
}

fn no_such_category() -> Invalid {
    Invalid::field(CATEGORIES, "Choose from the options for Categories.")
}

impl Asked {
    /// Reads what the form sent. The admin has held each part to its field's rules; a value that
    /// is no key was made by hand.
    pub(crate) fn of(values: &Values) -> Result<Self, Invalid> {
        let parts = |key: &str| {
            let value = values.get(key).cloned().unwrap_or_default();
            let parts: Vec<String> = value
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            parts
        };
        let categories: Option<BTreeSet<i64>> = parts(CATEGORIES).iter().map(|id| entry_id(id)).collect();

        Ok(Self {
            categories: categories.ok_or_else(no_such_category)?,
            tags: parts(TAG_NAMES).iter().map(|name| as_kept(name)).collect(),
        })
    }

    /// Whether a post that is filed under `was` may be filed as this asks, by what can be said
    /// before anything is looked up: how many there are, and that each name says something.
    ///
    /// A post that something else gave more than [`MOST`] may be saved with as many, so that they
    /// can be taken off a few at a time.
    fn judged(&self, was: &Filed) -> Result<(), Invalid> {
        // A post under no category is put under the default one.
        let many = |categories: usize, tags: usize| categories.max(1) + tags;
        let asked = many(self.categories.len(), self.tags.len());
        if asked > MOST.max(many(was.categories.len(), was.tags.len())) {
            // Said at the box that was changed: no tag more than there was, and it is a category.
            let field = if self.tags.len() > was.tags.len() {
                TAG_NAMES
            } else {
                CATEGORIES
            };
            return Err(Invalid::field(
                field,
                format!("A post takes {MOST} categories and tags at most, and this would be {asked}."),
            ));
        }
        let held = |name: &str| was.tags.iter().any(|tag| as_kept(&tag.name) == name);
        if self.tags.iter().any(|name| !says_something(name) && !held(name)) {
            return Err(Invalid::field(
                TAG_NAMES,
                "A tag needs at least one letter, digit, punctuation mark or symbol.",
            ));
        }

        Ok(())
    }
}

/// Whether a tag of this name can be in a box of names with commas between them. One that something
/// else made with a comma in its name can't: a form doesn't show it, and a save leaves it on its
/// post.
pub(crate) fn fits_the_box(tag: &Label) -> bool {
    !tag.name.contains(',')
}

/// The values of a post's form that say what it is filed under.
pub(crate) fn values_of(filed: &Filed) -> [(String, String); 2] {
    let ids: Vec<String> = filed.categories.iter().map(|label| label.id.to_string()).collect();
    let tags: Vec<&str> = filed
        .tags
        .iter()
        .filter(|tag| fits_the_box(tag))
        .map(|tag| tag.name.trim())
        .collect();

    [
        (CATEGORIES.to_owned(), ids.join(",")),
        (TAG_NAMES.to_owned(), tags.join(", ")),
    ]
}

/// What filing a post changed, for the log.
#[derive(Debug, Clone, Default)]
pub(crate) struct Changed {
    pub(crate) put: Vec<i64>,
    pub(crate) taken: Vec<i64>,
    /// The tags and the default category that were made for it.
    pub(crate) made: Vec<Made>,
}

impl Changed {
    /// The keys of what the post was given and of what was taken off it, as the line in the log
    /// about the post itself says them. A post carries [`MOST`] of them at most, so a line is no
    /// longer than that.
    pub(crate) fn keys(&self) -> [Option<String>; 2] {
        [&self.put, &self.taken].map(|ids| (!ids.is_empty()).then(|| listed(ids)))
    }

    /// Says in the log which categories and tags were made for the post, by whom. `kept` is said of a change that the
    /// database didn't tell about.
    pub(crate) fn told(&self, actor: i64, kept: Option<&str>) {
        for made in &self.made {
            made.told(actor, kept);
        }
    }
}

fn listed(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();

    ids.join(",")
}

/// A category or a tag that a change made.
#[derive(Debug, Clone)]
pub(crate) struct Made {
    pub(crate) id: i64,
    pub(crate) kind: TermKind,
    pub(crate) slug: String,
}

impl Made {
    /// `actor` is the person who made it, or what did.
    pub(crate) fn told(&self, actor: impl std::fmt::Display, kept: Option<&str>) {
        tracing::info!(
            actor = %actor,
            term = %self.id,
            kind = self.kind.name(),
            slug = %self.slug,
            kept,
            "Content: a category or a tag was added"
        );
    }
}

/// What this package keeps of a new category or tag beside its name.
pub(crate) struct Kept<'a> {
    pub(crate) slug: &'a str,
    pub(crate) parent: Option<i64>,
    pub(crate) description: &'a str,
    pub(crate) default: bool,
}

impl<'a> Kept<'a> {
    /// What is kept of a tag that has nothing but a name: its slug.
    const fn under(slug: &'a str) -> Self {
        Self {
            slug,
            parent: None,
            description: "",
            default: false,
        }
    }
}

/// `written`'s answer, with "another change has just taken that slug, or made the default
/// category" as a reason to begin again: the next try finds what the other made.
fn taken_meanwhile<T>(written: laravel::Result<T>) -> laravel::Result<T> {
    written.map_err(|error| {
        if db::is_unique_violation(&error) {
            BeginAgain.into()
        } else {
            error
        }
    })
}

/// This package's row for the category or tag `id`, which is called `name`.
fn row_of(id: i64, kind: TermKind, name: &str, kept: &Kept<'_>) -> db::Values {
    db::values! {
        tag_id: id,
        kind: kind.name(),
        slug: kept.slug,
        name_key: name_key(name),
        parent_id: kept.parent,
        description: kept.description,
        default_of: kept.default.then(|| kind.name()),
    }
}

/// Writes this package's row for the tag `id`, which is called `name` and has none.
pub(crate) async fn keep(id: i64, kind: TermKind, name: &str, kept: Kept<'_>) -> laravel::Result<()> {
    let row = db::table(TERMS).insert(row_of(id, kind, name, &kept)).await;

    taken_meanwhile(row.map(|_| ()))
}

/// The error of a change that would make a category or a tag in the place of one that is gone and whose row is there
/// still: under its number, which the database gives again, or as the default one, which that one is by its row. A
/// program that doesn't look after foreign keys deleted that one. Or it is on its way back: a backup that is put back
/// table by table has this package's rows before Spatie's. Made now, the new one would be in the way of it, so nothing
/// is made until somebody says which it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LeftBehind;

impl std::fmt::Display for LeftBehind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(
            "what is left of a category or a tag that is gone is in the way of a new one. Where no backup is being put \
             back, `content:mend-tags --forget` takes it away",
        )
    }
}

impl std::error::Error for LeftBehind {}

/// Writes this package's row for a tag this change has just made.
async fn keep_new(id: i64, kind: TermKind, name: &str, kept: Kept<'_>) -> laravel::Result<()> {
    let Err(error) = db::table(TERMS).insert(row_of(id, kind, name, &kept)).await else {
        return Ok(());
    };
    if db::is_unique_violation(&error) && is_of_another(id, &error).await? {
        tracing::error!(
            term = %id,
            "Content: a category or a tag wasn't made, since its number is that of one that is gone, whose row is there \
             still. Where no backup is being put back, `content:mend-tags --forget` takes that away"
        );

        return Err(LeftBehind.into());
    }

    taken_meanwhile(Err(error))
}

/// Whether a row was refused for its number, and not for its slug, which another has just taken.
async fn is_of_another(id: i64, error: &laravel::Error) -> laravel::Result<bool> {
    if driver() == Some(Driver::Postgres) {
        // It answers nothing more in this change, and names what refused.
        return Ok(
            actor::server_error(error).and_then(|server| server.constraint.as_deref()) == Some("content_terms_pkey"),
        );
    }
    let row: Option<i64> = db::table(TERMS).filter(col("tag_id").eq(id)).value("tag_id").await?;

    Ok(row.is_some())
}

/// Writes this package's row for the category or tag `id`, which is a `kind` called `name` now, again.
pub(crate) async fn keep_again(id: i64, kind: TermKind, name: &str, kept: Kept<'_>) -> laravel::Result<()> {
    let row = db::values! {
        kind: kind.name(),
        slug: kept.slug,
        name_key: name_key(name),
        parent_id: kept.parent,
        description: kept.description,
    };
    let row = db::table(TERMS).filter(col("tag_id").eq(id)).update(of_a(kind, row));

    taken_meanwhile(row.await.map(|_| ()))
}

/// `row` as one of `kind` has it: posts are given a category where none was chosen, and never a tag.
fn of_a(kind: TermKind, row: db::Values) -> db::Values {
    match kind {
        TermKind::Category => row,
        TermKind::Tag => row.set("default_of", None::<String>),
    }
}

/// Which of `slugs` another of `kind` than `own` has.
pub(crate) async fn slugs_taken(
    kind: TermKind,
    slugs: Vec<String>,
    own: Option<i64>,
) -> laravel::Result<BTreeSet<String>> {
    #[derive(db::FromRow)]
    struct Taken {
        tag_id: i64,
        slug: Loose<String>,
    }

    let rows: Vec<Taken> = db::table(TERMS)
        .filter(col("kind").eq(kind.name()) & col("slug").is_in(slugs))
        .select(["tag_id", "slug"])
        .get()
        .await?;

    // MySQL and MariaDB hold a slug in capitals, which only something else writes, for the same.
    Ok(rows
        .into_iter()
        .filter(|row| Some(row.tag_id) != own)
        .map(|row| row.slug.0.to_ascii_lowercase())
        .collect())
}

/// `name` as two names are compared: in small letters, each accent on its letter, one space where there are any,
/// and of what is drawn alone. Two names that look the same are one, and whoever writes a post makes a tag by typing.
fn folded(name: &str) -> String {
    let drawn: String = parts_of(name)
        .into_iter()
        .filter(|(_, part)| *part == Part::Drawn)
        .map(|(character, _)| character)
        .nfc()
        .collect();
    let words: Vec<&str> = drawn.split(is_space).filter(|word| !word.is_empty()).collect();

    words.join(" ").to_lowercase()
}

/// `name` as its address is made of it: as two names are compared, and without the letters that say whose a flag is.
/// So two names that are one make one address, and of two people who type them at once one makes the tag.
pub(crate) fn as_addressed(name: &str) -> String {
    folded(name)
        .chars()
        .filter(|character| !is_unseen(*character))
        .collect()
}

/// A name as it is kept of what somebody typed: without what nobody sees, which would put a break in its address or
/// carry a text of its own, and with one space where there are more. What has a word or a picture written otherwise
/// stays, and so does a name of nothing else, which is refused in words.
pub(crate) fn as_kept(typed: &str) -> String {
    let mut kept = String::with_capacity(typed.len());
    for (character, part) in parts_of(typed) {
        if part != Part::Unseen && !(is_space(character) && kept.ends_with(is_space)) {
            kept.push(character);
        }
    }
    let kept = kept.trim_matches(is_space);

    if kept.is_empty() { typed.trim() } else { kept }.to_owned()
}

/// The blank of Braille is a space to look at, and a symbol to Unicode.
fn is_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{2800}'
}

/// Whether anything of `name` can be seen that says something: a letter, a digit, a punctuation mark or a symbol.
pub(crate) fn says_something(name: &str) -> bool {
    folded(name).chars().any(written)
}

/// What a character is to whoever looks at a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// It is drawn, or is a space, or says whose flag a black one is.
    Drawn,
    /// It isn't, and has the one before it written otherwise ([`writes_otherwise`]). The name is the same without it.
    Form,
    Unseen,
}

fn parts_of(name: &str) -> Vec<(char, Part)> {
    let characters: Vec<char> = name.chars().collect();
    let mut parts: Vec<(char, Part)> = Vec::with_capacity(characters.len());
    let mut of_a_flag = 0;
    let mut room = ROOM;
    for (at, character) in characters.iter().copied().enumerate() {
        let after = &characters[at + 1..];
        let part = if of_a_flag > 0 {
            of_a_flag -= 1;
            Part::Drawn
        } else if !is_unseen(character) {
            Part::Drawn
        } else if writes_otherwise(&parts, character, after.first().copied())
            && let Some(left) = room.checked_sub(takes(character))
        {
            room = left;
            Part::Form
        } else {
            Part::Unseen
        };
        if character == BLACK_FLAG {
            of_a_flag = whose_flag(after);
        }
        parts.push((character, part));
    }

    parts
}

/// How much of what isn't drawn by itself a name has room for. Each says something to whoever looks for it, that it is
/// there and which of several, so a name that is full of them holds a text. A family of four has three joiners.
const ROOM: usize = 8;

/// How much of it `character` takes. The forms of a character of Chinese are 64, with six bits in each, where the rest
/// have one or two.
fn takes(character: char) -> usize {
    match character {
        '\u{e0100}'..='\u{e01ef}' => 4,
        _ => 1,
    }
}

const BLACK_FLAG: char = '\u{1f3f4}';

/// How many characters behind a black flag say whose it is. There are three such flags: England's, Scotland's and
/// that of Wales. Others would be drawn as a black one, with a text in them that nobody sees.
fn whose_flag(after: &[char]) -> usize {
    let theirs = ["gbeng", "gbsct", "gbwls"].iter().any(|flag| {
        let hidden = flag.bytes().map(|letter| char::from_u32(0xe0000 + u32::from(letter)));
        let mut end = after.iter().copied();

        hidden.eq(end.by_ref().take(flag.len()).map(Some)) && end.next() == Some('\u{e007f}')
    });

    if theirs { 6 } else { 0 }
}

/// What makes one picture of the two beside it, or joins two letters.
const JOINER: char = '\u{200d}';
/// What keeps two letters from being joined.
const NON_JOINER: char = '\u{200c}';
/// What draws an Arabic word out, and is no letter: with it and without it a word is the same.
const DRAWN_OUT: char = '\u{640}';
/// What stands for the consonant an Old Korean syllable doesn't begin with, before its vowel, and for the vowel it
/// hasn't.
const NO_CONSONANT: char = '\u{115f}';
const NO_VOWEL: char = '\u{1160}';

/// Whether `character`, which isn't drawn, has what is before it written otherwise: a joiner where letters are joined,
/// as Persian has it, or between two pictures, and the choice of a form behind a character that has several. Anywhere
/// else it does nothing, and is only there to be found by nobody.
fn writes_otherwise(before: &[(char, Part)], character: char, next: Option<char>) -> bool {
    if character == NO_CONSONANT {
        return matches!(next, Some('\u{1161}'..='\u{11a7}' | '\u{d7b0}'..='\u{d7c6}'));
    }
    let is_form = |(_, part): &(char, Part)| *part == Part::Form;
    let Some((last, _)) = before.last().filter(|last| !is_form(last)) else {
        // A picture may be drawn in colours and be joined to the next.
        return character == JOINER
            && before.last().is_some_and(|(last, _)| *last == IN_COLOURS)
            && next.is_some_and(is_picture);
    };
    let last = *last;

    match character {
        JOINER if is_picture(last) => next.is_some_and(is_picture),
        JOINER | NON_JOINER => is_joined(last),
        '\u{fe0e}' | IN_COLOURS => {
            is_picture(last)
                || last.general_category() == GeneralCategory::MathSymbol
                || matches!(last, '\u{203c}' | '\u{2049}' | '\u{2139}' | '\u{3030}' | '\u{303d}')
                || (matches!(last, '0'..='9' | '#' | '*') && next == Some('\u{20e3}'))
        }
        '\u{fe00}' if matches!(last, '\u{1000}'..='\u{109f}' | '\u{aa60}'..='\u{aa7f}') => true,
        '\u{fe00}'..='\u{fe02}' => is_of_china(last),
        DRAWN_OUT => is_joined(last),
        '\u{e0100}'..='\u{e013f}' => is_of_china(last),
        '\u{180b}'..='\u{180f}' => matches!(last, '\u{1820}'..='\u{18aa}'),
        NO_VOWEL => {
            matches!(last, '\u{1100}'..='\u{115e}' | '\u{a960}'..='\u{a97c}')
                && matches!(next, Some('\u{11a8}'..='\u{11ff}' | '\u{d7cb}'..='\u{d7fb}'))
        }
        _ => false,
    }
}

const IN_COLOURS: char = '\u{fe0f}';

/// An arrow and the colours of a skin are no symbols of the rest's kind.
fn is_picture(character: char) -> bool {
    matches!(character, '\u{2194}'..='\u{2195}' | '\u{1f3fb}'..='\u{1f3ff}')
        || character.general_category() == GeneralCategory::OtherSymbol
}

/// Whether it is a letter, or a mark on one, of a script that joins its letters: Arabic, those of India, Burmese,
/// Khmer, Mongolian and their kin.
fn is_joined(character: char) -> bool {
    use GeneralCategory::{LowercaseLetter, ModifierLetter, NonspacingMark, OtherLetter, SpacingMark, UppercaseLetter};

    matches!(
        character,
        '\u{600}'..='\u{dff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1700}'..='\u{1c7f}'
            | '\u{1cd0}'..='\u{1cff}'
            | '\u{a800}'..='\u{aaff}'
            | '\u{abc0}'..='\u{abff}'
            | '\u{fb50}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}'
            | '\u{10a00}'..='\u{11fff}'
            | '\u{1e900}'..='\u{1e95f}'
    ) && matches!(
        character.general_category(),
        OtherLetter | ModifierLetter | NonspacingMark | SpacingMark | UppercaseLetter | LowercaseLetter
    )
}

/// Whether it is a character of Chinese, as Japanese and others have them too.
fn is_of_china(character: char) -> bool {
    matches!(
        character,
        '\u{3005}'..='\u{3007}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}'
    )
}

/// Whether nothing is drawn for `character` by itself: a control character, or one that Unicode has a program not draw, which is
/// its property `Default_Ignorable_Code_Point` and a few that annotate a text, are a blank or stand for something that
/// isn't one.
pub(crate) fn is_unseen(character: char) -> bool {
    (character.is_control() && !character.is_whitespace())
        || matches!(
            character,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | DRAWN_OUT
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffc}'
                | '\u{13430}'..='\u{1343f}'
                | '\u{13441}'..='\u{13442}'
                | '\u{16fe4}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d159}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// What `name` is found by in this package's index on names: SHA-256 of it as names are compared. The names themselves
/// are in Spatie's table, as JSON and with no index, and that table may hold any number of tags: whoever
/// writes posts makes them.
pub(crate) fn name_key(name: &str) -> String {
    digest_of(&folded(name))
}

fn digest_of(text: &str) -> String {
    let digest = <sha2::Sha256 as sha2::Digest>::digest(text.as_bytes());

    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The tags that go by one of `names`, whatever the capitals, each with what it is called: one
/// statement, by this package's own index.
async fn tags_named(names: &[&str]) -> laravel::Result<Vec<Found>> {
    let keys: Vec<String> = names.iter().map(|name| name_key(name)).collect();

    found(TermKind::Tag, col("content_terms.name_key").is_in(keys)).await
}

/// The tag that goes by `name`.
async fn tag_of(name: &str) -> laravel::Result<Option<i64>> {
    let named = tags_named(&[name]).await?;

    Ok(named.iter().find(|tag| same_name(&tag.name, name)).map(|tag| tag.id))
}

/// Whether another tag than `own` goes by the name `name`, whatever the capitals.
pub(crate) async fn tag_named(name: &str, own: Option<i64>) -> laravel::Result<bool> {
    let named = tags_named(&[name]).await?;

    Ok(named
        .iter()
        .any(|tag| Some(tag.id) != own && same_name(&tag.name, name)))
}

/// The slug one of `kind` that is called `name` is given: the one its name makes, or that with a number behind it
/// where another than `own` has it. Past the last number it has something behind it that only the name and this
/// application make ([`its_own_end`]): two changes that make the same name at once ask for the same slug still, so the
/// index lets one of them make it.
pub(crate) async fn free_slug(kind: TermKind, name: &str, own: Option<i64>) -> laravel::Result<String> {
    Ok(free(kind, name, own).await?.slug)
}

/// [`free_slug`] for a tag that somebody types, of which there is one of a name. It was looked for before this, and
/// another change may have made it since, under the slug this one would have been given: this change is run again then
/// ([`BeginAgain`]), and finds it. The index refuses two that ask for one slug, and here the other's is seen as taken.
pub(crate) async fn free_slug_of_one(name: &str) -> laravel::Result<String> {
    let free = free(TermKind::Tag, name, None).await?;
    if !free.is_first && tag_named(name, None).await? {
        return Err(BeginAgain.into());
    }

    Ok(free.slug)
}

/// What the slug of `name` ends in where every number is used up. Whoever could tell what it will be could have a tag of
/// that slug first, and the name would have none that is the same for two who type it at once: so the application's key
/// is in it.
fn its_own_end(name: &str) -> String {
    let key = laravel::config().app.key.clone().unwrap_or_default();
    let mut end = digest_of(&format!("{key}\n{}", folded(name)));
    end.truncate(slug::BEHIND);

    end
}

/// A slug that nothing has.
struct Free {
    slug: String,
    /// Whether it is the one the name makes, with nothing behind it.
    is_first: bool,
}

async fn free(kind: TermKind, name: &str, own: Option<i64>) -> laravel::Result<Free> {
    let base = term::slug_of(kind, name).await?.text;
    let candidates = slug::candidates(&base);
    let mut last = its_own_end(name);
    let its_own = format!("{base}-{last}");
    let asked = candidates.iter().cloned().chain([its_own.clone()]).collect();
    let there = slugs_taken(kind, asked, own).await?;
    let taken = candidates.map(|candidate| there.contains(&candidate));
    if there.contains(&its_own) {
        // It was given to one that is called something else now.
        last = crate::form::last_resort(laravel::now().timestamp());
    }
    let slug = slug::first_free(&base, &taken, &last);

    Ok(Free {
        is_first: slug == base,
        slug,
    })
}

/// The place behind the last one in Spatie's order, for the tags one change makes.
///
/// Spatie's own call looks for it at each tag it makes, through the whole table, and is an error once
/// a tag has the last place there is, which any of the application's may have been given. Tags in one
/// place are in the order they were made.
pub(crate) async fn next_place() -> laravel::Result<i32> {
    let last: Option<i32> = db::table(TAGS).max("order_column").await?;

    Ok(last.unwrap_or_default().saturating_add(1))
}

/// What this package is writing itself, and sees to itself.
enum Ours {
    Made(TermKind, String),
    Renamed(i64, String),
    Deleted(i64),
}

tokio::task_local! {
    /// Set while this package makes, renames or deletes a tag. It says which: a listener of the application's may do
    /// something with another meanwhile, or give this one another name.
    static OURS: Ours;
    /// Set in a change of this package's ([`settled_after`]): the categories and tags that something else made or
    /// changed in it, whose rows haven't been looked at since, and which of them were made.
    static THEIRS: Mutex<BTreeMap<i64, Heard>>;
}

/// What was heard of a category or a tag of Spatie's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Heard {
    /// It was given another name or another type, or something is looked for that nobody was told of.
    Changed,
    /// It is new.
    Made,
}

fn is_ours(asked: impl FnOnce(&Ours) -> bool) -> bool {
    OURS.try_with(asked) == Ok(true)
}

/// Notes what was `heard` of the tag `id`, where a change of this package's is under way, and says whether one is.
fn noted(id: i64, heard: Heard) -> bool {
    THEIRS
        .try_with(|theirs| {
            let mut theirs = theirs.lock().unwrap_or_else(PoisonError::into_inner);
            let noted = theirs.entry(id).or_insert(heard);
            *noted = heard.max(*noted);
        })
        .is_ok()
}

/// Tells this package of `T`, a model of the application's own over Spatie's table of tags. A category or a tag that the
/// application makes or renames with it, or gives another type, is then heard of as one made through Spatie's own model
/// is: it is given its row of this package's, and is found by its name and has an address.
///
/// ```ignore
/// impl ServiceProvider for AppServiceProvider {
///     fn register(&self, app: &mut Registrar) {
///         otwdesign_content::listen::<Label>(app.events());
///     }
/// }
/// ```
///
/// A tag that nobody told this package about, since a query wrote it or a model it wasn't told of, is given its row
/// by `content:mend-tags`, or when somebody saves it on its screen or types its name on a post.
pub fn listen<T: TagModel>(events: &mut Dispatcher) {
    events
        .listen_at_dispatch(tag_made::<T>)
        .listen_at_dispatch(tag_changed::<T>)
        .listen_at_dispatch(tag_deleted::<T>);
}

/// Gives a category or a tag that something else in the application makes, through Spatie's package,
/// its row of this package's.
///
/// The event comes inside a change. In one of this package's own the row is written before the change is kept
/// ([`settled_after`]); in the application's, after it ([`soon`]).
async fn tag_made<T: TagModel>(event: Event<Created<T>>) -> laravel::Result<()> {
    let tag = &event.model;
    let Some(kind) = T::TYPE.get(tag).as_deref().and_then(TermKind::named) else {
        return Ok(());
    };
    let name = called(&T::NAME.get(tag).0, &term::locale());
    if is_ours(|ours| matches!(ours, Ours::Made(of, made) if *of == kind && *made == name)) {
        return Ok(());
    }
    let id = *T::META.key.get(tag);
    // Before its row is written, which is a change of its own: see `soon`.
    ContentChanged::terms(kind, Change::Added, [id]).tell().await?;

    heard_of(id, Heard::Made).await
}

/// Has a category or a tag that something else in the application renames, or gives another type, through
/// Spatie's package, found by what it is now.
async fn tag_changed<T: TagModel>(event: Event<Updated<T>>) -> laravel::Result<()> {
    if !event.changes.has(T::NAME) && !event.changes.has(T::TYPE) {
        return Ok(());
    }
    let id = *T::META.key.get(&event.model);
    let name = called(&T::NAME.get(&event.model).0, &term::locale());
    if is_ours(|ours| matches!(ours, Ours::Renamed(tag, to) if *tag == id && *to == name)) {
        return Ok(());
    }

    let [was, is] =
        [event.changes.old(T::TYPE), event.changes.new(T::TYPE)].map(|kind| kind.as_deref().and_then(TermKind::named));
    for (kind, change) in became(was, is) {
        ContentChanged::terms(kind, change, [id]).tell().await?;
    }
    heard_of(id, Heard::Changed).await?;
    if was == Some(TermKind::Category) && is != was {
        return leaves_posts().await;
    }

    Ok(())
}

/// What became of a tag of Spatie's that `was` one of the two kinds, or of a type of the application's own, and `is` what it is
/// now: a tag that is a category from now on is gone as the one and new as the other.
fn became(was: Option<TermKind>, is: Option<TermKind>) -> Vec<(TermKind, Change)> {
    match (was, is) {
        (Some(was), Some(is)) if was == is => vec![(is, Change::Saved)],
        (was, is) => was
            .map(|was| (was, Change::Deleted))
            .into_iter()
            .chain(is.map(|is| (is, Change::Added)))
            .collect(),
    }
}

/// Has other packages delete what they keep for a category or a tag that something else in the application deletes
/// through Spatie's package, and the posts that lose their only category by it put under the default one
/// ([`unfiled`]).
async fn tag_deleted<T: TagModel>(event: Event<Deleted<T>>) -> laravel::Result<()> {
    let id = *T::META.key.get(&event.model);
    let Some(kind) = T::TYPE.get(&event.model).as_deref().and_then(TermKind::named) else {
        return Ok(());
    };
    if is_ours(|ours| matches!(ours, Ours::Deleted(tag) if *tag == id)) {
        return Ok(());
    }
    Boxes::gone(kind.noun().1, [id]).await?;
    ContentChanged::terms(kind, Change::Deleted, [id]).tell().await?;
    if kind != TermKind::Category {
        return Ok(());
    }

    leaves_posts().await
}

/// Once the change that takes a category away is kept. Where an earlier listener of the application's fails after the
/// same change, this isn't come to.
async fn leaves_posts() -> laravel::Result<()> {
    db::after_commit(|| async {
        unfiled::may_be_left().await;

        Ok(())
    })
    .await
}

/// Deletes `tag` through Spatie's model, so that the application hears of it. What it leaves is the caller's to see to.
pub(crate) async fn delete(tag: Tag) -> laravel::Result<()> {
    OURS.scope(Ours::Deleted(tag.id), tag.delete().into_future()).await?;

    Ok(())
}

/// Has the row of the tag `id` fit it: with the change of this package's that is under way, or once the application's
/// own is kept.
async fn heard_of(id: i64, heard: Heard) -> laravel::Result<()> {
    if noted(id, heard) {
        return Ok(());
    }

    soon(id, heard).await
}

/// Does `change`, a change of this package's, and then makes the rows of the tags that something else touched in it fit
/// what they are: a listener of the application's may have made one more, or have given one that was made or renamed
/// here another name. Nothing is asked of the database where none did.
pub(crate) async fn settled_after<T>(change: impl Future<Output = laravel::Result<T>>) -> laravel::Result<T> {
    THEIRS
        .scope(Mutex::default(), async {
            let made = change.await?;
            settled_theirs().await?;

            Ok(made)
        })
        .await
}

/// Makes the rows of the tags that something else has made or changed in this change, since this was last asked, fit
/// them, so that they are found, and says whether there was one.
async fn settled_theirs() -> laravel::Result<bool> {
    let theirs = THEIRS
        .try_with(|theirs| std::mem::take(&mut *theirs.lock().unwrap_or_else(PoisonError::into_inner)))
        .unwrap_or_default();
    if theirs.is_empty() {
        return Ok(false);
    }
    let locale = term::locale();
    let rows: Vec<Beside> = Beside::of(db::table(TAGS))
        .filter(col("tags.id").is_in(theirs.keys().copied().collect::<Vec<_>>()))
        .get()
        .await?;
    for row in rows.iter().filter(|row| !row.fits(&locale)) {
        fit(row.id, theirs.get(&row.id).copied().unwrap_or(Heard::Changed)).await?;
    }

    Ok(true)
}

/// A tag of Spatie's with what this package's row beside it says of it.
#[derive(db::FromRow)]
pub(crate) struct Beside {
    pub(crate) id: i64,
    r#type: Loose<Option<String>>,
    name: Loose<db::Json<Value>>,
    kind: Loose<Option<String>>,
    name_key: Loose<Option<String>>,
}

impl Beside {
    /// `tags`, a query of Spatie's table, with the row beside each.
    pub(crate) fn of(tags: Builder) -> Builder {
        tags.left_join(TERMS, col("content_terms.tag_id").eq(col("tags.id")))
            .select([
                "tags.id",
                "tags.type",
                "tags.name",
                "content_terms.kind",
                "content_terms.name_key",
            ])
    }

    /// Whether the row is what [`fit`] would make it: a tag that is none of this package's is left as it is.
    pub(crate) fn fits(&self, locale: &str) -> bool {
        let Some(is) = self.r#type.0.as_deref().and_then(TermKind::named) else {
            return true;
        };

        self.kind.0.as_deref() == Some(is.name())
            && self.name_key.0.as_deref() == Some(&*name_key(&called(&self.name.0.0, locale)))
    }
}

/// Makes this package's row for the tag `id` fit it once the application's change to it is kept, and never at that
/// one's cost. Done inside it, it would take part in an order of locks nobody here knows: two changes of the application's
/// own that make the same two tags in opposite orders would stop each other. What can't be written is said in the
/// log, and is made to fit as what isn't heard of is ([`mending`](crate::mending)): where an earlier listener of the
/// application's fails after the same change, this isn't come to.
///
/// The application waits for it, for each tag: once one took long, or all of them together, the next are left for a
/// while ([`Pause`]).
async fn soon(id: i64, heard: Heard) -> laravel::Result<()> {
    db::after_commit(move || async move {
        let pause = match on_each::here::<Pause>().await {
            Ok(pause) => pause,
            Err(error) => {
                not_fitted(id, &error);
                return Ok(());
            }
        };
        if pause.is_on() {
            return Ok(());
        }
        let began = Instant::now();
        if let Err(error) = fit_now(id, heard).await {
            not_fitted(id, &error);
        }
        if pause.begins_after(began.elapsed()) {
            tracing::error!(
                term = %id,
                seconds = %PAUSE_LASTS.as_secs(),
                connection = on_each::connection(),
                "Content: what this package keeps of the categories and tags the application changed took too long to \
                 write. The application waits for it, so what it makes or changes in the next seconds is left without: \
                 run `content:mend-tags` afterwards"
            );
        }

        Ok(())
    })
    .await
}

/// How long the row of one tag takes at most where nothing is in its way.
const FITS_FAST: Duration = Duration::from_secs(2);

/// And how long all take together that are written in the time a pause lasts: an import may make ten thousand in one
/// change, and whoever sent it has their answer after thirty seconds at the latest.
const FIT_IN_ALL: Duration = Duration::from_secs(5);

/// For how long the rows of what the application makes aren't tried, after that took longer: whoever makes a
/// thousand tags while something holds the table waits for one of them.
const PAUSE_LASTS: Duration = Duration::from_secs(30);

/// When the last one began, if ever, and what was waited for since a moment before it.
#[derive(Debug, Default)]
pub(crate) struct Pause(Mutex<Waited>);

#[derive(Debug, Default)]
struct Waited {
    pause: Option<Instant>,
    since: Option<Instant>,
    in_all: Duration,
}

impl Pause {
    fn is_on(&self) -> bool {
        let waited = self.0.lock().unwrap_or_else(PoisonError::into_inner);

        waited.pause.is_some_and(|began| began.elapsed() < PAUSE_LASTS)
    }

    /// Counts what was waited for one more, and says whether that begins a pause.
    fn begins_after(&self, took: Duration) -> bool {
        let mut waited = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if waited.since.is_none_or(|since| since.elapsed() >= PAUSE_LASTS) {
            waited.since = Some(Instant::now());
            waited.in_all = Duration::ZERO;
        }
        waited.in_all += took;
        let is_on = waited.pause.is_some_and(|began| began.elapsed() < PAUSE_LASTS);
        if is_on || (took <= FITS_FAST && waited.in_all <= FIT_IN_ALL) {
            return false;
        }
        *waited = Waited {
            pause: Some(Instant::now()),
            ..Waited::default()
        };

        true
    }
}

pub(crate) fn not_fitted(id: i64, error: &laravel::Error) {
    tracing::error!(
        term = %id,
        error = %error,
        connection = on_each::connection(),
        "Content: what this package keeps of a category or a tag the application changed couldn't be written. \
         `content:mend-tags` tries it again, and so does whoever saves it on its screen"
    );
}

/// How long that may take, in seconds.
const FITS_WITHIN: u16 = 5;
/// How often it is tried: another may take the slug in the same moment.
const FIT_TRIES: usize = 5;

pub(crate) async fn fit_now(id: i64, heard: Heard) -> laravel::Result<()> {
    let began = Instant::now();
    let mut tried = 1;
    loop {
        match change_within(FITS_WITHIN, fit(id, heard)).await {
            Err(error)
                if tried < FIT_TRIES
                    && began.elapsed() < FITS_FAST
                    && Unmade::of(&error).is_some_and(|word| word != Unmade::NotKnown) =>
            {
                tried += 1;
            }
            ended => return ended,
        }
    }
}

/// Makes this package's row for the tag `id` what the tag is now: one with an address for one that had none, the key of
/// its name as it is, and of the other kind for a category that is a tag now. It takes no row away: a tag that is gone,
/// or is of a type of the application's own, may be on its way back, and with its row would go an address, a parent and
/// a description that somebody wrote. A tag that was only just made has none yet: what is there under its key
/// is of one that is gone.
async fn fit(id: i64, heard: Heard) -> laravel::Result<()> {
    #[derive(db::FromRow)]
    struct Is {
        name: Loose<db::Json<Value>>,
        r#type: Loose<Option<String>>,
    }
    #[derive(db::FromRow)]
    struct Has {
        kind: Loose<String>,
        slug: Loose<String>,
        name_key: Loose<String>,
    }

    // Spatie's row before this package's, as in every change.
    let is: Option<Is> = db::table(TAGS)
        .filter(col("id").eq(id))
        .select(["name", "type"])
        .shared_lock()
        .first()
        .await?;
    let Some(is) = is else {
        return Ok(());
    };
    let Some(kind) = is.r#type.0.as_deref().and_then(TermKind::named) else {
        return Ok(());
    };
    let name = called(&is.name.0.0, &term::locale());
    let row = || db::table(TERMS).filter(col("tag_id").eq(id));
    let has: Option<Has> = row()
        .select(["kind", "slug", "name_key"])
        .lock_for_update()
        .first()
        .await?;
    let key = name_key(&name);
    match has {
        Some(has) if has.kind.0 == kind.name() && has.name_key.0 == key => return Ok(()),
        Some(has) if heard == Heard::Changed => {
            let mut now = db::values! { kind: kind.name(), name_key: key };
            if has.kind.0 != kind.name() {
                // Nothing is under a tag, and another of the kind it is now may have its slug.
                let taken = slugs_taken(kind, vec![has.slug.0.to_ascii_lowercase()], Some(id)).await?;
                if !taken.is_empty() {
                    now = now.set("slug", free_slug(kind, &name, Some(id)).await?);
                }
                now = of_a(kind, now).set("parent_id", None::<i64>);
            }
            taken_meanwhile(row().update(now).await)?;
        }
        has => {
            if has.is_some() {
                // Of one that is gone, whose number the application's has now. Nothing is under this one yet.
                row().delete().await?;
                let under = db::table(TERMS).filter(col("parent_id").eq(id));
                under.update(db::values! { parent_id: None::<i64> }).await?;
            }
            let slug = free_slug(kind, &name, None).await?;
            keep(id, kind, &name, Kept::under(&slug)).await?;
        }
    }

    // It has an address now that it hadn't, or is found by another name.
    ContentChanged::terms(kind, Change::Saved, [id]).tell().await
}

/// What became of a new name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Renamed {
    Yes,
    Gone,
    /// Something else wrote the row, and Spatie's package can't read it, or not all of its names.
    Unreadable,
}

/// Gives the category or tag `id` the name `name` in the site's language, through Spatie's own call,
/// which keeps those in other languages. Its row of this package's is the caller's to write again.
pub(crate) async fn rename(id: i64, name: &str) -> laravel::Result<Renamed> {
    let renamed = async {
        let Some(mut tag) = Tag::query().filter(Tag::id.eq(id)).first().await? else {
            return Ok(Renamed::Gone);
        };
        let names = Tags::new(term::locale())?;
        OURS.scope(Ours::Renamed(id, name.to_owned()), names.rename(&mut tag, name))
            .await?;

        Ok(Renamed::Yes)
    };

    match renamed.await {
        Err(error) if is_unreadable(&error) => Ok(Renamed::Unreadable),
        renamed => renamed,
    }
}

/// Whether `error` says that a tag's row isn't one that Spatie's package can have written.
pub(crate) fn is_unreadable(error: &laravel::Error) -> bool {
    error.is::<spatie_tags::Error>()
        || error.is::<spatie_tags::spatie_translatable::Error>()
        || matches!(
            error.downcast_ref::<db::DatabaseError>(),
            Some(db::DatabaseError::ColumnDecode { .. })
        )
}

/// Makes a category or a tag, at `place` in Spatie's order ([`next_place`]): Spatie's row, with the
/// name, and this package's, with the rest. Of two changes that make one with the same slug in the
/// same moment the second is run again ([`BeginAgain`]), and Spatie's row goes with the transaction.
pub(crate) async fn make(kind: TermKind, name: &str, place: i32, kept: Kept<'_>) -> laravel::Result<Made> {
    let slug = kept.slug.to_owned();
    // As Spatie's own call makes one (`TagModel::create_tag`), which has no word for the place.
    let made = CreateBuilder::<Tag>::new()
        .set(Tag::NAME, db::Json(json!({ term::locale(): name })))
        .set(Tag::SLUG, db::Json(json!({})))
        .set(Tag::TYPE, Some(kind.name().to_owned()))
        .set(Tag::ORDER, Some(place));
    let ours = Ours::Made(kind, name.to_owned());
    let tag = OURS.scope(ours, made.into_future()).await?;
    keep_new(tag.id, kind, name, kept).await?;

    Ok(Made { id: tag.id, kind, slug })
}

#[derive(db::FromRow)]
struct Key {
    tag_id: i64,
}

/// The category a post is given when none was chosen for it, when there is one yet. The row of one that
/// is gone, or is no category any more, says nothing.
pub(crate) async fn default_category() -> laravel::Result<Option<i64>> {
    let found: Vec<Key> = db::table(TERMS)
        .join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("content_terms.default_of").eq(TermKind::Category.name()) & term::is_a(TermKind::Category))
        .select(["content_terms.tag_id"])
        .get()
        .await?;

    Ok(found.first().map(|key| key.tag_id))
}

/// Makes the default category, of a site that has none: "Uncategorized". A category that has its name or its
/// slug already is made the default instead: someone made it before any post needed one, or something else has taken
/// the mark off it.
pub(crate) async fn make_default() -> laravel::Result<(i64, Option<Made>)> {
    let default = made_or_marked().await?;
    // The post this is for is there already.
    let posts = db::table(TABLE).filter(of_kind(Kind::Post)).limit(2).select(["id"]);
    if posts.pluck::<i64>("id").await?.len() > 1 {
        tracing::warn!(
            term = %default.0,
            "Content: the site had no default category, and has one again. Posts may have lost the one before without \
             anybody being told, by a query of the application's say: `content:file-posts` puts those under this one"
        );
    }

    Ok(default)
}

async fn made_or_marked() -> laravel::Result<(i64, Option<Made>)> {
    #[derive(db::FromRow)]
    struct Left {
        tag_id: i64,
        id: Option<i64>,
        r#type: Loose<Option<String>>,
    }

    let category = TermKind::Category;
    // One that a query gave another type may have left its row, and no other could be the default beside it.
    let left: Vec<Left> = db::table(TERMS)
        .left_join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("content_terms.default_of").eq(category.name()))
        .select(["content_terms.tag_id", "tags.id", "tags.type"])
        .get()
        .await?;
    if let Some(gone) = left.iter().find(|row| row.id.is_none()) {
        tracing::error!(
            term = %gone.tag_id,
            "Content: the default category is gone, and its row is there still, so no other was made. Where no backup is \
             being put back, `content:mend-tags --forget` takes that away, and the next post that needs one has it made"
        );

        return Err(LeftBehind.into());
    }
    // Another has made one since this change looked for it.
    if left.iter().any(|row| row.r#type.0.as_deref() == Some(category.name())) {
        return Err(BeginAgain.into());
    }
    if !left.is_empty() {
        // By their keys: another that does the same in this moment may have made the new one by the time this is
        // let through, and that one stays. The index on the column then refuses this one's.
        let left: Vec<i64> = left.into_iter().map(|row| row.tag_id).collect();
        db::table(TERMS)
            .filter(col("tag_id").is_in(left))
            .update(db::values! { default_of: None::<String> })
            .await?;
    }
    let made = term::slug_of(category, UNCATEGORIZED).await?.text;
    let is_it = col("content_terms.slug").eq(made) | col("content_terms.name_key").eq(name_key(UNCATEGORIZED));
    let mut there = found(category, is_it).await?;
    if there.is_empty() {
        there = without_a_row(category, &[UNCATEGORIZED]).await?;
    }
    there.sort_by_key(|category| category.id);
    if let Some(there) = there.first() {
        // Whoever is deleting it holds it, and has read that it isn't the default one.
        let held = term::held(term::rows_by_key([there.id].into()).shared_lock()).await?;
        if held.get(&there.id) != Some(&category) {
            return Err(BeginAgain.into());
        }
        let row = db::table(TERMS)
            .filter(col("tag_id").eq(there.id))
            .update(db::values! { default_of: category.name() });
        taken_meanwhile(row.await)?;

        return Ok((there.id, None));
    }
    // As the slug of any other: a row that is left of one that is gone may hold it.
    let slug = free_slug(category, UNCATEGORIZED, None).await?;
    let kept = Kept {
        default: true,
        ..Kept::under(&slug)
    };
    let made = make(category, UNCATEGORIZED, next_place().await?, kept).await?;

    Ok((made.id, Some(made)))
}

/// A category or a tag found by its slug.
pub(crate) struct Found {
    pub(crate) id: i64,
    slug: String,
    name: String,
}

#[derive(db::FromRow)]
struct FoundRow {
    tag_id: i64,
    slug: Loose<String>,
    name: Loose<db::Json<Value>>,
    r#type: Loose<Option<String>>,
}

impl FoundRow {
    fn is(&self, kind: TermKind) -> bool {
        self.r#type.0.as_deref() == Some(kind.name())
    }
}

/// What has some slugs.
#[derive(Default)]
struct BySlug {
    found: Vec<Found>,
    /// The slugs kept by a row whose tag is gone or is none of this package's any more. They are nobody's name, and
    /// no other can have them.
    left: BTreeSet<String>,
}

/// Those of `kind` that have one of `slugs`: one statement, by the table's own index.
async fn with_slugs(kind: TermKind, slugs: &[String]) -> laravel::Result<BySlug> {
    let rows = rows_of(kind, col("content_terms.slug").is_in(slugs.to_vec())).await?;
    let (found, left): (Vec<FoundRow>, Vec<FoundRow>) = rows.into_iter().partition(|row| row.is(kind));

    Ok(BySlug {
        found: named(found),
        left: left.into_iter().map(|row| row.slug.0.to_ascii_lowercase()).collect(),
    })
}

/// Those of `kind` whose row of this package's is as `asked`.
async fn found(kind: TermKind, asked: Condition) -> laravel::Result<Vec<Found>> {
    let mut rows = rows_of(kind, asked).await?;
    rows.retain(|row| row.is(kind));

    Ok(named(rows))
}

/// The rows of this package's that are `asked` for and say `kind`, each with its tag, when there is one.
async fn rows_of(kind: TermKind, asked: Condition) -> laravel::Result<Vec<FoundRow>> {
    db::table(TERMS)
        .left_join(TAGS, col("tags.id").eq(col("content_terms.tag_id")))
        .filter(col("content_terms.kind").eq(kind.name()) & asked)
        .select(["content_terms.tag_id", "content_terms.slug", "tags.name", "tags.type"])
        .get()
        .await
}

fn named(rows: Vec<FoundRow>) -> Vec<Found> {
    let locale = term::locale();

    rows.into_iter()
        .map(|row| Found {
            id: row.tag_id,
            name: called(&row.name.0.0, &locale),
            slug: row.slug.0.to_ascii_lowercase(),
        })
        .collect()
}

/// Whether two names are one name: what is seen of them, whatever the capitals.
pub(crate) fn same_name(one: &str, other: &str) -> bool {
    one == other || folded(one) == folded(other)
}

/// What typed names stand for.
#[derive(Debug, Default)]
struct Resolved {
    /// Tags that are there.
    there: BTreeSet<i64>,
    /// Names that stand for no tag yet.
    new: BTreeSet<New>,
}

/// A name that stands for no tag yet, in the order of the slugs: two changes that make the same tags make them
/// in one order.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct New {
    /// The slug its name makes.
    slug: String,
    /// Whether that slug is, or may be, another tag's: this one is given the next that is free.
    taken: bool,
    name: String,
}

/// Finds the tags that `names` stand for, by the indexes of this package's rows. For a name that none of those has,
/// the tags without a row that is right for one are asked too ([`without_a_row`]).
///
/// A name stands for the tag that has it, whatever the capitals: `Rust`, `rust` and ` RUST ` are one tag on
/// every database, and `C`, `C++` and `C#` are three where the site has them. Where no tag has the name, one in
/// ASCII stands for the tag in ASCII with the slug it makes, as in WordPress: `C++` for `C`. In any other script
/// the slug says too little: `北京` and `背景` make one, and are two words, as `Обама` and `Obama` are, so there a name
/// nobody has is a new tag.
async fn resolved(names: &[&str]) -> laravel::Result<Resolved> {
    let mut resolved = Resolved::default();
    let mut unknown: Vec<&str> = Vec::new();
    let named = tags_named(names).await?;
    take(names, &named, &mut resolved, &mut unknown);
    if !unknown.is_empty() {
        let named = without_a_row(TermKind::Tag, &unknown).await?;
        take(&std::mem::take(&mut unknown), &named, &mut resolved, &mut unknown);
    }
    if unknown.is_empty() {
        return Ok(resolved);
    }
    let mut slugs: Vec<(Slug, &str)> = Vec::with_capacity(unknown.len());
    for name in unknown {
        slugs.push((term::slug_of(TermKind::Tag, name).await?, name));
    }
    // A slug that may have been cut says too little as well: two long names begin alike.
    let says_it = |slug: &Slug, name: &str| name.is_ascii() && slug.whole;
    let plain: Vec<String> = slugs
        .iter()
        .filter(|(slug, name)| says_it(slug, name))
        .map(|(slug, _)| slug.text.clone())
        .collect();
    let BySlug { found, left } = if plain.is_empty() {
        BySlug::default()
    } else {
        with_slugs(TermKind::Tag, &plain).await?
    };
    let there: BTreeMap<String, Found> = found.into_iter().map(|found| (found.slug.clone(), found)).collect();
    let mut given: BTreeSet<String> = BTreeSet::new();
    for (slug, name) in slugs {
        let (says_it, slug) = (says_it(&slug, name), slug.text);
        let has_it = there.get(&slug);
        if says_it {
            if let Some(tag) = has_it.filter(|tag| tag.name.is_ascii()) {
                resolved.there.insert(tag.id);
                continue;
            }
            // `C++, C#` where neither is there: the second would be found by the slug of the first.
            if !given.insert(slug.clone()) {
                continue;
            }
        }
        resolved.new.insert(New {
            taken: !says_it || has_it.is_some() || left.contains(&slug),
            name: name.to_owned(),
            slug,
        });
    }

    Ok(resolved)
}

/// Those of `names` that one of `kind` has which has no row of this package's, or one of the other kind: a query of
/// the application's own made it, or a model nobody told this package about. It is given its row, and is found by its
/// name from now on. Of several with one name that is one: the first with the very name, or else the first. An import
/// may have made thousands, and whoever types the name waits for it.
///
/// Spatie's table has no index on the names, nor on the type, so every tag is passed: by its key, and without a
/// name being read where all have a row. It is asked where a save makes a tag alone, which looks for the last place
/// among all of them too ([`next_place`]).
async fn without_a_row(kind: TermKind, names: &[&str]) -> laravel::Result<Vec<Found>> {
    #[derive(db::FromRow)]
    struct Bare {
        id: i64,
        name: Loose<db::Json<Value>>,
    }

    let locale = term::locale();
    let asked: BTreeSet<String> = names.iter().map(|name| folded(name)).collect();
    // By the name: whether it is the very one, and the key.
    let mut theirs: BTreeMap<String, (bool, i64)> = BTreeMap::new();
    let mut after = i64::MIN;
    loop {
        let has_one = col("content_terms.tag_id").eq(col("tags.id")) & col("content_terms.kind").eq(kind.name());
        let bare: Vec<Bare> = db::table(TAGS)
            .left_join(TERMS, has_one)
            .filter(term::is_a(kind) & col("content_terms.tag_id").is_null() & col("tags.id").gt(after))
            .order_by(col("tags.id").asc())
            .limit(BARE_AT_ONCE)
            .select(["tags.id", "tags.name"])
            .get()
            .await?;
        after = bare.last().map_or(after, |tag| tag.id);
        let last = (bare.len() as u64) < BARE_AT_ONCE;
        for tag in bare {
            let name = called(&tag.name.0.0, &locale);
            let (is_it, folded) = (names.contains(&name.trim()), folded(&name));
            if asked.contains(&folded) {
                let first = theirs.entry(folded).or_insert((is_it, tag.id));
                if is_it && !first.0 {
                    *first = (true, tag.id);
                }
            }
        }
        if last {
            break;
        }
    }
    if theirs.is_empty() {
        return Ok(Vec::new());
    }
    let theirs: BTreeSet<i64> = theirs.into_values().map(|(_, id)| id).collect();
    for id in &theirs {
        fit(*id, Heard::Changed).await?;
    }

    found(kind, col("content_terms.tag_id").is_in(theirs)).await
}

/// How many tags without a row one look reads the names of.
const BARE_AT_ONCE: u64 = 1_000;

/// Puts the tag among `tags` that goes by each of `names` to those that are there, the one with the very name
/// before one in other capitals, and a name none goes by to the `unknown`, once whatever its capitals.
fn take<'a>(names: &[&'a str], tags: &[Found], resolved: &mut Resolved, unknown: &mut Vec<&'a str>) {
    for name in names {
        let goes_by = tags
            .iter()
            .find(|tag| tag.name.trim() == *name)
            .or_else(|| tags.iter().find(|tag| same_name(&tag.name, name)));
        match goes_by {
            Some(tag) => {
                resolved.there.insert(tag.id);
            }
            None if unknown.iter().any(|other| same_name(other, name)) => {}
            None => unknown.push(name),
        }
    }
}

/// Files the post `entry` as `asked`: `was` is what it is filed under now, read behind its row,
/// which the change holds. Nothing is written when nothing is asked to change.
///
/// Who may do this is who may edit the post, which the change has asked by the time it comes
/// here.
pub(crate) async fn file(entry: i64, was: &Filed, asked: &Asked) -> laravel::Result<Result<Changed, Invalid>> {
    if let Err(invalid) = asked.judged(was) {
        return Ok(Err(invalid));
    }
    // A tag the form still names is left alone, by the name the form was shown, and so is one the
    // form couldn't show.
    let names: BTreeSet<&str> = asked.tags.iter().map(String::as_str).collect();
    let stays = |tag: &&Label| !fits_the_box(tag) || names.contains(&*as_kept(&tag.name));
    let had_by_name: BTreeSet<String> = was.tags.iter().map(|tag| as_kept(&tag.name)).collect();
    let typed: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| !had_by_name.contains(*name))
        .collect();
    // A listener of the application's may have made a tag as the post was written: it is there for this one.
    settled_theirs().await?;
    let resolved = if typed.is_empty() {
        Resolved::default()
    } else {
        resolved(&typed).await?
    };
    let had = Terms {
        categories: was.categories.iter().map(|label| label.id).collect(),
        tags: was.tags.iter().map(|label| label.id).collect(),
    };
    let mut wanted = Terms {
        categories: asked.categories.clone(),
        tags: was.tags.iter().filter(stays).map(|tag| tag.id).collect(),
    };
    wanted.tags.extend(&resolved.there);
    if wanted.categories.is_empty() {
        wanted.categories.extend(default_category().await?);
    }
    let unfiled = had.categories.is_empty() && asked.categories.is_empty();
    if let Err(gone) = stand(&had, &wanted, unfiled).await? {
        return Ok(Err(gone));
    }

    let mut changed = Changed::default();
    if wanted.categories.is_empty() {
        let (default, made) = make_default().await?;
        wanted.categories.insert(default);
        changed.made.extend(made);
    }
    let mut place = if resolved.new.is_empty() {
        0
    } else {
        next_place().await?
    };
    // Whether something else has made or renamed a tag since the names were looked up, as the last one was made. A name
    // may be that one's by now, and a slug may be taken.
    let mut look_again = false;
    for New { slug, taken, name } in &resolved.new {
        look_again |= settled_theirs().await?;
        if look_again && let Some(there) = tag_of(name).await? {
            wanted.tags.insert(there);
            continue;
        }
        let slug = if *taken || look_again {
            free_slug_of_one(name).await?
        } else {
            slug.clone()
        };
        let made = make(TermKind::Tag, name, place, Kept::under(&slug)).await?;
        place = place.saturating_add(1);
        wanted.tags.insert(made.id);
        changed.made.push(made);
    }

    let (had, wanted) = (had.all(), wanted.all());
    let post = Taggable::<Tag>::for_model(CARRIER, entry);
    changed.taken = had.difference(&wanted).copied().collect();
    changed.put = wanted.difference(&had).copied().collect();
    if holds_what_it_passes() {
        take_each_off(entry, changed.taken.iter().copied().collect()).await?;
    } else if !changed.taken.is_empty() {
        post.detach(&changed.taken).await?;
    }
    if !changed.put.is_empty() {
        post.attach(&changed.put).await?;
    }

    Ok(Ok(changed))
}

/// The keys of a post's categories and tags.
struct Terms {
    categories: BTreeSet<i64>,
    tags: BTreeSet<i64>,
}

impl Terms {
    fn all(self) -> BTreeSet<i64> {
        self.categories.into_iter().chain(self.tags).collect()
    }
}

/// Holds, with the others who file posts, every category and tag that a post which `had` some is
/// to be given or to lose, and says whether those it is to have are still there. Where its
/// categories change, all of them are held, those that stay too: another change could be deleting
/// one of those, and would find this post under the one that is about to go.
///
/// A category the post had that is gone was deleted while this change waited for it, and that
/// deletion filed the post anew: the form is out of date. One the form asks for that isn't there,
/// or is a tag, is no choice. A tag that is gone was there when its name was looked up a moment
/// ago: the change is run again, and makes it.
///
/// A post that had no category and asked for none (`unfiled`), and is given the default one alone,
/// holds nothing here: the database holds that one row itself as it writes the link to it. (On a site
/// with no default category yet a single row to hold is a tag's, and is held.)
async fn stand(had: &Terms, wanted: &Terms, unfiled: bool) -> laravel::Result<Result<(), Invalid>> {
    let mut hold: BTreeSet<i64> = had.tags.symmetric_difference(&wanted.tags).copied().collect();
    let moved = had.categories != wanted.categories;
    if moved {
        hold.extend(had.categories.union(&wanted.categories));
    }
    if hold.is_empty() || (unfiled && hold == wanted.categories) {
        return Ok(Ok(()));
    }
    let held = term::held(term::rows_by_key(hold).shared_lock()).await?;
    let mut given = wanted.tags.difference(&had.tags);
    let are = |ids: &BTreeSet<i64>, kind| ids.iter().all(|id| held.get(id) == Some(&kind));
    if moved && !are(&had.categories, TermKind::Category) {
        return Ok(Err(Invalid::stale()));
    }
    if moved && !are(&wanted.categories, TermKind::Category) {
        return Ok(Err(no_such_category()));
    }
    if !given.all(|id| held.get(id) == Some(&TermKind::Tag)) {
        return Err(BeginAgain.into());
    }

    Ok(Ok(()))
}

/// Holds the categories and tags of the posts `entries`, which the change is about to delete. A category that is being
/// deleted in the same moment is giving its posts another, and would give it to a post that is no longer there.
pub(crate) async fn hold_what_they_carry(entries: &[i64]) -> laravel::Result<()> {
    let carried: BTreeSet<i64> = carried_by(entries).await?.into_values().flatten().collect();
    if !carried.is_empty() {
        term::held(term::rows_by_key(carried).shared_lock()).await?;
    }

    Ok(())
}

/// Takes every category and tag off the posts `entries`, which the change has deleted, and what came while it waited for
/// those ([`hold_what_they_carry`]) included: Spatie's table has no link to an entry that would do it. Spatie has no call
/// for more than one of them, so it is a statement for each, and a bulk action takes two hundred at most.
///
/// It is the last a change does, and waits for nobody. "All of its rows" ends on MySQL and MariaDB where the next ones
/// belong, and behind the newest post that is where those of every new one go.
pub(crate) async fn take_off(entries: &[i64]) -> laravel::Result<()> {
    for entry in entries {
        Taggable::<Tag>::for_model(CARRIER, *entry).detach_all().await?;
    }

    Ok(())
}

/// Takes every category and tag off an entry that the application deletes through its model, and has other packages
/// delete what they keep for it, in the change that deletes it. What waits for that change to be kept isn't come to
/// where an earlier listener of the application's fails. The admin's own deletion takes them itself ([`take_off`]).
///
/// That change is the application's, and may go on for as long as it likes. So they are taken by their keys: MySQL and
/// MariaDB hold every row a statement passes, and where the entry is the newest one, "all of its rows" ends at the end
/// of the table, where the rows of every new post go. A tag that somebody put on the entry since that change first
/// looked at the database isn't seen by it there: [`entry_is_gone`].
pub(crate) async fn entry_deleted(event: Event<Deleted<Entry>>) -> laravel::Result<()> {
    let entry = &event.model;
    take_all_off(entry.id).await?;

    Boxes::gone(entry.kind.screen(), [entry.id]).await
}

/// Takes the rest off the entry once that change is kept, on MySQL and MariaDB. Whoever puts a tag on an entry holds it,
/// so none is put on it any more. What an entry has that was added under the same key since stays on it.
pub(crate) async fn entry_is_gone(event: Event<Deleted<Entry>>) -> laravel::Result<()> {
    let id = event.model.id;
    let rest = async {
        if holds_what_it_passes()
            && !carried_by(&[id]).await?.is_empty()
            && !Entry::query()
                .filter(Entry::id.eq(id))
                .use_write_connection()
                .exists()
                .await?
        {
            take_all_off(id).await?;
        }

        Ok::<_, laravel::Error>(())
    };
    if let Err(error) = rest.await {
        // Nothing fails for it: what the application does after the deletion is still to come.
        tracing::warn!(entry = id, %error, "Content: a tag may be left on an entry that was deleted. Run `content:mend-tags --forget`");
    }

    Ok(())
}

/// Takes what the entry `id` carries off it, and says how many there were.
pub(crate) async fn take_all_off(id: i64) -> laravel::Result<u64> {
    let carried = carried_by(&[id]).await?;

    take_each_off(id, carried.into_values().flatten().collect()).await
}

/// The same for what is no tag of anybody's any more: something that doesn't look after foreign keys deleted it.
pub(crate) async fn take_the_gone_off(id: i64) -> laravel::Result<u64> {
    let carried: Vec<i64> = carried_by(&[id]).await?.into_values().flatten().collect();
    let there = term::there(carried.iter().copied().collect()).await?;

    take_each_off(id, carried.into_iter().filter(|tag| !there.contains(tag)).collect()).await
}

/// Takes `tags` off the entry `id`. A statement for each, by its key: for one that names many MySQL and MariaDB read
/// the whole of a small table, and hold its end as well.
async fn take_each_off(id: i64, tags: BTreeSet<i64>) -> laravel::Result<u64> {
    let entry = Taggable::<Tag>::for_model(CARRIER, id);
    let mut taken = 0;
    for tag in tags {
        taken += entry.detach(&[tag]).await?;
    }

    Ok(taken)
}

/// The keys of all that `entries` carry in Spatie's table, the application's own tags as well.
async fn carried_by(entries: &[i64]) -> laravel::Result<BTreeMap<i64, Vec<i64>>> {
    #[derive(db::FromRow)]
    struct Link {
        entry: i64,
        tag: i64,
    }

    let pivot = term::pivot();
    let links: Vec<Link> = pivot
        .of_entries()
        .filter(col(pivot.entry()).is_in(entries.to_vec()))
        .select([col(pivot.entry()).alias("entry"), col(pivot.tag()).alias("tag")])
        .use_write_connection()
        .get()
        .await?;
    let mut carried: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for link in links {
        carried.entry(link.entry).or_default().push(link.tag);
    }

    Ok(carried)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One that took long begins a pause, and so do many that took a moment each. It ends, and is counted anew.
    #[test]
    fn a_pause_begins_after_one_that_is_slow_or_many_that_are_not() {
        let (moment, ago) = (
            Duration::from_millis(100),
            Instant::now().checked_sub(PAUSE_LASTS).unwrap(),
        );
        for took in [vec![FITS_FAST + moment], vec![moment; 51]] {
            let pause = Pause::default();
            let (last, before) = took.split_last().unwrap();
            assert!(!before.iter().any(|took| pause.begins_after(*took)) && !pause.is_on());
            assert!(pause.begins_after(*last) && pause.is_on());
            assert!(!pause.begins_after(FIT_IN_ALL + moment), "it is said once");
            pause.0.lock().unwrap().pause = Some(ago);
            assert!(!pause.is_on());
        }
        let pause = Pause::default();
        for _ in 0..3 {
            assert!(!(0..50).any(|_| pause.begins_after(moment)));
            pause.0.lock().unwrap().since = Some(ago);
        }
    }

    /// A name is typed with spaces around it and in any capitals, and something else may have stored it so.
    #[test]
    fn a_name_is_found_whatever_is_around_it_and_its_capitals() {
        for typed in [" Rust", "rust ", "\u{a0}RUST\n"] {
            assert_eq!(name_key(typed), name_key("Rust"), "{typed:?}");
        }
        assert_ne!(name_key("Rust 2"), name_key("Rust"));
    }

    /// What nobody sees of a name makes no other name of it, and what is seen does.
    #[test]
    fn two_names_that_look_the_same_are_one() {
        for typed in [
            "New\u{a0}York",
            "New  York",
            "New\u{200b} York\u{feff}",
            "\u{2060}New\u{ad} York",
            "New York\u{fe0f}",
            "New\u{2800}York",
            "\u{3164}new\u{202e}\u{2028}york\u{e0041}",
            "New\u{1} York",
        ] {
            assert!(same_name(typed, "New York"), "{typed:?}");
            assert_eq!(name_key(typed), name_key("new york"), "{typed:?}");
        }
        assert!(same_name("Cafe\u{301}", "caf\u{e9}"));
        assert!(same_name("e\u{200d}\u{301}", "\u{e9}"));
        for (one, other) in [
            ("Caf\u{e9}", "Cafe"),
            ("Rust", "\u{420}ust"),
            ("NewYork", "New York"),
            ("\u{915}\u{93f}", "\u{915}"),
            ("C++", "C"),
        ] {
            assert!(!same_name(one, other), "{one:?} {other:?}");
        }
    }
}

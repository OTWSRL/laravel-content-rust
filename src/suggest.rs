//! The names the Tags box on a post suggests: `GET {admin}/tags/names`.
//!
//! With something typed, the tags whose name holds it; with nothing, the tags most published
//! posts have. Answered to whoever may write posts, as in WordPress: they give posts these tags,
//! and make new ones by typing them. What they are told of each is its name, and of the most used
//! how many published posts have it, and nothing of any other post.

use laravel::db::{self, Builder, col};
use laravel::prelude::{Json, Request};
use otwdesign_admin::{authorize, look_in_turn, searched};
use serde_json::Value;

use crate::entry::{Kind, Loose, TABLE, of_kind, public_at};
use crate::filing::TAG_NAMES;
use crate::term::{self, TAGS, TERMS, TermKind, called};

/// How many characters are typed before names are looked for. WordPress's own number.
const LEAST: usize = 2;

/// How many names one answer holds.
const SUGGESTED: u64 = 20;

/// How many of the most used tags there are to choose from. WordPress's own number.
const MOST_USED: u64 = 45;

#[derive(db::FromRow)]
struct Named {
    name: Loose<db::Json<Value>>,
    posts: i64,
}

/// The names that hold what was typed, or the most used ones. A name with a comma in it, which
/// only something else gives a tag, can't be added by its name and is left out.
///
/// The box shows how much a tag is used by the size of its name, among the most used alone. For
/// what was typed that number isn't looked up, and is 0.
pub(crate) async fn names(request: Request) -> laravel::Result<Json<Vec<(String, i64)>>> {
    authorize(&request, Kind::Post.capabilities().edit).await?;
    let named: Vec<Named> = match searched(&request, TAG_NAMES) {
        Some(typed) if typed.chars().count() < LEAST => Vec::new(),
        Some(typed) => look_in_turn(&request, holding(&typed).get()).await?,
        None => look_in_turn(&request, most_used().get()).await?,
    };
    let locale = term::locale();

    Ok(Json(
        named
            .into_iter()
            .map(|tag| (called(&tag.name.0.0, &locale), tag.posts))
            .filter(|(name, _)| !name.contains(','))
            .collect(),
    ))
}

/// The tags whose name holds `typed`, by name. One without a row of this package's, which only a query of the
/// application's own leaves, isn't found by its name when a post is saved, and is offered to nobody.
fn holding(typed: &str) -> Builder {
    db::table(TAGS)
        .join(TERMS, col("content_terms.tag_id").eq(col("tags.id")))
        .filter(term::is_a(TermKind::Tag))
        .filter(term::name_holds(typed))
        .order_by(term::name_in_small_letters().asc())
        .order_by(col("tags.id").asc())
        .limit(SUGGESTED)
        .select((col("tags.name"), db::raw!("0").alias("posts")))
}

/// The keys of the `most` tags that the most published posts have, as `tag_id`, and how many, as `posts`.
///
/// Every link of an entry's is counted first, and only then is asked which of them are of tags: asked both at once,
/// SQLite looked for each post's links among those of every tag there is, posts times tags.
pub(crate) fn used(most: u64) -> Builder {
    let pivot = term::pivot();
    let counted = pivot
        .of_entries()
        .join(TABLE, col("content_entries.id").eq(col(pivot.entry())))
        .filter(of_kind(Kind::Post) & public_at(laravel::now().timestamp()))
        .group_by([pivot.tag()])
        .select((col(pivot.tag()).alias("tag_id"), col("*").count().alias("posts")));

    db::table(db::sub(counted, "counted"))
        .join(TAGS, col("tags.id").eq(col("counted.tag_id")))
        .filter(term::is_a(TermKind::Tag))
        .order_by(col("counted.posts").desc())
        .order_by(col("counted.tag_id").asc())
        // The databases count to that, and PostgreSQL and SQLite refuse a number above it.
        .limit(most.min(i64::MAX.unsigned_abs()))
        .select(["counted.tag_id", "counted.posts"])
}

/// The tags most published posts have, the most used first.
fn most_used() -> Builder {
    db::table(TAGS)
        .join(TERMS, col("content_terms.tag_id").eq(col("tags.id")))
        .join(db::sub(used(MOST_USED), "used"), col("used.tag_id").eq(col("tags.id")))
        .order_by(col("used.posts").desc())
        .order_by(col("tags.id").asc())
        .select(["tags.name", "used.posts"])
}

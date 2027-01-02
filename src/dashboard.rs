//! The package's boxes on the Dashboard, as WordPress has them: "At a Glance", with how much is published, and
//! "Activity", with what was published last and what is published next.
//!
//! The Dashboard waits for neither: the browser asks for them behind the page. See `otwdesign_admin::DashboardBox`.

use laravel::db::{self, Builder};
use laravel::prelude::Request;
use laravel::time::Timestamp;
use otwdesign_admin::capability::ACCESS_ADMIN;
use otwdesign_admin::{Access, Card, CardItem, DashboardBox, SiteAddress};

use crate::actor::Actor;
use crate::capability::{MANAGE_READING, POSTS};
use crate::entry::{Entry, Kind, Loose, Status, TABLE, of_kind, public_at, stands};
use crate::form;
use crate::registry::{Registry, Type};
use crate::rules::{Editing, Standing};
use crate::search_engines;
use crate::when::Zone;

/// How many posts each half of Activity names.
const MOST: u64 = 5;

/// How many posts, pages and entries of other types are published, and to whoever may change it that search engines are
/// discouraged.
///
/// It counts what is published by now and nothing else, as the lists do, so it tells nobody of an entry they may not read.
pub(crate) struct AtAGlance;

#[derive(db::FromRow)]
struct Published {
    kind: Loose<String>,
    entries: i64,
}

/// How many entries of each of `types` are published at `now`, by the kind's name: one statement.
async fn published(types: &[Type], now: Timestamp) -> laravel::Result<Vec<Published>> {
    let those = types
        .iter()
        .map(|one| of_kind(one.kind))
        .reduce(|these, more| these | more);

    db::table(TABLE)
        .filter(those.map(|those| those & public_at(now)))
        .select((db::col("type").alias("kind"), db::col("*").count().alias("entries")))
        .group_by(["type"])
        .get()
        .await
}

/// `entries` as English writes a number: `20,000`.
fn grouped(entries: i64) -> String {
    let digits = entries.to_string();
    let mut written = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            written.push(',');
        }
        written.push(digit);
    }

    written
}

impl DashboardBox for AtAGlance {
    fn id(&self) -> &str {
        "at-a-glance"
    }

    fn title(&self) -> &str {
        "At a Glance"
    }

    fn capability(&self) -> &str {
        POSTS.edit
    }

    async fn show(&self, request: &Request) -> laravel::Result<Option<Card>> {
        let Some(access) = Access::of(request) else {
            laravel::abort!(403);
        };
        let registry = laravel::resolve::<Registry>().await?;
        let counted = published(registry.types(), laravel::now().timestamp()).await?;
        let mut items = Vec::new();
        for one in registry.types() {
            let kind = one.kind;
            let of_this_kind = counted.iter().find(|counted| counted.kind.0 == kind.name());
            let Some(entries) = of_this_kind.map(|counted| counted.entries) else {
                continue;
            };
            let noun = &one.nouns[usize::from(entries != 1)];
            let item = CardItem::new(format!("{} Published {noun}", grouped(entries))).icon(&*one.icon);
            items.push(if access.can(kind.capabilities().edit).await? {
                item.to(format!("{}?view=publish", kind.screen()))
            } else {
                item
            });
        }
        let mut card = if items.is_empty() {
            Card::new().text("Nothing is published yet.")
        } else {
            Card::new().items(items)
        };
        if access.can(MANAGE_READING).await? && search_engines::discourages_search_engines().await? {
            card = card.items([CardItem::new("Search engines discouraged")
                .warns()
                .to("settings/reading")]);
        }

        Ok(Some(card))
    }
}

/// The posts that are published next and those that were published last.
pub(crate) struct Activity {
    /// Where the site shows its posts, when it has said so.
    pub(crate) seen_at: Option<SiteAddress>,
}

#[derive(db::FromRow)]
struct Post {
    id: i64,
    title: Loose<String>,
    author_id: Loose<i64>,
    published_at: Timestamp,
    public_slug: Loose<Option<String>>,
}

/// The first few of `posts`, which are ones this version knows. The bodies are not read.
async fn few(posts: Builder) -> laravel::Result<Vec<Post>> {
    posts
        .select(["id", "title", "author_id", "published_at", "public_slug"])
        .limit(MOST)
        .get()
        .await
}

/// What is published next, the soonest first, of the posts that somebody may write: everyone's for whoever edits other
/// people's, and their own otherwise.
async fn publishing_soon(editing: &Editing, now: Timestamp) -> laravel::Result<Vec<Post>> {
    if !editing.own {
        return Ok(Vec::new());
    }
    let mut posts = db::table(TABLE)
        .filter(of_kind(Kind::Post) & stands(Status::Publish) & Entry::published_at.gt(now))
        .order_by(Entry::published_at.asc())
        .order_by(Entry::id.asc());
    if !editing.others {
        posts = posts.filter(Entry::author_id.eq(editing.me));
    }

    few(posts).await
}

/// What was published last, the latest first: anybody can read these.
async fn recently_published(now: Timestamp) -> laravel::Result<Vec<Post>> {
    few(db::table(TABLE)
        .filter(of_kind(Kind::Post) & public_at(now))
        .order_by(Entry::published_at.desc())
        .order_by(Entry::id.desc()))
    .await
}

impl Activity {
    /// A post's title: it leads to its form for whoever may edit it, and to its page on the site for everyone else.
    fn item(&self, post: &Post, editing: &Editing, now: Timestamp) -> CardItem {
        let title = form::called(&post.title.0);
        let item = CardItem::new(title);
        let standing = Standing::of(post.author_id.0, Status::Publish, None, Some(post.published_at), true);
        if editing.may_edit(&standing) {
            return item
                .to(format!("posts/{}/edit", post.id))
                .read_out(format!("Edit “{title}”"));
        }
        let slug = post.public_slug.0.as_deref().filter(|_| standing.is_public(now));
        match self.seen_at.as_ref().zip(slug).and_then(|(site, slug)| site.of(slug)) {
            Some(page) => item.to(page).read_out(format!("View “{title}”")),
            None => item,
        }
    }
}

impl DashboardBox for Activity {
    fn id(&self) -> &str {
        "activity"
    }

    fn title(&self) -> &str {
        "Activity"
    }

    fn capability(&self) -> &str {
        ACCESS_ADMIN
    }

    async fn show(&self, request: &Request) -> laravel::Result<Option<Card>> {
        let now = laravel::now().timestamp();
        let editing = Actor::of(request)?.editing(Kind::Post).await?;
        let zone = Zone::of_application();
        let mut card = Card::new();
        let mut nothing = true;
        for (heading, posts) in [
            ("Publishing Soon", publishing_soon(&editing, now).await?),
            ("Recently Published", recently_published(now).await?),
        ] {
            if posts.is_empty() {
                continue;
            }
            nothing = false;
            card = card.heading(heading);
            for post in &posts {
                card = card.row_item(zone.near(post.published_at, now), self.item(post, &editing, now));
            }
        }

        Ok(Some(if nothing { card.text("No activity yet!") } else { card }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_written_in_threes() {
        for (entries, written) in [
            (0, "0"),
            (7, "7"),
            (999, "999"),
            (1_000, "1,000"),
            (20_000, "20,000"),
            (999_999, "999,999"),
            (1_234_567, "1,234,567"),
        ] {
            assert_eq!(grouped(entries), written);
        }
    }
}

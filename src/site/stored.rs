//! What was chosen for the site, as the database has it: one row, and a column for each.

use std::collections::BTreeMap;

use laravel::db::{self, IntoExpr, col, values};

use crate::menus::some_place_has_one;

use super::facts::{PER_PAGE, Settings};
use super::mark;

const TABLE: &str = "content_settings";
const ROW: i64 = 1;

/// The most posts that a page of a list shows.
pub(crate) const MOST_PER_PAGE: u32 = 100;

#[derive(db::FromRow)]
struct Row {
    front_page_id: Option<i64>,
    posts_page_id: Option<i64>,
    posts_per_page: Option<i32>,
    site_title: Option<String>,
    tagline: Option<String>,
    logo_id: Option<i64>,
    icon_id: Option<i64>,
    theme: Option<String>,
    discourages_search_engines: Option<bool>,
    has_menus: bool,
}

/// What is chosen now. Where nobody ever has, it is as a new site is.
pub(crate) async fn settings() -> laravel::Result<Settings> {
    // There is one answer also where nobody has chosen anything and there is no row: a menu may have been made.
    let row: Option<Row> = db::table(db::raw!("(select 1 as chosen) site"))
        .left_join(TABLE, col("content_settings.id").eq(ROW))
        .select([
            "front_page_id",
            "posts_page_id",
            "posts_per_page",
            "site_title",
            "tagline",
            "logo_id",
            "icon_id",
            "theme",
            "discourages_search_engines",
        ])
        .add_select([some_place_has_one().into_expr().alias("has_menus")])
        .get()
        .await?
        .into_iter()
        .next();

    Ok(row.map(Settings::from).unwrap_or_default())
}

impl From<Row> for Settings {
    fn from(row: Row) -> Self {
        let per_page = row.posts_per_page.and_then(|each| u64::try_from(each).ok());

        Self {
            front_page: row.front_page_id,
            posts_page: row.posts_page_id,
            per_page: per_page.unwrap_or(PER_PAGE).clamp(1, u64::from(MOST_PER_PAGE)),
            title: row.site_title.filter(|title| !title.trim().is_empty()),
            tagline: row.tagline.unwrap_or_default(),
            logo: row.logo_id,
            icon: row.icon_id,
            theme: row.theme.as_deref().map(read).unwrap_or_default(),
            discouraged: row.discourages_search_engines.unwrap_or(false),
            has_menus: row.has_menus,
        }
    }
}

/// What is chosen under Settings > Reading for the pages of the site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Front {
    /// The page that is the front page. Without one it has the latest posts.
    pub(crate) page: Option<i64>,
    /// The page that has the latest posts then.
    pub(crate) posts_page: Option<i64>,
    /// How many posts a page of a list has.
    pub(crate) per_page: u64,
}

type FrontRow = (Option<i64>, Option<i64>, Option<i32>, bool);

/// What is chosen there now, and whether search engines are discouraged. It is asked where the application writes: a form shows
/// what was saved a moment ago.
pub(crate) async fn front() -> laravel::Result<(Front, bool)> {
    let row: Option<FrontRow> = db::table(TABLE)
        .use_write_connection()
        .filter(col("id").eq(ROW))
        .select([
            "front_page_id",
            "posts_page_id",
            "posts_per_page",
            "discourages_search_engines",
        ])
        .get()
        .await?
        .into_iter()
        .next();
    let (page, posts_page, per_page, discouraged) = row.unwrap_or_default();
    let front = Front {
        page,
        posts_page,
        per_page: per_page.and_then(|each| u64::try_from(each).ok()).unwrap_or(PER_PAGE),
    };

    Ok((front, discouraged))
}

/// Makes the page `front` the front page, and has the latest posts at the page `posts`, as somebody does under Settings >
/// Reading. Without a `front` the front page has the posts. How many posts a page has stays as it is.
///
/// A program that sets a site up asks for it once: what is chosen there later is somebody's.
///
/// ```ignore
/// let home = create!(Entry { kind: Kind::Page, title: "Welcome", slug: "welcome", .. }).await?;
/// choose_front_page(Some(home.id), None).await?;
/// ```
///
/// # Errors
///
/// What the database said.
pub async fn choose_front_page(front: Option<i64>, posts: Option<i64>) -> laravel::Result<()> {
    let (chosen, _) = self::front().await?;

    keep_front(&Front {
        page: front,
        posts_page: posts,
        ..chosen
    })
    .await
}

/// Keeps what is chosen under Settings > Reading, and has the site drawn by it.
pub(crate) async fn keep_front(front: &Front) -> laravel::Result<()> {
    let row = values! {
        id: ROW,
        front_page_id: front.page,
        posts_page_id: front.posts_page,
        posts_per_page: i32::try_from(front.per_page).unwrap_or(i32::MAX),
    };
    db::table(TABLE)
        .upsert(row, ["id"], ["front_page_id", "posts_page_id", "posts_per_page"])
        .await?;

    mark::changed().await
}

/// What is chosen under Appearance > Theme. What is said of the site itself is there whatever theme draws it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Looks {
    pub(crate) title: String,
    pub(crate) tagline: String,
    pub(crate) logo: Option<i64>,
    pub(crate) icon: Option<i64>,
    /// What was chosen for each setting, by its name: also for those of a theme that the site had before.
    pub(crate) theme: BTreeMap<String, String>,
}

type LooksRow = (Option<String>, Option<String>, Option<i64>, Option<i64>, Option<String>);

/// What is chosen now, asked where the application writes.
pub(crate) async fn looks() -> laravel::Result<Looks> {
    let row: Option<LooksRow> = db::table(TABLE)
        .use_write_connection()
        .filter(col("id").eq(ROW))
        .select(["site_title", "tagline", "logo_id", "icon_id", "theme"])
        .get()
        .await?
        .into_iter()
        .next();
    let (title, tagline, logo, icon, theme) = row.unwrap_or_default();

    Ok(Looks {
        title: title.unwrap_or_default(),
        tagline: tagline.unwrap_or_default(),
        logo,
        icon,
        theme: theme.as_deref().map(read).unwrap_or_default(),
    })
}

/// Keeps what is chosen under Appearance > Theme, and has the site drawn by it.
pub(crate) async fn keep_looks(looks: &Looks) -> laravel::Result<()> {
    let row = values! {
        id: ROW,
        site_title: looks.title.as_str(),
        tagline: looks.tagline.as_str(),
        logo_id: looks.logo,
        icon_id: looks.icon,
        theme: serde_json::to_string(&looks.theme)?,
    };
    db::table(TABLE)
        .upsert(row, ["id"], ["site_title", "tagline", "logo_id", "icon_id", "theme"])
        .await?;

    mark::changed().await
}

/// What is stored for the settings of a theme. What nobody can read any more counts as nothing chosen: a site is shown all the
/// same.
fn read(theme: &str) -> BTreeMap<String, String> {
    serde_json::from_str(theme).unwrap_or_default()
}

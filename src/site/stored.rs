//! What was chosen for the site, as the database has it: one row, and a column for each.

use laravel::db::{self, col};

use super::facts::{PER_PAGE, Settings};

const TABLE: &str = "content_settings";
const ROW: i64 = 1;

/// The most posts that a page of a list shows.
pub(crate) const MOST_PER_PAGE: u64 = 100;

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
    discourages_search_engines: bool,
}

/// What is chosen now. Where nobody ever has, it is as a new site is.
pub(crate) async fn settings() -> laravel::Result<Settings> {
    let row: Option<Row> = db::table(TABLE)
        .filter(col("id").eq(ROW))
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
            per_page: per_page.unwrap_or(PER_PAGE).clamp(1, MOST_PER_PAGE),
            title: row.site_title.filter(|title| !title.trim().is_empty()),
            tagline: row.tagline.unwrap_or_default(),
            logo: row.logo_id,
            icon: row.icon_id,
            // What nobody can read any more counts as nothing chosen: a site is shown all the same.
            theme: row
                .theme
                .and_then(|theme| serde_json::from_str(&theme).ok())
                .unwrap_or_default(),
            discouraged: row.discourages_search_engines,
        }
    }
}

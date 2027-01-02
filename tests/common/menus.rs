//! Menus: as they lie in the tables, written there past the screen, and as the screen has them.

use laravel::db::{self, col, values};
use laravel::foundation::Application;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

/// An item of a menu: what it leads to, and how many stand above it.
#[derive(Debug, Clone, Default)]
pub struct Item {
    level: i32,
    leads_to: &'static str,
    target_id: Option<i64>,
    of_type: Option<&'static str>,
    words: Option<String>,
    address: Option<String>,
    new_tab: bool,
}

impl Item {
    /// Something that this version may not know.
    pub fn unknown(leads_to: &'static str) -> Self {
        Self {
            leads_to,
            ..Self::default()
        }
    }

    pub fn below(mut self, level: i32) -> Self {
        self.level = level;
        self
    }

    pub fn called(mut self, words: &str) -> Self {
        self.words = Some(words.to_owned());
        self
    }

    pub fn in_a_new_tab(mut self) -> Self {
        self.new_tab = true;
        self
    }
}

/// Something that this version of the package doesn't know.
pub fn unknown(leads_to: &'static str) -> Item {
    Item::unknown(leads_to)
}

pub fn entry(id: i64) -> Item {
    Item {
        target_id: Some(id),
        ..Item::unknown("entry")
    }
}

pub fn term(id: i64) -> Item {
    Item {
        target_id: Some(id),
        ..Item::unknown("term")
    }
}

pub fn front() -> Item {
    Item::unknown("front")
}

pub fn posts() -> Item {
    Item::unknown("posts")
}

pub fn list(of_type: &'static str) -> Item {
    Item {
        of_type: Some(of_type),
        ..Item::unknown("list")
    }
}

pub fn link(words: &str, address: &str) -> Item {
    Item {
        address: Some(address.to_owned()),
        ..Item::unknown("link").called(words)
    }
}

/// A word that leads nowhere itself and stands above others.
pub fn word(words: &str) -> Item {
    Item::unknown("link").called(words)
}

/// Stores a menu that is called `name`, and has it shown at `places`. No page is drawn anew by it.
pub async fn stored(name: &str, places: &[&str], items: &[Item]) -> laravel::Result<i64> {
    let menu: i64 = db::table("content_menus")
        .insert_get_id(values! { name: name, name_key: name.to_lowercase() }, "id")
        .await?;
    for (position, item) in (0_i32..).zip(items) {
        db::table("content_menu_items")
            .insert(values! {
                menu_id: menu,
                position: position,
                level: item.level,
                leads_to: item.leads_to,
                target_id: item.target_id,
                of_type: item.of_type,
                words: item.words.clone(),
                address: item.address.clone(),
                new_tab: item.new_tab,
            })
            .await?;
    }
    for place in places {
        shown_at(place, Some(menu)).await?;
    }

    Ok(menu)
}

/// Has the place `place` show `menu`, and no other.
pub async fn shown_at(place: &str, menu: Option<i64>) -> laravel::Result<()> {
    let places = || db::table("content_menu_places");
    places().filter(col("place").eq(place)).delete().await?;
    places().insert(values! { place: place, menu_id: menu }).await?;

    Ok(())
}

/// What the script of the screen goes by, as the page at `path` has it.
pub async fn opened(app: &Application, session: &TestResponse, path: &str) -> Value {
    state_in(&screen(app, session, path).await)
}

/// The HTML of the page at `path` of the screen.
pub async fn screen(app: &Application, session: &TestResponse, path: &str) -> String {
    let props = super::page(app, session, path).await;

    props["options"]["html"]
        .as_str()
        .unwrap_or_else(|| panic!("a page of a package's own: {props}"))
        .to_owned()
}

fn state_in(html: &str) -> Value {
    let (_, behind) = html
        .split_once("data-state=\"")
        .expect("the page has what the script goes by");
    let (state, _) = behind.split_once('"').expect("it ends");

    serde_json::from_str(&as_written(state)).expect("it is JSON")
}

/// `html` as the browser reads the text in it.
pub fn as_written(html: &str) -> String {
    [
        ("&quot;", "\""),
        ("&#039;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(html.to_owned(), |text, (written, read)| text.replace(written, read))
}

/// Saves a menu, as the script of the screen sends it.
pub async fn send(app: &Application, session: &TestResponse, menu: Value) -> TestResponse {
    app.post("/admin/nav-menus")
        .with_cookies_from(session)
        .header("accept", "application/json")
        .json(menu)
        .await
}

/// The key of the menu that `saved` leads to.
#[track_caller]
pub fn id_in(saved: &TestResponse) -> i64 {
    saved.assert_ok();
    let said: Value = saved.json();
    let to = said["to"]
        .as_str()
        .unwrap_or_else(|| panic!("it leads nowhere: {said}"));

    to.strip_prefix("/admin/nav-menus?menu=")
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| panic!("it leads to {to}"))
}

/// What the table has of the menu `menu`: for each item its level, what it leads to, and what it is called.
pub async fn kept(menu: i64) -> laravel::Result<Vec<String>> {
    #[derive(db::FromRow)]
    struct Row {
        level: i32,
        leads_to: String,
        target_id: Option<i64>,
        of_type: Option<String>,
        words: Option<String>,
        address: Option<String>,
        new_tab: bool,
    }

    let rows: Vec<Row> = db::table("content_menu_items")
        .filter(col("menu_id").eq(menu))
        .order_by(col("position").asc())
        .select([
            "level",
            "leads_to",
            "target_id",
            "of_type",
            "words",
            "address",
            "new_tab",
        ])
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let mut said = format!("{} {}", row.level, row.leads_to);
            let target = row.target_id.map(|id| id.to_string());
            let words = row.words.map(|words| format!("\"{words}\""));
            for more in [target, row.of_type, row.address, words].into_iter().flatten() {
                said = format!("{said} {more}");
            }

            if row.new_tab {
                format!("{said} in a new tab")
            } else {
                said
            }
        })
        .collect())
}

/// The menu of each place that has one.
pub async fn at_the_places() -> laravel::Result<Vec<(String, i64)>> {
    #[derive(db::FromRow)]
    struct Row {
        place: String,
        menu_id: i64,
    }

    let rows: Vec<Row> = db::table("content_menu_places")
        .filter(col("menu_id").is_not_null())
        .order_by(col("place").asc())
        .select(["place", "menu_id"])
        .get()
        .await?;

    Ok(rows.into_iter().map(|row| (row.place, row.menu_id)).collect())
}

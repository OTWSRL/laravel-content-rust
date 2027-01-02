//! Menus as they lie in the table, written there past the screen.

use laravel::db::{self, col, values};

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

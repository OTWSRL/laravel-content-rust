//! A menu that a program makes: an example of a site, a package that is set up, an import.

use laravel::db;
use laravel::validation::InvalidInput;

use crate::actor;
use crate::registry::Registry;

use super::asked::{Asked, Sent, SentItem, SentPlace};
use super::changes::{Site, make, not_made, of_the_item};
use super::item::Leads;
use super::menu::no_place;

/// A menu that isn't there yet, for a program that sets a site up. What [`menu`](crate::menu) gives is one that is there.
///
/// ```no_run
/// use otwdesign_content::{NewMenu, NewMenuItem};
///
/// async fn set_up(about: i64, team: i64, news: i64) -> laravel::Result<()> {
///     NewMenu::called("Main menu")
///         .shown_at("top")
///         .items([
///             NewMenuItem::front(),
///             NewMenuItem::entry(about).children([NewMenuItem::entry(team).called("Who we are")]),
///             NewMenuItem::term(news),
///             NewMenuItem::heading("More").children([
///                 NewMenuItem::link("Our shop", "https://shop.example.org").in_a_new_tab(),
///             ]),
///         ])
///         .create_once()
///         .await?;
///
///     Ok(())
/// }
/// ```
///
/// It is judged as one is that somebody saves in the admin: 200 items at most, on five levels, no two menus with one name, and no
/// address that runs as a script. What is wrong with it is an error that says all of it, and then nothing is kept. Nobody's
/// rights are asked: it is the program's. So an entry that no visitor sees can be in it too, and is on the site once it is public.
///
/// Inside a transaction of yours it is kept or undone with the rest, and comes behind what you do with entries, categories and tags:
/// that is the order in which every change here holds its rows. Where another change overtakes yours it fails with
/// [`BeginAgain`](otwdesign_admin::BeginAgain), and [`tried_within`](otwdesign_admin::tried_within) makes yours once more by itself.
/// Elsewhere it has a transaction of its own, which sees to that. The pages of a theme show it at once.
///
/// Later it is somebody's, who changes it in the admin. To change one is nothing for a program, which wouldn't see what it
/// takes away.
#[derive(Debug, Clone)]
#[must_use = "it isn't there until `create` or `create_once` is awaited"]
pub struct NewMenu {
    name: String,
    places: Vec<String>,
    items: Vec<NewMenuItem>,
}

/// An item of a [`NewMenu`]: what it leads to, what it is called, and the items below it.
///
/// It is called as what it leads to is, now and after another title, until [`called`](Self::called) gives it words of its own.
#[derive(Debug, Clone)]
#[must_use = "it is for the items of a menu, or for the children of another one"]
pub struct NewMenuItem {
    leads: Leads,
    words: Option<String>,
    new_tab: bool,
    children: Vec<NewMenuItem>,
}

impl NewMenu {
    /// A menu that people find under this name in the admin.
    pub fn called(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            places: Vec::new(),
            items: Vec::new(),
        }
    }

    /// Has the menu shown at `place`, which the site's theme has or the application has
    /// [named](crate::Content::menu_place). It may be shown at several.
    pub fn shown_at(mut self, place: impl Into<String>) -> Self {
        self.places.push(place.into());
        self
    }

    /// Adds these items at the top of the menu, behind those it has.
    pub fn items(mut self, items: impl IntoIterator<Item = NewMenuItem>) -> Self {
        self.items.extend(items);
        self
    }

    /// Makes the menu, and gives its key.
    ///
    /// # Errors
    ///
    /// All that is wrong with the menu, each in a sentence. It is wrong too where another one has its name, and where one of its
    /// places has a menu: no program takes that away.
    pub async fn create(self) -> laravel::Result<i64> {
        // Only one that is made once can be left out.
        self.made(false)
            .await?
            .ok_or_else(|| laravel::Error::msg("the menu was left out"))
    }

    /// Makes the menu the first time, for a program that runs at each start or with each deployment. Gives its key, and `None`
    /// where nothing is made.
    ///
    /// Nothing is made where a menu has the name, or where each of its places has ever had one. So what somebody has done since
    /// stays: another name for the menu, another menu at the place, or none because they took this one off or deleted it. Of
    /// several places it is shown at those that never had a menu. One that is for no place is made again after it was deleted:
    /// nothing tells then that it was there.
    ///
    /// # Errors
    ///
    /// As [`create`](Self::create), also where nothing would be made; but that the name or a place is taken is no error.
    pub async fn create_once(self) -> laravel::Result<Option<i64>> {
        self.made(true).await
    }

    async fn made(self, once: bool) -> laravel::Result<Option<i64>> {
        let registry = laravel::resolve::<Registry>().await?;
        let site = Site::of(&registry).await?;
        let asked = self.judged(&site, registry.menus.are_shown())?;
        let (asked, site) = (&asked, &site);
        let change = async |_: &mut db::Transaction<'_>| Box::pin(make(asked, site, once)).await;
        let id = if db::in_transaction()? {
            let Some(made) = db::transaction(change).await? else {
                return Ok(None);
            };
            let id = made.id;
            db::after_commit(move || async move {
                made.told(None);

                Ok(())
            })
            .await?;

            Some(id)
        } else {
            let made = actor::change(None, change).await?.said(|made, kept| {
                if let Some(made) = made {
                    made.told(kept);
                }
            })?;

            made.map(|made| made.id)
        };

        Ok(id)
    }

    /// The menu as a change goes by it, or what can be said against it before the database is asked for anything.
    fn judged(self, site: &Site, are_shown: bool) -> laravel::Result<Asked> {
        let mut wrong = Vec::new();
        if !are_shown {
            wrong.push(
                "Nothing on this site shows menus. Name a place for one where the application starts: \
                 `app.content().menu_place(\"top\", \"At the top\")`."
                    .to_owned(),
            );
        } else {
            let unknown = self.places.iter().filter(|place| !site.places.contains(*place));
            wrong.extend(unknown.map(|place| no_place(place)));
        }
        let mut items = Vec::new();
        sent(self.items, 0, &mut items);
        let words: Vec<Option<String>> = items.iter().map(|item| item.words.clone()).collect();
        let places = self.places.into_iter().map(|place| {
            let shown = SentPlace {
                shown: None,
                ticked: Some(true),
            };

            (place, shown)
        });
        let asked = Asked::of(Sent {
            id: None,
            version: None,
            name: Some(self.name.clone()),
            items: Some(items),
            places: Some(places.collect()),
        });

        match asked {
            Ok(asked) if wrong.is_empty() => Ok(asked),
            asked => {
                if let Err(input) = asked {
                    wrong.extend(in_sentences(&input, &words));
                }

                Err(not_made(&self.name, &wrong))
            }
        }
    }
}

impl NewMenuItem {
    const fn to(leads: Leads) -> Self {
        Self {
            leads,
            words: None,
            new_tab: false,
            children: Vec::new(),
        }
    }

    /// Leads to the entry with the key `id`: a page, a post, or one of a type that was added.
    pub const fn entry(id: i64) -> Self {
        Self::to(Leads::Entry(id))
    }

    /// Leads to the category or the tag with the key `id`.
    pub const fn term(id: i64) -> Self {
        Self::to(Leads::Term(id))
    }

    /// Leads to the front page.
    pub const fn front() -> Self {
        Self::to(Leads::Front)
    }

    /// Leads to the page with the latest posts, where the site has one.
    ///
    /// Until somebody chooses a page as the homepage, that is the front page: beside [`front`](Self::front) it is the same page twice.
    pub const fn posts() -> Self {
        Self::to(Leads::Posts)
    }

    /// Leads to the page with all entries of the type `key`, such as `docs`.
    pub fn list(key: impl Into<String>) -> Self {
        Self::to(Leads::List(key.into()))
    }

    /// Leads to an address: one that begins with `https://`, `http://`, `mailto:` or `tel:`, or one on this site with `/`, `#` or
    /// `?`.
    pub fn link(words: impl Into<String>, address: impl Into<String>) -> Self {
        Self::to(Leads::Link(address.into())).called(words)
    }

    /// Words that lead nowhere and stand above its [children](Self::children). It is on the site as long as one of those is.
    pub fn heading(words: impl Into<String>) -> Self {
        Self::link(words, "")
    }

    /// Gives the item words of its own in place of the title of what it leads to.
    pub fn called(mut self, words: impl Into<String>) -> Self {
        self.words = Some(words.into());
        self
    }

    /// Opens what the item leads to in a new tab.
    pub const fn in_a_new_tab(mut self) -> Self {
        self.new_tab = true;
        self
    }

    /// Adds these items below this one, behind those it has. One reads them as [`MenuItem::children`](crate::MenuItem::children).
    pub fn children(mut self, items: impl IntoIterator<Item = Self>) -> Self {
        self.children.extend(items);
        self
    }
}

/// Adds `items`, which stand below `level` others, and those below each to `all`, in the order in which one reads them: as the
/// screen of the admin sends them.
fn sent(items: Vec<NewMenuItem>, level: u16, all: &mut Vec<SentItem>) {
    for item in items {
        let (of, address) = match &item.leads {
            Leads::List(key) => (Some(key.clone()), None),
            Leads::Link(address) => (None, Some(address.clone())),
            _ => (None, None),
        };
        all.push(SentItem {
            leads_to: Some(item.leads.name().to_owned()),
            id: item.leads.target(),
            of,
            address,
            words: item.words,
            new_tab: Some(item.new_tab),
            level: Some(level),
        });
        sent(item.children, level.saturating_add(1), all);
    }
}

/// What is `wrong`, which the screen says beside each field, for whoever wrote these items in a program: each is named by its
/// number, and by its `words`.
fn in_sentences(wrong: &InvalidInput, words: &[Option<String>]) -> Vec<String> {
    let said = wrong.errors().iter().flat_map(|(field, whys)| {
        let position = field
            .strip_prefix("items.")
            .and_then(|field| field.split('.').next()?.parse::<usize>().ok());

        whys.iter().map(move |why| match position {
            Some(position) => of_the_item(position, words.get(position).and_then(Option::as_deref), why),
            None => why.clone(),
        })
    });

    said.collect()
}

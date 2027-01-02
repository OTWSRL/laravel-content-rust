//! What search engines show of a post: a package of its own, that adds a box to the form of a post and a column to
//! their list. What a program writes has them too (`docs.rs`): the box is filled in by people, and the text isn't.
//!
//! It is the example of an [`Extension`]. The content package knows nothing of it. It keeps what it adds in a table of
//! its own, which the site's pages read ([`listing`]). Where a theme draws the site, it says it there itself ([`said`]).

use std::collections::BTreeMap;

use laravel::container::Registrar;
use laravel::db;
use laravel::foundation::ServiceProvider;
use laravel::head::{self, Head};
use laravel::prelude::*;
use laravel::view::Html;
use otwdesign_admin::{Cells, Column, Extension, Field, Invalid, Person, RegistersAdmin, Values};
use otwdesign_content::{Place, RegistersContent, ShownPage};

laravel::db::migrations!(fn migrations = "database/seo");

const LISTINGS: &str = "seo_listings";

/// Registers the package, beside the content package's own provider.
pub struct SeoServiceProvider;

impl ServiceProvider for SeoServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
        for screen in ["posts", "functions"] {
            app.admin().extend(screen, Seo);
        }
        app.content().place(Place::Head, said);
    }
}

/// What was written for the entry of a page, in its head: it takes the place of what the theme says there.
async fn said(page: ShownPage) -> laravel::Result<Option<Html>> {
    let Some(entry) = page.entry() else {
        return Ok(None);
    };
    let Some(listing) = listing(entry.id).await? else {
        return Ok(None);
    };
    let mut words = Head::new();
    if !listing.title.is_empty() {
        words = words.exact_title(listing.title);
    }
    if !listing.description.is_empty() {
        words = words.description(listing.description);
    }
    head::merge(words);

    Ok(None)
}

/// What was written for one entry.
#[derive(Debug, db::FromRow)]
pub struct Listing {
    post_id: i64,
    pub title: String,
    pub description: String,
}

/// What was written for the entry `id`, for the head of its page.
pub async fn listing(id: i64) -> laravel::Result<Option<Listing>> {
    Ok(listings(vec![id]).await?.pop())
}

async fn listings(ids: Vec<i64>) -> laravel::Result<Vec<Listing>> {
    db::table(LISTINGS).filter(db::col("post_id").is_in(ids)).get().await
}

/// The admin hands an id over as its address has it. An entry's is a number.
fn keys(ids: &[String]) -> Vec<i64> {
    ids.iter().filter_map(|id| id.parse().ok()).collect()
}

struct Seo;

impl Extension for Seo {
    fn id(&self) -> &str {
        "seo"
    }

    fn title(&self) -> Option<&str> {
        Some("Search engine listing")
    }

    async fn fields(&self, _: &Request, _: Option<&str>) -> laravel::Result<Vec<Field>> {
        Ok(vec![
            Field::text("title", "Title")
                .max(60)
                .help("Left empty, it is the title above."),
            Field::textarea("description", "Description")
                .max(160)
                .help("Left empty, a search engine picks a few words of the text."),
        ])
    }

    async fn load(&self, id: &str) -> laravel::Result<Values> {
        let Some(listing) = listings(keys(&[id.to_owned()])).await?.pop() else {
            return Ok(Values::new());
        };

        Ok(Values::from([
            ("title".to_owned(), listing.title),
            ("description".to_owned(), listing.description),
        ]))
    }

    async fn save(&self, id: &str, values: &Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        let (title, description) = (&values["title"], &values["description"]);
        if title.is_empty() && description.is_empty() {
            self.gone(&[id.to_owned()]).await?;
            return Ok(Ok(()));
        }
        let post_id: i64 = id.parse()?;
        db::table(LISTINGS)
            .upsert(
                db::values! { post_id: post_id, title: title.clone(), description: description.clone() },
                ["post_id"],
                ["title", "description"],
            )
            .await?;

        Ok(Ok(()))
    }

    fn columns(&self) -> Vec<Column> {
        vec![Column::new("title", "SEO title")]
    }

    async fn cells(&self, _: &Request, ids: &[String]) -> laravel::Result<Cells> {
        let cell = |listing: Listing| {
            (
                listing.post_id.to_string(),
                BTreeMap::from([("title".to_owned(), listing.title)]),
            )
        };

        Ok(listings(keys(ids)).await?.into_iter().map(cell).collect())
    }

    async fn gone(&self, ids: &[String]) -> laravel::Result<()> {
        db::table(LISTINGS)
            .filter(db::col("post_id").is_in(keys(ids)))
            .delete()
            .await?;

        Ok(())
    }
}

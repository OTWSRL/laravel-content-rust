//! The settings screen: Settings → Reading, as WordPress has it.

use laravel::prelude::Request;
use otwdesign_admin::{Field, Group, Invalid, Person, SettingsScreen, Values};

use crate::capability::MANAGE_READING;
use crate::search_engines;

/// The screen's address is `{admin}/settings/reading`.
pub(crate) const SLUG: &str = "reading";
const DISCOURAGED: &str = "discourage_search_engines";

pub(crate) struct Reading;

impl SettingsScreen for Reading {
    fn slug(&self) -> &str {
        SLUG
    }

    fn label(&self) -> &str {
        "Reading"
    }

    fn capability(&self) -> &str {
        MANAGE_READING
    }

    async fn groups(&self, _: &Request) -> laravel::Result<Vec<Group>> {
        Ok(vec![
            Group::new("Search engine visibility").field(
                Field::checkbox(DISCOURAGED, "Discourage search engines from indexing this site")
                    .help("It is up to search engines to honor this request."),
            ),
        ])
    }

    async fn load(&self) -> laravel::Result<Values> {
        let ticked = if search_engines::load().await? { "1" } else { "" };

        Ok(Values::from([(DISCOURAGED.to_owned(), ticked.to_owned())]))
    }

    async fn save(&self, values: Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        let ticked = values.get(DISCOURAGED).is_some_and(|value| value == "1");
        search_engines::store(ticked).await?;

        Ok(Ok(()))
    }
}

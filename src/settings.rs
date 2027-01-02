//! The settings screen: Settings → Reading, as WordPress has it.

use laravel::prelude::Request;
use otwdesign_admin::{Field, Group, Invalid, Person, SettingsScreen, Values};

use crate::capability::MANAGE_READING;
use crate::search_engines;

/// The screen's address is `{admin}/settings/reading`.
pub(crate) const SLUG: &str = "reading";
const DISCOURAGED: &str = "discourage_search_engines";

/// The screen of a site whose pages this package doesn't draw. Where it does, [`site::Reading`](crate::site) is there in its place.
pub(crate) struct Reading;

/// What search engines are asked for, as a group of the screen.
pub(crate) fn visibility() -> Group {
    Group::new("Search engine visibility").field(
        Field::checkbox(DISCOURAGED, "Discourage search engines from indexing this site")
            .help("It is up to search engines to honor this request."),
    )
}

/// What the box says where search engines are `discouraged`, or aren't.
pub(crate) fn ticked(discouraged: bool) -> Values {
    let ticked = if discouraged { "1" } else { "" };

    Values::from([(DISCOURAGED.to_owned(), ticked.to_owned())])
}

/// Keeps what is ticked there.
pub(crate) async fn keep_visibility(values: &Values) -> laravel::Result<()> {
    let ticked = values.get(DISCOURAGED).is_some_and(|value| value == "1");

    search_engines::store(ticked).await
}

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
        Ok(vec![visibility()])
    }

    async fn load(&self) -> laravel::Result<Values> {
        Ok(ticked(search_engines::load().await?))
    }

    async fn save(&self, values: Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        keep_visibility(&values).await?;

        Ok(Ok(()))
    }
}

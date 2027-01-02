//! What the theme of the site says to its menus: which places it has, and what its pages know already.

use std::sync::Arc;

use crate::entry::Kind;
use crate::menus::{Menus, OfTheTheme, Place, Ways};

use super::appearance::definition;
use super::engine::Engine;
use super::own::facts_now;
use super::source::Reading;

pub(crate) struct MenusOfTheTheme;

impl OfTheTheme for MenusOfTheTheme {
    fn places(&self) -> Reading<'_, Vec<Place>> {
        Box::pin(async {
            let (_, definition) = definition().await?;
            let places = definition.menus.iter().enumerate();
            let places = places.map(|(number, (name, label))| Place {
                name: name.to_owned(),
                label: label.clone(),
                begins_with_pages: number == 0,
            });

            Ok(places.collect())
        })
    }

    fn lists(&self) -> Reading<'_, Vec<Kind>> {
        Box::pin(async {
            let engine = laravel::resolve::<Engine>().await?;

            Ok(engine.lists().into_iter().map(|(kind, ..)| kind).collect())
        })
    }

    fn ways(&self) -> Reading<'_, Ways> {
        Box::pin(async { Ok(facts_now().await?.ways()) })
    }

    fn menus(&self) -> Reading<'_, Arc<Menus>> {
        Box::pin(async { facts_now().await?.menus().await })
    }
}

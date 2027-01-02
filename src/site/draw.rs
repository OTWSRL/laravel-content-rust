//! From a page to its HTML: the template that is chosen for it, and the rounds until it has all it prints.

use std::sync::Arc;

use laravel::view::{View, view};

use super::cause::innermost;
use super::drawing::{Drawing, Viewer};
use super::facts::Facts;
use super::functions::{at_its_own_address, for_everybody, with_everything};
use super::page::Page;
use super::theme::is_plain;

/// How the theme's templates are named from outside the theme: `theme::index.html`.
pub(crate) const THEME: &str = "theme";

/// Where the framework has the theme's own templates while those that the site has in their place are at [`THEME`].
pub(crate) const BEHIND: &str = "theme-itself";

/// How often a page is drawn until it has all it asks for. What was read in one round lets a template ask for more in
/// the next, a few times at the most; more than this is a template that never comes to an end.
const ROUNDS: usize = 20;

/// A page as it was drawn.
#[derive(Debug)]
pub(crate) struct Drawn {
    pub(crate) html: String,
    pub(crate) drawing: Arc<Drawing>,
}

/// Draws `page` with the theme's template for it. `other_origin` is where the request asked for the site, where that
/// isn't the site's own address.
///
/// # Errors
///
/// What is wrong in the template, with its file and line, or what the database said.
pub(crate) async fn draw(
    facts: &Arc<Facts>,
    page: Page,
    viewer: Viewer,
    other_origin: Option<&str>,
) -> laravel::Result<Drawn> {
    let template = template_for(&page)?;
    let drawing = Drawing::new(Arc::clone(facts), page, viewer);
    let mut view = with_everything(for_everybody(view(template, ())), &drawing);
    if let Some(other) = other_origin {
        view = at_its_own_address(view, other, &facts.engine.addresses.absolute(""));
    }
    let html = in_rounds(&view, &drawing).await?;

    Ok(Drawn { html, drawing })
}

/// Draws `view` again and again until `drawing` has all that is printed in it.
pub(crate) async fn in_rounds(view: &View, drawing: &Drawing) -> laravel::Result<String> {
    for _ in 0..ROUNDS {
        // What goes wrong while something is still missing may be right once it is there.
        let html = view.render();
        if !drawing.load().await? {
            let html = html.map_err(|error| innermost(error, &drawing.facts.engine.files));

            return match (html, drawing.said.get()) {
                (Ok(html), None) => Ok(html.into_string()),
                (Ok(_), Some(said)) => Err(laravel::Error::msg(said.clone())),
                (Err(error), Some(said)) => Err(error.context(said.clone())),
                (Err(error), None) => Err(error),
            };
        }
    }

    Err(laravel::Error::msg(format!(
        "{:?} still asked for more after it was drawn {ROUNDS} times",
        drawing.page.url
    )))
}

/// The template `name` of the theme as it is named from outside: the site's own, where it has one of that name, or the
/// theme's.
fn there(name: &str) -> Option<String> {
    [THEME, BEHIND]
        .into_iter()
        .map(|from| format!("{from}::{name}"))
        .find(|name| laravel::view::exists(name))
}

/// The template `name` of the theme as it is named from outside, whether there is one or not.
pub(crate) fn outside(name: &str) -> String {
    there(name).unwrap_or_else(|| format!("{THEME}::{name}"))
}

/// The first template for `page` that there is: in the theme, or in the folder where the application puts its own in
/// place of the theme's.
pub(crate) fn template_for(page: &Page) -> laravel::Result<String> {
    page.templates()
        .into_iter()
        // The name may be made of a slug, which somebody typed.
        .filter(|name| is_plain(name))
        .find_map(|name| there(&format!("{name}.html")))
        .ok_or_else(|| {
            laravel::Error::msg("the theme has no `index.html`, which draws every page that has no template of its own")
        })
}

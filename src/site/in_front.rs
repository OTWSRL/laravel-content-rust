//! What of the application itself answers where its theme would: a route of its own, or a file in `public`.
//!
//! That is how it should be, and it surprises whoever has just made a theme and sees another page at `/`. So both commands
//! for themes name it.

use laravel::Application;

use super::address::{Addresses, ROBOTS};

/// What the application answers by itself at addresses of the theme's pages.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct InFront {
    /// The addresses, as the application has them in its routes.
    pub(crate) routes: Vec<String>,
    /// Whether it has an answer of its own where nothing is, which is asked before the theme.
    pub(crate) fallback: bool,
    /// Whether there is a `robots.txt` in `public`.
    pub(crate) robots: bool,
}

impl InFront {
    /// What `app` has, for a site whose pages are at `addresses`.
    pub(crate) fn of(app: &Application, addresses: &Addresses) -> Self {
        let pages = addresses.patterns();
        let mut found = Self {
            robots: app.config().app.public_path(ROBOTS.trim_start_matches('/')).is_file(),
            ..Self::default()
        };
        for route in app.routes().iter() {
            let answers = route.methods.iter().any(|method| method == "GET" || method == "ANY");
            // One for a host of its own is no page of this site.
            if !answers || route.domain.is_some() {
                continue;
            }
            if route.uri == FALLBACK {
                found.fallback = !route.handler.starts_with(concat!(env!("CARGO_CRATE_NAME"), "::"));
            } else if pages.contains(&without_names(&route.uri)) {
                found.routes.push(route.uri.clone());
            }
        }

        found
    }

    /// The routes as a sentence has them: "the route for `/` and the fallback". Nothing where there is none.
    pub(crate) fn routes_in_words(&self) -> Option<String> {
        let mut all: Vec<String> = self.routes.iter().map(|uri| format!("the route for `{uri}`")).collect();
        all.extend(self.fallback.then(|| "the fallback".to_owned()));
        let last = all.pop()?;

        Some(if all.is_empty() {
            last
        } else {
            format!("{} and {last}", all.join(", "))
        })
    }
}

/// How the list of routes names what answers where no other route does.
const FALLBACK: &str = "/{fallback}";

/// `uri` with empty braces for each of its names: `/blog/{post:slug}` and `/blog/{slug}` answer at the same addresses.
fn without_names(uri: &str) -> String {
    let mut plain = String::with_capacity(uri.len());
    let mut within = false;
    for letter in uri.chars() {
        match letter {
            '{' => within = true,
            '}' if within => {
                within = false;
                plain.push_str("{}");
            }
            _ if within => {}
            _ => plain.push(letter),
        }
    }

    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_routes_are_at_the_same_addresses_whatever_their_parts_are_called() {
        assert_eq!(without_names("/"), "/");
        assert_eq!(without_names("/blog/{post:slug}"), "/blog/{}");
        assert_eq!(without_names("/{year}/{slug}"), "/{}/{}");
    }

    #[test]
    fn what_stands_in_front_is_said_in_one_sentence() {
        let found = |routes: &[&str], fallback| InFront {
            routes: routes.iter().map(|&uri| uri.to_owned()).collect(),
            fallback,
            robots: true,
        };

        assert_eq!(found(&[], false).routes_in_words(), None);
        assert_eq!(found(&[], true).routes_in_words().unwrap(), "the fallback");
        assert_eq!(
            found(&["/", "/feed"], true).routes_in_words().unwrap(),
            "the route for `/`, the route for `/feed` and the fallback"
        );
    }
}

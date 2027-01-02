//! A theme: the folder that says what the site looks like.

use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use laravel::embed::Embedded;
use laravel::view::ViewConfig;
use laravel::view::minijinja::Environment;

use super::definition::{Definition, Mistake};
use super::draw::{BEHIND, THEME, outside};

/// The file in which a theme says what it is called and what can be set for it.
const DEFINITION: &str = "theme.json";

/// What the site looks like: a folder of templates, styles and a `theme.json`. [`theme!`](crate::theme!) names one, and
/// [`ContentServiceProvider::theme`](crate::ContentServiceProvider::theme) takes it.
///
/// ```ignore
/// providers.add(
///     otwdesign_content::service_provider::<User>().theme(otwdesign_content::theme!("themes/aurora")),
/// );
/// ```
///
/// A crate that is a theme hands it out:
///
/// ```ignore
/// pub fn theme() -> otwdesign_content::Theme {
///     otwdesign_content::theme!("theme")
/// }
/// ```
///
/// The folder is built into the program, so a server needs the program and nothing else. While `APP_DEBUG` is on and
/// the folder is where it was, its files are read from there, and a change shows at the next reload.
#[derive(Clone)]
pub struct Theme {
    folder: Arc<Folder>,
    /// What the site has in the place of some of the theme's templates.
    of_the_site: Option<Embedded>,
}

struct Folder {
    /// Where the folder was when the program was built.
    directory: &'static str,
    embedded: Embedded,
    definition: OnceLock<Result<Arc<Definition>, String>>,
}

/// The folder of a theme, by its path from the crate's own `Cargo.toml`: `theme!("themes/aurora")`. See [`Theme`].
///
/// A folder that isn't there doesn't compile. A new file in it is built in with the next build that looks for it: have
/// the crate's `build.rs` print `cargo::rerun-if-changed=themes`.
#[macro_export]
macro_rules! theme {
    ($folder:tt) => {
        $crate::Theme::__new(
            ::core::concat!(::core::env!("CARGO_MANIFEST_DIR"), "/", $folder),
            ::laravel::embed!($folder),
        )
    };
}

impl fmt::Debug for Theme {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Theme").field(&self.folder.directory).finish()
    }
}

/// Whether `path` names a file inside a folder, and in one way only: no part of it is empty or begins with a dot.
pub(crate) fn is_plain(path: &str) -> bool {
    path.split('/')
        .all(|part| !part.is_empty() && !part.starts_with('.') && !part.contains(['\\', ':', '\0']))
}

/// The files of a theme, as the program has them or as they are in the folder now.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    /// Where the folder was when the program was built: a file is named by it, whether it is there or not.
    directory: &'static str,
    embedded: Embedded,
    /// The folder, where it is read.
    folder: Option<PathBuf>,
    /// What the site has in the place of the theme's.
    of_the_site: Option<Embedded>,
}

impl Files {
    /// The content of the file at `path`, such as `assets/theme.css`.
    pub(crate) fn read(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        if !is_plain(path) {
            return None;
        }

        match &self.folder {
            Some(folder) => std::fs::read(folder.join(path)).ok().map(Cow::Owned),
            None => self.embedded.get(path).map(Cow::Borrowed),
        }
    }

    pub(crate) fn has(&self, path: &str) -> bool {
        is_plain(path)
            && match &self.folder {
                Some(folder) => folder.join(path).is_file(),
                None => self.embedded.get(path).is_some(),
            }
    }

    /// The file at `path` that the site has built into the program in the place of the theme's.
    pub(crate) fn of_the_site(&self, path: &str) -> Option<&'static [u8]> {
        self.of_the_site?.get(path)
    }

    /// The file at `path`, as a message names it.
    pub(crate) fn path(&self, path: &str) -> PathBuf {
        Path::new(self.directory).join(path)
    }

    /// The path of `file` within the folder, as the other functions take it.
    pub(crate) fn within<'a>(&self, file: &'a Path) -> Option<&'a str> {
        file.strip_prefix(self.directory).ok()?.to_str()
    }

    /// The folder on this machine, where it is read.
    pub(crate) fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// Whether a change of a file shows without a new build.
    pub(crate) const fn can_change(&self) -> bool {
        self.folder.is_some()
    }
}

impl Theme {
    /// What [`theme!`](crate::theme!) makes of a folder.
    #[doc(hidden)]
    #[must_use]
    pub fn __new(directory: &'static str, embedded: Embedded) -> Self {
        Self {
            folder: Arc::new(Folder {
                directory,
                embedded,
                definition: OnceLock::new(),
            }),
            of_the_site: None,
        }
    }

    /// Builds `templates` into the program, which the site has in the place of the theme's. One that the theme doesn't
    /// have is taken as if it had it, such as `single-docs.html` for a type of the site's own.
    ///
    /// ```ignore
    /// otwdesign_content::service_provider::<User>()
    ///     .theme(a_theme::theme().with(laravel::embed!("resources/views/vendor/theme")))
    /// ```
    ///
    /// A style sheet or a script of the site's own lies in `assets` beside them, and is named as the theme's are:
    /// `{{ asset("shop.css") }}`.
    ///
    /// A site finds the templates in that folder without this, as long as the folder is where the program runs. With it
    /// a server needs the program and nothing else. A file that is in the folder there comes before the one in the
    /// program.
    #[must_use]
    pub fn with(mut self, templates: Embedded) -> Self {
        self.of_the_site = Some(templates);
        self
    }

    /// Has the framework find the theme's templates, and those that the site has in their place.
    pub(crate) fn register(&self, views: &mut ViewConfig) {
        let theme = self.folder.embedded;
        match self.of_the_site {
            Some(own) => views.namespace(THEME, own).namespace(BEHIND, theme),
            None => views.namespace(THEME, theme),
        };
        views.minijinja(names_within_the_theme);
    }

    /// The theme's files: those in its folder while somebody works on it (`debug`), and those in the program else.
    pub(crate) fn files(&self, debug: bool) -> Files {
        let folder = Path::new(self.folder.directory);

        Files {
            directory: self.folder.directory,
            embedded: self.folder.embedded,
            folder: (debug && folder.is_dir()).then(|| folder.to_owned()),
            of_the_site: self.of_the_site,
        }
    }

    /// What the theme is called: as it says itself, or as its folder is called.
    pub(crate) fn name(&self, definition: &Definition) -> String {
        definition.name.clone().unwrap_or_else(|| {
            let folder = Path::new(self.folder.directory).file_name().unwrap_or_default();

            folder.to_string_lossy().into_owned()
        })
    }

    /// What the theme says in its `theme.json`: read once, or anew while somebody works on it.
    ///
    /// # Errors
    ///
    /// What is wrong with the file, with its line, for whoever wrote it.
    pub(crate) fn definition(&self, files: &Files) -> Result<Arc<Definition>, String> {
        if files.can_change() {
            return self.read_definition(files);
        }

        self.folder
            .definition
            .get_or_init(|| self.read_definition(files))
            .clone()
    }

    fn read_definition(&self, files: &Files) -> Result<Arc<Definition>, String> {
        let place = |line: usize| format!("{}/{DEFINITION}:{line}", self.folder.directory);
        let definition = match files.read(DEFINITION) {
            None => Definition::default(),
            Some(written) => {
                Definition::read(&written).map_err(|Mistake { line, says }| format!("{}: {says}", place(line)))?
            }
        };
        for (template, _) in definition.templates.iter() {
            if !files.has(template) {
                return Err(format!(
                    "{}/{DEFINITION}: the template `{template}` can be chosen for a page, and the theme has no such file",
                    self.folder.directory
                ));
            }
        }

        Ok(Arc::new(definition))
    }

    /// What keeps the theme from drawing anything: a mistake in its `theme.json`, or no `index.html`.
    pub(crate) fn problem(&self, files: &Files) -> Option<String> {
        if !files.has("index.html") {
            return Some(format!(
                "{} is no theme: it has no `index.html`, which draws every page that has no template of its own",
                self.folder.directory
            ));
        }

        self.definition(files).err()
    }
}

/// Lets a template of the theme name another as the theme's folder has it: `{% extends "layout.html" %}`. One of the
/// application's own names it from outside: `{% extends "theme::layout.html" %}`.
fn names_within_the_theme(environment: &mut Environment<'static>) {
    environment.set_path_join_callback(|name, from| {
        let in_the_theme = match name.split_once("::") {
            Some((THEME, name)) => Some(name),
            Some(_) => None,
            None => within_the_theme(from).map(|_| name),
        };

        in_the_theme.map_or(Cow::Borrowed(name), |name| Cow::Owned(outside(name)))
    });
}

/// The name that the template `called` has in the folder of the theme, where it is the theme's or stands in the place
/// of one.
pub(crate) fn within_the_theme(called: &str) -> Option<&str> {
    let (from, name) = called.split_once("::")?;

    [THEME, BEHIND].contains(&from).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_names_a_file_of_the_folder_in_one_way_only() {
        for path in [
            "index.html",
            "assets/theme.css",
            "assets/fonts/body-2.woff2",
            "single-post-a b.html",
        ] {
            assert!(is_plain(path), "{path}");
        }
        for path in [
            "",
            "/",
            "/etc/passwd",
            "assets/",
            "assets//theme.css",
            "assets/../theme.json",
            "..",
            ".env",
            "assets/.hidden",
            "assets\\theme.css",
            "C:/theme.css",
            "theme.css\0.html",
        ] {
            assert!(!is_plain(path), "{path:?}");
        }
    }
}

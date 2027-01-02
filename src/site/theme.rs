//! A theme: the folder that says what the site looks like.

use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use laravel::embed::Embedded;

use super::definition::{Definition, Mistake};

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
/// The folder is built into the program, so a server needs the program and nothing else. While `APP_DEBUG` is on and the
/// folder is where it was, its files are read from there, and a change shows at the next reload.
#[derive(Clone)]
pub struct Theme(Arc<Folder>);

struct Folder {
    /// Where the folder was when the program was built.
    directory: &'static str,
    embedded: Embedded,
    definition: OnceLock<Result<Arc<Definition>, String>>,
}

/// The folder of a theme, by its path from the crate's own `Cargo.toml`: `theme!("themes/aurora")`. See [`Theme`].
///
/// A folder that isn't there doesn't compile. A new file in it is built in with the next build that looks for it: have the
/// crate's `build.rs` print `cargo::rerun-if-changed=themes`.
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
        formatter.debug_tuple("Theme").field(&self.0.directory).finish()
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
        Self(Arc::new(Folder {
            directory,
            embedded,
            definition: OnceLock::new(),
        }))
    }

    /// The theme's templates, for the framework to find them in.
    pub(crate) fn embedded(&self) -> Embedded {
        self.0.embedded
    }

    /// The theme's files: those in its folder while somebody works on it (`debug`), and those in the program else.
    pub(crate) fn files(&self, debug: bool) -> Files {
        let folder = Path::new(self.0.directory);

        Files {
            directory: self.0.directory,
            embedded: self.0.embedded,
            folder: (debug && folder.is_dir()).then(|| folder.to_owned()),
        }
    }

    /// What the theme is called: as it says itself, or as its folder is called.
    pub(crate) fn name(&self, definition: &Definition) -> String {
        definition.name.clone().unwrap_or_else(|| {
            let folder = Path::new(self.0.directory).file_name().unwrap_or_default();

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

        self.0.definition.get_or_init(|| self.read_definition(files)).clone()
    }

    fn read_definition(&self, files: &Files) -> Result<Arc<Definition>, String> {
        let place = |line: usize| format!("{}/{DEFINITION}:{line}", self.0.directory);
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
                    self.0.directory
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
                self.0.directory
            ));
        }

        self.definition(files).err()
    }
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

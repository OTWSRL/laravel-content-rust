//! `make:theme`: writes a small theme that works, for somebody to make it their own.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use laravel::console::{Console, clap};
use laravel::container::Inject;
use laravel::{Application, ErrorContext as _};

use super::address::Addresses;
use super::in_front::InFront;
use crate::registry::Registry;

/// The folder that has the themes of a site, each in a folder of its own.
const THEMES: &str = "themes";

/// What `build.rs` tells Cargo of that folder.
const NOTICED: &str = "cargo::rerun-if-changed=themes";

/// How the program writes this package.
const PACKAGE: &str = env!("CARGO_CRATE_NAME");

/// What a new theme has in it, by the path in its folder.
const FILES: [(&str, &str); 9] = [
    ("theme.json", include_str!("../../stubs/theme/theme.json")),
    ("layout.html", include_str!("../../stubs/theme/layout.html")),
    ("index.html", include_str!("../../stubs/theme/index.html")),
    ("single.html", include_str!("../../stubs/theme/single.html")),
    ("page.html", include_str!("../../stubs/theme/page.html")),
    ("404.html", include_str!("../../stubs/theme/404.html")),
    ("parts/entry.html", include_str!("../../stubs/theme/parts/entry.html")),
    ("parts/pages.html", include_str!("../../stubs/theme/parts/pages.html")),
    ("assets/theme.css", include_str!("../../stubs/theme/assets/theme.css")),
];

/// Make a theme for the site.
///
/// It writes a small theme that works into `themes/<name>`, and says what the site needs to show it.
#[derive(clap::Parser)]
#[command(name = "make:theme")]
pub(crate) struct MakeTheme {
    /// The theme's name: small letters, digits and hyphens, such as `aurora`.
    name: String,
}

#[laravel::console::command]
impl MakeTheme {
    async fn handle(self, app: &Application, registry: Inject<Registry>, console: &mut Console) -> laravel::Result<u8> {
        let name = &*self.name;
        let base = &app.config().app.base_path;
        let folder = format!("{THEMES}/{name}");
        let refused = if !is_a_name(name) {
            Some(format!(
                "`{name}` is no name for a theme. Write small letters, digits and hyphens, a letter first, such as `aurora` \
                 or `night-sky`."
            ))
        } else if !base.join("Cargo.toml").is_file() {
            Some(format!(
                "There is no `Cargo.toml` in `{}`. Run this in the folder of the site.",
                base.display()
            ))
        } else if base.join(&folder).symlink_metadata().is_ok() {
            Some(format!("There is a `{folder}` already. Nothing was changed."))
        } else {
            None
        };
        if let Some(why) = refused {
            console.error(why);
            return Ok(1);
        }

        for (path, content) in FILES {
            let file = format!("{folder}/{path}");
            write(&base.join(&file), &content.replace("{{name}}", &in_words(name)))
                .with_context(|| format!("failed to write `{file}`"))?;
        }
        console.success(format!("Theme created at `{folder}`."));

        let site = Site {
            themed: registry.site.themed,
            in_front: InFront::of(
                app,
                &Addresses::of(app.config(), &registry).map_err(laravel::Error::msg)?,
            ),
            build: fs::read_to_string(base.join("build.rs")).ok(),
        };
        for (number, step) in (1..).zip(site.needs(&folder)) {
            console.new_line();
            console.line(format!("{number}. {step}"));
        }
        console.new_line();
        console.line(format!(
            "Then start the site. What you change in `{folder}` is there as soon as you load the page again."
        ));

        Ok(0)
    }
}

/// Whether a folder, a style and an address can all be called `name`.
fn is_a_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_lowercase())
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// The name as people read it: "Night sky" for `night-sky`.
fn in_words(name: &str) -> String {
    let words = name.replace('-', " ");
    let (first, rest) = words.split_at(1);

    format!("{}{rest}", first.to_uppercase())
}

/// Writes a file that isn't there yet.
fn write(file: &Path, content: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)?
        .write_all(content.as_bytes())
}

/// What there is of a site, as far as a new theme has to do with it.
struct Site {
    /// Whether it has a theme already.
    themed: bool,
    in_front: InFront,
    /// What is in its `build.rs`.
    build: Option<String>,
}

impl Site {
    /// What is still to do until the theme in `folder` draws the site, each step in words.
    fn needs(&self, folder: &str) -> Vec<String> {
        let theme = format!(".theme({PACKAGE}::theme!(\"{folder}\"))");
        let mut steps = vec![if self.themed {
            format!("In `src/app.rs`, name it in the place of the theme that is there:\n\n    {theme}")
        } else {
            format!(
                "In `src/app.rs`, give it to the provider of posts and pages:\n\n    providers.add(\n        \
                 {PACKAGE}::service_provider::<User>()\n            {theme},\n    );"
            )
        }];
        steps.extend(self.in_front.routes_in_words().map(|routes| {
            format!(
                "In `src/routes/web.rs`, take out what the theme is to draw: {routes}. What the site answers by itself \
                 comes before the theme."
            )
        }));
        let line = format!("println!(\"{NOTICED}\");");
        match &self.build {
            Some(build) if build.contains(NOTICED) => {}
            Some(_) => steps.push(format!(
                "In `build.rs`, add a line to `main`. With it, Cargo notices each new file of a theme:\n\n    {line}"
            )),
            None => steps.push(format!(
                "Make a file `build.rs` beside `Cargo.toml`. With it, Cargo notices each new file of a theme:\n\n    \
                 fn main() {{\n        {line}\n    }}"
            )),
        }
        if self.in_front.robots {
            steps.push(
                "Delete `public/robots.txt`, unless somebody wrote it for this site. It stands in front of the one that the \
                 site has with a theme, which tells search engines where the sitemap is."
                    .to_owned(),
            );
        }
        if !self.themed {
            steps.push(
                "Run `cargo run -- admin:install` once. It gives the administrators the right to change what a theme lets \
                 them choose, which is under Appearance."
                    .to_owned(),
            );
        }

        steps
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_new_theme_has_every_file_of_the_stubs() {
        fn files(folder: &Path, within: &Path, found: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    files(&path, within, found);
                } else {
                    let name = path.strip_prefix(within).unwrap().to_str().unwrap().to_owned();
                    found.insert(name, fs::read_to_string(&path).unwrap());
                }
            }
        }
        let stubs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stubs/theme");
        let mut there = BTreeMap::new();
        files(&stubs, &stubs, &mut there);

        let written: BTreeMap<String, String> = FILES
            .map(|(path, content)| (path.to_owned(), content.to_owned()))
            .into();
        assert_eq!(written, there);
    }

    #[test]
    fn a_name_is_one_for_a_folder() {
        for name in ["aurora", "a", "night-sky", "base-2"] {
            assert!(is_a_name(name), "{name}");
        }
        for name in [
            "",
            "-",
            "a-",
            "-a",
            "a--b",
            "2a",
            "Aurora",
            "themes/a",
            "..",
            "a b",
            "a_b",
            "\u{e9}t\u{e9}",
            "a.b",
        ] {
            assert!(!is_a_name(name), "{name:?}");
        }
        assert_eq!(in_words("night-sky"), "Night sky");
        assert_eq!(in_words("a"), "A");
    }

    #[test]
    fn only_what_is_missing_is_asked_for() {
        let new = Site {
            themed: false,
            in_front: InFront {
                routes: vec!["/".to_owned()],
                fallback: true,
                robots: true,
            },
            build: Some("fn main() {\n    println!(\"cargo::rerun-if-changed=database/migrations\");\n}\n".to_owned()),
        };
        let steps = new.needs("themes/aurora");
        assert_eq!(steps.len(), 5, "{steps:#?}");
        assert!(steps[0].contains(&format!("            .theme({PACKAGE}::theme!(\"themes/aurora\")),")));
        assert!(steps[1].contains("the route for `/` and the fallback"));
        assert!(steps[2].starts_with("In `build.rs`"));
        assert!(steps[3].contains("public/robots.txt"));
        assert!(steps[4].contains("admin:install"));

        let without_build = Site { build: None, ..new };
        assert!(without_build.needs("themes/aurora")[2].contains("    fn main() {\n        println!("));

        let ready = Site {
            themed: true,
            in_front: InFront::default(),
            build: Some(format!("println!(\"{NOTICED}\");")),
        };
        let steps = ready.needs("themes/second");
        assert_eq!(steps.len(), 1, "{steps:#?}");
        assert!(steps[0].contains("in the place of the theme that is there"));
    }
}

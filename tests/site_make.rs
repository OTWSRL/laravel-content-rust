//! `make:theme`: what it writes, and what it says is still to do.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::testing::prelude::*;

use common::bare;
use common::site::{begun, drawn_by};

/// The folder of a site, as `laravel new` leaves it, for one test alone.
fn a_site(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap();
    }
    fs::create_dir_all(folder.join("public")).unwrap();
    for (file, content) in [
        ("Cargo.toml", "[package]\n"),
        (
            "build.rs",
            "fn main() {\n    println!(\"cargo::rerun-if-changed=database/migrations\");\n}\n",
        ),
        ("public/robots.txt", "User-agent: *\nDisallow:\n"),
    ] {
        fs::write(folder.join(file), content).unwrap();
    }

    folder
}

/// `host`, run in `folder`.
fn in_folder(host: ApplicationBuilder, folder: &Path) -> Application {
    host.with_env("APP_BASE_PATH", folder.to_str().unwrap()).create()
}

/// Every file below `folder`, with what it holds.
fn files(folder: &Path) -> BTreeMap<String, String> {
    fn of(folder: &Path, within: &Path, found: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                of(&path, within, found);
            } else {
                let name = path.strip_prefix(within).unwrap().to_str().unwrap().to_owned();
                found.insert(name, fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    of(folder, folder, &mut found);

    found
}

/// The theme that the command begins with.
fn stubs() -> BTreeMap<String, String> {
    files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("stubs/theme"))
}

#[laravel::test]
async fn a_new_site_gets_a_theme_and_is_told_what_is_missing() {
    let folder = a_site("make-new");
    let app = in_folder(
        bare().with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/", || async { "the site's home" });
                route.get("/news", || async { "news" });
                route.fallback(async || laravel::abort(404));
            });
        }),
        &folder,
    );

    let ran = app.command("make:theme night-sky").await;
    ran.assert_exit_code(0);
    let mut expected = stubs();
    let definition = expected.get_mut("theme.json").unwrap();
    assert!(definition.contains("\"{{name}}\""));
    *definition = definition.replace("{{name}}", "Night sky");
    assert_eq!(files(&folder.join("themes/night-sky")), expected);

    assert!(ran.error_output().contains("Theme created at `themes/night-sky`."));
    let said = ran.output();
    for step in [
        "1. In `src/app.rs`",
        "2. In `src/routes/web.rs`, take out what the theme is to draw: the route for `/` and the fallback.",
        "3. In `build.rs`",
        "4. Delete `public/robots.txt`",
        "5. Run `cargo run -- admin:install` once.",
        "Then start the site.",
    ] {
        assert!(said.contains(step), "{step}: {said}");
    }
    assert!(!said.contains("/news"), "{said}");

    // A second time it changes nothing, also where somebody has changed it since.
    fs::write(folder.join("themes/night-sky/index.html"), "mine").unwrap();
    let again = app.command("make:theme night-sky").await;
    again.assert_exit_code(1);
    assert!(
        again
            .error_output()
            .contains("There is a `themes/night-sky` already. Nothing was changed.")
    );
    expected.insert("index.html".to_owned(), "mine".to_owned());
    assert_eq!(files(&folder.join("themes/night-sky")), expected);
}

#[laravel::test]
async fn a_site_that_is_ready_is_told_one_thing() {
    let folder = a_site("make-ready");
    fs::write(
        folder.join("build.rs"),
        "fn main() {\n    println!(\"cargo::rerun-if-changed=themes\");\n}\n",
    )
    .unwrap();
    fs::remove_file(folder.join("public/robots.txt")).unwrap();
    let app = in_folder(drawn_by(begun()), &folder);

    let ran = app.command("make:theme second").await;
    ran.assert_exit_code(0);
    let said = ran.output();
    assert!(
        said.contains("1. In `src/app.rs`, name it in the place of the theme that is there:"),
        "{said}"
    );
    assert!(!said.contains("2. "), "{said}");
}

#[laravel::test]
async fn what_cannot_be_made_is_said_and_nothing_is_written() {
    let folder = a_site("make-refused");
    let app = in_folder(bare(), &folder);
    for name in ["Aurora", "themes/aurora", "..", "night_sky"] {
        let ran = app.command_args(["make:theme", name]).await;
        ran.assert_exit_code(1);
        assert!(
            ran.error_output()
                .contains(&format!("`{name}` is no name for a theme.")),
            "{}",
            ran.error_output()
        );
    }
    assert!(!folder.join("themes").exists());

    fs::remove_file(folder.join("Cargo.toml")).unwrap();
    let ran = app.command("make:theme aurora").await;
    ran.assert_exit_code(1);
    assert!(ran.error_output().contains("There is no `Cargo.toml` in"));
    assert!(!folder.join("themes").exists());
}

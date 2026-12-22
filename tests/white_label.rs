//! The package under another company's name: nothing an application's database keeps or a screen
//! shows says whose it was. The company is named in the crate's own name and its admin's, in the
//! README and in the notices, and nowhere in what the code writes.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use laravel::testing::prelude::*;
use otwdesign_content::{Kind, Status};

/// The names the two crates are imported by. Rust code can't refer to a crate without one.
const CRATES: [&str; 2] = ["otwdesign_admin", "otwdesign_content"];

/// A company's name at the start of a word, in any case: `otw_content_entries`, `OTW Admin`.
/// A word that only contains the letters, as `notwithstanding` does, is not one.
fn names_the_company(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    for name in ["otw", "bytebunch"] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(name) {
            let at = from + at;
            let before = lower[..at].chars().next_back();
            if !before.is_some_and(|letter| letter.is_ascii_alphabetic()) {
                let start = lower[..at].char_indices().rev().nth(30).map_or(0, |(index, _)| index);
                let end = lower[at..]
                    .char_indices()
                    .nth(40)
                    .map_or(lower.len(), |(index, _)| at + index);
                return Some(lower[start..end].to_owned());
            }
            from = at + name.len();
        }
    }
    None
}

fn files_under(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display())) {
        let path = entry.expect("an entry of the folder").path();
        if path.is_dir() {
            files_under(&path, found);
        } else {
            found.push(path);
        }
    }
}

fn shipped(folder: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    files_under(&Path::new(env!("CARGO_MANIFEST_DIR")).join(folder), &mut found);
    assert!(!found.is_empty(), "`{folder}` holds no file");
    found
}

#[test]
fn the_rule_for_a_companys_name_reads_words_not_letters() {
    for named in [
        "update otw_content_entries set",
        "OTW Admin",
        "key='otw_x'",
        "ByteBunch",
    ] {
        assert!(names_the_company(named).is_some(), "`{named}` passed");
    }
    for plain in ["notwithstanding the above", "content_entries", "two"] {
        assert_eq!(names_the_company(plain), None, "`{plain}` was taken for a name");
    }
}

#[test]
fn nothing_a_database_keeps_names_the_company() {
    // `migrate` writes a migration's file name into the application's database, and the file
    // names the table and its indexes.
    for file in shipped("database/migrations") {
        let name = file.file_name().expect("a file's name").to_string_lossy().into_owned();
        assert_eq!(names_the_company(&name), None, "the migration {name}");
        let text = fs::read_to_string(&file).expect("a migration");
        assert_eq!(names_the_company(&text), None, "{name} names the company");
    }
}

#[test]
fn the_source_names_the_company_in_the_names_of_the_two_crates_alone() {
    // What the code writes into a database, a session, a log or a page is written in its own
    // lines, and its comments are what the crate's documentation shows. Every line is read,
    // without the two crates' names.
    for file in shipped("src") {
        let text = fs::read_to_string(&file).expect("a source file");
        for line in text.lines().map(str::trim) {
            let mut read = line.to_owned();
            for name in CRATES {
                read = read.replace(name, "");
            }
            assert_eq!(names_the_company(&read), None, "{}: {line}", file.display());
        }
    }
}

/// The usual application, with its admin under another name.
fn renamed() -> Application {
    bare().with_env("ADMIN_NAME", "Gloo Desk").create()
}

#[laravel::test(app = renamed)]
async fn the_screens_of_a_site_under_another_name_show_that_name_and_no_other(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let post = plant(
        Kind::Post,
        &people.editor,
        "A post",
        Status::Publish,
        moment("2026-12-01T10:00:00Z"),
    )
    .await?;
    let page = plant(
        Kind::Page,
        &people.editor,
        "A page",
        Status::Draft,
        moment("2026-12-01T10:00:00Z"),
    )
    .await?;
    let session = enter(&app, &people.editor.name).await;

    for path in [
        "/admin/posts".to_owned(),
        "/admin/posts?status=trash&s=post".to_owned(),
        "/admin/posts/new".to_owned(),
        format!("/admin/posts/{}/edit", post.id),
        "/admin/pages".to_owned(),
        "/admin/pages/new".to_owned(),
        format!("/admin/pages/{}/edit", page.id),
        "/admin/posts/0/edit".to_owned(),
    ] {
        let shown = app.get(&path).with_cookies_from(&session).await.text();
        assert!(shown.contains("Gloo Desk"), "{path} doesn't say the name");
        assert_eq!(names_the_company(&shown), None, "{path}");
    }

    Ok(())
}

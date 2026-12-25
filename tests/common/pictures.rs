//! A library of files for the tests, as any package may bring one: it is the admin's library, it
//! says which file stands behind an id, and nothing of this package knows it. Its files are kept
//! in memory. Whoever holds `upload_files` may choose from it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use otwdesign_admin::{Action, Attachment, Column, ListQuery, Listing, RegistersAdmin, Resource, Row};
use spatie_permission::HasRoles;

use super::{Account, bare};

/// The pictures there are at the start. [`PAPER`] is there too, and is none.
pub const HILLS: &str = "11";
pub const SEA: &str = "12";
pub const PAPER: &str = "13";
/// A picture whose record isn't named by a number.
pub const NAMED: &str = "autumn";

/// An account whose role is changed the next time the library is asked: its key, the role it
/// loses and the one it gets.
type Demoted = (i64, &'static str, &'static str);

#[derive(Clone)]
pub struct Pictures {
    files: Arc<Mutex<BTreeMap<String, String>>>,
    asked: Arc<Mutex<Vec<String>>>,
    fails: Arc<AtomicBool>,
    demotes: Arc<Mutex<Option<Demoted>>>,
}

impl Default for Pictures {
    fn default() -> Self {
        let files = [
            (HILLS, "hills.png"),
            (SEA, "sea.png"),
            (PAPER, "terms.pdf"),
            (NAMED, "autumn.png"),
        ];

        Self {
            files: Arc::new(Mutex::new(
                files.map(|(id, name)| (id.to_owned(), name.to_owned())).into(),
            )),
            asked: Arc::default(),
            fails: Arc::default(),
            demotes: Arc::default(),
        }
    }
}

impl Pictures {
    /// The ids it was asked about since the last call.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    /// Deletes a file from the library.
    pub fn lose(&self, id: &str) {
        self.files.lock().unwrap().remove(id);
    }

    /// Whether the library can't be read from now on.
    pub fn fails(&self, fails: bool) {
        self.fails.store(fails, Ordering::SeqCst);
    }

    /// Changes someone's role the next time it is asked, as an administrator would at that moment.
    pub fn demotes(&self, demoted: Demoted) {
        *self.demotes.lock().unwrap() = Some(demoted);
    }
}

impl Resource for Pictures {
    fn slug(&self) -> &str {
        "pictures"
    }

    fn label(&self) -> &str {
        "Pictures"
    }

    fn capability(&self, _: Action<'_>) -> &str {
        "upload_files"
    }

    fn columns(&self) -> Vec<Column> {
        vec![Column::new("name", "Name")]
    }

    fn grid(&self) -> bool {
        true
    }

    async fn attachment(&self, _: &Request, id: &str) -> laravel::Result<Option<Attachment>> {
        self.asked.lock().unwrap().push(id.to_owned());
        if self.fails.load(Ordering::SeqCst) {
            return Err(laravel::Error::msg("the pictures can't be read"));
        }
        let demoted = self.demotes.lock().unwrap().take();
        if let Some((account, from, to)) = demoted {
            let account = Account::query().find(account).await?.expect("the account is there");
            account.remove_role(from).await?;
            account.assign_role(to).await?;
        }
        let name = self.files.lock().unwrap().get(id).cloned();

        Ok(name.map(|name| {
            let file = Attachment::new(format!("/kept/{name}"), &name, "application/octet-stream");
            if name.ends_with(".png") {
                file.picture(640, 480)
            } else {
                file
            }
        }))
    }

    async fn list(&self, _: &Request, _: &ListQuery) -> laravel::Result<Listing> {
        let files = self.files.lock().unwrap();

        Ok(Listing {
            rows: files.keys().map(Row::new).collect(),
            total: files.len() as u64,
        })
    }
}

/// The tests' host with that library in it, given to the roles WordPress lets upload.
pub fn with_pictures() -> (ApplicationBuilder, Pictures) {
    use otwdesign_admin::capability::{ADMINISTRATOR, AUTHOR, EDITOR};

    let pictures = Pictures::default();
    let library = pictures.clone();
    let app = bare().with_services(move |app| {
        let admin = app.admin();
        admin
            .capability("upload_files", "Upload files")
            .roles([ADMINISTRATOR, EDITOR, AUTHOR]);
        admin.resource(library.clone());
        admin.library("pictures");
    });

    (app, pictures)
}

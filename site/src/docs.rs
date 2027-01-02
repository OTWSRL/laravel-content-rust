//! The documentation at `/docs`: a package of its own, that adds three types of content.
//!
//! It is the example of a [`ContentType`]. The chapters of the handbook stand under each other, the questions stand alone, and
//! what there is to say of each function is written by a program ([`write_reference`]). All three share one address, so a link
//! says nothing of which of them it leads to.

use std::collections::{BTreeMap, BTreeSet};

use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::view::Html;
use otwdesign_admin::{Access, Invalid};
use otwdesign_content::{
    ContentType, Entry, Found, Kind, RegistersContent, Status, Unsaved, edit_link, find_by_path, tree_of,
};

use crate::models::Account;
use crate::pages::{address, head, menu, text};

/// Where a chapter and a function are seen, and a question, which stands under nothing.
const AT: &str = "/docs/{path}";
const QUESTION_AT: &str = "/docs/{slug}";

/// Registers the package, beside the content package's own provider.
pub struct DocsServiceProvider;

impl ServiceProvider for DocsServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.content()
            .content_type(
                ContentType::new("docs", "Docs")
                    .singular("Doc")
                    .icon("book")
                    .nested()
                    .at(AT)
                    .previews(draw)
                    .checks(links_lead_somewhere),
            )
            .content_type(
                ContentType::new("faqs", "FAQs")
                    .singular("FAQ")
                    .icon("megaphone")
                    .at(QUESTION_AT)
                    .previews(draw),
            )
            .content_type(
                ContentType::new("functions", "Functions")
                    .singular("Function")
                    .icon("tools")
                    .nested()
                    .at(AT)
                    .previews(draw)
                    .read_only(),
            );
    }
}

/// The chapters of the handbook.
#[must_use]
pub fn chapters() -> Kind {
    Kind::own("docs")
}

/// The functions, of which a program writes: see [`write_reference`].
#[must_use]
pub fn functions() -> Kind {
    Kind::own("functions")
}

/// What is at `/docs`, in the order in which one of them has an address that two might have.
fn all() -> [Kind; 3] {
    [chapters(), Kind::own("faqs"), functions()]
}

/// `GET /docs/{*path}`: what is there, and the way to its form for whoever may edit it. Whoever comes by an address that it had
/// before is sent on.
pub async fn show(request: Request) -> laravel::Result<Response> {
    let path = request.path().strip_prefix("/docs/").unwrap_or_default().to_owned();
    let Some(Found { entry, path, moved, .. }) = find_by_path(&all(), &path).await? else {
        laravel::abort!(404);
    };
    if moved {
        return Ok(Redirect::to(address(AT, &path)?).into_response());
    }
    // A visitor who isn't signed in costs no statement here.
    let edit = match request.user::<Account>().await? {
        Some(user) => edit_link(&Access::for_user(&user).await?, &entry).await?,
        None => None,
    };
    let edit = edit.map_or_else(String::new, |form| {
        format!("<p><a href=\"{}\">Edit</a></p>", text(&form))
    });

    Ok(Html::raw(drawn(&entry).await? + &edit).into_response())
}

/// The page of `entry`, for a preview in the admin.
async fn draw(entry: Entry) -> laravel::Result<Html> {
    Ok(Html::raw(drawn(&entry).await?))
}

async fn drawn(entry: &Entry) -> laravel::Result<String> {
    Ok(format!(
        "{}{}<h1>{}</h1>{}",
        head(entry).await?,
        menu(chapters(), AT).await?,
        text(&entry.title),
        entry.body,
    ))
}

/// Refuses a chapter with a link to a page of the documentation that isn't there.
async fn links_lead_somewhere(chapter: Unsaved) -> laravel::Result<Result<(), Invalid>> {
    let linked: BTreeSet<&str> = chapter
        .body
        .split("href=\"/docs/")
        .skip(1)
        .filter_map(|rest| rest.split(['"', '#', '?']).next())
        .collect();
    if linked.is_empty() {
        return Ok(Ok(()));
    }
    // One statement for each type, however many links there are.
    let mut there = BTreeSet::new();
    for kind in all() {
        there.extend(tree_of(kind).await?.into_iter().map(|entry| entry.path));
    }

    Ok(match linked.into_iter().find(|path| !there.contains(*path)) {
        Some(path) => Err(Invalid::field(
            "body",
            format!("The link to /docs/{path} leads nowhere."),
        )),
        None => Ok(()),
    })
}

/// What the reference says of each function. A program that reads it from the source would be here.
const FUNCTIONS: [(&str, &str); 2] = [
    ("find_by_path", "<p>Finds an entry by its path.</p>"),
    ("tree_of", "<p>Every entry that is on the site, in order.</p>"),
];

/// Writes the reference: adds what is new, saves what is different, and deletes what isn't a function any more. What is as it
/// was is left alone, so nobody hears that it changed.
///
/// # Errors
///
/// Returns the database's error when a statement fails.
pub async fn write_reference() -> laravel::Result<()> {
    write(&FUNCTIONS).await
}

/// The same for what is `said` of functions: of each its name, and what there is to say.
///
/// # Errors
///
/// Returns the database's error when a statement fails.
pub async fn write(said: &[(&str, &str)]) -> laravel::Result<()> {
    let written = Entry::query().filter(Entry::kind.eq(functions())).get().await?;
    let mut written: BTreeMap<String, Entry> = written.into_iter().map(|entry| (entry.title.clone(), entry)).collect();
    for (name, body) in said {
        match written.remove(*name) {
            Some(entry) if entry.body == *body => {}
            Some(mut entry) => update!(entry { body: *body }).await?,
            None => {
                create!(Entry {
                    kind: functions(),
                    title: *name,
                    slug: name.replace('_', "-"),
                    body: *body,
                    status: Status::Publish,
                    // Nobody's.
                    author_id: 0,
                    published_at: laravel::now().timestamp(),
                })
                .await?;
            }
        }
    }
    for gone in written.into_values() {
        gone.delete().await?;
    }

    Ok(())
}

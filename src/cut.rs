//! `content:cut-bodies`: the entries whose body may end unfinished.
//!
//! Under 0.1.0, MySQL and MariaDB outside strict mode stored the beginning of a body that
//! didn't fit, and such a body is still in the table: nothing that checks a body when it is
//! written reaches one written before. A body that ends inside a tag, a comment, a style or a
//! script leaves it open on the page, and whatever the page prints next is read as part of it.

use laravel::console::{Command, Console, clap};
use laravel::db::{self, Driver};
use otwdesign_admin::ends_inside_a_tag;

use crate::entry::{Loose, Status, TABLE};
use crate::registry::{Registry, Type};

/// How many entries' sizes are asked for at a time.
const AT_A_TIME: u64 = 20;

/// The most bytes of bodies the command holds at one time: the bodies of one read together,
/// as the database counts them. A body the form takes is half a million characters, 2 MB at
/// four bytes each; a body larger than this bound is listed as too large to read, and not read.
const MOST_AT_ONCE: i64 = 8 * 1024 * 1024;

/// The most bytes a body may take in the request a form sends, under the framework's own limit
/// of 2 MB: written as JSON, where a quote, a backslash and a line end take two. An entry with a
/// larger one opens, and its save is refused.
const MOST_IN_A_FORM: usize = 2_000_000;

/// How much of a title a line shows.
const SHOWN: usize = 60;

/// An entry as the command reads it. Each column is read loosely: a row that something else
/// wrote, with a value of another kind in one of them, is a line of the list and not the end of
/// the command.
#[derive(db::FromRow)]
struct Sized {
    id: i64,
    r#type: Loose<String>,
    status: Loose<String>,
    title: Loose<String>,
    bytes: Loose<i64>,
}

impl Sized {
    /// The entry's line: its id, type, status and title, and `what` there is to do with it.
    /// Every field is whatever a row holds: each is shown as a quoted string, so that nothing
    /// in it is read by the terminal and none can make a line.
    fn line(&self, what: &str) -> String {
        let title: String = self.title.0.chars().take(SHOWN).collect();

        format!(
            "{}\t{:?}\t{:?}\t{title:?}\t{what}",
            self.id, self.r#type.0, self.status.0
        )
    }

    /// What a person can do about `body`, which ends unfinished, by where the entry stands: a
    /// form opens it, or none does. `types` are those the application has.
    fn to_do(&self, types: &[Type], body: &str) -> &'static str {
        if !types.iter().any(|one| one.kind.name() == self.r#type.0) {
            "in the database: no screen opens an entry of this type"
        } else if self.id < 1 {
            "in the database: no screen opens an entry of this number"
        } else if serde_json::to_string(body).map_or(true, |sent| sent.len() > MOST_IN_A_FORM) {
            "in the database: larger than a form sends back"
        } else if self.status.0 == Status::Trash.name() {
            "restore it from the Trash first, or delete it for good"
        } else {
            "open it"
        }
    }
}

/// Lists the posts, pages and other entries whose body may end unfinished: inside a tag, an attribute, a
/// comment, or the content of a style, a script or the like. It is what a database that cut a
/// body short left behind. It asks every entry's size, a few at a time by key, reads the bodies
/// in groups of at most 8 MB, and changes nothing. A body larger than that is listed with its
/// size and not read, and one that is no text is listed too. It ends with 1 when it lists any,
/// and with 0 when there are none.
#[derive(clap::Parser)]
#[command(name = "content:cut-bodies")]
pub(crate) struct CutBodies;

impl Command for CutBodies {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        // The size of a body in bytes, as each database says it, as one kind of number.
        let size = match db::default_connection()?.driver() {
            Driver::MySql | Driver::MariaDb => db::raw!("cast(length(body) as signed)"),
            Driver::Postgres => db::raw!("cast(octet_length(body) as bigint)"),
            Driver::Sqlite => db::raw!("length(cast(body as blob))"),
        };
        let registry = laravel::resolve::<Registry>().await?;
        let (mut after, mut read, mut found) = (None::<i64>, 0_u64, 0_u64);
        loop {
            let entries = db::table(TABLE).select([
                db::col("id").into(),
                db::col("type").into(),
                db::col("status").into(),
                db::col("title").into(),
                size.clone().alias("bytes"),
            ]);
            // Every key there is, whatever its sign: the first read has no lower end.
            let entries = match after {
                Some(after) => entries.filter(db::col("id").gt(after)),
                None => entries,
            };
            let entries: Vec<Sized> = entries.order_by(db::col("id").asc()).limit(AT_A_TIME).get().await?;
            let Some(last) = entries.last() else {
                break;
            };
            after = Some(last.id);
            read += entries.len() as u64;
            // The list goes to standard output, one entry a line, and what is said about it to
            // standard error.
            let mut group: Vec<i64> = Vec::new();
            let mut held = 0_i64;
            let mut rest = entries.iter().peekable();
            while let Some(entry) = rest.next() {
                if entry.bytes.0 > MOST_AT_ONCE {
                    found += 1;
                    console.line(entry.line(&format!(
                        "in the database: too large to read here, {} bytes",
                        entry.bytes.0
                    )));
                } else {
                    group.push(entry.id);
                    held += entry.bytes.0;
                }
                let next = rest.peek().map_or(0, |next| next.bytes.0.min(MOST_AT_ONCE));
                if group.is_empty() || (rest.peek().is_some() && held + next <= MOST_AT_ONCE) {
                    continue;
                }
                let bodies: Vec<(i64, Loose<Option<String>>)> = db::table(TABLE)
                    .filter(db::col("id").is_in(std::mem::take(&mut group)))
                    .select(["id", "body"])
                    .order_by(db::col("id").asc())
                    .get()
                    .await?;
                held = 0;
                for (id, body) in &bodies {
                    let Some(entry) = entries.iter().find(|entry| entry.id == *id) else {
                        continue;
                    };
                    let what = match &body.0 {
                        None => "in the database: its body is no text",
                        Some(body) if ends_inside_a_tag(body) => entry.to_do(registry.types(), body),
                        Some(_) => continue,
                    };
                    found += 1;
                    console.line(entry.line(what));
                }
            }
        }
        if found == 0 {
            console.success(format!("{read} entries read: no body ends unfinished."));

            return Ok(0);
        }
        console.error(format!(
            "{found} of {read} entries have a body that may end unfinished, or that can't be read here (id, type, \
             status and title, each quoted, and what to do). Open each in the admin as someone who may write any HTML, \
             an Editor or an Administrator: anyone else's save filters the whole body. On the Text tab find the last \
             tag, comment, style or script, the one that is never finished, finish it or take it out, and save. Until \
             then, what a page prints after such a body can be read as part of what it left open. A body with an SVG \
             picture, a formula, a select or a template in it can be listed and be whole."
        ));

        Ok(1)
    }
}

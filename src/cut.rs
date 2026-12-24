//! `content:cut-bodies`: the entries whose body ends unfinished.
//!
//! Under 0.1.0, MySQL and MariaDB outside strict mode stored the beginning of a body that
//! didn't fit, and such a body is still in the table: nothing that checks a body when it is
//! written reaches one written before. A body that ends inside a tag, a comment, a style or a
//! script leaves it open on the page, and whatever the page prints next is read as part of it.

use laravel::console::{Command, Console, clap};
use laravel::db::{self, Driver};
use otwdesign_admin::ends_inside_a_tag;

use crate::entry::TABLE;

/// How many entries' sizes are asked for at a time.
const AT_A_TIME: u64 = 20;

/// The most bytes of bodies the command holds at one time: the bodies of one read together,
/// as the database counts them. A body the form takes is half a million characters, 2 MB at
/// four bytes each; a body larger than this bound is listed as too large to read, and not read.
const MOST_AT_ONCE: i64 = 8 * 1024 * 1024;

/// How much of a title a line shows.
const SHOWN: usize = 60;

/// Lists the posts and pages whose body ends unfinished: inside a tag, an attribute, a comment,
/// or the content of a style, a script or the like. It is what a database that cut a body short
/// left behind. It asks every entry's size, a few at a time by key, reads the bodies in groups
/// of at most 8 MB, and changes nothing. A body larger than that is listed with its size and
/// not read. It ends with 1 when it lists any, and with 0 when there are none.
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
        let (mut after, mut read, mut found) = (0_i64, 0_u64, 0_u64);
        loop {
            let entries: Vec<(i64, String, String, String, i64)> = db::table(TABLE)
                .filter(db::col("id").gt(after))
                .select([
                    db::col("id").into(),
                    db::col("type").into(),
                    db::col("status").into(),
                    db::col("title").into(),
                    size.clone().alias("size"),
                ])
                .order_by(db::col("id").asc())
                .limit(AT_A_TIME)
                .get()
                .await?;
            let Some(last) = entries.last() else {
                break;
            };
            after = last.0;
            read += entries.len() as u64;
            // The list goes to standard output, one entry a line, and what is said about it to
            // standard error. Every field is whatever a row holds: each is shown as a quoted
            // string, so that nothing in it is read by the terminal and none can make a line.
            let line = |id: i64, kind: &str, status: &str, title: &str, what: &str| {
                let shown: String = title.chars().take(SHOWN).collect();
                format!("{id}\t{kind:?}\t{status:?}\t{shown:?}{what}")
            };
            let mut group: Vec<i64> = Vec::new();
            let mut held = 0_i64;
            let mut rest = entries.iter().peekable();
            while let Some((id, kind, status, title, bytes)) = rest.next() {
                if *bytes > MOST_AT_ONCE {
                    found += 1;
                    console.line(line(
                        *id,
                        kind,
                        status,
                        title,
                        &format!("\ttoo large to read: {bytes} bytes"),
                    ));
                } else {
                    group.push(*id);
                    held += bytes;
                }
                let next = rest.peek().map_or(0, |next| next.4.min(MOST_AT_ONCE));
                if group.is_empty() || (rest.peek().is_some() && held + next <= MOST_AT_ONCE) {
                    continue;
                }
                let bodies: Vec<(i64, String)> = db::table(TABLE)
                    .filter(db::col("id").is_in(std::mem::take(&mut group)))
                    .select(["id", "body"])
                    .order_by(db::col("id").asc())
                    .get()
                    .await?;
                held = 0;
                for (id, body) in &bodies {
                    if ends_inside_a_tag(body)
                        && let Some((_, kind, status, title, _)) = entries.iter().find(|entry| entry.0 == *id)
                    {
                        found += 1;
                        console.line(line(*id, kind, status, title, ""));
                    }
                }
            }
        }
        if found == 0 {
            console.success(format!("{read} entries read: no body ends unfinished."));

            return Ok(0);
        }
        console.error(format!(
            "{found} of {read} entries have a body that ends unfinished, or one too large to read (id, type, status, \
             title above, each quoted). Open each in the admin and save it: a save takes the unfinished end off and \
             changes nothing else of the body. Or move it to the Trash. Until then, what a page prints after such a \
             body is read as part of what it left open."
        ));

        Ok(1)
    }
}

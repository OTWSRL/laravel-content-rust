//! `content:cut-bodies`: the entries whose body ends inside a tag.
//!
//! Under 0.1.0, MySQL and MariaDB outside strict mode stored the beginning of a body that
//! didn't fit, and such a body is still in the table: nothing that checks a body when it is
//! written reaches one written before. A body that ends inside a tag leaves the tag open on the
//! page, and whatever the page prints next is read as part of it.

use laravel::console::{Command, Console, clap};
use laravel::db;
use otwdesign_admin::ends_inside_a_tag;

use crate::entry::TABLE;

/// How many entries are read at a time. A body may hold half a million characters.
const AT_A_TIME: u64 = 20;

/// How much of a title a line shows.
const SHOWN: usize = 60;

/// Lists the posts and pages whose body ends inside a tag, an attribute or a comment: what a
/// database that cut a body short left behind. It reads every entry, a few at a time by key,
/// and changes nothing. It ends with 1 when it lists any, and with 0 when there are none.
#[derive(clap::Parser)]
#[command(name = "content:cut-bodies")]
pub(crate) struct CutBodies;

impl Command for CutBodies {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let (mut after, mut read, mut found) = (0_i64, 0_u64, 0_u64);
        loop {
            let entries: Vec<(i64, String, String, String, String)> = db::table(TABLE)
                .filter(db::col("id").gt(after))
                .select(["id", "type", "status", "title", "body"])
                .order_by(db::col("id").asc())
                .limit(AT_A_TIME)
                .get()
                .await?;
            let Some(last) = entries.last() else {
                break;
            };
            after = last.0;
            for (id, kind, status, title, body) in &entries {
                read += 1;
                if ends_inside_a_tag(body) {
                    found += 1;
                    // A title is whatever someone typed: it is shown as a quoted string, so
                    // that nothing in it is read by the terminal.
                    let shown: String = title.chars().take(SHOWN).collect();
                    // The list goes to standard output, one entry a line, and what is said
                    // about it to standard error.
                    console.line(format!("{id}\t{kind}\t{status}\t{shown:?}"));
                }
            }
        }
        if found == 0 {
            console.success(format!("{read} entries read: no body ends inside a tag."));

            return Ok(0);
        }
        console.error(format!(
            "{found} of {read} entries have a body that ends inside a tag (id, type, status, title above). Open each \
             and save it, or move it to the Trash: until then, what a page prints after such a body is read as part \
             of its last tag."
        ));

        Ok(1)
    }
}

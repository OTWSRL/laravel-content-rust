//! One table for every kind of content, as WordPress has one `posts` table: a row's `type` says
//! whether it is a post or a page.

use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // On MySQL and MariaDB a run that was cut short has left it.
    otwdesign_admin::begin_again(tx, &["content_entries"]).await?;
    tx.schema()
        .create("content_entries", |table| {
            table.id();
            table.string("type").length(20);
            table.string("title");
            // The slug its author asked for. Drafts, entries waiting for review and entries in
            // the Trash may share one.
            table.string("slug").length(200);
            // The slug while the entry is published or scheduled, and nothing otherwise: what
            // the public finds it by. Every database lets any number of rows hold nothing here.
            table.string("public_slug").length(200).nullable();
            // The body is HTML of up to 500,000 characters. A MySQL `TEXT` holds 65,535 bytes; a
            // `MEDIUMTEXT` holds sixteen million.
            table.medium_text("body");
            table.text("excerpt");
            table.string("status").length(20);
            // The status an entry in the Trash had before: it decides who may restore or delete it.
            table.string("trashed_status").length(20).nullable();
            // The application's user who wrote it. No foreign key: the users' table is the
            // application's, and this package doesn't know its name when the table is made.
            table.big_integer("author_id");
            table.big_integer("parent_id").nullable();
            table.integer("menu_order").default(0);
            // When the entry is, or will be, published. It is never empty: until an entry is
            // published, it is the time it was last saved or the later time chosen for it.
            table.timestamp("published_at");
            // The year and month of `published_at` in the application's time zone, as 202612:
            // what the list's "All dates" filter goes by.
            table.integer("month");
            table.timestamps();

            // Two published entries of one type never share a slug, whatever two saves at once
            // decide.
            table.unique(["type", "public_slug"]);
            table.index(["type", "status", "published_at"]);
            table.index(["type", "published_at"]);
            table.index(["parent_id"]);
        })
        .await
}

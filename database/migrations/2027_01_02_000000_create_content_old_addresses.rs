//! The addresses that entries had while they were public, and have no more. Each leads to the entry that had it last, and goes
//! with that entry, whoever deletes it.

use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    crate::begin_again(tx, &["content_old_addresses"]).await?;

    tx.schema()
        .create("content_old_addresses", |table| {
            // The letters that this package makes slugs and keys of. In ASCII the index on them fits every row format MySQL
            // and MariaDB have, and by this collation those two compare letter for letter, as the others do.
            table.charset("ascii");
            table.collation("ascii_bin");
            table.id();
            // The entry's type, and its slug while it was public.
            table.string("type").length(20);
            table.string("slug").length(200);
            // The key of the one it stood under, in a nested type that was added. 0 at the top and in every other type: a unique
            // index takes any number of rows that hold nothing. No key is given twice, so what stood under one that is deleted
            // leads nowhere from then on.
            table.big_integer("place");
            table.foreign_id("entry_id").index();
            table
                .foreign(["entry_id"])
                .references("content_entries", ["id"])
                .cascade_on_delete();
            // Who had it last has it, whatever two saves at once decide.
            table.unique(["type", "place", "slug"]);
        })
        .await
}

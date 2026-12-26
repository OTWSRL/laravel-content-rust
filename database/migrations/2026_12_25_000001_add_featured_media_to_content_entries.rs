//! An entry's featured image: the key of a picture's record in the admin's library, whichever
//! package that library came with. There is no foreign key for that reason, and no index: nothing
//! asks for the entries of a picture.
//!
//! The column takes nothing and says so of every entry there is. Adding it writes no row on any of
//! the four databases, however many there are: see the README, "Upgrading from 0.1".

use laravel::db::{Driver, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep the column as soon as it is made, whether or not the run gets to say that it was. The
    // others undo it with the run.
    let keeps_it = matches!(tx.driver(), Driver::MySql | Driver::MariaDb);
    if keeps_it && tx.schema().has_column("content_entries", "featured_media").await? {
        return Ok(());
    }

    tx.schema()
        .alter("content_entries", |table| {
            table.big_integer("featured_media").nullable();
        })
        .await
}

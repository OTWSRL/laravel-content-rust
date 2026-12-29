/// What the extension of the tests keeps, for each record of each of the four screens.
pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("kept_words", |table| {
            table.string("screen").length(20);
            table.big_integer("record");
            table.string("words");
            table.primary(["screen", "record"]);
        })
        .await
}

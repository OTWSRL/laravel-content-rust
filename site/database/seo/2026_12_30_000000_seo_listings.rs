/// What a search engine is told of a post, where somebody wrote it.
pub async fn migrate(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("seo_listings", |table| {
            table.foreign_id("post_id").primary();
            table.string("title");
            table.string("description");
        })
        .await
}

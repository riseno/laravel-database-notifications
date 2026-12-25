use laravel::db::Transaction;

/// Each organization's members, numbered from 1 in each, as stancl's tenant users are.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("members", |table| {
            table.id();
            table.string("email");
            table.timestamps();
        })
        .await
}

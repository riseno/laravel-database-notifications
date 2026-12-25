use laravel::db::Transaction;

/// Users with `laravel new`'s keys, teams keyed by a UUID and accounts by a handle: notifiables
/// whose keys aren't all integers.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.string("name");
            table.string("email").unique();
            table.string("password");
            table.remember_token();
            table.timestamps();
        })
        .await?;
    tx.schema()
        .create("teams", |table| {
            table.uuid("id").primary();
            table.string("name");
            table.timestamps();
        })
        .await?;
    tx.schema()
        .create("accounts", |table| {
            table.string("id").primary();
        })
        .await
}

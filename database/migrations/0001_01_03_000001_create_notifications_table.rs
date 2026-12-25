use laravel::db::Transaction;

/// PHP Laravel's `notifications` table, with the notifiable's key as text, so a model keyed by an
/// integer, a UUID or a ULID can be notified.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("notifications", |table| {
            table.uuid("id").primary();
            table.string("type");
            table.string("notifiable_type");
            table.string("notifiable_id");
            table.json("data");
            table.timestamp("read_at").nullable();
            table.timestamps();
            // The bell and its unread count, and pruning by age.
            table.index(["notifiable_type", "notifiable_id", "read_at"]);
            table.index("created_at");
        })
        .await
}

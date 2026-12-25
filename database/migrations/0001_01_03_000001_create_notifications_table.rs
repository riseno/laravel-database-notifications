use laravel::db::{Driver, Transaction};

/// PHP Laravel's `notifications` table, with the notifiable's key as text, so a model keyed by an
/// integer, a UUID or a ULID can be notified.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL's default collation finds `Alice`'s and `alicé`'s rows for `alice`, so the notifiable
    // is compared byte for byte...
    let exact = match tx.driver() {
        Driver::MySql => Some("utf8mb4_0900_bin"),
        Driver::MariaDb => Some("utf8mb4_nopad_bin"),
        _ => None,
    };
    tx.schema()
        .create("notifications", |table| {
            table.uuid("id").primary();
            table.string("type");
            for column in ["notifiable_type", "notifiable_id"] {
                let column = table.string(column);
                if let Some(collation) = exact {
                    column.collation(collation);
                }
            }
            table.json("data");
            table.timestamp("read_at").nullable();
            table.timestamps();
            // The bell and its unread count, and pruning by age.
            table.index(["notifiable_type", "notifiable_id", "read_at"]);
            table.index("created_at");
        })
        .await
}

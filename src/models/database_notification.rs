use laravel::db;
use laravel::model::{Model, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::Value;

/// A notification the [`Database`](crate::Database) channel stored: a row of `notifications`.
/// Read a notifiable's with [`notifications`](crate::HasDatabaseNotifications::notifications):
///
/// ```no_run
/// use laravel_database_notifications::HasDatabaseNotifications;
///
/// # async fn example(user: impl HasDatabaseNotifications) -> laravel::Result<()> {
/// for mut notification in user.unread_notifications().get().await? {
///     println!("{}: {}", notification.kind, notification.data);
///     notification.mark_as_read().await?;
/// }
/// # Ok(()) }
/// ```
///
/// Its JSON, in a response, a page of them or the Inertia bell, is what a page shows, without the
/// notifiable's type and key:
///
/// ```json
/// { "id": "0194…", "type": "invoice-paid", "data": { "invoice_id": 42 }, "read_at": null, "created_at": "2027-01-04T09:00:00Z" }
/// ```
///
/// Route model binding finds any notifiable's notification by its id, as in PHP Laravel. Take the
/// id instead, and find it through the signed-in user's
/// [`notifications().find_or_fail(id)`](crate::Notifications::find_or_fail), which is a `404` for
/// anyone else's.
#[model(table = "notifications")]
#[non_exhaustive]
pub struct DatabaseNotification {
    pub id: Uuid,
    /// The message's type, such as `invoice-paid`: the `type` column, and `type` in JSON.
    #[column("type")]
    #[serde(rename = "type")]
    pub kind: String,
    /// The notifiable's morph name, such as `user`. Not in JSON.
    #[serde(skip)]
    pub notifiable_type: String,
    /// The notifiable's key, as text: `42`, or a UUID or ULID. Not in JSON.
    #[serde(skip)]
    pub notifiable_id: String,
    pub data: Value,
    pub read_at: Option<Timestamp>,
    pub created_at: Timestamp,
    /// Not in JSON.
    #[serde(skip)]
    pub updated_at: Timestamp,
}

impl DatabaseNotification {
    /// Whether it's been read.
    #[must_use]
    pub fn is_read(&self) -> bool {
        self.read_at.is_some()
    }

    /// Whether it hasn't been read.
    #[must_use]
    pub fn is_unread(&self) -> bool {
        self.read_at.is_none()
    }

    /// Mark it read now, unless it's read already: the first time it was read stands, whichever
    /// server marked it, and the model then holds the row as stored.
    ///
    /// ```no_run
    /// # async fn example(mut notification: laravel_database_notifications::DatabaseNotification) -> laravel::Result<()> {
    /// notification.mark_as_read().await?;
    /// assert!(notification.is_read());
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// When the database can't be written, and a `404` when the notification is gone.
    pub async fn mark_as_read(&mut self) -> laravel::Result<()> {
        if self.is_read() {
            return Ok(());
        }
        // Only while it's unread, on the database it was read from, so another server's or a
        // fresher copy's time stays...
        let unread = Self::id.eq(self.id) & Self::read_at.is_null();
        let mark = async move {
            Self::query()
                .filter(unread)
                .update()
                .read_at(laravel::now())
                .await
        };
        match self.__connection().name() {
            Some(connection) => db::using_connection(connection, mark).await?,
            None => mark.await?,
        };
        self.refresh().await
    }

    /// Mark it unread again.
    ///
    /// # Errors
    ///
    /// When the database can't be written.
    pub async fn mark_as_unread(&mut self) -> laravel::Result<()> {
        if self.is_read() {
            self.update().read_at(None::<Timestamp>).await?;
        }
        Ok(())
    }
}

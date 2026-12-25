use std::panic::Location;

use laravel::model::create;
use laravel::notification;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{DatabaseNotification, Recipient};

/// The `database` notification channel: a notification sends through it with a `#[via(Database)]`
/// method that returns a [`DatabaseMessage`], and the notifiable says whose row it is with
/// `Receives<Database>` (see [`Recipient`]):
///
/// ```no_run
/// use laravel::notification;
/// use laravel_database_notifications::{Database, DatabaseMessage};
/// use serde_json::json;
/// # use laravel_database_notifications::Recipient;
/// # #[laravel::model::model] pub struct User { pub id: u64 }
/// # impl notification::Receives<Database> for User { fn route(&self) -> Option<Recipient> { None } }
///
/// pub struct InvoicePaid {
///     pub invoice_id: i64,
/// }
///
/// #[notification]
/// impl InvoicePaid {
///     #[via(Database)]
///     fn database(&self, _user: &User) -> DatabaseMessage {
///         DatabaseMessage::new("invoice-paid", json!({ "invoice_id": self.invoice_id }))
///     }
/// }
/// ```
///
/// Each notifiable gets a row of `notifications`, unread. A queued delivery writes it on the
/// worker, where the route says: with the `organization` feature, in the organization's database
/// for a notifiable kept there, and in the central one otherwise.
#[derive(Debug, Clone, Copy)]
pub struct Database;

#[notification::channel(name = "database")]
impl Database {
    async fn send(recipient: Recipient, message: DatabaseMessage) -> laravel::Result<()> {
        recipient
            .within(|| {
                create!(DatabaseNotification {
                    kind: message.kind,
                    notifiable_type: &recipient.notifiable_type,
                    notifiable_id: &recipient.notifiable_id,
                    data: message.data,
                })
            })
            .await
            .map(drop)
    }

    fn check(message: &DatabaseMessage) -> laravel::Result<()> {
        let length = message.kind.chars().count();
        if (1..=255).contains(&length) {
            return Ok(());
        }
        // The channel never sees the notification's type, so the call that built the message
        // says which it is...
        let built = message
            .location
            .map(|location| format!(" at {location}"))
            .unwrap_or_default();
        let got = match length {
            0 => "an empty type".to_owned(),
            _ => format!("a type of {length} characters"),
        };
        Err(laravel::abort_with(
            500,
            format!(
                "The database message built{built} has {got}: give `DatabaseMessage::new` a type of 1 to 255 characters, such as \"invoice-paid\"."
            ),
        ))
    }
}

/// What the [`Database`] channel stores for one notifiable: a type the application's pages tell
/// notifications apart by, such as `invoice-paid`, and the data they show. PHP Laravel's
/// `toDatabase` array and `databaseType` in one.
///
/// ```
/// use laravel_database_notifications::DatabaseMessage;
/// use serde_json::json;
///
/// let message = DatabaseMessage::new("invoice-paid", json!({ "invoice_id": 42, "amount": "$120.00" }));
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseMessage {
    /// The `type` column: a stable name, which a renamed notification struct doesn't change.
    #[serde(rename = "type")]
    pub kind: String,
    /// The `data` column.
    pub data: Value,
    /// Where [`new`](Self::new) was called, for the channel's error.
    #[serde(skip)]
    location: Option<&'static Location<'static>>,
}

impl DatabaseMessage {
    /// A message of type `kind` with `data`. The type is 1 to 255 characters: the channel refuses
    /// any other in the code that sends the notification, before anything is stored, with an
    /// error that names the line that called `new`.
    #[must_use]
    #[track_caller]
    pub fn new(kind: impl Into<String>, data: impl Into<Value>) -> Self {
        Self {
            kind: kind.into(),
            data: data.into(),
            location: Some(Location::caller()),
        }
    }
}

/// Equal with the same type and data, wherever each was built.
impl PartialEq for DatabaseMessage {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.data == other.data
    }
}

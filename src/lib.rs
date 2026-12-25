#![doc = include_str!("../README.md")]

mod channels;
mod console;
#[cfg(feature = "inertia")]
pub mod inertia;
mod models;
mod service_provider;

pub use channels::database::{Database, DatabaseMessage};
pub use channels::recipient::Recipient;
pub use models::database_notification::DatabaseNotification;
pub use models::has_database_notifications::{HasDatabaseNotifications, Notifications};
pub use service_provider::{DatabaseNotificationsServiceProvider, migrations};

/// What most code needs: `use laravel_database_notifications::prelude::*;`.
pub mod prelude {
    pub use crate::{
        Database, DatabaseMessage, DatabaseNotification, DatabaseNotificationsServiceProvider,
        HasDatabaseNotifications, Recipient,
    };
}

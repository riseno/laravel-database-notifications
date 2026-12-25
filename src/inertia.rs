//! The bell's prop for Inertia pages: a notifiable's unread count and newest notifications.

use laravel::inertia::{self, IntoProp, Prop};
use serde_json::{Value, json};

use crate::{DatabaseNotification, HasDatabaseNotifications, Notifications};

/// The bell of `notifiable`, as an Inertia prop: `null` for a guest, else
///
/// ```json
/// { "unread": 3, "items": [{ "id": "..", "type": "invoice-paid", "data": {..}, "read": false, "created_at": ".." }] }
/// ```
///
/// with the 10 newest items unless [`limit`](NotificationsProp::limit) says. Share it from
/// `HandleInertiaRequests::share` for a user on the session guard:
///
/// ```no_run
/// use laravel::inertia::{self, Props, props};
/// use laravel::prelude::*;
/// # use laravel_database_notifications::HasDatabaseNotifications;
/// # #[laravel::model::model] #[derive(laravel::auth::Authenticatable)]
/// # pub struct User { pub id: u64, #[serde(skip)] pub password: laravel::hash::PasswordHash, #[serde(skip)] pub remember_token: Option<laravel::auth::RememberToken> }
/// # impl HasDatabaseNotifications for User {}
///
/// pub struct HandleInertiaRequests;
///
/// impl inertia::Middleware for HandleInertiaRequests {
///     async fn share(&self, request: &Request) -> laravel::Result<Props> {
///         let user: Option<User> = request.user().await?;
///
///         Ok(props! {
///             notifications => laravel_database_notifications::inertia::notifications(user.as_ref()).limit(12),
///         })
///     }
/// }
/// ```
///
/// It's lazy: a partial reload that leaves it out runs no query, and it's read after the handler,
/// so a page that marks notifications read shows the new count. Where the notifications are is
/// settled when it's called, so for a notifiable in each organization's database, whom `share`
/// can't know since it runs before the route's middleware, call it from a route middleware after
/// the organization's, with `inertia::share("notifications", ..)`.
pub fn notifications<N: HasDatabaseNotifications>(notifiable: Option<&N>) -> NotificationsProp {
    NotificationsProp {
        notifications: notifiable.map(HasDatabaseNotifications::notifications),
        limit: 10,
    }
}

/// The bell's prop, which [`notifications`] makes.
#[derive(Debug)]
#[must_use = "the prop is shared when it's given to `props!` or `inertia::share`"]
pub struct NotificationsProp {
    notifications: Option<Notifications>,
    limit: u64,
}

impl NotificationsProp {
    /// The `count` newest items, rather than 10.
    pub fn limit(mut self, count: u64) -> Self {
        self.limit = count;
        self
    }
}

impl IntoProp for NotificationsProp {
    fn into_prop(self) -> Prop {
        inertia::lazy(async move || -> laravel::Result<Value> {
            let Some(notifications) = self.notifications else {
                return Ok(Value::Null);
            };
            let unread = notifications.clone().unread().count().await?;
            let items: Vec<Value> = notifications
                .limit(self.limit)
                .get()
                .await?
                .iter()
                .map(item)
                .collect();
            Ok(json!({ "unread": unread, "items": items }))
        })
    }
}

/// One of the bell's items.
fn item(notification: &DatabaseNotification) -> Value {
    json!({
        "id": notification.id,
        "type": notification.kind,
        "data": notification.data,
        "read": notification.is_read(),
        "created_at": notification.created_at,
    })
}

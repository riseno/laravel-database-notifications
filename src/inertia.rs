//! The bell's prop for Inertia pages: a notifiable's unread count and newest notifications.

use laravel::inertia::{self, IntoProp, Prop};
use serde_json::{Value, json};

use crate::{HasDatabaseNotifications, Notifications};

/// The bell of `notifiable`, as an Inertia prop: `null` for a guest, else
///
/// ```json
/// { "unread": 3, "items": [{ "id": "..", "type": "invoice-paid", "data": {..}, "read_at": null, "created_at": ".." }] }
/// ```
///
/// with the 10 newest items, each a [`DatabaseNotification`](crate::DatabaseNotification)'s JSON,
/// unless [`limit`](NotificationsProp::limit) says. Share it from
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
/// so a page that marks notifications read shows the new count. A member in each organization's
/// database, whom `share` can't know since it runs before the route's middleware, gets theirs from
/// a route middleware behind laravel-organization's `AuthenticateMember`, with
/// `inertia::share("notifications", ..)`, which replaces the prop `share` gave.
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
            let items = notifications.limit(self.limit).get().await?;
            Ok(json!({ "unread": unread, "items": items }))
        })
    }
}

# laravel-database-notifications

Database notifications for [Laravel Rust](https://github.com/laravel/rust-framework): the `database` notification channel, a `notifications` table with read and unread, mark as read, pruning, and an Inertia prop for the bell. A notification lives where its notifiable does: in the application's database, or with the `organization` feature, in each laravel-organization organization's own.

## At a glance

```rust,no_run
# use laravel::notification;
# use laravel::notification::Receives;
# use laravel_database_notifications::prelude::*;
# use serde_json::json;
# #[laravel::model::model] pub struct User { pub id: u64 }
# pub struct InvoicePaid { pub invoice_id: i64 }
# async fn example(providers: &mut laravel::foundation::Providers, user: User, id: laravel::str::Uuid) -> laravel::Result<()> {
// Setup: src/app.rs and src/models/user.rs
providers.add(DatabaseNotificationsServiceProvider::new());  // the notifications table, notifications:prune daily
impl HasDatabaseNotifications for User {}                    // any model, any key
impl Receives<Database> for User {
    fn route(&self) -> Option<Recipient> { Some(Recipient::of(self)) }
}

// A notification's database message, next to its mail and SMS
#[notification]
impl InvoicePaid {
    #[via(Database)]
    fn database(&self, _user: &User) -> DatabaseMessage {
        DatabaseMessage::new("invoice-paid", json!({ "invoice_id": self.invoice_id }))
    }
}
notification::to(&user).queue(InvoicePaid { invoice_id: 42 }).await?;

// The bell
let latest = user.notifications().limit(10).get().await?;      // newest first
let unread = user.unread_notifications().count().await?;
user.notifications().find_or_fail(id).await?.mark_as_read().await?;  // a 404 for anyone else's
user.notifications().mark_all_as_read().await?;
# Ok(()) }
```

Every type, method, column and command is in the [reference](docs/api.md).

## Contents

- [Install](#install)
- [Send to the database](#send-to-the-database)
- [Read a notifiable's notifications](#read-a-notifiables-notifications)
- [Mark them read](#mark-them-read)
- [Show the bell with Inertia](#show-the-bell-with-inertia)
- [Prune old notifications](#prune-old-notifications)
- [Organizations](#organizations)
- [Test your app](#test-your-app)
- [Coming from Laravel PHP](#coming-from-laravel-php)
- [Not supported yet](#not-supported-yet)
- [Testing the crate](#testing-the-crate)

## Install

Requirements: Rust 1.99, `laravel-rust` 0.7.0 with a database driver, and for the `organization` feature, laravel-organization 0.6. For `laravel-rust` 0.5, use laravel-database-notifications 0.1.x.

```toml
[dependencies]
laravel-database-notifications = "0.3"
# laravel-database-notifications = { version = "0.3", features = ["organization", "inertia"] }
```

Register the provider in `src/app.rs`, and run `migrate` for the `notifications` table:

```rust,no_run
use laravel::Application;
use laravel_database_notifications::DatabaseNotificationsServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(DatabaseNotificationsServiceProvider::new());
});
```

- **`organization`:** notifiables in each organization's own database, and central ones kept central from inside an organization. See [Organizations](#organizations).
- **`inertia`:** the bell's prop. See [Show the bell with Inertia](#show-the-bell-with-inertia).

## Send to the database

A notifiable takes database notifications with `HasDatabaseNotifications`, and says they go to it with `Receives<Database>`. Any model with any key works: an `i64` or `u64`, a UUID, a ULID or a string.

```rust,no_run
use laravel::model::model;
use laravel::notification::Receives;
use laravel_database_notifications::{Database, HasDatabaseNotifications, Recipient};

#[model]
pub struct User {
    pub id: u64,
    pub name: String,
}

impl HasDatabaseNotifications for User {}

impl Receives<Database> for User {
    fn route(&self) -> Option<Recipient> {
        Some(Recipient::of(self))
    }
}
```

A notification's `#[via(Database)]` method builds the message: a type, which your pages tell notifications apart by, and the data they show.

```rust,no_run
# use laravel_database_notifications::prelude::*;
# #[laravel::model::model] pub struct User { pub id: u64 }
# impl laravel::notification::Receives<Database> for User { fn route(&self) -> Option<Recipient> { None } }
use laravel::notification;
use laravel_database_notifications::{Database, DatabaseMessage};
use serde_json::json;

pub struct InvoicePaid {
    pub invoice_id: i64,
    pub amount: String,
}

#[notification]
impl InvoicePaid {
    #[via(Database)]
    fn database(&self, _user: &User) -> DatabaseMessage {
        DatabaseMessage::new("invoice-paid", json!({
            "invoice_id": self.invoice_id,
            "amount": self.amount,
        }))
    }
}

# async fn example(user: User) -> laravel::Result<()> {
notification::to(&user)
    .queue(InvoicePaid { invoice_id: 42, amount: "$120.00".into() })
    .await?;
# Ok(()) }
```

- **Each notifiable gets a row,** unread. `send` writes it before it returns, and `queue` from a worker, which retries it as the framework retries any channel.
- **The type is yours to name,** 1 to 255 characters, such as an event key: renaming the struct doesn't change it, as PHP's `databaseType` doesn't. Any other type fails in the code that sends the notification, before anything is stored or queued, with an error that names the line that built the message.
- **`data` is any JSON value.** Keep it to what the bell shows, and ids to load the rest: it's stored as it is, unsealed.
- Without `channels`, a notification goes to every channel it has a method for; with it, add `Database` as you add `Mail`.
- **A row names its notifiable by its morph name and key:** the struct's name in snake case, such as `user`, unless `#[model(morph = "..")]` gives another. Two notifiable models with one name, as `admin::User` and `User`, would share their bells, so give one of them another.

## Read a notifiable's notifications

```rust,no_run
# use laravel_database_notifications::HasDatabaseNotifications;
# async fn example(user: impl HasDatabaseNotifications) -> laravel::Result<()> {
let latest = user.notifications().limit(12).get().await?;  // Vec<DatabaseNotification>, newest first
let unread = user.unread_notifications().count().await?;
let read = user.read_notifications().get().await?;
let page = user.notifications().paginate(20).await?;      // from the request's `page`
let third = user.notifications().page(3).paginate(20).await?; // or a number you have
let newest = user.notifications().first().await?;

for notification in &latest {
    println!("{} {} {}", notification.kind, notification.data, notification.is_unread());
}
# Ok(()) }
```

- `notifications()` is a builder: narrow it with `unread()`, `read()` and `limit(n)`, then await `get`, `first`, `count`, `find`, `find_or_fail` or `paginate`.
- Newest first, by `created_at`, then by id: ids are UUIDv7, so notifications made in the same second keep their order.
- A `DatabaseNotification` has `id`, `kind` (the `type` column, `type` in JSON), `notifiable_type`, `notifiable_id`, `data`, `read_at` and the timestamps.
- **Its JSON is one shape,** in a response, a page from `paginate` and the bell's items, without the notifiable's type and key: `{ "id", "type", "data", "read_at", "created_at" }`.

## Mark them read

A route that takes a notification's id finds it through the signed-in user's notifications, so anyone else's is a `404`:

```rust,no_run
# use laravel::auth::Authenticated;
# use laravel_database_notifications::HasDatabaseNotifications;
# #[laravel::model::model] #[derive(laravel::auth::Authenticatable)]
# pub struct User { pub id: u64, #[serde(skip)] pub password: laravel::hash::PasswordHash, #[serde(skip)] pub remember_token: Option<laravel::auth::RememberToken> }
# impl HasDatabaseNotifications for User {}
use laravel::prelude::*;
use laravel::str::Uuid;

// route.post("/notifications/{id}/read", notifications::read);
pub async fn read(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    user.notifications().find_or_fail(id).await?.mark_as_read().await?;

    Ok(Redirect::back())
}

// route.post("/notifications/read", notifications::read_all);
pub async fn read_all(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    user.notifications().mark_all_as_read().await?;   // how many were unread

    Ok(Redirect::back())
}
```

- `mark_as_read` keeps the first time a notification was read, whichever server or copy of it marks it, and the model then holds the row as stored. `mark_as_unread` clears it.
- `mark_all_as_read` and `delete` act on what the builder has, as `user.read_notifications().delete()`, and return how many rows changed.
- **Don't bind a `DatabaseNotification` from the route,** as `read(notification: DatabaseNotification)`: route model binding finds anyone's notification by its id, as it does in PHP Laravel. Take the id and go through `user.notifications()`.

## Show the bell with Inertia

With the `inertia` feature, `inertia::notifications` is the bell's prop: `null` for a guest, else the unread count and the newest items. Share it from `HandleInertiaRequests` for users on the session guard:

```rust,no_run
# #[cfg(feature = "inertia")]
# mod example {
# use laravel_database_notifications::HasDatabaseNotifications;
# #[laravel::model::model] #[derive(laravel::auth::Authenticatable)]
# pub struct User { pub id: u64, #[serde(skip)] pub password: laravel::hash::PasswordHash, #[serde(skip)] pub remember_token: Option<laravel::auth::RememberToken> }
# impl HasDatabaseNotifications for User {}
use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user: Option<User> = request.user().await?;

        Ok(props! {
            notifications => laravel_database_notifications::inertia::notifications(user.as_ref()).limit(12),
        })
    }
}
# }
```

```json
{ "unread": 3, "items": [{ "id": "0194…", "type": "invoice-paid", "data": { "invoice_id": 42 }, "read_at": null, "created_at": "2027-01-04T09:00:00Z" }] }
```

- **The items are notifications' JSON,** as a page from `paginate` is, so one type covers the bell and the list.
- **It's lazy:** a partial reload that leaves it out runs no query, so poll it alone with `usePoll(30000, { only: ['notifications'] })`, and it's read after the handler, so a page that marks notifications read shows the new count.
- **10 items** unless `limit` says.
- **Members in each organization's database:** `share` runs before the route's middleware, so it knows neither the organization nor a member that laravel-organization's members guard signs in. Share their bell from a route middleware behind `AuthenticateMember`, with `inertia::share`:

```rust,no_run
# #[cfg(all(feature = "inertia", feature = "organization"))]
# mod example {
# use laravel_database_notifications::HasDatabaseNotifications;
# #[laravel::model::model] #[derive(laravel::auth::Authenticatable)]
# pub struct Member { pub id: i64, #[serde(skip)] pub password: laravel::hash::PasswordHash, #[serde(skip)] pub remember_token: Option<laravel::auth::RememberToken> }
# impl HasDatabaseNotifications for Member { const IN_ORGANIZATION_DATABASE: bool = true; }
# #[laravel::model::model] #[derive(laravel::auth::Authenticatable)]
# pub struct User { pub id: i64, #[serde(skip)] pub password: laravel::hash::PasswordHash, #[serde(skip)] pub remember_token: Option<laravel::auth::RememberToken> }
# impl laravel_organization::HasOrganizations for User {}
# async fn login() -> &'static str { "" }
# async fn dashboard() -> &'static str { "" }
use laravel::auth::Authenticated;
use laravel::http::{Next, Response, middleware};
use laravel::inertia;
use laravel::prelude::*;
use laravel_organization::{AuthenticateMember, IdentifyOrganization, OrganizationServiceProvider};

# fn provider() -> OrganizationServiceProvider<User> {
// src/app.rs: members sign in with laravel-organization's members guard
OrganizationServiceProvider::<User>::new().members::<Member>()
# }

# fn routes(route: &mut laravel::routing::Router) {
// src/routes/web.rs
route.middleware(IdentifyOrganization::guests()).group(|route| {
    route.post("/login", login); // MemberAuth<Member>'s attempt
    route
        .middleware((AuthenticateMember, share_member_notifications))
        .group(|route| {
            route.get("/dashboard", dashboard);
        });
});
# }

#[middleware]
pub async fn share_member_notifications(
    Authenticated(member): Authenticated<Member>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    inertia::share("notifications", laravel_database_notifications::inertia::notifications(Some(&member)))?;

    Ok(next.run(request).await)
}
# }
```

- **It replaces what `share` gave:** a later `inertia::share` of a key wins, and the prop it replaces runs no query, as it's lazy. So members see their bell on their pages, and users theirs everywhere else, with one session signed in as both.
- **Only behind `AuthenticateMember`:** before it, as on the organization's login form, asking for the member, as `Authenticated<Member>`, `Option<Authenticated<Member>>` or `Auth<Member>`, is a `500`, since no session guard logs members in. Those pages keep the bell `share` gives: the user's, or `null`.

## Prune old notifications

The provider runs `notifications:prune` every day: it deletes the notifications created more than 90 days ago, read or not, a thousand at a time.

```rust,no_run
# use laravel_database_notifications::DatabaseNotificationsServiceProvider;
# fn example(providers: &mut laravel::foundation::Providers) {
providers.add(DatabaseNotificationsServiceProvider::new().prune_after_days(30));
providers.add(DatabaseNotificationsServiceProvider::new().without_pruning());   // keep them all
# }
```

```shell
laravel notifications:prune             # older than 90 days
laravel notifications:prune --days=7
```

- With the `organization` feature and a database for each organization, it prunes the central database, then each organization's that has the table: one without it keeps no notifiable, so it has nothing to prune. One organization's failure doesn't stop the others: the command names each one that failed, as `Organization 4 (globex): ..` with the database's error, and exits with status 1.
- It runs on one server each day, as laravel-organization's purge does, with a cache store all the servers share, such as `CACHE_STORE=database`. With the `memory` store, each server that runs `schedule:run` runs it, which is harmless: what one deletes, the others don't find.

## Organizations

With the `organization` feature, **a notification lives where its notifiable does.**

- **A notifiable in the central database,** as the users are, has its notifications there. That holds when it's notified from inside an organization, from its requests, its jobs or `execute`, and when its notifications are read there: every call runs in `central(..)`, so a user's bell is the same in every organization.
- **A notifiable in each organization's database,** as members kept there are, says so with `IN_ORGANIZATION_DATABASE`, and its notifications are in the database of the organization it was read in. Add the package's migration to the organizations':

```rust,no_run
# #[cfg(feature = "organization")]
# mod example {
use laravel::model::model;
use laravel_database_notifications::HasDatabaseNotifications;
use laravel_organization::{DatabasePerOrganization, in_organization_database};

#[in_organization_database]
#[model]
pub struct Member {
    pub id: i64,
    pub email: String,
}

impl HasDatabaseNotifications for Member {
    const IN_ORGANIZATION_DATABASE: bool = true;
}

# fn tenant_migrations() -> laravel::db::Migrations { unimplemented!() }
// src/app.rs, with laravel::db::migrations!(fn tenant_migrations = "database/tenant")
pub fn isolation() -> DatabasePerOrganization {
    DatabasePerOrganization::new()
        .migrations(tenant_migrations())
        .migrations(laravel_database_notifications::migrations())
}
# }
```

- **Where it was read:** a member read in Acme, in a request behind `IdentifyOrganization`, a job with `InOrganization` or `acme.execute(..)`, has its notifications in Acme's database. That holds from inside Acme and from outside any organization, as a test or the queue's worker is, so a queued delivery writes there on the worker, and the fake's assertions match wherever they run. The route records the organization, from the connection the member was read from.
- **Another organization's members are out of reach.** Each organization numbers its members from 1, and their notifications are in its database alone, so Globex's member 1 never sees Acme's member 1's, by its id or any other way. A member read in Acme and used while Globex is current is refused there with `NotInOrganizationDatabase`, as laravel-organization refuses a query through a model read in another organization; queued, it's delivered in Acme. A member read from no database, as one deserialized, is refused in every call. Read members in the organization the code runs in; a job carries their keys.
- **A model read from an organization's database without `IN_ORGANIZATION_DATABASE` is refused,** in every call, with an error that says to add it: its notifications would be central, and every organization's member with its key would share them.
- **Both tables are `notifications`.** The package picks each query's database itself, so the table isn't one of laravel-organization's organization tables, and its guard doesn't keep the two names apart.
- **Notifications belong to the notifiable, not to an organization,** as in PHP Laravel: in a shared database, a user's bell shows what they got in every organization. Put the organization in `data` when your pages need to tell them apart.
- **Exports and purges:** a member's notifications aren't in laravel-organization's `export()`, since the table isn't registered with it. `purge()` drops them with the organization's database. In a shared database, it leaves its members' notifications until `notifications:prune` takes them, and central users' notifications sent from inside it are theirs, kept after it.

## Test your app

```rust,no_run
# use laravel::testing::prelude::*;
# use laravel::notification;
# use laravel_database_notifications::prelude::*;
# use serde_json::json;
# #[laravel::model::model] pub struct User { pub id: u64 }
# impl HasDatabaseNotifications for User {}
# impl laravel::notification::Receives<Database> for User { fn route(&self) -> Option<Recipient> { Some(Recipient::of(self)) } }
# pub struct InvoicePaid;
# #[notification] impl InvoicePaid { #[via(Database)] fn database(&self, _: &User) -> DatabaseMessage { DatabaseMessage::new("invoice-paid", json!({ "invoice_id": 42 })) } }
# async fn example(app: Application, user: User) -> laravel::Result<()> {
let notifications = notification::fake();
// ... the code that notifies
notifications.assert_sent_to_where::<InvoicePaid>(&user, |sent| {
    sent.message::<Database>().is_some_and(|message| message.data["invoice_id"] == 42)
});

// Or store them for real, and read them back
app.command("queue:work --stop-when-empty").await.assert_successful();
assert_eq!(user.unread_notifications().count().await?, 1);
# Ok(()) }
```

A member kept in each organization's database is tested the same way. The fake's `assert_sent_to` and `assert_not_sent_to` compare the organization the member was read in, so they hold wherever the test asserts, inside an organization or outside any:

```rust,no_run
# #[cfg(feature = "organization")]
# mod example {
# use laravel::notification;
# use laravel_database_notifications::prelude::*;
# use serde_json::json;
# #[laravel::model::model] pub struct Member { pub id: i64 }
# impl HasDatabaseNotifications for Member { const IN_ORGANIZATION_DATABASE: bool = true; }
# impl laravel::notification::Receives<Database> for Member { fn route(&self) -> Option<Recipient> { Some(Recipient::of(self)) } }
# pub struct AccessApproved;
# #[notification] impl AccessApproved { #[via(Database)] fn database(&self, _: &Member) -> DatabaseMessage { DatabaseMessage::new("access-approved", json!({})) } }
# async fn example(acme: laravel_organization::Organization, globex: laravel_organization::Organization) -> laravel::Result<()> {
let ada = acme.execute(|| Member::find_or_fail(1)).await?;      // read in Acme
let grace = globex.execute(|| Member::find_or_fail(1)).await?;  // Globex's member 1

let notifications = notification::fake();
acme.execute(|| notification::to(&ada).send(AccessApproved)).await?;
notifications.assert_sent_to::<AccessApproved>(&ada);
notifications.assert_not_sent_to::<AccessApproved>(&grace);
# Ok(()) }
# }
```

- **`notification::fake()`** records the message, as built and checked, and stores nothing.
- **Stored for real,** a member's are read back without `execute`: `ada.unread_notifications().count()` reads Acme's database from outside any organization too.
- **Old notifications:** `app.travel(91.days())` before `notifications:prune`.

## Coming from Laravel PHP

| PHP Laravel | Here |
| --- | --- |
| `use Notifiable;` and `routeNotificationForDatabase` | `impl HasDatabaseNotifications for User {}` and `Receives<Database>` |
| `via()` returning `'database'`, `toDatabase()` or `toArray()` | `#[via(Database)] fn database(..) -> DatabaseMessage` |
| `databaseType()` | `DatabaseMessage::new(type, data)` |
| `$user->notifications`, `->unreadNotifications`, `->readNotifications` | `user.notifications()`, `.unread_notifications()`, `.read_notifications()` |
| `$notification->markAsRead()`, `->markAsUnread()`, `->read()`, `->unread()` | `.mark_as_read()`, `.mark_as_unread()`, `.is_read()`, `.is_unread()` |
| `$user->unreadNotifications->markAsRead()` | `user.notifications().mark_all_as_read()` |
| `$user->notifications()->delete()` | `user.notifications().delete()` |
| `make:notifications-table` | The provider's migration |
| A `Prunable` model and `model:prune` | `notifications:prune`, scheduled by the provider |
| stancl's `CentralConnection` on the notification model | Central by default, `IN_ORGANIZATION_DATABASE` for tenant members |

The table is PHP's, but `notifiable_id` is text and `data` is JSON: a data migration from PHP casts them.

## Not supported yet

- Broadcasting a new notification, as PHP's broadcast channel does. Pair the database message with a broadcast event and an Inertia live prop.
- `initialDatabaseReadAtValue`: every notification starts unread.
- A notification's organization in a shared database, as a column: put it in `data`.

## Testing the crate

`cargo test --all-features --features laravel/database-sqlite` runs everything on SQLite. [docs/api.md](docs/api.md#testing-the-crate) says how to run it on PostgreSQL and MySQL, as CI does.

## License

MIT

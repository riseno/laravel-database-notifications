# laravel-database-notifications API reference

Every public item, by type. `N` is any model that implements `HasDatabaseNotifications`. Async calls return `laravel::Result<..>`. IDs are `laravel::str::Uuid`, instants `laravel::time::Timestamp`.

## Setup

| Item | What it does |
| --- | --- |
| `DatabaseNotificationsServiceProvider::new()` | Registers the `notifications` migration, `notifications:prune`, and its daily schedule on one server for notifications older than 90 days |
| `.prune_after_days(days)` | Schedules `notifications:prune --days={days}` daily instead |
| `.without_pruning()` | Leaves `notifications:prune` unscheduled; it can still be run by hand |
| `migrations()` | The package's `laravel::db::Migrations`, for laravel-organization's `DatabasePerOrganization::migrations(..)`, so each organization's database has the table |
| `prelude::*` | `Database`, `DatabaseMessage`, `DatabaseNotification`, `DatabaseNotificationsServiceProvider`, `HasDatabaseNotifications`, `Recipient` |

## `Database`

The notification channel, named `database` in queued jobs. A `#[notification]` impl sends through it with a `#[via(Database)]` method that returns a `DatabaseMessage`, and the notifiable implements `Receives<Database>`, returning a `Recipient`.

| Behaviour | |
| --- | --- |
| `send` | Writes one row for each notifiable before it returns |
| `queue` | One delivery job for each notifiable, on the default connection and queue, as the framework's package channels are. It makes up to three attempts at a failed write |
| Its check | Refuses a message whose type is empty or over 255 characters, with a `500` that names the line that called `DatabaseMessage::new`, what type it got and the fix, in the code that sends or queues the notification, before anything is stored |
| Where the row goes | Where the route says: the default database, or with the `organization` feature, the central one or the route's organization's |

## `DatabaseMessage`

| Item | |
| --- | --- |
| `DatabaseMessage::new(kind, data)` | `kind`: any `Into<String>`, the `type` column. `data`: any `Into<serde_json::Value>`, the `data` column |
| `.kind` | `String`, `type` when serialized |
| `.data` | `serde_json::Value` |

It's `Serialize` and `Deserialize`, as a queued job stores it, and the fake's `sent.message::<Database>()` returns it. `new` records where it was called, for the check's error; two messages with the same type and data are equal wherever each was built.

## `Recipient`

The channel's route: the notifiable's morph name (the struct's name in snake case, or `#[model(morph = "..")]`) and its key as text.

| Item | Returns |
| --- | --- |
| `Recipient::of(&model)` | The recipient that is `model`, from the model alone, so the fake's `*_to` assertions match wherever they run. With the `organization` feature and `IN_ORGANIZATION_DATABASE`, it records the organization the model was read in, from its connection, `organization_{id}`, or the central database for one read there, as in a shared database. A call while another organization is current, or through a model read from no database or another connection, fails with `NotInOrganizationDatabase`. Without `IN_ORGANIZATION_DATABASE`, a model read from another connection than the central one or its own `#[model(connection)]`, as an organization's, fails every call |

## `HasDatabaseNotifications`

A model that receives database notifications, with an empty `impl`. Its key may be any type the framework's models take.

| Item | Returns |
| --- | --- |
| `notifications()` | [`Notifications`](#notifications): all of them, newest first |
| `unread_notifications()` | `notifications().unread()` |
| `read_notifications()` | `notifications().read()` |
| `IN_ORGANIZATION_DATABASE` | `const bool`, with the `organization` feature: `false` by default, so the notifications are in the central database whatever organization is current, and a model read from an organization's database fails every call. `true` for a model in each organization's own database: its notifications are in the database of the organization it was read in |

### `Notifications`

A builder over one notifiable's notifications, newest first: `created_at`, then `id`, descending.

| Method | Returns |
| --- | --- |
| `.unread()` | Only those with no `read_at` |
| `.read()` | Only those with a `read_at` |
| `.limit(n)` | At most `n`, the newest |
| `.page(n)` | Which page `paginate` reads, from 1 (`0` is 1), in place of the request's `page` |
| `.get()` | `Vec<DatabaseNotification>` |
| `.first()` | `Option<DatabaseNotification>`: the newest |
| `.count()` | `u64`, whatever the limit |
| `.find(id)` | `Option<DatabaseNotification>`, if it's one of these |
| `.find_or_fail(id)` | `DatabaseNotification`, or a `404` unless it's one of these: where a route that takes an id starts |
| `.paginate(per_page)` | `laravel::pagination::Paginator<DatabaseNotification>`, page `.page(n)`, else the request's `page` |
| `.mark_all_as_read()` | `u64`: sets `read_at` to now on those that were unread, up to the limit, and counts them |
| `.delete()` | `u64`: deletes them, up to the limit, and counts them |

Each call runs in the notifiable's database: with the `organization` feature, in `central(..)` for a central notifiable, and in its organization's `execute` for one with `IN_ORGANIZATION_DATABASE`, from inside that organization or outside any, failing with `NotInOrganizationDatabase` while another is current.

## `DatabaseNotification`

A `#[model]` of the `notifications` table, `#[non_exhaustive]`.

| Field | Type | |
| --- | --- | --- |
| `id` | `Uuid` | UUIDv7 |
| `kind` | `String` | the `type` column, `type` when serialized |
| `notifiable_type` | `String` | the notifiable's morph name, not in JSON |
| `notifiable_id` | `String` | the notifiable's key as text, not in JSON |
| `data` | `serde_json::Value` | |
| `read_at` | `Option<Timestamp>` | |
| `created_at` | `Timestamp` | |
| `updated_at` | `Timestamp` | not in JSON |

Its JSON, in a response, a `paginate` page and the bell's items, is `{ "id", "type", "data", "read_at", "created_at" }`.

| Method | Returns |
| --- | --- |
| `.is_read()` | `bool` |
| `.is_unread()` | `bool` |
| `.mark_as_read()` | Sets `read_at` to now, unless it's set already, in the database too, where one statement keeps the first time; then reloads the model. A `404` when the row is gone |
| `.mark_as_unread()` | Clears `read_at` |

Its writes go to the database it was read from. Route model binding of it, and `DatabaseNotification::find`, find anyone's notification by its id: go through `notifications().find_or_fail(id)` in a route.

## `inertia` (feature `inertia`)

| Item | Returns |
| --- | --- |
| `inertia::notifications(Option<&N>)` | `NotificationsProp`, for `props!` or `inertia::share`. Where the notifications are is settled when it's called |
| `NotificationsProp::limit(n)` | The `n` newest items, rather than 10 |

The prop is an `inertia::lazy` one: `null` for `None`, else `{ "unread": u64, "items": [..] }`, each item a `DatabaseNotification`'s JSON. A later `inertia::share` of its key replaces it, and it then runs no query.

## `notifications:prune`

| Option | |
| --- | --- |
| `--days N` | Deletes notifications created more than `N` days ago, read or not, 1,000 rows per statement. Default 90 |

It prints `Notifications pruned: N.` on stderr. With the `organization` feature, it prunes the central database, then each organization's own that has the `notifications` table, unless they share the central one. An organization that fails is named on stderr, as `Organization 4 (globex): ` and the database's error, the others are pruned, and the command exits with status 1.

## The table

`notifications`, made by `0001_01_03_000001_create_notifications_table`:

| Column | Type |
| --- | --- |
| `id` | uuid, primary key |
| `type` | string |
| `notifiable_type` | string, `utf8mb4_0900_bin` on MySQL and `utf8mb4_nopad_bin` on MariaDB |
| `notifiable_id` | string, as `notifiable_type` |
| `data` | json |
| `read_at` | timestamp, nullable |
| `created_at`, `updated_at` | timestamps |

Indexes: `(notifiable_type, notifiable_id, read_at)` and `(created_at)`.

## Features

| Feature | Adds |
| --- | --- |
| `organization` | laravel-organization 0.6: `IN_ORGANIZATION_DATABASE`, central calls from inside an organization, and pruning each organization's database |
| `inertia` | `laravel/inertia`: the `inertia` module |

## Testing the crate

The suite runs on SQLite in memory by default, and on the server `TEST_DATABASE_URL` names, where each test takes a copy of that database and, with the `organization` feature, makes its organizations' databases beside it. The user needs permission to create databases, which on PostgreSQL is `CREATEDB`, not a superuser.

```shell
cargo test --features laravel/database-sqlite
cargo test --all-features --features laravel/database-sqlite

docker run -d --name ldn-pg -e POSTGRES_PASSWORD=password -p 127.0.0.1:55641:5432 postgres:16
docker exec ldn-pg psql -U postgres -c "CREATE ROLE ldn LOGIN PASSWORD 'password' CREATEDB" -c "CREATE DATABASE ldn OWNER ldn"
TEST_DATABASE_URL=postgres://ldn:password@127.0.0.1:55641/ldn cargo test --all-features --features laravel/database-postgres --lib --tests

docker run -d --name ldn-mysql -e MYSQL_ROOT_PASSWORD=password -e MYSQL_DATABASE=ldn -p 127.0.0.1:55642:3306 mysql:8.4
TEST_DATABASE_URL=mysql://root:password@127.0.0.1:55642/ldn cargo test --all-features --features laravel/database-mysql --lib --tests
```

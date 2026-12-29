# Changelog

## 0.3.0

Released on 2026-12-29.

`Notifications::page(n)` picks the page `paginate` reads, for code that has the number itself, such as a server function. Without it, `paginate` reads the request's `page` as before. No migrations.

### Upgrading

Set `laravel-database-notifications = "0.3"`.

## 0.2.0

Released on 2026-12-27, for `laravel-rust` 0.7.0 and laravel-organization 0.6.

For `laravel-rust` 0.7.0, skipping 0.6. 0.1.x stays the line for `laravel-rust` 0.5.0. No migrations, and the package's API is unchanged: it built on 0.7.0 as it was.

- Requires `laravel-rust` 0.7.0 and, with the `organization` feature, laravel-organization 0.6.

### Upgrading

Move the application to `laravel-rust` 0.7.0 with its upgrade guide, its 0.6.0 section first, and laravel-organization 0.6, and set `laravel-database-notifications = "0.2"`.

## 0.1.0

Released on 2026-12-25. The first version, for `laravel-rust` 0.5.0 and, with the `organization` feature, laravel-organization 0.5.1, on SQLite, PostgreSQL and MySQL. The [README](README.md) shows each part and [docs/api.md](docs/api.md) lists every item.

- The `database` notification channel: a `#[via(Database)]` method returning `DatabaseMessage::new(type, data)`, sent now or from the queue, with the type checked in the sending code by an error that names the line that built the message.
- The `notifications` table, PHP Laravel's with the notifiable's key as text, for any model and any key.
- `HasDatabaseNotifications`: `notifications()`, `unread_notifications()` and `read_notifications()`, newest first, with `limit`, `get`, `first`, `count`, `find`, `find_or_fail` (a `404` for anyone else's), `paginate`, `mark_all_as_read` and `delete`.
- `DatabaseNotification`: `is_read`, `is_unread`, `mark_as_read`, which keeps the first time it was read whichever server marks it, and `mark_as_unread`. Its JSON is `{ "id", "type", "data", "read_at", "created_at" }`, in a response, a page and the bell.
- `notifications:prune`, scheduled daily on one server for notifications older than 90 days: `prune_after_days(n)` and `without_pruning()` on the provider.
- The `inertia` feature: `inertia::notifications(user)`, a lazy prop with the unread count and the newest notifications.
- The `organization` feature: central notifiables stay central from inside an organization, and a notifiable with `IN_ORGANIZATION_DATABASE` has its notifications in the database of the organization it was read in, from inside it or outside any, so `notification::fake()`'s assertions match wherever they run. It fails closed while another organization is current, with a model read in none, and with a model read from an organization's database that leaves `IN_ORGANIZATION_DATABASE` out. `migrations()` adds the table to each organization's database, and pruning reaches every one that has it, naming each that fails by its id and slug.
- On MySQL and MariaDB, the notifiable's columns compare byte for byte, so a text key matches no key that differs from it in case or accents.

use laravel::db;
use laravel::model::Model;
use laravel::pagination::Paginator;
use laravel::str::Uuid;

use crate::{DatabaseNotification, Recipient};

/// A model that receives database notifications, such as the application's user. Implement it with
/// an empty `impl`, for a model keyed by an integer, a UUID or a ULID, and say that its database
/// notifications go to it with `Receives<Database>`:
///
/// ```no_run
/// use laravel::model::model;
/// use laravel::notification::Receives;
/// use laravel_database_notifications::{Database, HasDatabaseNotifications, Recipient};
///
/// #[model]
/// pub struct User {
///     pub id: u64,
///     pub name: String,
/// }
///
/// impl HasDatabaseNotifications for User {}
///
/// impl Receives<Database> for User {
///     fn route(&self) -> Option<Recipient> {
///         Some(Recipient::of(self))
///     }
/// }
///
/// # async fn example(user: User) -> laravel::Result<()> {
/// let bell = user.notifications().limit(10).get().await?;
/// let unread = user.unread_notifications().count().await?;
/// # Ok(()) }
/// ```
pub trait HasDatabaseNotifications: Model {
    /// Whether the model's notifications are in each laravel-organization organization's own
    /// database, as members kept there are: `false` by default, for a model in the central
    /// database, whose notifications stay central when it's notified from inside an organization.
    ///
    /// With `true`, its notifications are sent and read in the database of the organization it was
    /// read in, with none current too, as on the queue's worker, and fail with
    /// `NotInOrganizationDatabase` while another is current. Add the package's
    /// [`migrations`](crate::migrations) to the organizations' own. A model read from an
    /// organization's database with `false` fails every call, as its central notifications would
    /// be every organization's model with its key's.
    ///
    /// ```no_run
    /// # use laravel::model::model;
    /// # use laravel_database_notifications::HasDatabaseNotifications;
    /// #[laravel_organization::in_organization_database]
    /// #[model]
    /// pub struct Member {
    ///     pub id: i64,
    ///     pub email: String,
    /// }
    ///
    /// impl HasDatabaseNotifications for Member {
    ///     const IN_ORGANIZATION_DATABASE: bool = true;
    /// }
    /// ```
    #[cfg(feature = "organization")]
    const IN_ORGANIZATION_DATABASE: bool = false;

    /// The model's notifications, newest first.
    ///
    /// ```no_run
    /// # use laravel_database_notifications::HasDatabaseNotifications;
    /// # async fn example(user: impl HasDatabaseNotifications) -> laravel::Result<()> {
    /// let latest = user.notifications().limit(10).get().await?;
    /// # Ok(()) }
    /// ```
    fn notifications(&self) -> Notifications {
        Notifications {
            recipient: Recipient::of(self),
            read: None,
            limit: None,
            page: None,
        }
    }

    /// The model's unread notifications, newest first.
    ///
    /// ```no_run
    /// # use laravel_database_notifications::HasDatabaseNotifications;
    /// # async fn example(user: impl HasDatabaseNotifications) -> laravel::Result<()> {
    /// let unread = user.unread_notifications().count().await?;
    /// # Ok(()) }
    /// ```
    fn unread_notifications(&self) -> Notifications {
        self.notifications().unread()
    }

    /// The model's read notifications, newest first.
    fn read_notifications(&self) -> Notifications {
        self.notifications().read()
    }
}

/// A notifiable's notifications, newest first, which
/// [`notifications`](HasDatabaseNotifications::notifications) starts: narrow them, then await a
/// call that reads or changes them. Every call reaches the notifiable's notifications alone, so
/// [`find_or_fail`](Self::find_or_fail) is where a route that takes a notification's id starts.
///
/// ```no_run
/// # use laravel::str::Uuid;
/// # use laravel_database_notifications::HasDatabaseNotifications;
/// # async fn example(user: impl HasDatabaseNotifications, id: Uuid) -> laravel::Result<()> {
/// let mut notification = user.notifications().find_or_fail(id).await?; // a 404 for another's
/// notification.mark_as_read().await?;
///
/// let marked = user.notifications().mark_all_as_read().await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
#[must_use = "notifications are read when `get`, `count` or another call is awaited"]
pub struct Notifications {
    recipient: Recipient,
    read: Option<bool>,
    limit: Option<u64>,
    page: Option<u64>,
}

impl Notifications {
    /// Only the unread ones.
    pub fn unread(mut self) -> Self {
        self.read = Some(false);
        self
    }

    /// Only the read ones.
    pub fn read(mut self) -> Self {
        self.read = Some(true);
        self
    }

    /// At most `count` of them, the newest.
    pub fn limit(mut self, count: u64) -> Self {
        self.limit = Some(count);
        self
    }

    /// Which page [`paginate`](Self::paginate) reads, from 1, in place of the request's `page`:
    /// for code that has the number itself, such as a server function or a job.
    ///
    /// ```no_run
    /// # use laravel_database_notifications::HasDatabaseNotifications;
    /// # async fn example(user: impl HasDatabaseNotifications) -> laravel::Result<()> {
    /// let third = user.notifications().page(3).paginate(20).await?;
    /// # Ok(()) }
    /// ```
    pub fn page(mut self, page: u64) -> Self {
        self.page = Some(page);
        self
    }

    /// The notifications.
    ///
    /// # Errors
    ///
    /// When the database can't be read, and with the `organization` feature,
    /// `NotInOrganizationDatabase` for a notifiable read in another organization than the current
    /// one, or in none.
    pub async fn get(self) -> laravel::Result<Vec<DatabaseNotification>> {
        self.recipient.within(|| self.query().get()).await
    }

    /// The newest of them: `None` for none.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get)'s.
    pub async fn first(self) -> laravel::Result<Option<DatabaseNotification>> {
        Ok(self.limit(1).get().await?.pop())
    }

    /// How many there are, whatever the [`limit`](Self::limit).
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get)'s.
    pub async fn count(self) -> laravel::Result<u64> {
        self.recipient.within(|| self.filtered().count()).await
    }

    /// The notification `id`, if it's one of these.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get)'s.
    pub async fn find(self, id: Uuid) -> laravel::Result<Option<DatabaseNotification>> {
        self.recipient.within(|| self.filtered().find(id)).await
    }

    /// The notification `id`, or a `404` unless it's one of these: where a route that takes a
    /// notification's id starts.
    ///
    /// # Errors
    ///
    /// The `404`, and [`get`](Self::get)'s.
    pub async fn find_or_fail(self, id: Uuid) -> laravel::Result<DatabaseNotification> {
        self.recipient
            .within(|| self.filtered().find_or_fail(id))
            .await
    }

    /// A page of `per_page` of them: the one [`page`](Self::page) names, else the request's `page`
    /// parameter's.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get)'s.
    pub async fn paginate(self, per_page: u64) -> laravel::Result<Paginator<DatabaseNotification>> {
        self.recipient
            .within(|| {
                let paginate = self.ordered().paginate(per_page);
                match self.page {
                    Some(number) => paginate.page(number),
                    None => paginate,
                }
            })
            .await
    }

    /// Mark the unread ones read, now: how many there were. PHP Laravel's
    /// `$user->unreadNotifications->markAsRead()`.
    ///
    /// # Errors
    ///
    /// When the database can't be written, and as [`get`](Self::get)'s.
    pub async fn mark_all_as_read(self) -> laravel::Result<u64> {
        self.recipient
            .within(|| {
                self.query()
                    .filter(DatabaseNotification::read_at.is_null())
                    .update()
                    .read_at(laravel::now())
            })
            .await
    }

    /// Delete them: how many there were.
    ///
    /// # Errors
    ///
    /// When the database can't be written, and as [`get`](Self::get)'s.
    pub async fn delete(self) -> laravel::Result<u64> {
        self.recipient.within(|| self.query().delete()).await
    }

    /// The notifiable's notifications, read or unread as asked.
    fn filtered(&self) -> db::Builder<DatabaseNotification> {
        let notifications = self.recipient.notifications();
        match self.read {
            Some(true) => notifications.filter(DatabaseNotification::read_at.is_not_null()),
            Some(false) => notifications.filter(DatabaseNotification::read_at.is_null()),
            None => notifications,
        }
    }

    /// [`filtered`](Self::filtered), newest first. IDs are UUIDv7, so they order notifications
    /// made in the same second.
    fn ordered(&self) -> db::Builder<DatabaseNotification> {
        self.filtered()
            .latest(DatabaseNotification::created_at)
            .latest(DatabaseNotification::id)
    }

    /// [`ordered`](Self::ordered), up to the limit.
    fn query(&self) -> db::Builder<DatabaseNotification> {
        match self.limit {
            Some(limit) => self.ordered().limit(limit),
            None => self.ordered(),
        }
    }
}

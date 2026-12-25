use laravel::container::Registrar;
use laravel::db::Migrations;
use laravel::foundation::ServiceProvider;

use crate::console::prune::Prune;

laravel::db::migrations!(fn package_migrations = "database/migrations");

/// The package's migration, which creates the `notifications` table. The provider runs it on the
/// central database. With laravel-organization's database for each organization, add it to the
/// organizations' own, for a notifiable kept there:
///
/// ```no_run
/// # #[cfg(feature = "organization")]
/// # fn example(tenant_migrations: laravel::db::Migrations) {
/// let isolation = laravel_organization::DatabasePerOrganization::new()
///     .migrations(tenant_migrations)
///     .migrations(laravel_database_notifications::migrations());
/// # }
/// ```
#[must_use]
pub fn migrations() -> Migrations {
    package_migrations()
}

/// Registers database notifications: the `notifications` table and `notifications:prune`, run
/// daily for notifications older than 90 days unless you say otherwise.
///
/// ```no_run
/// use laravel::Application;
/// use laravel_database_notifications::DatabaseNotificationsServiceProvider;
///
/// let app = Application::configure().with_providers(|providers| {
///     providers.add(DatabaseNotificationsServiceProvider::new());
/// });
/// # let _ = app;
/// ```
#[derive(Clone, Debug)]
pub struct DatabaseNotificationsServiceProvider {
    prune_after_days: Option<u32>,
}

impl Default for DatabaseNotificationsServiceProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl DatabaseNotificationsServiceProvider {
    /// The provider, pruning notifications older than 90 days every day.
    #[must_use]
    pub fn new() -> Self {
        Self {
            prune_after_days: Some(90),
        }
    }

    /// Prune, every day, the notifications created more than `days` days ago, read or not.
    ///
    /// ```
    /// let provider = laravel_database_notifications::DatabaseNotificationsServiceProvider::new()
    ///     .prune_after_days(30);
    /// ```
    #[must_use]
    pub fn prune_after_days(mut self, days: u32) -> Self {
        self.prune_after_days = Some(days);
        self
    }

    /// Keep every notification: `notifications:prune` isn't scheduled, though you may run it.
    ///
    /// ```
    /// let provider = laravel_database_notifications::DatabaseNotificationsServiceProvider::new()
    ///     .without_pruning();
    /// ```
    #[must_use]
    pub fn without_pruning(mut self) -> Self {
        self.prune_after_days = None;
        self
    }
}

impl ServiceProvider for DatabaseNotificationsServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
        app.commands().add::<Prune>();
        if let Some(days) = self.prune_after_days {
            // On one server, with a shared cache store, so many don't each reach every
            // organization's database at midnight...
            app.schedule()
                .command(format!("notifications:prune --days={days}"))
                .daily()
                .on_one_runner();
        }
    }
}

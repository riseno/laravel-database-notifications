//! A test app: users keyed by `u64`, teams keyed by a UUID and, with the `organization` feature,
//! members in each organization's own database, all notified by `InvoicePaid`. Each test borrows
//! a copy of the database, `TEST_DATABASE_URL`'s or SQLite in memory, as `refresh_database` does.

#![allow(dead_code, reason = "each test file uses some of these")]

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::auth::{Authenticatable, RememberToken};
use laravel::foundation::ApplicationBuilder;
use laravel::hash::PasswordHash;
use laravel::model::{self, create, model};
use laravel::notification;
use laravel::notification::Receives;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel_database_notifications::prelude::*;
use serde_json::json;

laravel::db::migrations!(fn migrations = "tests/migrations");
#[cfg(feature = "organization")]
laravel::db::migrations!(fn tenant_migrations = "tests/tenant-migrations");

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: u64,
    pub name: String,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl HasDatabaseNotifications for User {}

impl Receives<Database> for User {
    fn route(&self) -> Option<Recipient> {
        Some(Recipient::of(self))
    }
}

#[cfg(feature = "organization")]
impl laravel_organization::HasOrganizations for User {}

#[model]
pub struct Team {
    pub id: Uuid,
    pub name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl HasDatabaseNotifications for Team {}

impl Receives<Database> for Team {
    fn route(&self) -> Option<Recipient> {
        Some(Recipient::of(self))
    }
}

/// A member in each organization's own database, numbered from 1 there. It derives `Deserialize`,
/// as an application's may, for a member that wasn't read from a database.
#[cfg(feature = "organization")]
#[laravel_organization::in_organization_database]
#[model]
#[derive(serde::Deserialize)]
pub struct Member {
    pub id: i64,
    pub email: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[cfg(feature = "organization")]
impl HasDatabaseNotifications for Member {
    const IN_ORGANIZATION_DATABASE: bool = true;
}

#[cfg(feature = "organization")]
impl Receives<Database> for Member {
    fn route(&self) -> Option<Recipient> {
        Some(Recipient::of(self))
    }
}

pub struct InvoicePaid {
    pub invoice_id: i64,
}

impl InvoicePaid {
    fn message(&self) -> DatabaseMessage {
        DatabaseMessage::new("invoice-paid", json!({ "invoice_id": self.invoice_id }))
    }
}

#[notification]
impl InvoicePaid {
    #[via(Database)]
    fn to_user(&self, _user: &User) -> DatabaseMessage {
        self.message()
    }
}

#[notification]
impl InvoicePaid {
    #[via(Database)]
    fn to_team(&self, _team: &Team) -> DatabaseMessage {
        self.message()
    }
}

#[cfg(feature = "organization")]
#[notification]
impl InvoicePaid {
    #[via(Database)]
    fn to_member(&self, _member: &Member) -> DatabaseMessage {
        self.message()
    }
}

/// A notification whose type the application got wrong.
pub struct Untyped(pub String);

#[notification]
impl Untyped {
    #[via(Database)]
    fn database(&self, _user: &User) -> DatabaseMessage {
        DatabaseMessage::new(self.0.clone(), json!({}))
    }
}

pub fn database_url() -> String {
    std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned())
}

/// The app on a copy of the test database, with the package's provider, and laravel-organization's
/// with a shared database under the `organization` feature.
pub fn app() -> Application {
    configure(DatabaseNotificationsServiceProvider::new()).create()
}

/// [`app`], with the package's provider as `provider`.
pub fn configure(provider: DatabaseNotificationsServiceProvider) -> ApplicationBuilder {
    let builder = base().with_providers(move |providers| {
        providers.add(provider);
    });
    #[cfg(feature = "organization")]
    let builder = builder.with_providers(|providers| {
        providers.add(laravel_organization::OrganizationServiceProvider::<User>::new());
    });
    builder
}

/// The app with a database for each organization, the package's table in each.
#[cfg(feature = "organization")]
pub fn per_organization() -> ApplicationBuilder {
    with_databases_per_organization(base())
}

/// `builder` with a database for each organization, the package's table in each.
#[cfg(feature = "organization")]
pub fn with_databases_per_organization(builder: ApplicationBuilder) -> ApplicationBuilder {
    use laravel_organization::{DatabasePerOrganization, OrganizationServiceProvider};

    let isolation = DatabasePerOrganization::new()
        .migrations(tenant_migrations())
        .migrations(laravel_database_notifications::migrations());
    builder.with_providers(move |providers| {
        providers.add(DatabaseNotificationsServiceProvider::new());
        providers.add(OrganizationServiceProvider::<User>::new().isolation(isolation));
    })
}

/// `n` notifications to `user`, a minute apart, invoice 1 the oldest.
pub async fn notify_many(app: &Application, user: &User, n: i64) {
    for invoice_id in 1..=n {
        notify(user, invoice_id).await;
        app.travel(1.minutes());
    }
}

/// The settings and migrations every app has, with no provider.
pub fn base() -> ApplicationBuilder {
    on(&database_url()).refresh_database()
}

/// [`base`] on the database `url`, which it doesn't refresh, as each server of a cluster is.
pub fn on(url: &str) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("DATABASE_URL", url),
            ("QUEUE_CONNECTION", "database"),
            (
                "APP_KEY",
                "base64:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
            ),
        ])
        .with_migrations(migrations())
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
}

static USERS: AtomicU64 = AtomicU64::new(0);

/// A new user.
pub async fn user(name: &str) -> User {
    let n = USERS.fetch_add(1, Ordering::Relaxed);
    create!(User {
        name,
        email: format!("{}{n}@example.com", name.to_lowercase()),
        password: "password",
    })
    .await
    .unwrap()
}

/// A new team, keyed by a UUID.
pub async fn team(name: &str) -> Team {
    create!(Team { name }).await.unwrap()
}

/// Send `InvoicePaid` with `invoice_id` to `user` now.
pub async fn notify(user: &User, invoice_id: i64) {
    notification::to(user)
        .send(InvoicePaid { invoice_id })
        .await
        .unwrap();
}

/// A new member of `organization`, in its database.
#[cfg(feature = "organization")]
pub async fn member(organization: &laravel_organization::Organization, email: &str) -> Member {
    organization
        .execute(|| create!(Member { email }))
        .await
        .unwrap()
}

/// A new organization, owned by a new user.
#[cfg(feature = "organization")]
pub async fn organization(name: &str) -> laravel_organization::Organization {
    use laravel_organization::{HasOrganizations, Organization};

    let owner = user(&format!("{name} owner")).await;
    create!(Organization {
        name,
        owner_id: owner.user_id(),
    })
    .await
    .unwrap()
}

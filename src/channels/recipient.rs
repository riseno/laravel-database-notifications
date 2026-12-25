use std::future::IntoFuture;

use laravel::db;
use serde::{Deserialize, Serialize};

use crate::{DatabaseNotification, HasDatabaseNotifications};

/// Whose notifications: the [`Database`](crate::Database) channel's route, which a notifiable's
/// `Receives<Database>` returns, and what [`HasDatabaseNotifications::notifications`] reads.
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
/// ```
///
/// It's the model's morph name, such as `user`, and its key as text, as the `notifiable_type` and
/// `notifiable_id` columns keep them. With the `organization` feature, it also says which database
/// the rows are in, from the model alone, so a queued delivery writes where the sending code meant,
/// and `notification::fake()`'s assertions match wherever they run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    pub(crate) notifiable_type: String,
    pub(crate) notifiable_id: String,
    #[cfg(feature = "organization")]
    #[serde(default)]
    database: Place,
}

impl Recipient {
    /// The notifiable `model`. With the `organization` feature, a model whose
    /// [`IN_ORGANIZATION_DATABASE`](HasDatabaseNotifications::IN_ORGANIZATION_DATABASE) is `true`
    /// has its rows in the database of the organization it was read in; and one whose constant is
    /// `false` but was read from an organization's database has none, so every call through it
    /// fails.
    ///
    /// ```no_run
    /// # use laravel_database_notifications::{HasDatabaseNotifications, Recipient};
    /// # fn example(user: &impl HasDatabaseNotifications) {
    /// let recipient = Recipient::of(user);
    /// # }
    /// ```
    #[must_use]
    pub fn of<N: HasDatabaseNotifications>(model: &N) -> Self {
        Self {
            notifiable_type: N::META.morph.to_owned(),
            notifiable_id: N::META.key.get(model).to_string(),
            #[cfg(feature = "organization")]
            database: Place::of(model),
        }
    }

    /// The recipient's notifications, as a query to run [`within`](Self::within) its database.
    pub(crate) fn notifications(&self) -> db::Builder<DatabaseNotification> {
        DatabaseNotification::query().filter(
            DatabaseNotification::notifiable_type.eq(self.notifiable_type.as_str())
                & DatabaseNotification::notifiable_id.eq(self.notifiable_id.as_str()),
        )
    }

    /// Run `work` on the database the recipient's notifications are in.
    #[cfg(feature = "organization")]
    pub(crate) async fn within<T, F>(&self, work: impl FnOnce() -> F) -> laravel::Result<T>
    where
        F: IntoFuture<Output = laravel::Result<T>>,
    {
        use laravel_organization::{Organization, central};

        match &self.database {
            Place::Central => central(work).await,
            Place::Organization { id, read_from } => {
                // Inside an organization, a notifiable read in another is refused, as
                // laravel-organization refuses a query through it; outside any, as on the
                // queue's worker, it's the one it was read in...
                let organization = match Organization::current() {
                    Some(current) => current,
                    None => central(|| Organization::find_or_fail(*id)).await?,
                };
                organization
                    .execute(|| async {
                        if *db::manager().default_connection_name() != **read_from {
                            return Err(not_in_organization_database());
                        }
                        work().await
                    })
                    .await
            }
            Place::NotInOrganizationDatabase => Err(not_in_organization_database()),
            Place::NotCentral { model, read_from } => Err(laravel::Error::msg(format!(
                "`{model}` was read from the connection `{read_from}`, not the central database, so its notifications can't be the central ones, which another organization's `{model}` with its key would share: a model kept in each organization's database says so with `const IN_ORGANIZATION_DATABASE: bool = true`."
            ))),
        }
    }

    #[cfg(not(feature = "organization"))]
    pub(crate) async fn within<T, F>(&self, work: impl FnOnce() -> F) -> laravel::Result<T>
    where
        F: IntoFuture<Output = laravel::Result<T>>,
    {
        work().await
    }
}

/// laravel-organization's refusal of a query on the `notifications` table off the notifiable's
/// organization's database.
#[cfg(feature = "organization")]
fn not_in_organization_database() -> laravel::Error {
    let table = <DatabaseNotification as laravel::model::Model>::META.table;
    laravel_organization::Error::NotInOrganizationDatabase { table }.into()
}

/// The database a recipient's notifications are in, as the model says: never the current
/// organization, which the fake's assertions would see change.
#[cfg(feature = "organization")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Place {
    /// The central one, from inside an organization too.
    #[default]
    Central,
    /// Organization `id`'s, for a notifiable read from its connection, `read_from`.
    Organization { id: i64, read_from: String },
    /// A notifiable in each organization's database, read from none, as one deserialized is, or
    /// from a connection that's no organization's: every call fails closed.
    NotInOrganizationDatabase,
    /// A central notifiable, by its `IN_ORGANIZATION_DATABASE`, read from another connection, as
    /// an organization's: every call fails closed.
    NotCentral { model: String, read_from: String },
}

#[cfg(feature = "organization")]
impl Place {
    fn of<N: HasDatabaseNotifications>(model: &N) -> Self {
        let read_from = model.__connection().name().map(ToOwned::to_owned);
        let central = &laravel::config().database.default;
        if !N::IN_ORGANIZATION_DATABASE {
            return match read_from {
                Some(read_from)
                    if read_from != *central && Some(&*read_from) != N::META.connection =>
                {
                    Self::NotCentral {
                        model: N::META.name.to_owned(),
                        read_from,
                    }
                }
                _ => Self::Central,
            };
        }
        match read_from {
            // A shared database's, which every organization's members are in...
            Some(read_from) if read_from == *central => Self::Central,
            // `DatabasePerOrganization` registers organization `id`'s database as the connection
            // `organization_{id}`: `within` checks it's that organization's...
            Some(read_from) => read_from
                .strip_prefix("organization_")
                .and_then(|id| id.parse().ok())
                .map_or(Self::NotInOrganizationDatabase, |id| Self::Organization {
                    id,
                    read_from,
                }),
            None => Self::NotInOrganizationDatabase,
        }
    }
}

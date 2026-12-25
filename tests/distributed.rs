//! Several servers on one database at once, as production runs them: each `Application` has its own
//! connection pool, container and clock, and the database is all they share. Marking read keeps the
//! first time whichever server wins, counts add up, and pruning deletes each old row once, in every
//! organization's database.

mod common;

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{User, notify, on, user};
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel_database_notifications::prelude::*;

/// Several servers on one database of their own, which goes when the cluster does.
struct Cluster {
    apps: Vec<Application>,
    database: Database,
}

/// Where a cluster's database is, to delete it afterwards, with its organizations' beside it.
enum Database {
    File(String),
    /// The server's URL and the database's name.
    Server(String, String),
}

impl Cluster {
    /// `work` on server `i`, as a request to it would run.
    async fn on<T>(&self, i: usize, work: impl AsyncFnOnce() -> T) -> T {
        self.apps[i].scope(work).await
    }

    /// Each server's result of `work(i)`, all at once.
    async fn race<T: Send + 'static>(
        &self,
        work: impl Fn(usize) -> Pin<Box<dyn Future<Output = T> + Send>>,
    ) -> Vec<T> {
        let tasks: Vec<_> = (0..self.apps.len())
            .map(|i| {
                let (app, job) = (self.apps[i].clone(), work(i));
                tokio::spawn(async move { app.scope(async || job.await).await })
            })
            .collect();
        let mut results = Vec::with_capacity(tasks.len());
        for task in tasks {
            results.push(task.await.expect("a server panicked"));
        }
        results
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        // The organizations' databases too, which the tests number from 1...
        let names = |name: &str| -> Vec<String> {
            let organizations = (1..=5).map(|id| format!("{name}_organization{id}"));
            std::iter::once(name.to_owned())
                .chain(organizations)
                .collect()
        };
        match &self.database {
            Database::File(file) => {
                let file = std::path::Path::new(file);
                let stem = file.file_stem().unwrap().to_string_lossy();
                for name in names(&stem) {
                    for suffix in ["", "-wal", "-shm", ".lock"] {
                        let _ = std::fs::remove_file(
                            file.with_file_name(format!("{name}.sqlite{suffix}")),
                        );
                    }
                }
            }
            // From a runtime of its own, as `Drop` can't await, and the server's own database, as
            // a database can't be dropped from inside it...
            Database::Server(server, name) => {
                let (server, names) = (server.clone(), names(name));
                let dropped = std::thread::spawn(move || {
                    let postgres = server.starts_with("postgres");
                    let maintenance = if postgres { "postgres" } else { "mysql" };
                    let app = Application::configure()
                        .for_testing(env!("CARGO_MANIFEST_DIR"))
                        .with_env("DATABASE_URL", format!("{server}/{maintenance}"))
                        .create();
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a runtime to drop the databases");
                    runtime.block_on(app.scope(async || -> laravel::Result<()> {
                        for name in names {
                            let sql = if postgres {
                                format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)")
                            } else {
                                format!("DROP DATABASE IF EXISTS `{name}`")
                            };
                            db::default_connection()?
                                .query(db::AssertSqlSafe(sql))
                                .statement()
                                .await?;
                        }
                        Ok(())
                    }))
                });
                if let Ok(Err(error)) = dropped.join() {
                    eprintln!("couldn't drop the test databases: {error}");
                }
            }
        }
    }
}

static DATABASES: AtomicU64 = AtomicU64::new(0);

/// `n` servers, each `make` from the URL of a new, migrated database: a SQLite file, or one on
/// `TEST_DATABASE_URL`'s server.
async fn cluster(n: usize, make: impl Fn(&str) -> ApplicationBuilder) -> Cluster {
    let name = format!(
        "ldn_{}_{}",
        std::process::id(),
        DATABASES.fetch_add(1, Ordering::Relaxed)
    );
    let (url, database) = match std::env::var("TEST_DATABASE_URL") {
        Ok(url) => {
            let (server, _) = url.rsplit_once('/').expect("a URL that names a database");
            (
                format!("{server}/{name}"),
                Database::Server(server.to_owned(), name),
            )
        }
        Err(_) => {
            let file = std::env::temp_dir().join(format!("{name}.sqlite"));
            let file = file.to_string_lossy().into_owned();
            (
                format!("sqlite://{file}?mode=rwc&journal_mode=wal&busy_timeout=20000"),
                Database::File(file),
            )
        }
    };
    let apps: Vec<Application> = (0..n)
        .map(|_| make(&url).with_env("DB_MAX_CONNECTIONS", "2").create())
        .collect();
    apps[0]
        .command("migrate:fresh --force")
        .await
        .assert_successful();
    Cluster { apps, database }
}

/// `n` servers with the package's provider, on a shared database.
async fn servers(n: usize) -> Cluster {
    cluster(n, |url| {
        on(url).with_providers(|providers| {
            providers.add(DatabaseNotificationsServiceProvider::new());
        })
    })
    .await
}

/// `taylor`'s one notification, as server `i` reads it.
async fn theirs(cluster: &Cluster, i: usize, taylor: &User) -> DatabaseNotification {
    cluster
        .on(i, async || taylor.notifications().first().await)
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn servers_marking_one_notification_read_keep_the_first_time() {
    let cluster = servers(4).await;
    let taylor = cluster
        .on(0, async || {
            let taylor = user("Taylor").await;
            notify(&taylor, 1).await;
            taylor
        })
        .await;
    // Each server read it unread, and their clocks are a minute apart...
    let start: Timestamp = "2027-01-04T09:00:00Z".parse().unwrap();
    let mut copies = Vec::new();
    for (i, app) in cluster.apps.iter().enumerate() {
        app.travel_to(
            start
                .checked_add(i64::try_from(i).unwrap().minutes())
                .unwrap(),
        );
        copies.push(theirs(&cluster, i, &taylor).await);
    }

    let marked = cluster
        .race(|i| {
            let mut copy = copies[i].clone();
            Box::pin(async move { copy.mark_as_read().await.map(|()| copy.read_at) })
        })
        .await;

    let stored = theirs(&cluster, 0, &taylor).await.read_at;
    assert!(stored.is_some());
    for read_at in marked {
        assert_eq!(
            read_at.unwrap(),
            stored,
            "each server has the time that stands"
        );
    }
    // ...and a later one, still holding its unread copy, doesn't move it.
    cluster.apps[3].travel(1.hours());
    let mut late = copies[3].clone();
    cluster
        .on(3, async || late.mark_as_read().await)
        .await
        .unwrap();
    assert_eq!(theirs(&cluster, 1, &taylor).await.read_at, stored);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn servers_marking_all_read_at_once_count_each_once() {
    let cluster = servers(4).await;
    let (taylor, dana) = cluster
        .on(0, async || {
            let (taylor, dana) = (user("Taylor").await, user("Dana").await);
            for invoice_id in 1..=10 {
                notify(&taylor, invoice_id).await;
            }
            notify(&dana, 11).await;
            (taylor, dana)
        })
        .await;

    let counts = cluster
        .race(|_| {
            let taylor = taylor.clone();
            Box::pin(async move { taylor.notifications().mark_all_as_read().await.unwrap() })
        })
        .await;

    assert_eq!(counts.iter().sum::<u64>(), 10, "{counts:?}");
    cluster
        .on(2, async || {
            assert_eq!(taylor.unread_notifications().count().await.unwrap(), 0);
            assert_eq!(dana.unread_notifications().count().await.unwrap(), 1);
        })
        .await;
}

/// With laravel-organization: each organization's database, made by whichever server creates it.
#[cfg(feature = "organization")]
mod organizations {
    use common::{InvoicePaid, Member, member, organization, with_databases_per_organization};
    use laravel::notification;
    use laravel_organization::Organization;

    use super::*;

    async fn servers(n: usize) -> Cluster {
        cluster(n, |url| with_databases_per_organization(on(url))).await
    }

    /// The notifications in `organization`'s database, of anyone, as server `i` counts them.
    async fn rows(cluster: &Cluster, i: usize, organization: &Organization) -> u64 {
        cluster
            .on(i, async || {
                organization
                    .execute(|| DatabaseNotification::query().count())
                    .await
            })
            .await
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_members_notification_queued_on_one_server_is_written_by_anothers_worker() {
        let cluster = servers(2).await;
        let (acme, globex, ada) = cluster
            .on(0, async || {
                let (acme, globex) = (organization("Acme").await, organization("Globex").await);
                let ada = member(&acme, "ada@acme.test").await;
                member(&globex, "grace@globex.test").await;
                acme.execute(|| notification::to(&ada).queue(InvoicePaid { invoice_id: 7 }))
                    .await
                    .unwrap();
                (acme, globex, ada)
            })
            .await;

        cluster.apps[1]
            .command("queue:work --stop-when-empty")
            .await
            .assert_successful();

        let delivered = cluster
            .on(1, async || acme.execute(|| ada.notifications().get()).await)
            .await
            .unwrap();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].data["invoice_id"], 7);
        assert_eq!(rows(&cluster, 0, &globex).await, 0);
        assert_eq!(
            cluster
                .on(0, async || DatabaseNotification::query().count().await)
                .await
                .unwrap(),
            0,
            "none in the central database"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn servers_pruning_at_once_delete_each_old_row_once_in_every_organization() {
        let cluster = servers(3).await;
        let (acme, globex) = cluster
            .on(0, async || {
                let (acme, globex) = (organization("Acme").await, organization("Globex").await);
                let (ada, grace) = (
                    member(&acme, "ada@acme.test").await,
                    member(&globex, "grace@globex.test").await,
                );
                let taylor = user("Taylor").await;
                for invoice_id in 1..=4 {
                    acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id }))
                        .await
                        .unwrap();
                    globex
                        .execute(|| notification::to(&grace).send(InvoicePaid { invoice_id }))
                        .await
                        .unwrap();
                    notify(&taylor, invoice_id).await;
                }
                (acme, globex)
            })
            .await;
        // 12 old rows, and on Acme a new one...
        for app in &cluster.apps {
            app.travel(91.days());
        }
        cluster
            .on(0, async || {
                let ada = acme.execute(|| Member::find_or_fail(1)).await.unwrap();
                acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 5 }))
                    .await
            })
            .await
            .unwrap();

        let outputs = cluster
            .race(|i| {
                let app = cluster.apps[i].clone();
                Box::pin(async move {
                    let run = app.command("notifications:prune").await;
                    run.assert_successful();
                    run.error_output().to_owned()
                })
            })
            .await;

        let pruned: u64 = outputs
            .iter()
            .map(|output| {
                let count = output.split("pruned: ").nth(1).unwrap();
                count.trim().trim_end_matches('.').parse::<u64>().unwrap()
            })
            .sum();
        assert_eq!(pruned, 12, "{outputs:?}");
        assert_eq!(rows(&cluster, 1, &acme).await, 1);
        assert_eq!(rows(&cluster, 2, &globex).await, 0);
    }
}

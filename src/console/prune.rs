use laravel::console::{Console, clap};
use laravel::time::{Timestamp, ToSpan};

use crate::DatabaseNotification;

/// How many rows one statement deletes, so a large prune doesn't hold a long lock.
const BATCH: u64 = 1_000;

/// Delete the notifications created more than `--days` days ago, read or not. With the
/// `organization` feature and a database for each organization, the central database's and then
/// each organization's that has the table: one organization's failure doesn't stop the others, and
/// the command names it and exits with status 1.
#[derive(clap::Parser)]
#[command(name = "notifications:prune")]
pub(crate) struct Prune {
    /// Delete the notifications created more than this many days ago.
    #[arg(long, default_value_t = 90)]
    days: u32,
}

#[laravel::console::command]
impl Prune {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let before = laravel::now()
            .checked_sub(i64::from(self.days).days())?
            .timestamp();
        let (pruned, failed) = everywhere(before).await?;
        console.info(format!("Notifications pruned: {pruned}."));
        for failure in &failed {
            console.error(failure);
        }
        Ok(u8::from(!failed.is_empty()))
    }
}

/// Prune the default database, the only one without the `organization` feature.
#[cfg(not(feature = "organization"))]
async fn everywhere(before: Timestamp) -> laravel::Result<(u64, Vec<String>)> {
    Ok((prune(before).await?, Vec::new()))
}

/// Prune the central database, then each organization's own that has the table, unless they share
/// the central one: each organization that failed, named with its error.
#[cfg(feature = "organization")]
async fn everywhere(before: Timestamp) -> laravel::Result<(u64, Vec<String>)> {
    use laravel_organization::{Organization, central};

    let mut pruned = central(|| prune(before)).await?;
    let mut failed = Vec::new();
    // ponytail: every organization in memory at once; chunk_by_id when there are many thousands.
    let organizations = central(|| Organization::query().get()).await?;
    let central_name = laravel::config().database.default.clone();
    for organization in organizations {
        let outcome = organization
            .execute(|| async {
                // A shared database is the central one, pruned already.
                if laravel::db::manager().default_connection_name() == central_name {
                    return Ok(None);
                }
                // One that keeps no notifiable has nothing to prune...
                if !laravel::db::default_connection()?
                    .schema()
                    .has_table("notifications")
                    .await?
                {
                    return Ok(Some(0));
                }
                prune(before).await.map(Some)
            })
            .await;
        match outcome {
            Ok(Some(count)) => pruned += count,
            Ok(None) => break,
            Err(error) => failed.push(format!(
                "Organization {} ({}): {error}",
                organization.id, organization.slug
            )),
        }
    }
    Ok((pruned, failed))
}

/// Delete the default connection's notifications made before `before`, a batch at a time.
async fn prune(before: Timestamp) -> laravel::Result<u64> {
    let mut pruned = 0;
    loop {
        let deleted = DatabaseNotification::query()
            .filter(DatabaseNotification::created_at.lt(before))
            .limit(BATCH)
            .delete()
            .await?;
        pruned += deleted;
        if deleted < BATCH {
            return Ok(pruned);
        }
    }
}

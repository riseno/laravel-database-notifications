//! `notifications:prune`: old notifications go, read or not, and the provider schedules it.

mod common;

use common::{app, configure, notify, user};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_database_notifications::prelude::*;

#[laravel::test(app = app)]
async fn notifications_older_than_the_days_go(app: Application) {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;
    taylor.notifications().mark_all_as_read().await.unwrap();
    notify(&taylor, 2).await;
    app.travel(60.days());
    notify(&taylor, 3).await;
    app.travel(31.days());

    app.command("notifications:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Notifications pruned: 2.");
    let left = taylor.notifications().get().await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].data["invoice_id"], 3);
}

#[laravel::test(app = app)]
async fn days_says_how_old(app: Application) {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;
    app.travel(8.days());
    notify(&taylor, 2).await;

    app.command("notifications:prune --days=7")
        .await
        .assert_successful();
    assert_eq!(taylor.notifications().count().await.unwrap(), 1);
}

#[laravel::test(app = app)]
async fn more_than_a_batch_goes(app: Application) {
    let taylor = user("Taylor").await;
    for invoice_id in 0..1_005 {
        notify(&taylor, invoice_id).await;
    }
    app.travel(91.days());

    app.command("notifications:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Notifications pruned: 1005.");
    assert_eq!(taylor.notifications().count().await.unwrap(), 0);
}

#[laravel::test(app = app)]
async fn the_provider_schedules_it_daily_on_one_server(app: Application) {
    let list = app.command("schedule:list --json").await;
    let tasks: Vec<serde_json::Value> =
        serde_json::from_str(list.assert_successful().output()).unwrap();

    let prune = tasks
        .iter()
        .find(|task| {
            task["command"]
                .as_str()
                .unwrap()
                .contains("notifications:prune")
        })
        .unwrap();
    assert!(prune["command"].as_str().unwrap().contains("--days=90"));
    assert_eq!(prune["expression"], "0 0 * * *");
    assert_eq!(prune["on_one_server"], true);
}

fn pruning_after_30_days() -> Application {
    configure(DatabaseNotificationsServiceProvider::new().prune_after_days(30)).create()
}

#[laravel::test(app = pruning_after_30_days)]
async fn prune_after_days_reaches_the_schedule(app: Application) {
    app.command("schedule:list")
        .await
        .assert_output_contains("notifications:prune --days=30");
}

fn keeping_them() -> Application {
    configure(DatabaseNotificationsServiceProvider::new().without_pruning()).create()
}

#[laravel::test(app = keeping_them)]
async fn without_pruning_leaves_it_unscheduled(app: Application) {
    app.command("schedule:list")
        .await
        .assert_output_missing("notifications:prune");
    app.command("notifications:prune").await.assert_successful();
}

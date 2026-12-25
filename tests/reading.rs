//! A notifiable's notifications: newest first, read and unread, marking and deleting them, and
//! nobody else's.

mod common;

use common::{InvoicePaid, app, notify, notify_many, team, user};
use laravel::notification;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_database_notifications::prelude::*;
use serde_json::json;

/// `user`'s notifications' invoice ids, newest first.
async fn invoices(notifications: laravel_database_notifications::Notifications) -> Vec<i64> {
    notifications
        .get()
        .await
        .unwrap()
        .iter()
        .map(|notification| notification.data["invoice_id"].as_i64().unwrap())
        .collect()
}

#[laravel::test(app = app)]
async fn notifications_come_newest_first(app: Application) {
    let taylor = user("Taylor").await;
    notify_many(&app, &taylor, 3).await;

    assert_eq!(invoices(taylor.notifications()).await, [3, 2, 1]);
    assert_eq!(invoices(taylor.notifications().limit(2)).await, [3, 2]);
    let newest = taylor.notifications().first().await.unwrap().unwrap();
    assert_eq!(newest.data, json!({ "invoice_id": 3 }));
}

#[laravel::test(app = app)]
async fn notifications_made_in_the_same_second_keep_their_order() {
    let taylor = user("Taylor").await;
    for invoice_id in 1..=5 {
        notify(&taylor, invoice_id).await;
    }

    assert_eq!(invoices(taylor.notifications()).await, [5, 4, 3, 2, 1]);
}

#[laravel::test(app = app)]
async fn read_and_unread_ones_apart(app: Application) {
    let taylor = user("Taylor").await;
    notify_many(&app, &taylor, 3).await;

    let mut oldest = taylor.notifications().get().await.unwrap().pop().unwrap();
    oldest.mark_as_read().await.unwrap();
    assert!(oldest.is_read());

    assert_eq!(invoices(taylor.unread_notifications()).await, [3, 2]);
    assert_eq!(invoices(taylor.read_notifications()).await, [1]);
    assert_eq!(taylor.unread_notifications().count().await.unwrap(), 2);
    assert_eq!(taylor.notifications().limit(1).count().await.unwrap(), 3);

    oldest.mark_as_unread().await.unwrap();
    assert!(oldest.is_unread());
    assert_eq!(taylor.unread_notifications().count().await.unwrap(), 3);
}

#[laravel::test(app = app)]
async fn marking_read_twice_keeps_the_first_time(app: Application) {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;

    let mut notification = taylor.notifications().first().await.unwrap().unwrap();
    notification.mark_as_read().await.unwrap();
    // As stored: the database keeps microseconds, and `laravel::now()` has nanoseconds on Linux...
    let read_at = taylor
        .notifications()
        .first()
        .await
        .unwrap()
        .unwrap()
        .read_at;
    app.travel(1.hours());
    notification.mark_as_read().await.unwrap();

    let stored = taylor.notifications().first().await.unwrap().unwrap();
    assert!(read_at.is_some());
    assert_eq!(stored.read_at, read_at);
}

#[laravel::test(app = app)]
async fn mark_all_as_read_counts_and_touches_only_its_own() {
    let (taylor, dana) = (user("Taylor").await, user("Dana").await);
    notify(&taylor, 1).await;
    notify(&taylor, 2).await;
    notify(&dana, 3).await;
    let mut first = taylor.notifications().first().await.unwrap().unwrap();
    first.mark_as_read().await.unwrap();

    assert_eq!(taylor.notifications().mark_all_as_read().await.unwrap(), 1);
    assert_eq!(taylor.unread_notifications().count().await.unwrap(), 0);
    assert_eq!(taylor.notifications().mark_all_as_read().await.unwrap(), 0);
    assert_eq!(dana.unread_notifications().count().await.unwrap(), 1);
}

#[laravel::test(app = app)]
async fn another_users_notification_is_out_of_reach() {
    let (taylor, dana) = (user("Taylor").await, user("Dana").await);
    notify(&dana, 1).await;
    let theirs = dana.notifications().first().await.unwrap().unwrap();

    assert!(
        taylor
            .notifications()
            .find(theirs.id)
            .await
            .unwrap()
            .is_none()
    );
    let refused = taylor.notifications().find_or_fail(theirs.id).await;
    assert_eq!(refused.unwrap_err().status(), 404);
    let missing = taylor
        .notifications()
        .find_or_fail(laravel::str::uuid7())
        .await;
    assert_eq!(missing.unwrap_err().status(), 404);

    let mut found = dana.notifications().find_or_fail(theirs.id).await.unwrap();
    found.mark_as_read().await.unwrap();
    assert_eq!(dana.unread_notifications().count().await.unwrap(), 0);
}

#[laravel::test(app = app)]
async fn a_teams_notifications_are_its_own() {
    let taylor = user("Taylor").await;
    let website = team("Website").await;
    notification::to(&website)
        .send(InvoicePaid { invoice_id: 9 })
        .await
        .unwrap();

    assert_eq!(taylor.notifications().count().await.unwrap(), 0);
    assert_eq!(website.notifications().count().await.unwrap(), 1);
}

#[laravel::test(app = app)]
async fn delete_removes_only_its_own() {
    let (taylor, dana) = (user("Taylor").await, user("Dana").await);
    notify(&taylor, 1).await;
    notify(&taylor, 2).await;
    notify(&dana, 3).await;
    let mut first = taylor.notifications().first().await.unwrap().unwrap();
    first.mark_as_read().await.unwrap();

    assert_eq!(taylor.read_notifications().delete().await.unwrap(), 1);
    assert_eq!(taylor.notifications().count().await.unwrap(), 1);
    assert_eq!(taylor.notifications().delete().await.unwrap(), 1);
    assert_eq!(dana.notifications().count().await.unwrap(), 1);
}

#[laravel::test(app = app)]
async fn a_page_of_them(app: Application) {
    let taylor = user("Taylor").await;
    notify_many(&app, &taylor, 3).await;

    let page = taylor.notifications().paginate(2).await.unwrap();
    assert_eq!(page.total(), 3);
    let ids: Vec<i64> = page
        .items()
        .iter()
        .map(|notification| notification.data["invoice_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [3, 2]);
}

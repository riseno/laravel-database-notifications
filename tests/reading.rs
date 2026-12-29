//! A notifiable's notifications: newest first, read and unread, marking and deleting them, and
//! nobody else's.

mod common;

use common::{InvoicePaid, app, notify, notify_many, team, user};
use laravel::model::{create, model};
use laravel::notification;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel_database_notifications::prelude::*;
use serde_json::json;

/// A notifiable keyed by a handle its owner picks.
#[model]
pub struct Account {
    pub id: String,
}

impl HasDatabaseNotifications for Account {}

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
    let read_at = notification.read_at;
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

#[laravel::test(app = app)]
async fn its_json_is_what_a_page_shows() {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;

    let notification = taylor.notifications().first().await.unwrap().unwrap();
    let json = serde_json::to_value(&notification).unwrap();
    let mut keys: Vec<&str> = json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["created_at", "data", "id", "read_at", "type"]);
    assert_eq!(json["type"], "invoice-paid");
    assert_eq!(json["read_at"], serde_json::Value::Null);
}

#[laravel::test(app = app)]
async fn the_read_time_is_the_one_stored(app: Application) {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;
    // A clock with nanoseconds, as Linux's is...
    app.travel_to(
        "2027-01-04T09:00:00.123456789Z"
            .parse::<Timestamp>()
            .unwrap(),
    );

    let mut notification = taylor.notifications().first().await.unwrap().unwrap();
    notification.mark_as_read().await.unwrap();

    let stored = taylor.notifications().first().await.unwrap().unwrap();
    assert_eq!(notification.read_at, stored.read_at);
    assert_eq!(notification.updated_at, stored.updated_at);
}

#[laravel::test(app = app)]
async fn a_stale_copy_keeps_the_first_read_time(app: Application) {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;
    let mut first = taylor.notifications().first().await.unwrap().unwrap();
    let mut stale = first.clone();

    first.mark_as_read().await.unwrap();
    app.travel(1.hours());
    stale.mark_as_read().await.unwrap();

    let stored = taylor.notifications().first().await.unwrap().unwrap();
    assert_eq!(stored.read_at, first.read_at);
    assert_eq!(stale.read_at, first.read_at);
}

#[laravel::test(app = app)]
async fn a_text_key_matches_itself_alone() {
    let alice = create!(Account { id: "alice" }).await.unwrap();
    // As accounts with these handles would be, in a table that tells them apart...
    for handle in ["Alice", "ALICE", "alicé", "alice "] {
        create!(DatabaseNotification {
            kind: "invoice-paid",
            notifiable_type: "account",
            notifiable_id: handle,
            data: json!({}),
        })
        .await
        .unwrap();
    }

    assert_eq!(alice.notifications().count().await.unwrap(), 0);
    assert_eq!(alice.notifications().mark_all_as_read().await.unwrap(), 0);
}

#[laravel::test(app = app)]
async fn a_limited_change_touches_only_its_own(app: Application) {
    let (taylor, dana) = (user("Taylor").await, user("Dana").await);
    notify(&dana, 1).await;
    app.travel(1.minutes());
    notify_many(&app, &taylor, 3).await;

    assert_eq!(
        taylor
            .notifications()
            .limit(2)
            .mark_all_as_read()
            .await
            .unwrap(),
        2
    );
    assert_eq!(invoices(taylor.unread_notifications()).await, [1]);
    assert_eq!(taylor.notifications().limit(2).delete().await.unwrap(), 2);
    assert_eq!(invoices(taylor.notifications()).await, [1]);
    assert_eq!(dana.unread_notifications().count().await.unwrap(), 1);
}

/// `page` picks the page where there's no request's `page` to read, such as in a server function.
#[laravel::test(app = app)]
async fn a_page_is_picked_by_number(app: Application) {
    let (taylor, dana) = (user("Taylor").await, user("Dana").await);
    notify_many(&app, &taylor, 5).await;
    notify(&dana, 9).await;
    let numbers = |page: &laravel::pagination::Paginator<DatabaseNotification>| {
        page.items()
            .iter()
            .map(|notification| notification.data["invoice_id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };

    let first = taylor.notifications().page(1).paginate(2).await.unwrap();
    assert_eq!(numbers(&first), [5, 4]);
    assert_eq!((first.current_page(), first.total()), (1, 5));

    // The last page holds what's left..
    let last = taylor.notifications().page(3).paginate(2).await.unwrap();
    assert_eq!(numbers(&last), [1]);
    assert_eq!((last.current_page(), last.last_page()), (3, 3));
    assert!(!last.has_more_pages());

    // ..past it there's nothing, not even another's, and page 0 is the first.
    let past = taylor.notifications().page(4).paginate(2).await.unwrap();
    assert!(past.items().is_empty());
    assert_eq!((past.current_page(), past.total()), (4, 5));
    let zeroth = taylor.notifications().page(0).paginate(2).await.unwrap();
    assert_eq!(zeroth.current_page(), 1);

    // Read or unread holds on every page.
    let mut newest = taylor.notifications().first().await.unwrap().unwrap();
    newest.mark_as_read().await.unwrap();
    let unread = taylor
        .unread_notifications()
        .page(2)
        .paginate(3)
        .await
        .unwrap();
    assert_eq!(numbers(&unread), [1]);
    assert_eq!(unread.total(), 4);
}

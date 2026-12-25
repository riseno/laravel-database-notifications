//! The `database` channel: a row for each notifiable, sent now or from the queue.

mod common;

use common::{InvoicePaid, Untyped, app, notify, team, user};
use laravel::notification;
use laravel::testing::prelude::*;
use laravel_database_notifications::prelude::*;
use serde_json::json;

#[laravel::test(app = app)]
async fn sending_stores_an_unread_row_for_the_notifiable() {
    let taylor = user("Taylor").await;

    notify(&taylor, 42).await;

    let notifications = taylor.notifications().get().await.unwrap();
    assert_eq!(notifications.len(), 1);
    let notification = &notifications[0];
    assert_eq!(notification.kind, "invoice-paid");
    assert_eq!(notification.notifiable_type, "user");
    assert_eq!(notification.notifiable_id, taylor.id.to_string());
    assert_eq!(notification.data, json!({ "invoice_id": 42 }));
    assert!(notification.is_unread());
}

#[laravel::test(app = app)]
async fn a_queued_notification_is_stored_by_the_worker(app: Application) {
    let taylor = user("Taylor").await;

    notification::to(&taylor)
        .queue(InvoicePaid { invoice_id: 7 })
        .await
        .unwrap();
    assert_eq!(taylor.notifications().count().await.unwrap(), 0);

    app.command("queue:work --stop-when-empty")
        .await
        .assert_successful();
    let notification = taylor.notifications().first().await.unwrap().unwrap();
    assert_eq!(notification.data, json!({ "invoice_id": 7 }));
}

#[laravel::test(app = app)]
async fn each_notifiable_gets_its_own_row_whatever_its_key() {
    let (taylor, dana) = (user("Taylor").await, user("Dana").await);
    let website = team("Website").await;

    notification::to([taylor.clone(), dana.clone()].as_slice())
        .send(InvoicePaid { invoice_id: 1 })
        .await
        .unwrap();
    notification::to(&website)
        .send(InvoicePaid { invoice_id: 2 })
        .await
        .unwrap();

    assert_eq!(taylor.notifications().count().await.unwrap(), 1);
    assert_eq!(dana.notifications().count().await.unwrap(), 1);
    let theirs = website.notifications().first().await.unwrap().unwrap();
    assert_eq!(theirs.notifiable_type, "team");
    assert_eq!(theirs.notifiable_id, website.id.to_string());
    assert_eq!(theirs.data, json!({ "invoice_id": 2 }));
}

#[laravel::test(app = app)]
async fn a_type_that_is_empty_or_too_long_fails_in_the_sending_code() {
    let taylor = user("Taylor").await;

    for (kind, got) in [
        (String::new(), "has an empty type"),
        ("x".repeat(256), "has a type of 256 characters"),
    ] {
        let refused = notification::to(&taylor).queue(Untyped(kind)).await;
        let error = refused.unwrap_err();
        assert_eq!(error.status(), 500);
        // The line that built it, in the notification's `#[via(Database)]` method...
        let error = error.to_string();
        assert!(
            error.starts_with("The database message built at tests/common/mod.rs:"),
            "{error}"
        );
        assert!(
            error.ends_with(&format!(
                "{got}: give `DatabaseMessage::new` a type of 1 to 255 characters, such as \"invoice-paid\"."
            )),
            "{error}"
        );
    }
    notification::to(&taylor)
        .send(Untyped("x".repeat(255)))
        .await
        .unwrap();
    assert_eq!(taylor.notifications().count().await.unwrap(), 1);
}

#[laravel::test(app = app)]
async fn the_fake_records_the_message() {
    let taylor = user("Taylor").await;
    let notifications = notification::fake();

    notify(&taylor, 42).await;

    notifications.assert_sent_to_where::<InvoicePaid>(&taylor, |sent| {
        sent.message::<Database>().is_some_and(|message| {
            message.kind == "invoice-paid" && message.data == json!({ "invoice_id": 42 })
        })
    });
    assert_eq!(taylor.notifications().count().await.unwrap(), 0);
}

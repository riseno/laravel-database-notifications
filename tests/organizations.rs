//! With laravel-organization: central notifiables stay central from inside an organization, and
//! members' notifications are in their organization's own database alone.

#![cfg(feature = "organization")]

mod common;

use common::{InvoicePaid, Member, app, notify, organization, per_organization, user};
use laravel::model::create;
use laravel::notification;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_database_notifications::prelude::*;
use laravel_organization::{Error, Organization};

fn per_organization_app() -> Application {
    per_organization().create()
}

/// A new member of `organization`, in its database.
async fn member(organization: &Organization, email: &str) -> Member {
    organization
        .execute(|| create!(Member { email }))
        .await
        .unwrap()
}

/// How many notifications the default connection has, of anyone.
async fn rows() -> u64 {
    DatabaseNotification::query().count().await.unwrap()
}

#[laravel::test(app = app)]
async fn in_a_shared_database_a_users_notifications_are_theirs_in_every_organization() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let taylor = user("Taylor").await;

    acme.execute(|| async {
        notify(&taylor, 1).await;
        Ok(())
    })
    .await
    .unwrap();

    let seen = globex
        .execute(|| taylor.notifications().count())
        .await
        .unwrap();
    assert_eq!(seen, 1);
    assert_eq!(taylor.notifications().count().await.unwrap(), 1);
}

#[laravel::test(app = app)]
async fn in_a_shared_database_prune_runs_once(app: Application) {
    organization("Acme").await;
    organization("Globex").await;
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;
    app.travel(91.days());

    app.command("notifications:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Notifications pruned: 1.");
}

#[laravel::test(app = per_organization_app)]
async fn a_members_notifications_are_in_its_organizations_database_alone() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    let grace = member(&globex, "grace@globex.test").await;
    assert_eq!(
        ada.id, grace.id,
        "each organization numbers its members from 1"
    );

    acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();

    assert_eq!(
        acme.execute(|| ada.notifications().count()).await.unwrap(),
        1
    );
    assert_eq!(
        globex
            .execute(|| grace.notifications().count())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        globex.execute(|| async { Ok(rows().await) }).await.unwrap(),
        0
    );
    assert_eq!(rows().await, 0, "the central database has none");
}

#[laravel::test(app = per_organization_app)]
async fn a_central_user_notified_inside_an_organization_gets_a_central_row() {
    let acme = organization("Acme").await;
    let taylor = user("Taylor").await;

    acme.execute(|| async {
        notify(&taylor, 1).await;
        // Read from inside, it's still the central row...
        assert_eq!(taylor.notifications().count().await?, 1);
        let mut notification = taylor.notifications().first().await?.unwrap();
        notification.mark_as_read().await?;
        Ok(())
    })
    .await
    .unwrap();

    assert_eq!(rows().await, 1);
    assert_eq!(taylor.read_notifications().count().await.unwrap(), 1);
    assert_eq!(
        acme.execute(|| async { Ok(rows().await) }).await.unwrap(),
        0
    );
}

#[laravel::test(app = per_organization_app)]
async fn a_queued_members_notification_reaches_its_organization_from_the_worker(app: Application) {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    member(&globex, "grace@globex.test").await;

    acme.execute(|| notification::to(&ada).queue(InvoicePaid { invoice_id: 7 }))
        .await
        .unwrap();
    app.command("queue:work --stop-when-empty")
        .await
        .assert_successful();

    let theirs = acme.execute(|| ada.notifications().get()).await.unwrap();
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0].data["invoice_id"], 7);
    assert_eq!(
        globex.execute(|| async { Ok(rows().await) }).await.unwrap(),
        0
    );
    assert_eq!(rows().await, 0);
}

#[laravel::test(app = per_organization_app)]
async fn a_member_with_no_organization_current_fails_closed() {
    let acme = organization("Acme").await;
    let ada = member(&acme, "ada@acme.test").await;

    let read = ada.notifications().count().await;
    assert!(matches!(
        read.unwrap_err().downcast_ref::<Error>(),
        Some(Error::NoCurrentOrganization)
    ));
    let sent = notification::to(&ada)
        .send(InvoicePaid { invoice_id: 1 })
        .await;
    assert!(matches!(
        sent.unwrap_err().downcast_ref::<Error>(),
        Some(Error::NoCurrentOrganization)
    ));
    assert_eq!(
        acme.execute(|| ada.notifications().count()).await.unwrap(),
        0
    );
}

#[laravel::test(app = per_organization_app)]
async fn another_organizations_member_cant_find_or_mark_it() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    let grace = member(&globex, "grace@globex.test").await;
    acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();
    let id = acme
        .execute(|| ada.notifications().first())
        .await
        .unwrap()
        .unwrap()
        .id;

    let found = globex
        .execute(|| grace.notifications().find(id))
        .await
        .unwrap();
    assert!(found.is_none());
    let refused = globex
        .execute(|| grace.notifications().find_or_fail(id))
        .await;
    assert_eq!(refused.unwrap_err().status(), 404);
    let marked = globex
        .execute(|| grace.notifications().mark_all_as_read())
        .await
        .unwrap();
    assert_eq!(marked, 0);
    assert_eq!(
        acme.execute(|| ada.unread_notifications().count())
            .await
            .unwrap(),
        1
    );
}

#[laravel::test(app = per_organization_app)]
async fn prune_reaches_every_organizations_database(app: Application) {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    let grace = member(&globex, "grace@globex.test").await;
    let taylor = user("Taylor").await;
    acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();
    globex
        .execute(|| notification::to(&grace).send(InvoicePaid { invoice_id: 2 }))
        .await
        .unwrap();
    notify(&taylor, 3).await;
    app.travel(91.days());
    acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 4 }))
        .await
        .unwrap();

    app.command("notifications:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Notifications pruned: 3.");
    let left = acme.execute(|| ada.notifications().get()).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].data["invoice_id"], 4);
    assert_eq!(
        globex
            .execute(|| grace.notifications().count())
            .await
            .unwrap(),
        0
    );
    assert_eq!(taylor.notifications().count().await.unwrap(), 0);
}

#[laravel::test(app = per_organization_app)]
async fn a_member_read_in_another_organization_is_refused_there() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    member(&acme, "ada@acme.test").await;
    let grace = member(&globex, "grace@globex.test").await;
    globex
        .execute(|| notification::to(&grace).send(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();
    let ada = acme.execute(|| Member::find_or_fail(1)).await.unwrap();

    // Acme's member 1, carried into Globex, whose member 1 is Grace: neither her bell nor a write
    // to it...
    let read = globex.execute(|| ada.notifications().count()).await;
    assert!(matches!(
        read.unwrap_err().downcast_ref::<Error>(),
        Some(Error::NotInOrganizationDatabase { .. })
    ));
    let sent = globex
        .execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 2 }))
        .await;
    assert!(matches!(
        sent.unwrap_err().downcast_ref::<Error>(),
        Some(Error::NotInOrganizationDatabase { .. })
    ));
    assert_eq!(
        globex
            .execute(|| grace.notifications().count())
            .await
            .unwrap(),
        1
    );
    // In its own organization, it's hers...
    assert_eq!(
        acme.execute(|| ada.notifications().count()).await.unwrap(),
        0
    );
}

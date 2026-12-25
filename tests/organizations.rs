//! With laravel-organization: central notifiables stay central from inside an organization, and
//! members' notifications are in their organization's own database alone.

#![cfg(feature = "organization")]

mod common;

use common::{InvoicePaid, Member, app, member, notify, organization, per_organization, user};
use laravel::model::model;
use laravel::notification;
use laravel::notification::Receives;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_database_notifications::prelude::*;
use laravel_organization::Error;

fn per_organization_app() -> Application {
    per_organization().create()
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

/// The users' table, as a model kept in each organization's database would be in a shared one.
#[model(table = "users")]
pub struct SharedMember {
    pub id: u64,
}

impl HasDatabaseNotifications for SharedMember {
    const IN_ORGANIZATION_DATABASE: bool = true;
}

#[laravel::test(app = app)]
async fn in_a_shared_database_a_members_notifications_are_central() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let taylor = user("Taylor").await;
    let member = acme
        .execute(|| SharedMember::find_or_fail(taylor.id))
        .await
        .unwrap();
    laravel::model::create!(DatabaseNotification {
        kind: "invoice-paid",
        notifiable_type: "shared_member",
        notifiable_id: taylor.id.to_string(),
        data: serde_json::json!({}),
    })
    .await
    .unwrap();

    assert_eq!(member.notifications().count().await.unwrap(), 1);
    assert_eq!(
        globex
            .execute(|| member.notifications().count())
            .await
            .unwrap(),
        1
    );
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
async fn with_no_organization_current_a_members_notifications_are_where_it_was_read() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    let grace = member(&globex, "grace@globex.test").await;

    notification::to(&ada)
        .send(InvoicePaid { invoice_id: 1 })
        .await
        .unwrap();

    assert_eq!(ada.notifications().count().await.unwrap(), 1);
    assert_eq!(grace.notifications().count().await.unwrap(), 0);
    assert_eq!(
        acme.execute(|| async { Ok(rows().await) }).await.unwrap(),
        1
    );
    assert_eq!(rows().await, 0, "the central database has none");
}

#[laravel::test(app = per_organization_app)]
async fn the_fake_matches_a_members_notification_wherever_it_asserts() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    let grace = member(&globex, "grace@globex.test").await;
    let notifications = notification::fake();

    acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();

    // Outside any organization, and in each, it's Ada's, not that of Grace, Globex's member 1...
    let not_ada = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        notifications.assert_not_sent_to::<InvoicePaid>(&ada);
    }));
    assert!(not_ada.is_err(), "Ada was notified");
    notifications
        .assert_sent_to::<InvoicePaid>(&ada)
        .assert_not_sent_to::<InvoicePaid>(&grace);
    for organization in [&acme, &globex] {
        organization
            .execute(|| async {
                notifications
                    .assert_sent_to::<InvoicePaid>(&ada)
                    .assert_not_sent_to::<InvoicePaid>(&grace);
                Ok(())
            })
            .await
            .unwrap();
    }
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

/// `Member`'s table, by a model that leaves out `IN_ORGANIZATION_DATABASE`, as an application's
/// member model may.
#[laravel_organization::in_organization_database]
#[model(table = "members")]
pub struct Forgetful {
    pub id: i64,
    pub email: String,
}

impl HasDatabaseNotifications for Forgetful {}

impl Receives<Database> for Forgetful {
    fn route(&self) -> Option<Recipient> {
        Some(Recipient::of(self))
    }
}

struct Welcome;

#[notification]
impl Welcome {
    #[via(Database)]
    fn database(&self, _member: &Forgetful) -> DatabaseMessage {
        DatabaseMessage::new("welcome", serde_json::json!({}))
    }
}

#[laravel::test(app = per_organization_app)]
async fn a_model_read_in_an_organizations_database_without_the_const_is_refused() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    member(&acme, "ada@acme.test").await;
    member(&globex, "grace@globex.test").await;
    let ada = acme.execute(|| Forgetful::find_or_fail(1)).await.unwrap();
    let grace = globex.execute(|| Forgetful::find_or_fail(1)).await.unwrap();

    // Central notifications of member 1 would be every organization's member 1's...
    let sent = acme.execute(|| notification::to(&ada).send(Welcome)).await;
    let error = sent.unwrap_err().to_string();
    assert!(error.contains("IN_ORGANIZATION_DATABASE"), "{error}");
    let read = globex.execute(|| grace.notifications().count()).await;
    assert!(read.is_err());
    assert_eq!(rows().await, 0);
}

#[laravel::test(app = per_organization_app)]
async fn a_member_that_wasnt_read_from_a_database_is_refused() {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    let grace = member(&globex, "grace@globex.test").await;
    globex
        .execute(|| notification::to(&grace).send(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();
    // As a cache or an application's own payload would carry Acme's member 1...
    let carried: Member = serde_json::from_value(serde_json::to_value(&ada).unwrap()).unwrap();

    let read = globex.execute(|| carried.notifications().count()).await;
    assert!(matches!(
        read.unwrap_err().downcast_ref::<Error>(),
        Some(Error::NotInOrganizationDatabase { .. })
    ));
    let marked = globex
        .execute(|| carried.notifications().mark_all_as_read())
        .await;
    assert!(marked.is_err());
    assert_eq!(
        globex
            .execute(|| grace.unread_notifications().count())
            .await
            .unwrap(),
        1
    );
}

#[laravel::test(app = per_organization_app)]
async fn a_delivery_for_a_purged_organization_reaches_no_other(app: Application) {
    laravel::storage::fake("local").unwrap();
    let acme = organization("Acme").await;
    let ada = member(&acme, "ada@acme.test").await;
    acme.execute(|| notification::to(&ada).queue(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();
    acme.clone().purge().await.unwrap();

    // The next organization takes a new key, so its member 1 isn't Ada...
    let initech = organization("Initech").await;
    assert_ne!(initech.id, acme.id);
    let peter = member(&initech, "peter@initech.test").await;
    app.command("queue:work --stop-when-empty")
        .await
        .assert_successful();
    assert_eq!(
        initech
            .execute(|| peter.notifications().count())
            .await
            .unwrap(),
        0
    );
}

fn row_level_security_app() -> Application {
    common::base()
        .with_providers(|providers| {
            providers.add(DatabaseNotificationsServiceProvider::new());
            providers.add(
                laravel_organization::OrganizationServiceProvider::<common::User>::new()
                    .row_level_security(),
            );
        })
        .create()
}

#[laravel::test(app = row_level_security_app)]
async fn with_row_level_security_a_users_bell_and_prune_still_work(app: Application) {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let taylor = user("Taylor").await;
    acme.execute(|| async {
        notify(&taylor, 1).await;
        Ok(())
    })
    .await
    .unwrap();

    let mut theirs = globex
        .execute(|| taylor.notifications().first())
        .await
        .unwrap()
        .unwrap();
    globex.execute(|| theirs.mark_as_read()).await.unwrap();
    assert_eq!(taylor.read_notifications().count().await.unwrap(), 1);
    app.travel(91.days());
    app.command("notifications:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Notifications pruned: 1.");
}

/// A database for each organization, keeping no notifiable, so none has the table.
fn central_notifiables_app() -> Application {
    common::base()
        .with_providers(|providers| {
            providers.add(DatabaseNotificationsServiceProvider::new());
            providers.add(
                laravel_organization::OrganizationServiceProvider::<common::User>::new()
                    .isolation(laravel_organization::DatabasePerOrganization::new()),
            );
        })
        .create()
}

#[laravel::test(app = central_notifiables_app)]
async fn prune_skips_an_organizations_database_without_the_table(app: Application) {
    organization("Acme").await;
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;
    app.travel(91.days());

    app.command("notifications:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Notifications pruned: 1.");
}

#[laravel::test(app = per_organization_app)]
async fn prune_names_an_organization_that_fails_and_prunes_the_others(app: Application) {
    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = member(&acme, "ada@acme.test").await;
    let taylor = user("Taylor").await;
    notification::to(&ada)
        .send(InvoicePaid { invoice_id: 1 })
        .await
        .unwrap();
    notify(&taylor, 2).await;
    // A table that prune can't delete from...
    globex
        .execute(|| {
            laravel::db::query!("ALTER TABLE notifications RENAME COLUMN created_at TO made_at")
                .statement()
        })
        .await
        .unwrap();
    app.travel(91.days());

    app.command("notifications:prune")
        .await
        .assert_failed()
        .assert_error_output_contains("Notifications pruned: 2.")
        .assert_error_output_contains(&format!("Organization {} (globex): ", globex.id));
    assert_eq!(ada.notifications().count().await.unwrap(), 0);
}

//! The bell's Inertia prop: shared for the signed-in user, lazy, and for a member from a route
//! middleware after the organization's.

#![cfg(feature = "inertia")]

mod common;

use common::{User, configure, notify, notify_many, user};
use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, Props, props};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel_database_notifications::prelude::*;
use serde_json::{Value, json};

struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user: Option<User> = request.user().await?;

        Ok(props! {
            name => "Bells",
            notifications => laravel_database_notifications::inertia::notifications(user.as_ref()).limit(2),
        })
    }
}

async fn dashboard() -> Page {
    inertia::render("Dashboard", ())
}

/// Marks every notification read, then renders: the bell is read after it.
async fn read_all(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    user.notifications().mark_all_as_read().await?;
    Ok(inertia::render("Dashboard", ()))
}

fn inertia_app() -> Application {
    configure(DatabaseNotificationsServiceProvider::new())
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
            });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/dashboard", dashboard);
                route.get("/read-all", read_all);
                #[cfg(feature = "organization")]
                members::routes(route);
            });
        })
        .create()
}

#[laravel::test(app = inertia_app)]
async fn the_bell_has_the_unread_count_and_the_newest_items(app: Application) {
    let taylor = user("Taylor").await;
    notify_many(&app, &taylor, 3).await;
    let mut oldest = taylor.notifications().get().await.unwrap().pop().unwrap();
    oldest.mark_as_read().await.unwrap();

    app.get("/dashboard")
        .header("x-inertia", "true")
        .acting_as(&taylor)
        .await
        .assert_inertia()
        .equals("notifications.unread", 2)
        .has_count("notifications.items", 2)
        .first("notifications.items", |item| {
            item.equals("type", "invoice-paid")
                .equals("data", json!({ "invoice_id": 3 }))
                .equals("read_at", Value::Null)
                .has("id")
                .has("created_at")
        });
}

#[laravel::test(app = inertia_app)]
async fn a_guest_has_no_bell(app: Application) {
    app.get("/dashboard")
        .header("x-inertia", "true")
        .await
        .assert_inertia()
        .equals("notifications", Value::Null);
}

#[laravel::test(app = inertia_app)]
async fn a_partial_reload_reads_it_only_when_asked(app: Application) {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;

    let page = app
        .get("/dashboard")
        .header("x-inertia", "true")
        .acting_as(&taylor)
        .await
        .assert_inertia();
    page.reload_only(&["name"]).await.missing("notifications");
    notify(&taylor, 2).await;
    page.reload_only(&["notifications"])
        .await
        .equals("notifications.unread", 2)
        .missing("name");
}

#[laravel::test(app = inertia_app)]
async fn its_read_after_the_handler(app: Application) {
    let taylor = user("Taylor").await;
    notify(&taylor, 1).await;

    app.get("/read-all")
        .header("x-inertia", "true")
        .acting_as(&taylor)
        .await
        .assert_inertia()
        .equals("notifications.unread", 0)
        .first("notifications.items", |item| {
            item.satisfies("read_at", |read_at: Option<String>| read_at.is_some())
                .etc()
        });
}

/// Members in each organization's database, whom `share` can't know: a route middleware after
/// the organization's shares their bell.
#[cfg(feature = "organization")]
mod members {
    use laravel::http::{Next, Response, middleware};
    use laravel::inertia;
    use laravel::prelude::*;
    use laravel::routing::Router;
    use laravel_organization::IdentifyOrganization;

    use crate::common::Member;

    /// Stands in for a members guard: the member whose key the `x-member` header has, in the
    /// organization's database.
    #[middleware]
    pub async fn share_member_bell(request: Request, next: Next) -> laravel::Result<Response> {
        let id: i64 = request.header("x-member").unwrap_or_default().parse()?;
        let member = Member::find(id).await?;
        inertia::share(
            "notifications",
            laravel_database_notifications::inertia::notifications(member.as_ref()),
        )?;
        Ok(next.run(request).await)
    }

    pub fn routes(route: &mut Router) {
        route
            .middleware((IdentifyOrganization::guests(), share_member_bell))
            .group(|route| {
                route.get("/members/bell", super::dashboard);
            });
    }
}

#[cfg(feature = "organization")]
#[laravel::test(app = members_app)]
async fn a_members_bell_is_its_organizations(app: Application) {
    use common::{InvoicePaid, Member, organization};
    use laravel::model::create;
    use laravel::notification;

    let (acme, globex) = (organization("Acme").await, organization("Globex").await);
    let ada = acme
        .execute(|| {
            create!(Member {
                email: "ada@acme.test"
            })
        })
        .await
        .unwrap();
    globex
        .execute(|| {
            create!(Member {
                email: "grace@globex.test"
            })
        })
        .await
        .unwrap();
    acme.execute(|| notification::to(&ada).send(InvoicePaid { invoice_id: 1 }))
        .await
        .unwrap();
    // A user signed in on the same session, whose bell `share` gives...
    let taylor = user("Taylor").await;
    notify_many(&app, &taylor, 3).await;

    for (slug, unread) in [("acme", 1), ("globex", 0)] {
        app.get("/members/bell")
            .header("x-inertia", "true")
            .header("x-organization", slug)
            .header("x-member", ada.id.to_string())
            .acting_as(&taylor)
            .await
            .assert_inertia()
            .equals("notifications.unread", unread);
    }
}

#[cfg(feature = "organization")]
fn members_app() -> Application {
    common::per_organization()
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
            });
        })
        .with_routing(|routing, _| {
            routing.web(members::routes);
        })
        .create()
}

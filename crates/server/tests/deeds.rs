//! Who did what: only admins read it, only of their organization.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    deeds::{Deed, Done},
    filters::Page,
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, developer, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn told(client: &mut Client, search: &str) -> Vec<(Deed, Option<String>)> {
    let page: Page<Done> = client.get(&format!("/api/deeds?{search}")).await.read();
    page.rows.into_iter().map(|done| (done.deed, done.about)).collect()
}

fn on(deed: Deed, about: &str) -> (Deed, Option<String>) {
    (deed, Some(about.to_owned()))
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_reads_who_did_what(pool: PgPool) {
    let (mut north, north_id) = admin(&pool, "norte", "jefa@norte.test").await;
    let (mut south, _) = admin(&pool, "sur", "jefa@sur.test").await;
    join(&pool, north_id, "sol@norte.test", "supervisor").await;
    let center = north.post("/api/centers", json!({ "code": "N1", "name": "Centro Uno" })).await.read::<Center>().id;
    let change = json!({ "name": "Centro Dos", "is_active": true, "place": {} });
    north.put(&format!("/api/centers/{center}"), change).await.read::<Value>();
    let incident = json!({ "id": Uuid::now_v7(), "center_id": center, "kind": "other", "description": "Se cayó",
                           "is_urgent": false });
    let code: String = north.post("/api/incidents", incident).await.read();
    let steps = format!("/api/incidents/{code}/steps");
    north.post(&steps, json!({ "close": "Ya quedó" })).await.read::<()>();
    // Nothing changed, so nothing is written.
    north.post(&steps, json!({ "urgent": false })).await.fails(StatusCode::CONFLICT, "already_resolved");

    let all = told(&mut north, "").await;
    let last = [
        on(Deed::IncidentClosed, &code),
        on(Deed::IncidentReported, &code),
        on(Deed::CenterChanged, "Centro Dos"),
        on(Deed::CenterCreated, "Centro Uno"),
    ];
    assert_eq!(all[..4], last);
    assert_eq!(told(&mut north, "&area=incidents").await, last[..2]);
    assert_eq!(told(&mut north, "text=centro%20uno").await, last[3..]);
    assert_eq!(told(&mut north, "from=2020-01-01&to=2020-01-02").await, []);
    assert_eq!(told(&mut north, &format!("person={}", Uuid::now_v7())).await, []);
    let first: Page<Done> = north.get("/api/deeds").await.read();
    assert_eq!(told(&mut north, &format!("after={}", first.rows[1].id)).await, all[2..]);
    assert_eq!(first.rows[0].person.as_deref(), Some("Admin"));
    assert_eq!(north.get("/api/deeds/people").await.read::<Vec<(Uuid, String)>>().len(), 2);

    // The other organization does not see it, and the supervisor neither.
    assert!(!told(&mut south, "").await.iter().any(|(deed, _)| *deed == Deed::CenterCreated));
    let mut sol = Client::new(&pool).await;
    sol.login("sol@norte.test", PASSWORD).await.read::<Value>();
    sol.get("/api/deeds").await.fails(StatusCode::FORBIDDEN, "forbidden");
    sol.get("/api/deeds/people").await.fails(StatusCode::FORBIDDEN, "forbidden");

    // What the development team does inside is told too.
    let mut dev = developer(&pool, "dev@taller.test").await;
    dev.post(&format!("/api/developer/organizations/{north_id}/suspend"), json!({})).await.read::<()>();
    dev.post(&format!("/api/developer/organizations/{north_id}/resume"), json!({})).await.read::<()>();
    let page: Page<Done> = north.get("/api/deeds").await.read();
    assert_eq!((page.rows[0].deed, page.rows[0].person.as_ref()), (Deed::OrganizationResumed, None));
    let theirs = [(Deed::OrganizationResumed, None), (Deed::OrganizationSuspended, None)];
    assert_eq!(told(&mut north, "person=none").await, theirs);
}

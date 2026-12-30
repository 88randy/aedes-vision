//! Incidents from the phone and the web, and who can do what with them.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Snapshot},
    filters::Page,
    incidents::{Happened, Incident, IncidentPage, OpenIncidents, OwnState},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, connect, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

fn at(minutes: i64) -> String {
    (OffsetDateTime::now_utc() + Duration::minutes(minutes)).format(&Rfc3339).unwrap()
}

/// Sent by a phone whose clock is one hour ahead.
async fn send(phone: &mut Client, incidents: Value) -> Vec<String> {
    let body = json!({ "sent_at": at(60), "workdays": [], "visits": [], "track": [], "incidents": incidents });
    let report: BatchReport = phone.post("/api/field/sync", body).await.read();
    report.rejected.into_iter().map(|r| r.code).collect()
}

async fn open_ones(client: &mut Client, center: Uuid) -> OpenIncidents {
    client.get(&format!("/api/incidents/open?center_id={center}")).await.read()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_report_from_the_phone_is_solved_and_answered(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let person = field_person(&pool, &mut boss, "norte", center).await;
    let (mut phone, _) = connect(&pool, &mut boss, person, "visits").await;
    let id = Uuid::now_v7();
    let place = json!({ "latitude": 19.0, "longitude": -99.0, "accuracy_m": 8.0 });
    let incident = json!({ "id": id, "kind": "accident", "description": "Me caí", "is_urgent": true, "location": place, "device_time": at(50) });
    let mut wrong = incident.clone();
    wrong["id"] = json!(Uuid::now_v7());
    wrong["description"] = json!(" ");
    assert_eq!(send(&mut phone, json!([incident, wrong])).await, ["invalid_note"]);
    // The same report again, because the answer was lost.
    assert!(send(&mut phone, json!([incident])).await.is_empty());

    let list = open_ones(&mut boss, center).await;
    assert_eq!((list.total, list.people.len()), (1, 1));
    let found = format!("/api/incidents?center_id={center}");
    let seen = &boss.get(&found).await.read::<Page<Incident>>().rows[0];
    assert!((seen.at - (OffsetDateTime::now_utc() - Duration::minutes(10))).abs() < Duration::minutes(1));
    assert_eq!((seen.code.as_str(), seen.reported_by.as_str(), seen.is_urgent), ("I-000001", "Leo", true));

    let steps = "/api/incidents/I-000001/steps";
    for step in [
        json!({ "assign": list.people[0].0 }),
        json!({ "assign": list.people[0].0 }),
        json!({ "urgent": false }),
        json!({ "comment": "Ya fue al doctor" }),
        json!({ "close": "Está bien" }),
    ] {
        boss.post(steps, step).await.read::<()>();
    }
    let solver = list.people[0].0;
    for (filter, expected) in [
        (String::new(), 0),
        ("&closed=true".to_owned(), 1),
        ("&closed=true&text=me%20cai".to_owned(), 1),
        ("&closed=true&text=perro".to_owned(), 0),
        ("&closed=true&kind=accident".to_owned(), 1),
        ("&closed=true&kind=phone".to_owned(), 0),
        ("&closed=true&urgent=true".to_owned(), 0),
        ("&closed=true&assignee=none".to_owned(), 0),
        (format!("&closed=true&assignee={solver}&person={person}"), 1),
        (format!("&closed=true&person={solver}"), 0),
        ("&closed=true&to=2020-01-01".to_owned(), 0),
        (format!("&closed=true&after={id}"), 0),
    ] {
        let page: Page<Incident> = boss.get(&format!("{found}{filter}")).await.read();
        assert_eq!(page.rows.len(), expected, "{filter}");
    }
    boss.post(steps, json!({ "close": "Otra vez" })).await.fails(StatusCode::CONFLICT, "already_resolved");
    let own = phone.get("/api/field/snapshot").await.read::<Snapshot>().incidents;
    assert_eq!((own[0].id, &own[0].state), (id, &OwnState::Closed { reason: "Está bien".into() }));

    boss.post(steps, json!({ "reopen": "Le duele de nuevo" })).await.read::<()>();
    let page: IncidentPage = boss.get("/api/incidents/I-000001").await.read();
    let what: Vec<_> = page.events.into_iter().map(|e| e.what).collect();
    assert_eq!(what.len(), 5);
    assert_eq!(what[1], Happened::Lowered);
    assert_eq!(what[4], Happened::Reopened { note: "Le duele de nuevo".into() });
    assert!(page.incident.closed_at.is_none());
    let own = phone.get("/api/field/snapshot").await.read::<Snapshot>().incidents;
    assert!(matches!(own[0].state, OwnState::Open { assignee: Some(_) }));
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_works_in_the_center_sees_and_solves(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let (mut other, _) = admin(&pool, "sur", "jefa@sur.test").await;
    other.post("/api/centers", json!({ "code": "S1", "name": "S" })).await.read::<Center>();
    let new = |assignee: Option<Uuid>| json!({ "center_id": center, "kind": "other", "description": "Falta luz", "is_urgent": false, "assignee_id": assignee });
    // A supervisor without this center cannot be in charge.
    join(&pool, organization, "sup@norte.test", "supervisor").await;
    let stranger: Uuid = sqlx::query_scalar(
        "select m.id from membership m join app_user u on u.id = m.user_id where u.email = 'sup@norte.test'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let refused = boss.post("/api/incidents", new(Some(stranger))).await;
    refused.fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_person");
    assert!(open_ones(&mut boss, center).await.total == 0);
    let code: String = boss.post("/api/incidents", new(None)).await.read();

    let page = format!("/api/incidents/{code}");
    other.get(&page).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.post(&format!("{page}/steps"), json!({ "comment": "Hola" })).await.fails(StatusCode::NOT_FOUND, "not_found");
    let mut supervisor = Client::new(&pool).await;
    supervisor.login("sup@norte.test", PASSWORD).await;
    assert_ne!(supervisor.get(&page).await.status, StatusCode::OK);
    let list = format!("/api/incidents?center_id={center}");
    assert_ne!(supervisor.get(&list).await.status, StatusCode::OK);
}

//! The notices of the web and the announcements of the development team: who receives them and who can write.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Snapshot},
    notices::{Announcement, IncidentNews, News, Notice},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, connect, developer, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

const ANNOUNCEMENTS: &str = "/api/developer/announcements";

fn now() -> String {
    OffsetDateTime::now_utc().format(&Rfc3339).unwrap()
}

async fn notices(client: &mut Client) -> Vec<Notice> {
    client.get("/api/notices").await.read()
}

/// What each one says, and whether it is new.
async fn told(client: &mut Client) -> Vec<(String, bool)> {
    let text = |notice: Notice| match notice.what {
        News::Announced { body } => (body, notice.is_new),
        News::Incident { text, step, .. } => (format!("{step:?}: {text}"), notice.is_new),
        News::Heat { center, highest, .. } => (format!("heat in {center}: {highest}"), notice.is_new),
    };
    notices(client).await.into_iter().map(text).collect()
}

fn new(text: &str) -> (String, bool) {
    (text.to_owned(), true)
}

async fn inbox(phone: &mut Client) -> Vec<(String, Option<String>, bool)> {
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    snapshot.messages.into_iter().map(|m| (m.body, m.sent_by, m.is_seen)).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_announcement_reaches_one_organization_or_everyone(pool: PgPool) {
    let (mut north, north_id) = admin(&pool, "norte", "jefa@norte.test").await;
    let (mut south, _) = admin(&pool, "sur", "jefa@sur.test").await;
    let center = north.post("/api/centers", json!({ "code": "N1", "name": "Norte" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut north, "norte", center).await;
    let (mut phone, _) = connect(&pool, &mut north, leo, "visits").await;
    let mut dev = developer(&pool, "dev@taller.test").await;

    let id = Uuid::now_v7();
    let everyone = json!({ "id": id, "client_id": null, "body": " Hoy se actualiza a las 20:00 " });
    dev.post(ANNOUNCEMENTS, everyone.clone()).await.read::<()>();
    // Sent again after losing the answer.
    dev.post(ANNOUNCEMENTS, everyone.clone()).await.read::<()>();
    let one = json!({ "id": Uuid::now_v7(), "client_id": north_id, "body": "Solo para Norte" });
    dev.post(ANNOUNCEMENTS, one.clone()).await.read::<()>();
    for (body, status, code) in [
        (json!({ "id": Uuid::now_v7(), "client_id": null, "body": " a " }), 422, "invalid_message"),
        (json!({ "id": Uuid::now_v7(), "client_id": Uuid::now_v7(), "body": "Hola" }), 404, "not_found"),
    ] {
        dev.post(ANNOUNCEMENTS, body).await.fails(StatusCode::from_u16(status).unwrap(), code);
    }

    assert_eq!(told(&mut north).await, [new("Solo para Norte"), new("Hoy se actualiza a las 20:00")]);
    assert_eq!(told(&mut south).await, [new("Hoy se actualiza a las 20:00")]);
    assert_eq!(
        inbox(&mut phone).await,
        [("Solo para Norte".into(), None, false), ("Hoy se actualiza a las 20:00".into(), None, false)]
    );

    // Opening the notices counts on the web, and the button on the phone.
    let newest = notices(&mut north).await[0].at.format(&Rfc3339).unwrap();
    north.post("/api/notices/seen", json!({ "until": newest })).await.read::<()>();
    assert!(told(&mut north).await.iter().all(|(_, is_new)| !is_new));
    let seen = json!([{ "id": Uuid::now_v7(), "message_id": id, "device_time": now() }]);
    let batch = json!({ "sent_at": now(), "workdays": [], "visits": [], "track": [], "seen": seen });
    assert!(phone.post("/api/field/sync", batch.clone()).await.read::<BatchReport>().rejected.is_empty());
    assert!(phone.post("/api/field/sync", batch).await.read::<BatchReport>().rejected.is_empty());
    assert!(inbox(&mut phone).await[1].2);
    let sent: Vec<Announcement> = dev.get(ANNOUNCEMENTS).await.read();
    let counts: Vec<_> = sent.iter().map(|a| (a.client_name.as_deref(), a.people, a.seen)).collect();
    assert_eq!(counts, [(Some("norte"), 2, 1), (None, 3, 2)]);

    dev.post(&format!("{ANNOUNCEMENTS}/{id}/void"), json!({})).await.read::<()>();
    assert!(told(&mut south).await.is_empty() && inbox(&mut phone).await.len() == 1);
    assert!(dev.get(ANNOUNCEMENTS).await.read::<Vec<Announcement>>()[1].voided_at.is_some());

    // Each organization knows what was told only to it, once, and nothing about the ones for everybody.
    dev.post(ANNOUNCEMENTS, one.clone()).await.read::<()>();
    for _ in 0..2 {
        dev.post(&format!("{ANNOUNCEMENTS}/{}/void", one["id"].as_str().unwrap()), json!({})).await.read::<()>();
    }
    let done: Vec<(Uuid, String)> = sqlx::query_as(
        "select organization_id, action from audit_event where action like 'message_%' order by created_at, action",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(done, [(north_id, "message_sent".to_owned()), (north_id, "message_voided".to_owned())]);

    // Nobody else writes to everyone.
    north.post(ANNOUNCEMENTS, everyone).await.fails(StatusCode::FORBIDDEN, "forbidden");
    north.get(ANNOUNCEMENTS).await.fails(StatusCode::FORBIDDEN, "forbidden");
    north.post(&format!("{ANNOUNCEMENTS}/{id}/void"), json!({})).await.fails(StatusCode::FORBIDDEN, "forbidden");
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_solves_incidents_hears_about_them(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    // Both work in C1.
    join(&pool, organization, "luz@norte.test", "supervisor").await;
    join(&pool, organization, "lab@norte.test", "lab").await;
    let centers: Vec<Center> = boss.get("/api/centers").await.read();
    let far = boss.post("/api/centers", json!({ "code": "Z1", "name": "Lejos" })).await.read::<Center>().id;
    let (mut luz, mut lab) = (Client::new(&pool).await, Client::new(&pool).await);
    luz.login("luz@norte.test", PASSWORD).await;
    lab.login("lab@norte.test", PASSWORD).await;
    let near = centers[0].id;
    let report = |center: Uuid, text: &str| -> Value {
        json!({ "center_id": center, "kind": "other", "description": text, "is_urgent": false, "assignee_id": null })
    };
    let code: String = boss.post("/api/incidents", report(near, "Se cayó la barda")).await.read();
    boss.post("/api/incidents", report(far, "Muy lejos")).await.read::<String>();
    assert_eq!(told(&mut luz).await, [new("Reported: Se cayó la barda")]);
    // Nobody is told what they did themselves, nor what they cannot open.
    assert!(told(&mut boss).await.is_empty() && told(&mut lab).await.is_empty());

    let who: Uuid = sqlx::query_scalar(
        "select m.id from membership m join app_user u on u.id = m.user_id where u.email = 'luz@norte.test'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let path = format!("/api/incidents/{code}/steps");
    boss.post(&path, json!({ "assign": who })).await.read::<()>();
    boss.post(&path, json!({ "comment": "Lleva cinta" })).await.read::<()>();
    let theirs = notices(&mut luz).await;
    assert_eq!(theirs.len(), 2, "being in charge replaces the first notice");
    assert_eq!(told(&mut luz).await, [new("Commented: Lleva cinta"), new("Assigned: Se cayó la barda")]);
    let News::Incident { code: linked, step, .. } = &theirs[1].what else { panic!("not an incident") };
    assert_eq!((linked, *step), (&code, IncidentNews::Assigned));

    luz.post(&path, json!({ "close": "Ya quedó" })).await.read::<()>();
    assert_eq!(told(&mut boss).await, [new("Closed: Ya quedó")]);
    // One that arrives while the list is open stays new.
    let first = theirs[1].at.format(&Rfc3339).unwrap();
    luz.post("/api/notices/seen", json!({ "until": first })).await.read::<()>();
    let are_new: Vec<_> = notices(&mut luz).await.iter().map(|n| n.is_new).collect();
    assert_eq!(are_new, [true, false]);
}

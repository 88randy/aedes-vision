//! Messages to the phones: who receives them, who read them and who can see that.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Snapshot},
    filters::Page,
    messages::{Audience, Message, MessagePage, Reachable},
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

fn message(audience: Value, body: &str) -> Value {
    json!({ "id": Uuid::now_v7(), "audience": audience, "body": body })
}

async fn see(phone: &mut Client, message: Uuid, device_time: &str) -> usize {
    let seen = json!([{ "id": Uuid::now_v7(), "message_id": message, "device_time": device_time }]);
    let body = json!({ "sent_at": at(0), "workdays": [], "visits": [], "track": [], "seen": seen });
    phone.post("/api/field/sync", body).await.read::<BatchReport>().rejected.len()
}

async fn inbox(phone: &mut Client) -> Vec<(String, bool)> {
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    snapshot.messages.into_iter().map(|m| (m.body, m.is_seen)).collect()
}

async fn bodies(client: &mut Client, query: &str) -> Vec<String> {
    let page: Page<Message> = client.get(&format!("/api/messages?{query}")).await.read();
    page.rows.into_iter().map(|m| m.body).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_message_reaches_the_phone_and_tells_who_read_it(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let north = boss.post("/api/centers", json!({ "code": "N1", "name": "Norte" })).await.read::<Center>().id;
    let empty = boss.post("/api/centers", json!({ "code": "S1", "name": "Sur" })).await.read::<Center>().id;
    let everyone = json!({ "to": "everyone" });
    boss.post("/api/messages", message(everyone.clone(), "Hola a todos"))
        .await
        .fails(StatusCode::CONFLICT, "no_recipients");
    let leo = field_person(&pool, &mut boss, "norte", north).await;
    let people: Vec<Reachable> = boss.get("/api/messages/people").await.read();
    assert_eq!((people.len(), people[0].id, people[0].has_phone), (1, leo, false));
    let (mut phone, _) = connect(&pool, &mut boss, leo, "visits").await;
    assert!(boss.get("/api/messages/people").await.read::<Vec<Reachable>>()[0].has_phone);

    let new = message(json!({ "to": "person", "who": leo }), "  Pasa por la oficina  ");
    let id: Uuid = boss.post("/api/messages", new.clone()).await.read();
    // Sent again after losing the answer.
    assert_eq!(boss.post("/api/messages", new).await.read::<Uuid>(), id);
    let to_center = |which: Uuid| json!({ "to": "center", "which": which });
    boss.post("/api/messages", message(to_center(empty), "Hola sur"))
        .await
        .fails(StatusCode::CONFLICT, "no_recipients");
    boss.post("/api/messages", message(to_center(north), "Hoy llueve")).await.read::<Uuid>();
    boss.post("/api/messages", message(everyone, " a "))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_message");
    boss.post("/api/messages", message(json!({ "to": "person", "who": Uuid::now_v7() }), "Hola"))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_person");

    let page: MessagePage = boss.get(&format!("/api/messages/{id}")).await.read();
    assert_eq!((page.people[0].received_at, page.people[0].seen_at), (None, None));
    assert_eq!(page.message.audience, Audience::Person { who: "Leo".into() });
    let unread = |body: &str| (body.to_owned(), false);
    assert_eq!(inbox(&mut phone).await, [unread("Hoy llueve"), unread("Pasa por la oficina")]);
    let page: MessagePage = boss.get(&format!("/api/messages/{id}")).await.read();
    assert!(page.people[0].received_at.is_some() && page.people[0].seen_at.is_none());

    // A clock that is late never says that it was read before it was sent. And the first time counts.
    assert_eq!(see(&mut phone, id, &at(-60)).await, 0);
    let first: MessagePage = boss.get(&format!("/api/messages/{id}")).await.read();
    assert_eq!(first.people[0].seen_at, Some(first.message.at));
    assert_eq!((see(&mut phone, id, &at(0)).await, see(&mut phone, Uuid::now_v7(), &at(0)).await), (0, 0));
    let again: MessagePage = boss.get(&format!("/api/messages/{id}")).await.read();
    assert_eq!((again.people[0].seen_at, again.message.seen), (first.people[0].seen_at, 1));
    assert_eq!(inbox(&mut phone).await[1], ("Pasa por la oficina".to_owned(), true));

    assert_eq!(bodies(&mut boss, "").await, ["Hoy llueve", "Pasa por la oficina"]);
    assert_eq!(bodies(&mut boss, "pending=true").await, ["Hoy llueve"]);
    assert_eq!(bodies(&mut boss, "text=OFICINA").await, ["Pasa por la oficina"]);
    assert_eq!(bodies(&mut boss, &format!("person={leo}&from=2020-01-01&to=2020-01-02")).await, Vec::<String>::new());
    assert_eq!(bodies(&mut boss, &format!("after={}", Uuid::now_v7())).await, Vec::<String>::new());

    // A voided one leaves the phone, and is only listed when asked.
    boss.post(&format!("/api/messages/{id}/void"), json!({})).await.read::<()>();
    assert_eq!(inbox(&mut phone).await, [unread("Hoy llueve")]);
    assert_eq!(bodies(&mut boss, "").await, ["Hoy llueve"]);
    assert_eq!(bodies(&mut boss, "voided=true").await, ["Pasa por la oficina"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_supervisor_writes_to_their_people_and_sees_only_what_they_sent(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    // Both work in C1.
    join(&pool, organization, "luz@norte.test", "supervisor").await;
    join(&pool, organization, "leo@norte.test", "field").await;
    join(&pool, organization, "lab@norte.test", "lab").await;
    let far = boss.post("/api/centers", json!({ "code": "Z1", "name": "Lejos" })).await.read::<Center>().id;
    let invited = json!({ "email": "mar@norte.test", "display_name": "Mar", "role": "field", "center_ids": [far] });
    let token = boss.post("/api/people/invitations", invited).await.read::<aedes_domain::people::NewLink>().token;
    let mut mar = Client::new(&pool).await;
    mar.post("/api/links/accept", json!({ "token": token, "password": PASSWORD }))
        .await
        .read::<aedes_domain::access::Me>();

    let everyone = json!({ "to": "everyone" });
    let theirs: Uuid = boss.post("/api/messages", message(everyone.clone(), "De la jefa")).await.read();
    assert_eq!(boss.get(&format!("/api/messages/{theirs}")).await.read::<MessagePage>().people.len(), 2);

    let mut luz = Client::new(&pool).await;
    luz.login("luz@norte.test", PASSWORD).await;
    assert_eq!(luz.get("/api/messages/people").await.read::<Vec<Reachable>>().len(), 1);
    let own: Uuid = luz.post("/api/messages", message(everyone, "De Luz")).await.read();
    assert_eq!(luz.get(&format!("/api/messages/{own}")).await.read::<MessagePage>().people.len(), 1);
    luz.post("/api/messages", message(json!({ "to": "center", "which": far }), "Hola"))
        .await
        .fails(StatusCode::NOT_FOUND, "not_found");
    assert_eq!(bodies(&mut luz, "").await, ["De Luz"]);
    luz.get(&format!("/api/messages/{theirs}")).await.fails(StatusCode::NOT_FOUND, "not_found");
    luz.post(&format!("/api/messages/{theirs}/void"), json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");
    boss.post(&format!("/api/messages/{own}/void"), json!({})).await.read::<()>();

    let mut lab = Client::new(&pool).await;
    lab.login("lab@norte.test", PASSWORD).await;
    lab.get("/api/messages").await.fails(StatusCode::FORBIDDEN, "forbidden");
    mar.get("/api/messages").await.fails(StatusCode::FORBIDDEN, "forbidden");

    let (mut other, _) = admin(&pool, "sur", "jefa@sur.test").await;
    other.get(&format!("/api/messages/{theirs}")).await.fails(StatusCode::NOT_FOUND, "not_found");
    assert!(bodies(&mut other, "").await.is_empty());
}

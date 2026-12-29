//! Phones: connecting, downloading the plan and sending records.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Device, LocationMode, NewDeviceCode, Snapshot},
    points::AssignmentsSaved,
};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Client, admin, blocked, connect, field_person};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

struct Setup {
    boss: Client,
    phone: Client,
    device: Uuid,
    person: Uuid,
    point: Uuid,
    center: Uuid,
}

fn at(minutes: i64) -> String {
    (OffsetDateTime::now_utc() + Duration::minutes(minutes)).format(&Rfc3339).unwrap()
}

async fn setup(pool: &PgPool, organization: &str, mode: &str) -> Setup {
    let (mut boss, _) = admin(pool, organization, &format!("jefa@{organization}.test")).await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let person = field_person(pool, &mut boss, organization, center).await;
    let body = json!({ "center_id": center, "code": "P-1", "name": "Casa", "latitude": "19", "longitude": "-99" });
    let point: Uuid = boss.post("/api/points", body).await.read();
    let (phone, device) = connect(pool, &mut boss, person, mode).await;
    Setup { boss, phone, device, person, point, center }
}

fn batch(workdays: Vec<Value>, visits: Vec<Value>, track: Vec<Value>) -> Value {
    json!({ "sent_at": at(0), "workdays": workdays, "visits": visits, "track": track })
}

fn workday(id: Uuid) -> Value {
    json!({ "id": id, "started_at": at(-60), "ended_at": null })
}

impl Setup {
    fn visit(&self, workday: Uuid, bag: &str) -> Value {
        json!({ "id": Uuid::now_v7(), "workday_id": workday, "point_id": self.point, "assignment_id": null,
                "result": "collected", "has_eggs": true, "bag_code": bag,
                "location": { "latitude": 19.0, "longitude": -99.0, "accuracy_m": 8.0 }, "device_time": at(-30) })
    }

    async fn sync(&mut self, body: Value) -> Vec<String> {
        let report: BatchReport = self.phone.post("/api/field/sync", body).await.read();
        report.rejected.into_iter().map(|r| r.code).collect()
    }
}

async fn total(pool: &PgPool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("select count(*) from {table}"))).fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn sending_twice_saves_once(pool: PgPool) {
    let mut s = setup(&pool, "norte", "full").await;
    let day = Uuid::now_v7();
    let track = json!({ "workday_id": day, "recorded_at": at(-20), "location": { "latitude": 19.0, "longitude": -99.0, "accuracy_m": null } });
    let mut body = batch(vec![workday(day)], vec![s.visit(day, "b-1")], vec![track]);
    assert!(s.sync(body.clone()).await.is_empty());
    body["workdays"][0]["ended_at"] = json!(at(0));
    assert!(s.sync(body.clone()).await.is_empty());
    // A late copy without the end does not open the workday again.
    body["workdays"][0]["ended_at"] = Value::Null;
    assert!(s.sync(body).await.is_empty());
    assert_eq!(
        (total(&pool, "workday").await, total(&pool, "visit").await, total(&pool, "track_point").await),
        (1, 1, 1)
    );
    let (bag, ended): (String, bool) =
        sqlx::query_as("select v.bag_code, w.ended_at is not null from visit v, workday w")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(bag == "B-1" && ended);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_bad_record_does_not_hold_back_the_others(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    let day = Uuid::now_v7();
    let mut unknown_point = s.visit(day, "B-2");
    unknown_point["point_id"] = json!(Uuid::now_v7());
    let mut bad_place = s.visit(day, "B-3");
    bad_place["location"]["latitude"] = json!(200.0);
    let visits = vec![
        s.visit(day, "B-1"),
        s.visit(day, "B-1"),
        unknown_point,
        bad_place,
        s.visit(Uuid::now_v7(), "B-4"),
        s.visit(day, "bolsa rara"),
        s.visit(day, "B-5"),
    ];
    let codes = s.sync(batch(vec![workday(day)], visits, vec![])).await;
    assert_eq!(codes, ["bag_used", "unknown_point", "invalid_record", "unknown_workday", "invalid_code_format"]);
    assert_eq!(total(&pool, "visit").await, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_revoked_phone_is_out_at_once(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    s.phone.get("/api/field/snapshot").await.read::<Snapshot>();
    s.boss.post(&format!("/api/devices/{}/revoke", s.device), json!({})).await.read::<Value>();
    s.phone.get("/api/field/snapshot").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    s.phone
        .post("/api/field/sync", batch(vec![], vec![], vec![]))
        .await
        .fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    assert!(s.boss.get("/api/devices").await.read::<Vec<Device>>().is_empty());

    // Taking away the person's access does the same.
    let (mut other, _) = connect(&pool, &mut s.boss, s.person, "visits").await;
    let change = json!({ "role": "field", "center_ids": [s.center], "is_active": false });
    s.boss.put(&format!("/api/people/{}", s.person), change).await.read::<Value>();
    other.get("/api/field/snapshot").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_route_is_only_kept_when_allowed_and_during_the_workday(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    let day = Uuid::now_v7();
    let place = json!({ "latitude": 19.0, "longitude": -99.0, "accuracy_m": 5.0 });
    let track = |minutes: i64| json!({ "workday_id": day, "recorded_at": at(minutes), "location": place });
    let mut closed = workday(day);
    closed["ended_at"] = json!(at(-10));
    let body = batch(vec![closed], vec![], vec![track(-90), track(-30), track(-5)]);
    s.sync(body.clone()).await;
    assert_eq!(total(&pool, "track_point").await, 0, "this phone only shares visits");

    s.boss.put(&format!("/api/devices/{}", s.device), json!({ "location_mode": "full" })).await.read::<Value>();
    assert_eq!(s.phone.get("/api/field/snapshot").await.read::<Snapshot>().location_mode, LocationMode::Full);
    s.sync(body).await;
    assert_eq!(total(&pool, "track_point").await, 1, "before starting and after ending are left out");

    // A forgotten workday ends later, at its last visit: the route after it is deleted.
    let forgotten = Uuid::now_v7();
    let track = |minutes: i64| json!({ "workday_id": forgotten, "recorded_at": at(minutes), "location": place });
    let visit = s.visit(forgotten, "B-1");
    assert!(s.sync(batch(vec![workday(forgotten)], vec![visit], vec![track(-40), track(-5)])).await.is_empty());
    assert_eq!(total(&pool, "track_point").await, 3);
    let mut ended = workday(forgotten);
    ended["ended_at"] = json!(at(-50));
    s.sync(batch(vec![ended], vec![], vec![])).await;
    assert_eq!(total(&pool, "track_point").await, 2);
    let at_visit: bool = sqlx::query_scalar(
        "select w.ended_at = v.device_time from workday w join visit v on v.workday_id = w.id where w.id = $1",
    )
    .bind(forgotten)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(at_visit, "it never ends before a visit made with another phone");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_snapshot_has_the_plan_and_knows_what_is_done(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    let today: time::Date =
        sqlx::query_scalar("select (now() at time zone 'America/Mexico_City')::date").fetch_one(&pool).await.unwrap();
    let plan =
        json!({ "center_id": s.center, "point_ids": [s.point], "person_id": s.person, "due_on": today, "weeks": 4 });
    s.boss.post("/api/assignments", plan).await.read::<AssignmentsSaved>();
    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    assert_eq!((snapshot.points.len(), snapshot.visits.len()), (1, 3), "two weeks ahead");
    assert!(!snapshot.visits[0].is_done);

    let day = Uuid::now_v7();
    let mut visit = s.visit(day, "B-1");
    visit["assignment_id"] = json!(snapshot.visits[0].id);
    assert!(s.sync(batch(vec![workday(day)], vec![visit], vec![])).await.is_empty());
    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    assert_eq!(snapshot.visits.iter().map(|v| v.is_done).collect::<Vec<_>>(), [true, false, false]);

    sqlx::query("update center set is_active = false").execute(&pool).await.unwrap();
    assert!(s.phone.get("/api/field/snapshot").await.read::<Snapshot>().points.is_empty(), "a closed center");
}

#[sqlx::test(migrations = "../../migrations")]
async fn phones_do_not_cross_organizations(pool: PgPool) {
    let mut north = setup(&pool, "norte", "visits").await;
    let mut south = setup(&pool, "sur", "visits").await;
    let day = Uuid::now_v7();
    let visit = north.visit(day, "B-1");
    assert!(north.sync(batch(vec![workday(day)], vec![visit.clone()], vec![])).await.is_empty());

    // Same identifiers, another organization.
    assert_eq!(south.sync(batch(vec![workday(day)], vec![], vec![])).await, ["id_taken"]);
    let own = Uuid::now_v7();
    let mut copy = south.visit(own, "B-1");
    copy["id"] = visit["id"].clone();
    assert_eq!(south.sync(batch(vec![workday(own)], vec![copy], vec![])).await, ["id_taken"]);
    let mut foreign_point = south.visit(own, "B-2");
    foreign_point["point_id"] = json!(north.point);
    assert_eq!(south.sync(batch(vec![], vec![foreign_point], vec![])).await, ["unknown_point"]);
    // Bag codes are independent.
    let same_bag = south.visit(own, "B-1");
    assert!(south.sync(batch(vec![], vec![same_bag], vec![])).await.is_empty());

    south
        .boss
        .post(&format!("/api/devices/{}/revoke", north.device), json!({}))
        .await
        .fails(StatusCode::NOT_FOUND, "not_found");
    // A phone token is not a web session, nor the other way around.
    north.phone.get("/api/devices").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    north.boss.get("/api/field/snapshot").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
}

#[sqlx::test(migrations = "../../migrations")]
async fn expired_codes_do_not_connect(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    let body = json!({ "person_id": s.person, "name": "Moto", "location_mode": "visits" });
    let new: NewDeviceCode = s.boss.post("/api/devices", body).await.read();
    sqlx::query("update device set code_expires_at = now()").execute(&pool).await.unwrap();
    Client::new(&pool)
        .await
        .post("/api/devices/connect", json!({ "code": new.code }))
        .await
        .fails(StatusCode::NOT_FOUND, "invalid_link");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_replacement_phone_finishes_the_workday(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    let day = Uuid::now_v7();
    assert!(s.sync(batch(vec![workday(day)], vec![], vec![])).await.is_empty());
    (s.phone, s.device) = connect(&pool, &mut s.boss, s.person, "visits").await;
    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    assert_eq!(snapshot.open_workday.unwrap().id, day);
    let visit = s.visit(day, "B-1");
    assert!(s.sync(batch(vec![workday(day)], vec![visit], vec![])).await.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn labels_are_never_repeated(pool: PgPool) {
    let mut north = setup(&pool, "norte", "visits").await;
    let mut south = setup(&pool, "sur", "visits").await;
    let body = json!({ "count": 2 });
    let first: Vec<String> = north.boss.post("/api/labels", body.clone()).await.read();
    let second: Vec<String> = north.boss.post("/api/labels", body.clone()).await.read();
    assert_eq!([first, second].concat(), ["B-000001", "B-000002", "B-000003", "B-000004"]);
    // Each kind has its own numbers.
    let traps = json!({ "kind": "trap", "count": 1 });
    assert_eq!(north.boss.post("/api/labels", traps).await.read::<Vec<String>>(), ["T-000001"]);
    assert_eq!(south.boss.post("/api/labels", body).await.read::<Vec<String>>()[0], "B-000001");
    south
        .boss
        .post("/api/labels", json!({ "count": 501 }))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_count");
}

/// A phone that lost the answer sends again while the first request is still being saved.
#[sqlx::test(migrations = "../../migrations")]
async fn two_equal_requests_at_once_save_once(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    let day = Uuid::now_v7();
    assert!(s.sync(batch(vec![workday(day)], vec![], vec![])).await.is_empty());
    let body = batch(vec![], vec![s.visit(day, "B-1")], vec![]);
    let mut twin = Client::new(&pool).await;
    twin.bearer.clone_from(&s.phone.bearer);
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("select 1 from device where id = $1 for update").bind(s.device).execute(&mut *gate).await.unwrap();
    let release = async {
        blocked(&pool, 2).await;
        gate.commit().await.unwrap();
    };
    let (one, two, ()) =
        tokio::join!(s.phone.post("/api/field/sync", body.clone()), twin.post("/api/field/sync", body), release);
    for reply in [one, two] {
        assert_eq!(reply.read::<BatchReport>().rejected.len(), 0);
    }
    assert_eq!(total(&pool, "visit").await, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_plan_is_sent_again_only_when_it_changed(pool: PgPool) {
    let mut s = setup(&pool, "norte", "visits").await;
    let tag = s.phone.get("/api/field/snapshot").await.tag.unwrap();
    let ask = |tag: &str| Request::get("/api/field/snapshot").header("if-none-match", tag);
    assert_eq!(s.phone.send(ask(&tag), Body::empty()).await.status, StatusCode::NOT_MODIFIED);
    let day = Uuid::now_v7();
    let visit = s.visit(day, "B-1");
    let id: Uuid = serde_json::from_value(visit["id"].clone()).unwrap();
    assert!(s.sync(batch(vec![workday(day)], vec![visit], vec![])).await.is_empty());
    let changed = s.phone.send(ask(&tag), Body::empty()).await;
    assert_ne!(changed.tag.as_ref(), Some(&tag));
    assert!(changed.read::<Snapshot>().voided.is_empty());

    s.boss.post(&format!("/api/visits/{id}/void"), json!({ "reason": "Otra casa" })).await.read::<()>();
    assert_eq!(s.phone.get("/api/field/snapshot").await.read::<Snapshot>().voided, [id]);
}

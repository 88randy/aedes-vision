//! Which ovitrap and which paddle is at each point, whatever the order in which it is known.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Snapshot},
    filters::Page,
    inventory::{Carrier, Lot, Saved, Supply},
    results::VisitHistory,
    traps::{End, PaddleRow, Trace, Traps},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, connect, counted, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

struct Setup {
    boss: Client,
    phone: Client,
    person: Uuid,
    center: Uuid,
    points: [Uuid; 2],
    day: Uuid,
}

fn at(days: i64) -> String {
    (OffsetDateTime::now_utc() + Duration::days(days)).format(&Rfc3339).unwrap()
}

async fn setup(pool: &PgPool) -> Setup {
    let (mut boss, _) = admin(pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let person = field_person(pool, &mut boss, "norte", center).await;
    let mut points = [Uuid::nil(); 2];
    for (i, id) in points.iter_mut().enumerate() {
        let code = format!("P-{}", i + 1);
        let body = json!({ "center_id": center, "code": code, "name": "Casa", "latitude": "19", "longitude": "-99" });
        *id = boss.post("/api/points", body).await.read();
    }
    let (phone, _) = connect(pool, &mut boss, person, "visits").await;
    let mut s = Setup { boss, phone, person, center, points, day: Uuid::now_v7() };
    let day = json!({ "id": s.day, "started_at": at(-60), "ended_at": null });
    s.send(json!({ "workdays": [day], "visits": [] })).await;
    s
}

impl Setup {
    async fn send(&mut self, mut body: Value) -> Vec<String> {
        body["sent_at"] = json!(at(0));
        body["track"] = json!([]);
        let report: BatchReport = self.phone.post("/api/field/sync", body).await.read();
        report.rejected.into_iter().map(|r| r.code).collect()
    }

    /// Sends one visit of these days ago and returns its identifier.
    async fn visit(&mut self, point: usize, days_ago: i64, said: Value) -> Uuid {
        let (id, codes) = self.try_visit(point, days_ago, said).await;
        assert!(codes.is_empty(), "{codes:?}");
        id
    }

    async fn try_visit(&mut self, point: usize, days_ago: i64, said: Value) -> (Uuid, Vec<String>) {
        let id = Uuid::now_v7();
        let mut visit = json!({ "id": id, "workday_id": self.day, "point_id": self.points[point],
            "assignment_id": null, "location": null, "device_time": at(-days_ago) });
        visit.as_object_mut().unwrap().extend(said.as_object().unwrap().clone());
        let codes = self.send(json!({ "workdays": [], "visits": [visit] })).await;
        (id, codes)
    }

    async fn traps(&mut self) -> Traps {
        self.boss.get(&format!("/api/traps?center_id={}", self.center)).await.read()
    }

    async fn trace(&mut self, code: &str) -> Trace {
        self.boss.get(&format!("/api/trace/{code}")).await.read::<Option<Trace>>().unwrap()
    }

    async fn paddles(&mut self, filter: &str) -> Vec<PaddleRow> {
        let path = format!("/api/paddles?center_id={}{filter}", self.center);
        self.boss.get(&path).await.read::<Page<PaddleRow>>().rows
    }
}

fn installed(trap: &str, paddle: Option<&str>) -> Value {
    json!({ "result": "installed", "left": { "trap_code": trap, "paddle": { "new": paddle } } })
}

fn collected(bag: &str, paddle: Option<&str>) -> Value {
    json!({ "result": "collected", "has_eggs": true, "bag_code": bag, "left": { "paddle": { "new": paddle } } })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_paddle_is_followed_from_the_point_to_its_count(pool: PgPool) {
    let mut s = setup(&pool).await;
    assert_eq!(s.traps().await.empty.len(), 2);
    s.visit(0, 14, installed("T-000001", Some("PA-000001"))).await;
    let first = s.visit(0, 7, collected("B-000001", Some("PA-000002"))).await;
    counted(&pool, first, 12).await;
    // A closed house changes nothing.
    s.visit(0, 5, json!({ "result": "closed" })).await;

    let traps = s.traps().await;
    assert_eq!((traps.traps.len(), traps.empty.len()), (1, 1));
    let row = &traps.traps[0];
    assert_eq!((row.stay.trap_code.as_str(), row.stay.point_code.as_str(), row.stay.until), ("T-000001", "P-1", None));
    assert_eq!((row.found.visits, row.found.counted, row.found.positive, row.found.eggs), (2, 1, 1, 12));
    assert!((row.found.days.unwrap() - 7.0).abs() < 0.01);

    let paddles = s.paddles("").await;
    let said: Vec<_> = paddles.iter().map(|p| (p.code.as_deref(), p.ended_by, p.eggs)).collect();
    assert_eq!(said, [(Some("PA-000002"), None, None), (Some("PA-000001"), Some(End::Collected), Some(12))]);
    assert!(paddles.iter().all(|p| p.trap_code.as_deref() == Some("T-000001")));

    let person = s.person;
    for (filter, codes) in [
        ("&state=there", vec!["PA-000002"]),
        ("&state=collected&eggs=12", vec!["PA-000001"]),
        ("&eggs=13", vec![]),
        ("&eggs=0", vec![]),
        ("&days=7&text=pa-000001", vec!["PA-000001"]),
        ("&days=30", vec![]),
        ("&text=t-000001&quadrant=none", vec!["PA-000002", "PA-000001"]),
        (&format!("&person={person}&state=missed"), vec![]),
    ] {
        let found = s.paddles(filter).await;
        assert_eq!(found.iter().filter_map(|p| p.code.as_deref()).collect::<Vec<_>>(), codes, "{filter}");
    }

    // The phone knows what it will find.
    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    let point = snapshot.points.iter().find(|p| p.code == "P-1").unwrap();
    assert_eq!(point.trap.as_deref(), Some("T-000001"));
    assert_eq!(point.paddle.as_ref().unwrap().code.as_deref(), Some("PA-000002"));

    // Every code leads to the same story.
    for (code, visits) in [("P-1", 3), ("T-000001", 3), ("PA-000001", 2), ("B-000001", 1)] {
        let history = s.boss.get(&format!("/api/history/{code}")).await.read::<Page<VisitHistory>>().rows;
        assert_eq!(history.len(), visits, "{code}");
        let visit = history.iter().find(|v| v.visit_id == first).unwrap();
        assert_eq!((visit.paddle_code.as_deref(), visit.days), (Some("PA-000001"), Some(7)));
    }
    let trace = s.trace("p-1").await;
    assert_eq!((trace.found.eggs, trace.counts.len(), trace.stays.len()), (12, 1, 1));
    assert_eq!(trace.paddle.unwrap().code.as_deref(), Some("PA-000002"));
    let nothing: Option<Trace> = s.boss.get("/api/trace/T-999").await.read();
    assert!(nothing.is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_ovitrap_is_in_one_place_even_when_visits_arrive_late(pool: PgPool) {
    let mut s = setup(&pool).await;
    // It was moved to the second point, and the phone that saw it arrives before the one that installed it.
    s.visit(1, 3, installed("T-000001", None)).await;
    s.visit(0, 20, installed("T-000001", None)).await;
    let moved = s.trace("T-000001").await.stays;
    let said: Vec<_> = moved.iter().map(|s| (s.point_code.as_str(), s.ended_by)).collect();
    assert_eq!(said, [("P-2", None), ("P-1", Some(End::Moved))]);

    // Broken, and another one stays in its place.
    let broken = json!({ "result": "damaged", "left": { "trap_code": "T-000002", "paddle": { "new": null } } });
    let broken = s.visit(1, 1, broken).await;
    let there: Vec<_> = s.trace("P-2").await.stays.into_iter().map(|s| (s.trap_code, s.ended_by)).collect();
    assert_eq!(there, [("T-000002".to_owned(), None), ("T-000001".to_owned(), Some(End::Damaged))]);

    // Voiding the visit puts everything back.
    s.boss.post(&format!("/api/visits/{broken}/void"), json!({ "reason": "Era otra casa" })).await.read::<Value>();
    let back = s.trace("P-2").await.stays;
    assert_eq!((back.len(), back[0].trap_code.as_str(), back[0].until), (1, "T-000001", None));

    s.visit(1, 0, json!({ "result": "lost" })).await;
    let gone = s.traps().await;
    assert_eq!((gone.traps[0].stay.ended_by, gone.empty.len()), (Some(End::Lost), 2));
}

#[sqlx::test(migrations = "../../migrations")]
async fn labels_are_not_mixed_up_or_used_twice(pool: PgPool) {
    let mut s = setup(&pool).await;
    s.visit(0, 9, installed("T-000001", Some("PA-000001"))).await;
    for (said, code) in [
        (installed("PA-000009", None), "not_a_trap"),
        (json!({ "result": "installed" }), "missing_trap"),
        (installed("T-000002", Some("PA-000001")), "paddle_used"),
        (collected("PA-000003", None), "not_a_bag"),
        (collected("B-000001", Some("B-000001")), "not_a_paddle"),
    ] {
        assert_eq!(s.try_visit(1, 2, said).await.1, [code]);
    }
    // A phone without this version says nothing about the paddle, and nothing is made up.
    s.visit(0, 1, json!({ "result": "collected", "has_eggs": false, "bag_code": "B-1" })).await;
    assert!(s.paddles("").await.iter().all(|p| p.until.is_some()));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_supervisor_writes_what_no_phone_recorded(pool: PgPool) {
    let mut s = setup(&pool).await;
    let placed = |point: Uuid, trap: &str| json!({ "what": "placed", "point_id": point, "trap_code": trap });
    let ended = |point: Uuid| json!({ "what": "ended", "point_id": point, "by": "removed" });
    let [first, second] = s.points;
    let notes = "/api/traps/notes";
    s.boss.post(notes, ended(first)).await.fails(StatusCode::CONFLICT, "no_trap");
    s.boss.post(notes, placed(first, "P-2")).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "not_a_trap");
    s.boss.post(notes, placed(first, " t-1 ")).await.read::<Value>();
    s.boss.post(notes, placed(first, "T-1")).await.read::<Value>();
    assert_eq!(s.trace("P-1").await.stays.len(), 1);
    s.boss.post(notes, placed(second, "T-1")).await.read::<Value>();
    s.boss.post(notes, ended(second)).await.read::<Value>();
    let stays: Vec<_> = s.trace("T-1").await.stays.into_iter().map(|s| (s.point_code, s.ended_by)).collect();
    assert_eq!(stays, [("P-2".to_owned(), Some(End::Removed)), ("P-1".to_owned(), Some(End::Moved))]);

    // A supervisor of another center sees nothing and writes nothing.
    let organization: Uuid =
        sqlx::query_scalar("select organization_id from organization").fetch_one(&pool).await.unwrap();
    join(&pool, organization, "otra@norte.test", "supervisor").await;
    let mut other = Client::new(&pool).await;
    other.login("otra@norte.test", PASSWORD).await;
    other.get(&format!("/api/traps?center_id={}", s.center)).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.post(notes, placed(first, "T-9")).await.fails(StatusCode::NOT_FOUND, "not_found");
    assert!(other.get("/api/trace/T-1").await.read::<Option<Trace>>().is_none());
    s.phone.get(&format!("/api/traps?center_id={}", s.center)).await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_a_visit_used_is_explained_when_the_day_closes(pool: PgPool) {
    let mut s = setup(&pool).await;
    let supply = json!({ "name": "Papeletas", "unit": "piece", "min_stock": null, "expires": false });
    let supply = s.boss.post("/api/inventory/supplies", supply).await.read::<Supply>().id;
    let entry = json!({ "id": Uuid::now_v7(), "center_id": s.center, "supply_id": supply, "quantity": 50,
        "maker_code": null, "expires_on": null });
    let lot = s.boss.post("/api/inventory/entries", entry).await.read::<Lot>().id;
    let hand = json!({ "id": Uuid::now_v7(), "center_id": s.center,
        "action": { "kind": "hand_out", "person_id": s.person }, "items": [{ "lot_id": lot, "quantity": 10 }] });
    s.boss.post("/api/inventory/operations", hand).await.read::<Saved>();

    let mut first = installed("T-1", None);
    first["supplies"] = json!([{ "lot_id": lot, "quantity": 2 }, { "lot_id": Uuid::now_v7(), "quantity": 1 }]);
    s.visit(0, 2, first).await;
    let mut second = collected("B-1", None);
    second["supplies"] = json!([{ "lot_id": lot, "quantity": 1 }]);
    s.visit(0, 1, second.clone()).await;
    second["supplies"] = json!([{ "lot_id": lot, "quantity": -1 }]);
    assert_eq!(s.try_visit(1, 1, second).await.1, ["invalid_quantity"]);

    let left = async |s: &mut Setup| s.phone.get("/api/field/snapshot").await.read::<Snapshot>().supplies[0].left;
    let reported = async |s: &mut Setup| {
        let path = format!("/api/inventory/carried?center_id={}", s.center);
        let lots = s.boss.get(&path).await.read::<Vec<Carrier>>().remove(0).lots;
        (lots[0].quantity, lots[0].reported)
    };
    assert_eq!((left(&mut s).await, reported(&mut s).await), (7, (10, 3)));
    assert_eq!(s.trace("P-1").await.supplies[0].quantity, 3);
    // Of the ovitrap, only what was used after it was there.
    assert_eq!(s.trace("T-1").await.supplies[0].quantity, 1);

    let close = json!({ "id": Uuid::now_v7(), "center_id": s.center, "person_id": s.person, "reason": null,
        "lines": [{ "lot_id": lot, "returned": 0, "used": 3, "lost": 0 }] });
    let folio = s.boss.post("/api/inventory/closings", close).await.read::<Saved>().folio.unwrap();
    assert_eq!((left(&mut s).await, reported(&mut s).await), (7, (7, 0)));

    // Undoing the closing asks for the explanation again.
    let used: Uuid = sqlx::query_scalar("select id from stock_movement where folio = $1")
        .bind(folio)
        .fetch_one(&pool)
        .await
        .unwrap();
    s.boss
        .post(&format!("/api/inventory/movements/{used}/reverse"), json!({ "reason": "Me equivoqué" }))
        .await
        .read::<Value>();
    assert_eq!((left(&mut s).await, reported(&mut s).await), (7, (10, 3)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_closing_explains_only_what_was_on_screen(pool: PgPool) {
    let mut s = setup(&pool).await;
    let supply = json!({ "name": "Papeletas", "unit": "piece", "min_stock": null, "expires": false });
    let supply = s.boss.post("/api/inventory/supplies", supply).await.read::<Supply>().id;
    let entry = json!({ "id": Uuid::now_v7(), "center_id": s.center, "supply_id": supply, "quantity": 50,
        "maker_code": null, "expires_on": null });
    let lot = s.boss.post("/api/inventory/entries", entry).await.read::<Lot>().id;
    let hand = json!({ "id": Uuid::now_v7(), "center_id": s.center,
        "action": { "kind": "hand_out", "person_id": s.person }, "items": [{ "lot_id": lot, "quantity": 10 }] });
    s.boss.post("/api/inventory/operations", hand).await.read::<Saved>();
    let mut visit = installed("T-1", None);
    visit["supplies"] = json!([{ "lot_id": lot, "quantity": 2 }]);
    s.visit(0, 2, visit).await;
    let reported = async |s: &mut Setup| {
        let path = format!("/api/inventory/carried?center_id={}", s.center);
        s.boss.get(&path).await.read::<Vec<Carrier>>().remove(0).lots[0].reported
    };
    let close = |shown: i64| {
        json!({ "id": Uuid::now_v7(), "center_id": s.center, "person_id": s.person, "reason": "Se mojaron",
            "lines": [{ "lot_id": lot, "returned": 0, "used": 0, "lost": 2, "reported": shown }] })
    };
    let (stale, close) = (close(0), close(2));
    // The visit arrived after the page was open.
    s.boss.post("/api/inventory/closings", stale).await.fails(StatusCode::CONFLICT, "changed_meanwhile");
    assert_eq!(reported(&mut s).await, 2);
    let folio = s.boss.post("/api/inventory/closings", close).await.read::<Saved>().folio.unwrap();
    assert_eq!(reported(&mut s).await, 0);
    // The loss was the explanation, so undoing it asks again.
    let lost: Uuid = sqlx::query_scalar("select id from stock_movement where folio = $1")
        .bind(folio)
        .fetch_one(&pool)
        .await
        .unwrap();
    let undo = format!("/api/inventory/movements/{lost}/reverse");
    s.boss.post(&undo, json!({ "reason": "Me equivoqué" })).await.read::<Value>();
    assert_eq!(reported(&mut s).await, 2);
}

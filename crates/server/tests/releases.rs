//! Capsules: lots, plans and what the phones release.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Snapshot},
    points::AssignmentsSaved,
    releases::{CapsuleLot, ReleaseState, ReleaseTotals, ReleaseWeek, Skip},
    territory::SaveReport,
};
use axum::http::StatusCode;
use common::{Client, admin, connect, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

struct Setup {
    boss: Client,
    phone: Client,
    person: Uuid,
    center: Uuid,
    points: Vec<Uuid>,
    today: Date,
    workday: Uuid,
}

fn at(minutes: i64) -> String {
    (OffsetDateTime::now_utc() + Duration::minutes(minutes)).format(&Rfc3339).unwrap()
}

/// A quadrant with two release points, 111 meters apart.
async fn setup(pool: &PgPool, organization: &str) -> Setup {
    let (mut boss, _) = admin(pool, organization, &format!("jefa@{organization}.test")).await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let corners = json!([[-99.0, 19.0], [-98.99, 19.0], [-98.99, 19.01], [-99.0, 19.01], [-99.0, 19.0]]);
    let item = |kind: &str, code: &str, center: Option<Uuid>, place: Value| json!({ "id": Uuid::now_v7(), "kind": kind, "code": code, "center_id": center, "place": place, "before": null });
    let items = [
        item("quadrant", "C-1", Some(center), json!({ "area": [corners] })),
        item("release", "R-1", None, json!({ "spot": [-98.995, 19.005] })),
        item("release", "R-2", None, json!({ "spot": [-98.995, 19.006] })),
    ];
    let points = items[1..].iter().map(|i| i["id"].as_str().unwrap().parse().unwrap()).collect();
    boss.post("/api/territory/save", json!({ "items": items, "decisions": {}, "reason": "" }))
        .await
        .read::<SaveReport>();
    let person = field_person(pool, &mut boss, organization, center).await;
    let (phone, _) = connect(pool, &mut boss, person, "visits").await;
    let today = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1");
    let today = today.fetch_one(pool).await.unwrap();
    let mut s = Setup { boss, phone, person, center, points, today, workday: Uuid::now_v7() };
    let day = json!({ "id": s.workday, "started_at": at(-60), "ended_at": null });
    assert!(s.send(json!([day]), json!([])).await.is_empty());
    s
}

impl Setup {
    async fn send(&mut self, workdays: Value, releases: Value) -> Vec<String> {
        let body = json!({ "sent_at": at(0), "workdays": workdays, "visits": [], "track": [], "releases": releases });
        let report: BatchReport = self.phone.post("/api/field/sync", body).await.read();
        report.rejected.into_iter().map(|r| r.code).collect()
    }

    fn new_lot(&self, quantity: i32) -> Value {
        json!({ "center_id": self.center, "strain": " wAlbB ", "made_on": self.today, "quantity": quantity })
    }

    async fn lot(&mut self, quantity: i32) -> CapsuleLot {
        let code: String = self.boss.post("/api/capsule-lots", self.new_lot(quantity)).await.read();
        self.lots().await.into_iter().find(|l| l.code == code).unwrap()
    }

    async fn lots(&mut self) -> Vec<CapsuleLot> {
        self.boss.get(&format!("/api/capsule-lots?center_id={}", self.center)).await.read()
    }

    fn plan(&self, weeks: u8) -> Value {
        json!({ "center_id": self.center, "point_ids": self.points, "person_id": self.person,
                "due_on": self.today, "weeks": weeks, "quantity": 200 })
    }

    fn released(&self, point: usize, plan: Option<Uuid>, lot: Uuid, quantity: i32) -> Value {
        json!({ "id": Uuid::now_v7(), "workday_id": self.workday, "point_id": self.points[point], "plan_id": plan,
                "result": "released", "lot_id": lot, "quantity": quantity,
                "location": { "latitude": 19.005, "longitude": -98.995, "accuracy_m": 5.0 }, "device_time": at(-5) })
    }

    async fn week(&mut self) -> ReleaseWeek {
        self.boss.get(&format!("/api/releases?center_id={}&on={}", self.center, self.today)).await.read()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_planned_release_is_made_counted_and_voided(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let lot = s.lot(1000).await;
    assert_eq!((lot.code.as_str(), lot.strain.as_deref()), ("M-000001", Some("wAlbB")));
    let saved: AssignmentsSaved = s.boss.post("/api/release-plans", s.plan(2)).await.read();
    assert_eq!((saved.created, saved.skipped), (4, 0));
    let again: AssignmentsSaved = s.boss.post("/api/release-plans", s.plan(1)).await.read();
    assert_eq!((again.created, again.skipped), (0, 2));

    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    assert_eq!((snapshot.releases.len(), snapshot.lots[0].left), (4, 1000));
    assert_eq!(snapshot.releases[0].point.name, "Cuadrante C-1");
    let plans: Vec<Uuid> = snapshot.releases.iter().take(2).map(|r| r.id).collect();
    let made = s.released(0, Some(plans[0]), lot.id, 180);
    let mut skipped = s.released(1, Some(plans[1]), lot.id, 1);
    skipped["result"] = json!("skipped");
    skipped["reason"] = json!("weather");
    // Sending twice saves once.
    for _ in 0..2 {
        assert!(s.send(json!([]), json!([made, skipped])).await.is_empty());
    }
    let week = s.week().await;
    let expected = ReleaseTotals { capsules: 180, eggs: None, made: 1, skipped: 1, waiting: 0, missed: 0 };
    assert_eq!(ReleaseTotals::of(&week.rows), expected);
    assert_eq!(week.trend.last().unwrap().1, 180);
    // Nobody had said how many eggs a capsule has. Once it is known, what was released knows it too.
    let eggs = format!("/api/capsule-lots/{}/eggs", lot.id);
    let zero = s.boss.post(&eggs, json!({ "eggs_per_capsule": 0 })).await;
    zero.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_eggs_per_capsule");
    s.boss.post(&eggs, json!({ "eggs_per_capsule": 30 })).await.read::<()>();
    assert_eq!(ReleaseTotals::of(&s.week().await.rows).eggs, Some(5400));
    assert_eq!(week.trend.len(), 12);
    let far = week.rows.iter().find(|r| r.state == ReleaseState::Skipped { reason: Skip::Weather }).unwrap();
    assert!((far.meters.unwrap() - 111.0).abs() < 1.0);
    let release = week.rows.iter().find(|r| matches!(r.state, ReleaseState::Released { .. })).unwrap();
    assert_eq!((release.planned, s.lots().await[0].left()), (Some(200), 820));
    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    assert_eq!((snapshot.releases.iter().filter(|r| r.is_done).count(), snapshot.lots[0].left), (2, 820));

    // Voiding keeps it in sight, returns the capsules to the lot and opens the plan again.
    let void = format!("/api/releases/{}/void", release.id);
    s.boss.post(&void, json!({ "reason": " " })).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_reason");
    s.boss.post(&void, json!({ "reason": "Lote equivocado" })).await.read::<()>();
    s.boss.post(&void, json!({ "reason": "Otra vez" })).await.fails(StatusCode::CONFLICT, "already_resolved");
    let week = s.week().await;
    assert_eq!(week.rows.len(), 3);
    assert_eq!((ReleaseTotals::of(&week.rows).capsules, ReleaseTotals::of(&week.rows).waiting), (0, 1));
    assert_eq!((s.lots().await[0].left(), week.trend.last().unwrap().1), (1000, 0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn wrong_releases_are_rejected_one_by_one(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let lot = s.lot(100).await;
    let other = setup(&pool, "sur").await;
    let mut lost = s.released(0, None, lot.id, 10);
    lost["workday_id"] = json!(Uuid::now_v7());
    let mut nowhere = s.released(0, None, lot.id, 10);
    nowhere["point_id"] = json!(other.points[0]);
    let releases = json!([
        lost,
        nowhere,
        s.released(0, None, Uuid::now_v7(), 10),
        s.released(0, None, lot.id, 0),
        // More than the lot had. It happened, so it is saved, and the lot shows it.
        s.released(0, Some(Uuid::now_v7()), lot.id, 150),
    ]);
    let codes = s.send(json!([]), releases).await;
    assert_eq!(codes, ["unknown_workday", "unknown_point", "unknown_lot", "invalid_release_quantity"]);
    assert_eq!(s.lots().await[0].left(), -50);

    // A closed lot leaves the phones, and what was released from it still arrives.
    let close = format!("/api/capsule-lots/{}/close", lot.id);
    s.boss.post(&close, json!({ "reason": "Se terminó" })).await.read::<()>();
    assert!(s.phone.get("/api/field/snapshot").await.read::<Snapshot>().lots.is_empty());
    let late = s.released(1, None, lot.id, 5);
    assert!(s.send(json!([]), json!([late])).await.is_empty());
    assert_eq!(s.lots().await[0].closed.as_ref().unwrap().reason, "Se terminó");
}

#[sqlx::test(migrations = "../../migrations")]
async fn plans_and_lots_are_checked_and_private(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    s.boss.post("/api/capsule-lots", s.new_lot(0)).await.fails(unprocessable, "invalid_lot_quantity");
    let mut future = s.new_lot(10);
    future["made_on"] = json!(s.today + Duration::days(5));
    s.boss.post("/api/capsule-lots", future).await.fails(unprocessable, "invalid_made_on");
    for (field, value, code) in [
        ("quantity", json!(0), "invalid_release_quantity"),
        ("due_on", json!(s.today - Duration::days(1)), "invalid_date"),
        ("person_id", json!(Uuid::now_v7()), "unknown_person"),
        ("point_ids", json!([Uuid::now_v7()]), "unknown_point"),
    ] {
        let mut plan = s.plan(1);
        plan[field] = value;
        s.boss.post("/api/release-plans", plan).await.fails(unprocessable, code);
    }
    let lot = s.lot(10).await;
    s.boss.post("/api/release-plans", s.plan(1)).await.read::<AssignmentsSaved>();
    let plan = s.week().await.rows[0].id;

    let mut other = setup(&pool, "sur").await;
    let (cancel, close) = (format!("/api/release-plans/{plan}/cancel"), format!("/api/capsule-lots/{}/close", lot.id));
    other.boss.post(&cancel, json!({})).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.boss.post(&close, json!({ "reason": "Ajeno" })).await.fails(StatusCode::NOT_FOUND, "not_found");
    let eggs = format!("/api/capsule-lots/{}/eggs", lot.id);
    other.boss.post(&eggs, json!({ "eggs_per_capsule": 5 })).await.fails(StatusCode::NOT_FOUND, "not_found");
    let organization = sqlx::query_scalar("select organization_id from organization where name = 'norte'");
    join(&pool, organization.fetch_one(&pool).await.unwrap(), "lab@norte.test", "lab").await;
    let mut lab = Client::new(&pool).await;
    lab.login("lab@norte.test", common::PASSWORD).await;
    let week = format!("/api/releases?center_id={}&on={}", s.center, s.today);
    lab.get(&week).await.fails(StatusCode::FORBIDDEN, "forbidden");
    s.boss.post(&cancel, json!({})).await.read::<()>();
    let all = s.week().await;
    assert_eq!(all.rows.len(), 1);

    let quadrant: Uuid = sqlx::query_scalar("select quadrant_id from release_point where id = $1")
        .bind(all.rows[0].point_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let person = all.rows[0].person_id;
    let nobody = Uuid::nil();
    for (filter, rows, places) in [
        (format!("quadrant={quadrant}&person={person}"), 1, all.places.len()),
        (format!("quadrant={nobody}"), 0, 0),
        (format!("person={nobody}"), 0, all.places.len()),
    ] {
        let found: ReleaseWeek = s.boss.get(&format!("{week}&{filter}")).await.read();
        assert_eq!((found.rows.len(), found.places.len()), (rows, places), "{filter}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn closing_a_center_cancels_its_releases(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    s.boss.post("/api/release-plans", s.plan(2)).await.read::<AssignmentsSaved>();
    let close = json!({ "name": "N", "is_active": false, "place": {} });
    s.boss.put(&format!("/api/centers/{}", s.center), close).await.read::<Value>();
    let left: i64 = sqlx::query_scalar("select count(*) from release_plan where cancelled_at is null")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn retiring_a_point_frees_its_releases(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let lot = s.lot(1000).await;
    s.boss.post("/api/release-plans", s.plan(2)).await.read::<AssignmentsSaved>();
    let snapshot: Snapshot = s.phone.get("/api/field/snapshot").await.read();
    assert_eq!(snapshot.releases[0].quadrant.as_deref(), Some("C-1"));
    let done = snapshot.releases.iter().find(|r| r.point.id == s.points[0]).unwrap().id;
    assert!(s.send(json!([]), json!([s.released(0, Some(done), lot.id, 200)])).await.is_empty());
    s.boss
        .post(&format!("/api/release-plans/{done}/cancel"), json!({}))
        .await
        .fails(StatusCode::CONFLICT, "plan_changed");

    let retire = json!({ "is_active": false, "reason": "Obra en la calle" });
    s.boss.put(&format!("/api/spots/{}/state", s.points[0]), retire).await.read::<()>();
    let left: Vec<Uuid> =
        sqlx::query_scalar("select id from release_plan where point_id = $1 and cancelled_at is null")
            .bind(s.points[0])
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(left, [done]);
}

//! Samples of mosquitoes, their results and the prevalence they give.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    filters::Page,
    results::{VisitHistory, What},
    wolbachia::{Prevalence, SampleState, Samples, Tested},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, Seed, admin, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration};
use uuid::Uuid;

struct Setup {
    boss: Client,
    organization: Uuid,
    center: Uuid,
    quadrant: Uuid,
    today: Date,
}

/// A quadrant with a block that holds the point of bag B-1. The point of B-2 is outside.
async fn setup(pool: &PgPool, name: &str) -> Setup {
    let (mut boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    let center = boss.post("/api/centers", json!({ "code": "C1", "name": "N" })).await.read::<Center>().id;
    for (point, bag) in [("P-1", "B-1"), ("P-2", "B-2")] {
        Seed { point, bag: Some(bag), ..Seed::default() }.save(pool, organization).await;
    }
    let (quadrant, block) = (Uuid::now_v7(), Uuid::now_v7());
    for (id, kind, parent, code) in [(quadrant, "quadrant", None, "C-1"), (block, "block", Some(quadrant), "M-1")] {
        sqlx::query(
            "insert into area (id, organization_id, center_id, kind, quadrant_id, code)
             values ($1, $2, $3, $4::area_kind, $5, $6)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(kind)
        .bind(parent)
        .bind(code)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
         select $1, a.id, 1, '[]', 1, 1, m.id from area a, membership m
         where a.organization_id = $1 and m.organization_id = $1",
    )
    .bind(organization)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("update sampling_point set block_id = $1 where code = 'P-1' and organization_id = $2")
        .bind(block)
        .bind(organization)
        .execute(pool)
        .await
        .unwrap();
    let today = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1");
    Setup { boss, organization, center, quadrant, today: today.fetch_one(pool).await.unwrap() }
}

impl Setup {
    fn sample(&self, source: Value, quantity: i32) -> Value {
        json!({ "center_id": self.center, "source": source, "stage": "adult", "collected_on": self.today, "quantity": quantity })
    }

    async fn samples(&mut self) -> Samples {
        self.boss.get(&format!("/api/pcr/samples?center_id={}", self.center)).await.read()
    }

    async fn prevalence(&mut self) -> Prevalence {
        self.boss.get(&format!("/api/prevalence?center_id={}&on={}&weeks=12", self.center, self.today)).await.read()
    }

    fn shipment(&self, samples: &[Uuid]) -> Value {
        json!({ "center_id": self.center, "sample_ids": samples, "laboratory": "Lab Central", "tracking": "", "sent_on": self.today })
    }

    fn tests(&self, tests: &[(Uuid, i32, i32, i32)]) -> Value {
        let tests: Vec<Value> = tests
            .iter()
            .map(|(id, p, n, i)| json!({ "sample_id": id, "positive": p, "negative": n, "invalid": i }))
            .collect();
        json!({ "tests": tests, "tested_on": self.today })
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn invalid_mosquitoes_are_tested_again_without_counting_twice(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let from_bag = s.sample(json!({ "bag": "b-1" }), 10);
    let from_quadrant = s.sample(json!({ "quadrant": s.quadrant }), 5);
    assert_eq!(s.boss.post("/api/pcr/samples", from_bag).await.read::<String>(), "W-000001");
    assert_eq!(s.boss.post("/api/pcr/samples", from_quadrant).await.read::<String>(), "W-000002");
    let samples = s.samples().await.samples;
    let (second, first) = (samples[0].id, samples[1].id);
    assert_eq!((samples[1].quadrant_code.as_str(), samples[1].bag_code.as_deref()), ("C-1", Some("B-1")));

    let shipment = s.shipment(&[first]);
    assert_eq!(s.boss.post("/api/pcr/shipments", shipment.clone()).await.read::<String>(), "E-000001");
    s.boss.post("/api/pcr/shipments", shipment.clone()).await.fails(StatusCode::CONFLICT, "samples_changed");
    let samples = s.samples().await;
    assert_eq!((samples.samples[1].state(), samples.samples[0].state()), (SampleState::Sent, SampleState::New));
    assert_eq!(samples.laboratories, ["Lab Central"]);

    // One wrong answer stops all of them.
    let wrong = s.tests(&[(first, 7, 1, 2), (second, 5, 1, 0)]);
    s.boss.post("/api/pcr/tests", wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "result_mismatch");
    let right = s.tests(&[(first, 7, 1, 2)]);
    s.boss.post("/api/pcr/tests", right).await.read::<()>();
    assert_eq!(s.samples().await.samples.iter().find(|x| x.id == first).unwrap().state(), SampleState::Repeat);
    let report = s.prevalence().await;
    assert_eq!((report.quadrants[0].tested, report.quadrants[0].pending), (Tested { positive: 7, negative: 1 }, 7));

    // What was invalid can travel again, and only those are answered.
    s.boss.post("/api/pcr/shipments", shipment).await.read::<String>();
    let repeated = s.tests(&[(first, 1, 1, 0)]);
    s.boss.post("/api/pcr/tests", repeated.clone()).await.read::<()>();
    s.boss.post("/api/pcr/tests", repeated).await.fails(StatusCode::CONFLICT, "samples_changed");
    let report = s.prevalence().await;
    assert_eq!((report.quadrants[0].tested, report.quadrants[0].pending), (Tested { positive: 8, negative: 2 }, 5));
    assert_eq!((report.trend.len(), report.trend[11].1), (12, Tested { positive: 8, negative: 2 }));

    let history = s.boss.get("/api/history/B-1").await.read::<Page<VisitHistory>>().rows;
    let tested = history[0].steps.iter().filter(|step| matches!(step.what, What::Tested { .. })).count();
    assert!(tested == 2 && history[0].steps.iter().any(|x| matches!(x.what, What::Sampled { quantity: 10, .. })));

    let void = format!("/api/pcr/samples/{first}/void");
    s.boss.post(&void, json!({ "reason": "Tubo equivocado" })).await.read::<()>();
    s.boss.post(&void, json!({ "reason": "Otra vez" })).await.fails(StatusCode::CONFLICT, "already_resolved");
    assert_eq!(s.prevalence().await.quadrants[0].tested, Tested::default());
    assert_eq!(s.samples().await.samples.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn samples_are_checked_and_private(pool: PgPool) {
    let mut s = setup(&pool, "norte").await;
    let mut other = setup(&pool, "sur").await;
    let quadrant = json!({ "quadrant": s.quadrant });
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    for (sample, code) in [
        (s.sample(quadrant.clone(), 0), "invalid_sample_quantity"),
        (s.sample(json!({ "bag": "B-9" }), 5), "unknown_bag"),
        (s.sample(json!({ "bag": "B-2" }), 5), "bag_without_quadrant"),
        (s.sample(json!({ "quadrant": other.quadrant }), 5), "unknown_quadrant"),
    ] {
        s.boss.post("/api/pcr/samples", sample).await.fails(unprocessable, code);
    }
    let mut future = s.sample(quadrant.clone(), 5);
    future["collected_on"] = json!(s.today + Duration::days(1));
    s.boss.post("/api/pcr/samples", future).await.fails(unprocessable, "invalid_past_date");

    s.boss.post("/api/pcr/samples", s.sample(quadrant, 5)).await.read::<String>();
    let id = s.samples().await.samples[0].id;
    let theirs = other.tests(&[(id, 5, 0, 0)]);
    other.boss.post("/api/pcr/tests", theirs).await.fails(StatusCode::CONFLICT, "samples_changed");
    let theirs = other.shipment(&[id]);
    other.boss.post("/api/pcr/shipments", theirs).await.fails(StatusCode::CONFLICT, "samples_changed");
    let void = format!("/api/pcr/samples/{id}/void");
    other.boss.post(&void, json!({ "reason": "Ajena" })).await.fails(StatusCode::NOT_FOUND, "not_found");

    // Supervisors read the prevalence. The lab writes the results.
    join(&pool, s.organization, "sup@norte.test", "supervisor").await;
    let mut supervisor = Client::new(&pool).await;
    supervisor.login("sup@norte.test", PASSWORD).await;
    let samples = format!("/api/pcr/samples?center_id={}", s.center);
    supervisor.get(&samples).await.fails(StatusCode::FORBIDDEN, "forbidden");
    let report = format!("/api/prevalence?center_id={}&on={}&weeks=4", s.center, s.today);
    assert_eq!(supervisor.get(&report).await.read::<Prevalence>().quadrants[0].pending, 5);
    let strange = report.replace("weeks=4", "weeks=5");
    supervisor.get(&strange).await.fails(unprocessable, "invalid_period");
}

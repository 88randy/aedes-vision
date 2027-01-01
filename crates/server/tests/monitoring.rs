//! Monitoring quality: trap density, how much of the network is read, and the effort behind each week.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    monitoring::{Phase, Report},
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
    /// A quadrant of two square kilometres, with two blocks and four ovitraps inside it.
    quadrant: Uuid,
    points: [Uuid; 4],
    today: Date,
}

fn square(left: f64, bottom: f64, side: f64) -> Value {
    json!([[
        [left, bottom],
        [left + side, bottom],
        [left + side, bottom + side],
        [left, bottom + side],
        [left, bottom]
    ]])
}

async fn setup(pool: &PgPool, name: &str) -> Setup {
    let (mut boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    join(pool, organization, &format!("campo@{name}.test"), "field").await;
    Seed::default().save(pool, organization).await;
    let center = boss.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let (quadrant, blocks) = (Uuid::now_v7(), [Uuid::now_v7(), Uuid::now_v7()]);
    sqlx::query("insert into area (id, organization_id, center_id, kind, code) values ($1, $2, $3, 'quadrant', 'C-1')")
        .bind(quadrant)
        .bind(organization)
        .bind(center)
        .execute(pool)
        .await
        .unwrap();
    for (n, id) in blocks.iter().enumerate() {
        sqlx::query(
            "insert into area (id, organization_id, center_id, kind, quadrant_id, code)
             values ($1, $2, $3, 'block', $4, $5)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(quadrant)
        .bind(format!("C-1-M{}", n + 1))
        .execute(pool)
        .await
        .unwrap();
    }
    for (id, shape, m2) in [
        (quadrant, square(0.0, 0.0, 0.1), 2_000_000.0),
        (blocks[0], square(0.0, 0.0, 0.05), 500_000.0),
        (blocks[1], square(0.05, 0.05, 0.05), 500_000.0),
    ] {
        sqlx::query(
            "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
             select $1, $2, 1, $3, $4, 1, m.id from membership m where m.organization_id = $1 order by m.id limit 1",
        )
        .bind(organization)
        .bind(id)
        .bind(&shape)
        .bind(m2)
        .execute(pool)
        .await
        .unwrap();
    }
    // Four ovitraps, two in each block.
    let points = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
    for (n, id) in points.iter().enumerate() {
        sqlx::query(
            "insert into sampling_point (id, organization_id, center_id, block_id, code, name, latitude, longitude,
                                         created_at)
             values ($1, $2, $3, $4, $5, $6, 0.01, 0.01, now() - interval '400 days')",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(blocks[n / 2])
        .bind(format!("OV-{}", n + 1))
        .bind(format!("Ovitrampa {}", n + 1))
        .execute(pool)
        .await
        .unwrap();
    }
    // The seed leaves a visit and a point of its own; the network of this test is only the four ovitraps.
    sqlx::query("delete from visit where organization_id = $1").bind(organization).execute(pool).await.unwrap();
    sqlx::query("delete from sampling_point where organization_id = $1 and code = 'P-1'")
        .bind(organization)
        .execute(pool)
        .await
        .unwrap();
    let today: Date = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1")
        .fetch_one(pool)
        .await
        .unwrap();
    Setup { boss, organization, center, quadrant, points, today }
}

impl Setup {
    async fn report(&mut self) -> Report {
        self.boss.get(&format!("/api/monitoring?center_id={}", self.center)).await.read()
    }

    /// Somebody went to the point and read it, so many days ago.
    async fn read(&self, pool: &PgPool, point: Uuid, days_ago: i64) {
        sqlx::query(
            "insert into visit (id, organization_id, center_id, point_id, workday_id, device_id, membership_id,
                                result, has_eggs, bag_code, device_time, clock_offset_s)
             select $1, $2, $3, $4, w.id, w.device_id, w.membership_id, 'collected', true, $5, $6, 0
             from (select * from workday where organization_id = $2 limit 1) w",
        )
        .bind(Uuid::now_v7())
        .bind(self.organization)
        .bind(self.center)
        .bind(point)
        .bind(format!("B-{}", Uuid::now_v7().simple().to_string()[20..].to_uppercase()))
        .bind((self.today - Duration::days(days_ago)).with_hms(18, 0, 0).unwrap().assume_utc())
        .execute(pool)
        .await
        .unwrap();
    }

    /// Mosquitoes of the quadrant sent to the laboratory, and what the laboratory answered.
    async fn screened(&self, pool: &PgPool, days_ago: i64, quantity: i32, positive: i32, negative: i32) {
        let sample = Uuid::now_v7();
        sqlx::query(
            "insert into pcr_sample (id, organization_id, center_id, quadrant_id, code, stage, method,
                                     collected_on, quantity, created_by)
             select $1, $2, $3, $4, $5, 'adult', 'trapped_adults', $6, $7, m.id from membership m
             where m.organization_id = $2 order by m.id limit 1",
        )
        .bind(sample)
        .bind(self.organization)
        .bind(self.center)
        .bind(self.quadrant)
        .bind(format!("W-{:06}", days_ago + 100))
        .bind(self.today - Duration::days(days_ago))
        .bind(quantity)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "insert into pcr_test (sample_id, attempt, organization_id, positive, negative, invalid, tested_on,
                                   recorded_by)
             select $1, 1, $2, $3, $4, 0, $5, m.id from membership m
             where m.organization_id = $2 order by m.id limit 1",
        )
        .bind(sample)
        .bind(self.organization)
        .bind(positive)
        .bind(negative)
        .bind(self.today - Duration::days(days_ago))
        .execute(pool)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn density_is_the_traps_over_the_ground_they_stand_on(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let report = one.report().await;
    assert_eq!(report.areas.len(), 1);
    let area = &report.areas[0];
    assert_eq!((area.points, area.all_points), (4, 4));
    assert!((area.area_km2() - 2.0).abs() < 1e-9);
    assert!((area.points_per_km2().unwrap() - 2.0).abs() < 1e-9);
    assert!((report.points_per_km2().unwrap() - 2.0).abs() < 1e-9);
    assert_eq!(area.phase, Phase::Before, "a quadrant starts before any release");
    assert_eq!(report.weeks.len(), 52, "a year of weeks, even with nothing in them");
    assert!(report.weeks.iter().all(|week| week.points == 4 && week.read == 0));
    assert_eq!(report.coverage(), Some(0.0), "a network nobody reads covers nothing");
    assert_eq!(report.never_read().count(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_trap_in_no_block_is_still_read_and_listed(pool: PgPool) {
    let mut one = setup(&pool, "nueve").await;
    sqlx::query(
        "insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude, created_at)
         values (gen_random_uuid(), $1, $2, 'OV-9', 'Sin manzana', 0.01, 0.01, now() - interval '400 days')",
    )
    .bind(one.organization)
    .bind(one.center)
    .execute(&pool)
    .await
    .unwrap();
    let report = one.report().await;
    assert_eq!(report.loose_points, 1);
    assert_eq!((report.placed_points(), report.points()), (4, 5), "the quadrant counts four, the center five");
    assert!((report.points_per_km2().unwrap() - 2.0).abs() < 1e-9, "a point that stands nowhere has no density");
    assert_eq!(report.weeks.last().unwrap().points, 5, "a week can still read it");
    let loose = report.stale.iter().find(|point| point.code == "OV-9").unwrap();
    assert_eq!(loose.area_code, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn reading_coverage_is_counted_week_by_week(pool: PgPool) {
    let mut one = setup(&pool, "dos").await;
    for point in &one.points[..3] {
        one.read(&pool, *point, 3).await;
    }
    one.read(&pool, one.points[0], 10).await;
    let report = one.report().await;
    let week = report.weeks.last().unwrap();
    assert_eq!((week.points, week.read), (4, 3));
    assert!((week.coverage().unwrap() - 0.75).abs() < 1e-9);
    assert_eq!(week.unread(), 1);
    assert_eq!((week.visits, week.collected), (3, 3), "the effort behind the week");
    // The week before holds the single earlier reading, and the ones before that are zeros, not holes.
    let before = &report.weeks[report.weeks.len() - 2];
    assert_eq!((before.points, before.read), (4, 1));
    assert_eq!(report.weeks[0].coverage(), Some(0.0));
    assert_eq!(report.areas[0].last_read_on, Some(one.today - Duration::days(3)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn points_nobody_reads_are_listed_with_how_long_they_waited(pool: PgPool) {
    let mut one = setup(&pool, "tres").await;
    // Two read today, one read a month ago, one never read.
    one.read(&pool, one.points[0], 0).await;
    one.read(&pool, one.points[1], 0).await;
    one.read(&pool, one.points[2], 30).await;
    let report = one.report().await;
    let codes: Vec<&str> = report.stale.iter().map(|point| point.code.as_str()).collect();
    assert_eq!(codes, ["OV-4", "OV-3"], "never read first, then the one that waited longest");
    assert_eq!(report.stale[0].weeks_unread(report.today), None);
    assert_eq!(report.stale[1].weeks_unread(report.today), Some(4));
    assert_eq!(report.stale[1].area_code.as_deref(), Some("C-1"));
    assert_eq!(report.areas[0].stale_points, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_phase_says_how_often_the_traps_mean_to_be_read(pool: PgPool) {
    let mut one = setup(&pool, "cuatro").await;
    // Every trap read a fortnight apart: fine after the releases, late while releasing.
    for days_ago in [28, 14, 0] {
        for point in one.points {
            one.read(&pool, point, days_ago).await;
        }
    }
    let path = format!("/api/monitoring/areas/{}", one.quadrant);
    assert_eq!(one.boss.put(&path, json!({ "phase": "releasing" })).await.status, StatusCode::OK);
    let report = one.report().await;
    assert_eq!(report.areas[0].phase, Phase::Releasing);
    assert_eq!(report.areas[0].median_interval_days, Some(14));
    assert_eq!(report.frequency.every_days(Phase::Releasing), 7, "what the organization means to keep");
    assert_eq!(report.areas[0].drifts(&report.frequency), Some(true));
    assert_eq!(report.drifting().count(), 1);

    assert_eq!(one.boss.put(&path, json!({ "phase": "after" })).await.status, StatusCode::OK);
    let report = one.report().await;
    assert_eq!(report.areas[0].phase, Phase::After);
    assert_eq!(report.frequency.every_days(Phase::After), 14);
    assert_eq!(report.areas[0].drifts(&report.frequency), Some(false), "a fortnight is what this phase asks for");
    assert_eq!(report.drifting().count(), 0);
    assert!(report.stale.is_empty(), "everything was read today");
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_week_says_how_many_mosquitoes_are_behind_it(pool: PgPool) {
    let mut one = setup(&pool, "cinco").await;
    one.read(&pool, one.points[0], 2).await;
    one.screened(&pool, 2, 30, 20, 8).await;
    one.screened(&pool, 9, 10, 4, 6).await;
    let report = one.report().await;
    let week = report.weeks.last().unwrap();
    assert_eq!((week.samples, week.mosquitoes), (1, 28), "a sample counts the mosquitoes the laboratory answered");
    assert_eq!(report.samples(), 2);
    assert_eq!(report.mosquitoes(), 38);
    assert_eq!(report.visits(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_organization_never_sees_the_network_of_another(pool: PgPool) {
    let mut one = setup(&pool, "seis").await;
    let mut two = setup(&pool, "siete").await;
    assert_eq!(two.boss.get(&format!("/api/monitoring?center_id={}", one.center)).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        two.boss.put(&format!("/api/monitoring/areas/{}", one.quadrant), json!({ "phase": "releasing" })).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(one.report().await.areas[0].phase, Phase::Before, "nothing of the other organization got through");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_field_does_not_read_the_monitoring_report(pool: PgPool) {
    let one = setup(&pool, "ocho").await;
    let mut hand = Client::new(&pool).await;
    hand.login("campo@ocho.test", PASSWORD).await;
    assert_eq!(hand.get(&format!("/api/monitoring?center_id={}", one.center)).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        hand.put(&format!("/api/monitoring/areas/{}", one.quadrant), json!({ "phase": "after" })).await.status,
        StatusCode::FORBIDDEN
    );
}

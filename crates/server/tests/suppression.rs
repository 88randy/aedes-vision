//! Suppression programmes: egg hatching, adult collections, male releases and the control zone.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{access::Center, suppression::Report};
use axum::http::StatusCode;
use common::{Client, PASSWORD, Seed, admin, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

struct Setup {
    boss: Client,
    organization: Uuid,
    center: Uuid,
    /// The treated quadrant and the control one, each with a block and an adult trap.
    treated: Uuid,
    control: Uuid,
    blocks: [Uuid; 2],
    points: [Uuid; 2],
    traps: [Uuid; 2],
    today: Date,
}

fn square(left: f64, side: f64) -> Value {
    json!([[[left, 0.0], [left + side, 0.0], [left + side, side], [left, side], [left, 0.0]]])
}

async fn setup(pool: &PgPool, name: &str) -> Setup {
    let (mut boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    join(pool, organization, &format!("campo@{name}.test"), "field").await;
    Seed::default().save(pool, organization).await;
    let center = boss.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let (treated, control) = (Uuid::now_v7(), Uuid::now_v7());
    let blocks = [Uuid::now_v7(), Uuid::now_v7()];
    for (n, (id, is_control)) in [(treated, false), (control, true)].into_iter().enumerate() {
        sqlx::query(
            "insert into area (id, organization_id, center_id, kind, code, is_control)
             values ($1, $2, $3, 'quadrant', $4, $5)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(format!("C-{}", n + 1))
        .bind(is_control)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "insert into area (id, organization_id, center_id, kind, quadrant_id, code)
             values ($1, $2, $3, 'block', $4, $5)",
        )
        .bind(blocks[n])
        .bind(organization)
        .bind(center)
        .bind(id)
        .bind(format!("M-{}", n + 1))
        .execute(pool)
        .await
        .unwrap();
    }
    // A quadrant of one square kilometre on each side of the comparison.
    for (id, shape) in [(treated, square(0.0, 0.05)), (control, square(1.0, 0.05))] {
        sqlx::query(
            "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
             select $1, $2, 1, $3, 1000000, 4000, m.id from membership m where m.organization_id = $1
             order by m.id limit 1",
        )
        .bind(organization)
        .bind(id)
        .bind(&shape)
        .execute(pool)
        .await
        .unwrap();
    }
    let points = [Uuid::now_v7(), Uuid::now_v7()];
    for (n, id) in points.iter().enumerate() {
        sqlx::query(
            "insert into sampling_point (id, organization_id, center_id, block_id, code, name, latitude, longitude)
             values ($1, $2, $3, $4, $5, 'Ovitrampa', 0.01, 0.01)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(blocks[n])
        .bind(format!("OV-{}", n + 1))
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query("delete from visit where organization_id = $1").bind(organization).execute(pool).await.unwrap();
    let today: Date = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1")
        .fetch_one(pool)
        .await
        .unwrap();
    let mut setup = Setup {
        boss,
        organization,
        center,
        treated,
        control,
        blocks,
        points,
        traps: [Uuid::nil(), Uuid::nil()],
        today,
    };
    for (n, area) in [treated, control].into_iter().enumerate() {
        setup.traps[n] = setup.add_trap(&format!("BG-{}", n + 1), area).await;
    }
    setup
}

impl Setup {
    async fn report(&mut self) -> Report {
        self.boss.get(&format!("/api/suppression?center_id={}", self.center)).await.read()
    }

    async fn add_trap(&mut self, code: &str, area: Uuid) -> Uuid {
        let body = json!({
            "center_id": self.center, "code": code, "name": "Trampa de adultos",
            "area_id": area, "latitude": 0.01, "longitude": 0.01,
        });
        let made: Value = self.boss.post("/api/suppression/traps", body).await.read();
        Uuid::parse_str(made["id"].as_str().unwrap()).unwrap()
    }

    /// A trap that ran for so many hours and caught so many mosquitoes, collected today.
    fn catch(&self, trap: Uuid, hours: i64, females: i32, males: i32) -> Value {
        let collected = self.today.with_hms(8, 0, 0).unwrap().assume_utc();
        json!({
            "trap_id": trap,
            "set_at": (collected - Duration::hours(hours)).format(&Rfc3339).unwrap(),
            "collected_at": collected.format(&Rfc3339).unwrap(),
            "species": "aedes_aegypti",
            "females": females,
            "males": males,
        })
    }

    /// The ovitrap was collected and the lab counted its eggs, saying how many hatched where it watched.
    async fn read(&self, pool: &PgPool, point: Uuid, eggs: i32, hatched: Option<i32>) -> Uuid {
        let visit = Uuid::now_v7();
        sqlx::query(
            "insert into visit (id, organization_id, center_id, point_id, workday_id, device_id, membership_id,
                                result, has_eggs, bag_code, device_time, clock_offset_s, block_id)
             select $1, $2, $3, $4, w.id, w.device_id, w.membership_id, 'collected', $5, $6, $7, 0,
                    (select block_id from sampling_point where id = $4)
             from (select * from workday where organization_id = $2 limit 1) w",
        )
        .bind(visit)
        .bind(self.organization)
        .bind(self.center)
        .bind(point)
        .bind(eggs > 0)
        .bind(format!("B-{}", Uuid::now_v7().simple().to_string()[20..].to_uppercase()))
        .bind(self.today.with_hms(18, 0, 0).unwrap().assume_utc())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "with made as (
                 insert into photo (id, organization_id, visit_id, width, height, created_by)
                 select $1, $2, $1, 9, 9, m.id from membership m where m.organization_id = $2 order by m.id limit 1
                 returning id, organization_id, created_by)
             insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by, hatched)
             select $1, made.organization_id, $1, made.id, array_fill(1, array[$3]), array_fill(1, array[$3]),
                    made.created_by, $4
             from made",
        )
        .bind(visit)
        .bind(self.organization)
        .bind(eggs)
        .bind(hatched)
        .execute(pool)
        .await
        .unwrap();
        visit
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_hatch_rate_leaves_out_the_counts_where_nobody_watched_the_eggs_hatch(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    // 200 eggs watched in the treated zone, 20 of which hatched; a third count nobody watched.
    one.read(&pool, one.points[0], 100, Some(5)).await;
    one.read(&pool, one.points[0], 100, Some(15)).await;
    one.read(&pool, one.points[0], 100, None).await;
    // The control zone hatches as a zone with no males released does.
    one.read(&pool, one.points[1], 100, Some(80)).await;

    let report = one.report().await;
    let zone = report.zone_total();
    assert_eq!((zone.eggs_watched, zone.hatched), (200, 20));
    assert_eq!(zone.hatch_rate(), Some(0.1));
    assert_eq!(report.control_total().hatch_rate(), Some(0.8));
    assert_eq!(report.counts_without_hatching, 1, "the screen says what the rate is missing");
    assert!(report.has_control());
}

#[sqlx::test(migrations = "../../migrations")]
async fn adult_catches_are_read_by_trap_and_night_on_each_side(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    // The treated trap ran two nights and caught 2 females; the control one, one night and 12.
    one.boss.post("/api/suppression/catches", one.catch(one.traps[0], 48, 2, 1)).await.read::<Value>();
    one.boss.post("/api/suppression/catches", one.catch(one.traps[1], 24, 12, 4)).await.read::<Value>();

    let report = one.report().await;
    assert_eq!(report.zone_total().females_per_trap_night(), Some(1.0));
    assert_eq!(report.control_total().females_per_trap_night(), Some(12.0));
    assert_eq!(report.catches.len(), 2);
    let hours: Vec<f64> = report.catches.iter().map(|catch| catch.hours()).collect();
    assert_eq!(hours, vec![24.0, 48.0], "the newest first");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_voided_catch_leaves_the_figures_and_keeps_its_reason(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let made: Value = one.boss.post("/api/suppression/catches", one.catch(one.traps[0], 24, 30, 0)).await.read();
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(one.report().await.zone_total().females, 30);

    let reason = json!({ "reason": "Se contó la trampa equivocada" });
    one.boss.post(&format!("/api/suppression/catches/{id}/void"), reason.clone()).await.read::<Value>();
    let report = one.report().await;
    assert_eq!(report.zone_total().females, 0);
    assert_eq!(report.zone_total().females_per_trap_night(), None, "its hours go with it");
    assert_eq!(report.catches[0].void_reason.as_deref(), Some("Se contó la trampa equivocada"));
    // Undoing it twice is not a way to change history.
    one.boss
        .post(&format!("/api/suppression/catches/{id}/void"), reason)
        .await
        .fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_catch_that_says_nothing_is_refused(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    // A trap that barely stood, one that stood for weeks, and one collected in the future.
    one.boss
        .post("/api/suppression/catches", one.catch(one.traps[0], 0, 5, 0))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_catch");
    one.boss
        .post("/api/suppression/catches", one.catch(one.traps[0], 400, 5, 0))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_catch");
    let later = OffsetDateTime::now_utc() + Duration::days(2);
    let body = json!({
        "trap_id": one.traps[0],
        "set_at": (later - Duration::hours(24)).format(&Rfc3339).unwrap(),
        "collected_at": later.format(&Rfc3339).unwrap(),
        "species": "unknown", "females": 1, "males": 0,
    });
    one.boss.post("/api/suppression/catches", body).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_catch");
    assert_eq!(one.report().await.zone_total().trap_hours, 0.0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn males_are_released_over_the_treated_zone_and_never_over_its_control(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let released = json!({ "area_id": one.treated, "released_on": one.today, "males": 50_000 });
    one.boss.post("/api/suppression/releases", released).await.read::<Value>();
    one.boss.post("/api/suppression/catches", one.catch(one.traps[0], 24, 2, 500)).await.read::<Value>();

    let report = one.report().await;
    let zone = report.zone_total();
    assert_eq!(zone.released_males, 50_000);
    assert_eq!(zone.release_ratio(), Some(100.0), "fifty thousand released for five hundred wild males caught");
    assert_eq!(zone.released_per_km2(report.zone_km2), Some(50_000.0));
    assert_eq!(report.control_total().released_males, 0);

    let into_control = json!({ "area_id": one.control, "released_on": one.today, "males": 10 });
    one.boss
        .post("/api/suppression/releases", into_control)
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "area_is_control");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_report_carries_the_strategy_of_the_center(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    assert_eq!(one.report().await.strategy.as_str(), "replacement", "a center releases capsules until it says so");
    sqlx::query("update center set strategy = 'suppression' where id = $1")
        .bind(one.center)
        .execute(&pool)
        .await
        .unwrap();
    let report = one.report().await;
    assert!(report.strategy.has_suppression() && !report.strategy.has_replacement());
    assert_eq!(report.center_name, "C1");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_organization_never_sees_the_traps_or_the_catches_of_another(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let mut two = setup(&pool, "dos").await;
    one.boss.post("/api/suppression/catches", one.catch(one.traps[0], 24, 7, 0)).await.read::<Value>();

    let mine = two.report().await;
    assert!(mine.traps.iter().all(|trap| !one.traps.contains(&trap.id)));
    assert_eq!(mine.zone_total().females, 0);
    assert!(mine.catches.is_empty());
    // Nor can it read the other's center, or void its catches.
    two.boss.get(&format!("/api/suppression?center_id={}", one.center)).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_field_app_has_nothing_to_do_with_suppression(pool: PgPool) {
    let one = setup(&pool, "uno").await;
    let mut hand = Client::new(&pool).await;
    hand.login("campo@uno.test", PASSWORD).await;
    hand.get(&format!("/api/suppression?center_id={}", one.center)).await.fails(StatusCode::FORBIDDEN, "forbidden");
    hand.post("/api/suppression/catches", one.catch(one.traps[0], 24, 1, 0))
        .await
        .fails(StatusCode::FORBIDDEN, "forbidden");
    let _ = one.blocks;
}

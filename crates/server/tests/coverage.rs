//! Coverage: the ground of each area, the density of the releases, and how closely the plan was kept.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{access::Center, coverage::Report, releases::Skip};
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
    /// A quadrant of one square kilometre, with two blocks inside it.
    quadrant: Uuid,
    blocks: [Uuid; 2],
    points: [Uuid; 2],
    today: Date,
}

/// A square of about one square kilometre, in a corner of the world where nothing else lives.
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
    // The quadrant covers a tenth of a degree; each block covers a half of its width.
    let shapes =
        [(quadrant, square(0.0, 0.0, 0.1)), (blocks[0], square(0.0, 0.0, 0.05)), (blocks[1], square(0.05, 0.05, 0.05))];
    for (id, shape) in shapes {
        sqlx::query(
            "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
             select $1, $2, 1, $3, $4, 1, m.id from membership m where m.organization_id = $1 order by m.id limit 1",
        )
        .bind(organization)
        .bind(id)
        .bind(&shape)
        .bind(if id == quadrant { 2_000_000.0 } else { 500_000.0 })
        .execute(pool)
        .await
        .unwrap();
    }
    // Two release points, each inside one of the blocks.
    let points = [Uuid::now_v7(), Uuid::now_v7()];
    for (n, (id, at)) in points.iter().zip([(0.01, 0.01), (0.06, 0.06)]).enumerate() {
        sqlx::query(
            "insert into release_point (id, organization_id, center_id, quadrant_id, code, latitude, longitude)
             values ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(quadrant)
        .bind(format!("L-{}", n + 1))
        .bind(at.1)
        .bind(at.0)
        .execute(pool)
        .await
        .unwrap();
    }
    // A lot whose capsules hold ten eggs each, so the eggs can be counted.
    sqlx::query(
        "insert into capsule_lot (id, organization_id, center_id, code, made_on, quantity, eggs_per_capsule,
                                  created_by)
         select gen_random_uuid(), $1, $2, 'M-000001', current_date, 100000, 10, m.id from membership m
         where m.organization_id = $1 order by m.id limit 1",
    )
    .bind(organization)
    .bind(center)
    .execute(pool)
    .await
    .unwrap();
    let today: Date = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1")
        .fetch_one(pool)
        .await
        .unwrap();
    Setup { boss, organization, center, quadrant, blocks, points, today }
}

impl Setup {
    async fn report(&mut self) -> Report {
        self.boss.get(&format!("/api/coverage?center_id={}", self.center)).await.read()
    }

    /// A release plan for a point, some days ago.
    async fn plan(&self, pool: &PgPool, point: Uuid, days_ago: i64) -> Uuid {
        let id = Uuid::now_v7();
        sqlx::query(
            "insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity,
                                       created_by)
             select $1, $2, $3, $4, m.id, $5, 100, m.id from membership m
             where m.organization_id = $2 order by m.id limit 1",
        )
        .bind(id)
        .bind(self.organization)
        .bind(self.center)
        .bind(point)
        .bind(self.today - Duration::days(days_ago))
        .execute(pool)
        .await
        .unwrap();
        id
    }

    /// What happened at a point: released capsules, or a skip with its reason.
    async fn happened(&self, pool: &PgPool, point: Uuid, days_ago: i64, quantity: Option<i32>, skip: Option<&str>) {
        sqlx::query(
            "insert into release (id, organization_id, center_id, point_id, workday_id, device_id, membership_id,
                                  lot_id, quantity, skipped, device_time, clock_offset_s)
             select $1, $2, $3, $4, w.id, w.device_id, w.membership_id,
                    case when $5::integer is not null then l.id end, $5, $6::release_skip, $7, 0
             from (select * from workday where organization_id = $2 limit 1) w
             left join capsule_lot l on l.organization_id = $2",
        )
        .bind(Uuid::now_v7())
        .bind(self.organization)
        .bind(self.center)
        .bind(point)
        .bind(quantity)
        .bind(skip)
        .bind((self.today - Duration::days(days_ago)).with_hms(18, 0, 0).unwrap().assume_utc())
        .execute(pool)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn ground_points_and_blocks_come_from_what_was_drawn(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let report = one.report().await;
    assert_eq!(report.areas.len(), 1, "only the quadrants are listed");
    let area = &report.areas[0];
    assert_eq!(area.id, one.quadrant);
    assert!((area.area_km2() - 2.0).abs() < 1e-9);
    assert_eq!(area.active_release_points, 2);
    assert_eq!(area.blocks, 2);
    assert_eq!(area.blocks_with_release, 2, "each point falls inside one block");
    assert!((area.points_per_km2().unwrap() - 1.0).abs() < 1e-9);
    assert_eq!(area.last_release_on, None);
    assert_eq!(report.untouched(), 0);
    assert_eq!(report.weeks.len(), 52, "a year of weeks, even with nothing in them");
    assert!(report.weeks.iter().all(|week| week.planned == 0 && week.released == 0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_plan_and_what_happened_are_counted_week_by_week(pool: PgPool) {
    let mut one = setup(&pool, "dos").await;
    for point in one.points {
        one.plan(&pool, point, 3).await;
    }
    one.happened(&pool, one.points[0], 3, Some(120), None).await;
    one.happened(&pool, one.points[1], 3, None, Some("weather")).await;
    let report = one.report().await;
    let week = report.weeks.last().unwrap();
    assert_eq!((week.planned, week.released, week.skipped), (2, 1, 1));
    assert_eq!(week.capsules, 120);
    assert_eq!(week.points_reached, 1);
    assert_eq!(week.skips, vec![(Skip::Weather, 1)]);
    assert_eq!(week.unanswered(), 0);
    assert!((report.adherence().unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(report.skips(), vec![(Skip::Weather, 1)]);
    assert!((report.capsules_per_km2().unwrap() - 60.0).abs() < 1e-9);
    assert_eq!(report.areas[0].last_release_on, Some(one.today - Duration::days(3)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_interval_kept_comes_from_the_days_between_rounds(pool: PgPool) {
    let mut one = setup(&pool, "tres").await;
    for days_ago in [21, 14, 7] {
        one.happened(&pool, one.points[0], days_ago, Some(50), None).await;
    }
    let report = one.report().await;
    assert_eq!(report.areas[0].median_interval_days, Some(7));
    assert_eq!(report.median_interval_days(), Some(7));
    assert_eq!(report.release_every_days, 7, "what the organization means to keep");
    assert_eq!(report.areas[0].weeks_since_release(report.today), Some(1));
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_are_saved_with_their_source_and_year_or_not_at_all(pool: PgPool) {
    let mut one = setup(&pool, "cuatro").await;
    let path = format!("/api/coverage/areas/{}", one.quadrant);
    let people = json!({ "people": { "residents": 9000, "households": 2700, "source": "Censo", "year": 2020 } });
    assert_eq!(one.boss.put(&path, people).await.status, StatusCode::OK);
    let report = one.report().await;
    let saved = report.areas[0].people.clone().unwrap();
    assert_eq!((saved.residents, saved.households, saved.year), (Some(9000), Some(2700), 2020));
    assert_eq!(report.total_residents(), Some(9000));
    assert_eq!(report.without_people(), 0);
    // A figure with no source, or with no figure at all, is refused.
    for bad in [
        json!({ "people": { "residents": 9000, "households": null, "source": " ", "year": 2020 } }),
        json!({ "people": { "residents": null, "households": null, "source": "Censo", "year": 2020 } }),
        json!({ "people": { "residents": 9000, "households": null, "source": "Censo", "year": 1800 } }),
    ] {
        assert_eq!(one.boss.put(&path, bad.clone()).await.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    // Saving nothing clears what was there.
    assert_eq!(one.boss.put(&path, json!({ "people": null })).await.status, StatusCode::OK);
    let report = one.report().await;
    assert_eq!(report.areas[0].people, None);
    assert_eq!(report.total_residents(), None);
    assert_eq!(report.without_people(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_organization_never_sees_the_ground_of_another(pool: PgPool) {
    let mut one = setup(&pool, "cinco").await;
    let mut two = setup(&pool, "seis").await;
    assert_eq!(
        two.boss.get(&format!("/api/coverage?center_id={}", one.center)).await.status,
        StatusCode::NOT_FOUND,
        "the center of another organization does not exist here"
    );
    assert_eq!(
        two.boss.put(&format!("/api/coverage/areas/{}", one.quadrant), json!({ "people": null })).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(one.report().await.areas.len(), 1);
    assert_eq!(two.report().await.areas.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_courier_does_not_read_the_coverage_of_the_center(pool: PgPool) {
    let one = setup(&pool, "siete").await;
    join(&pool, one.organization, "mano@siete.test", "field").await;
    let mut hand = Client::new(&pool).await;
    hand.login("mano@siete.test", PASSWORD).await;
    assert_eq!(
        hand.get(&format!("/api/coverage?center_id={}", one.center)).await.status,
        StatusCode::FORBIDDEN,
        "coverage is for supervision, not for the field"
    );
    let _ = one.blocks;
}

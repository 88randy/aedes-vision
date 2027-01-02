//! The programme of a center: every quadrant with the indicators of the other screens, and the same as a file.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{access::Center, monitoring::Phase, programme::Programme, wolbachia::Standing};
use axum::http::StatusCode;
use common::{Client, Seed, admin, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration};
use uuid::Uuid;

struct Setup {
    boss: Client,
    organization: Uuid,
    center: Uuid,
    /// Two square kilometres of quadrant, with a block and a release point inside it, and an empty one beside.
    quadrant: Uuid,
    block: Uuid,
    point: Uuid,
    empty: Uuid,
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
    Seed { point: "P-1", bag: Some("B-000001"), has_eggs: true, ..Seed::default() }.save(pool, organization).await;
    let center = boss.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let (quadrant, empty, block) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    for (id, kind, parent, code) in [
        (quadrant, "quadrant", None, "C-1"),
        (empty, "quadrant", None, "C-2"),
        (block, "block", Some(quadrant), "C-1-M1"),
    ] {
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
    for (id, side, m2) in [(quadrant, 0.1, 2_000_000.0), (empty, 0.1, 1_000_000.0), (block, 0.05, 500_000.0)] {
        sqlx::query(
            "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
             select $1, $2, 1, $3, $4, 1, m.id from membership m where m.organization_id = $1 order by m.id limit 1",
        )
        .bind(organization)
        .bind(id)
        .bind(square(0.0, 0.0, side))
        .bind(m2)
        .execute(pool)
        .await
        .unwrap();
    }
    // The ovitrap of the seed belongs to the block, so its readings count in the quadrant.
    sqlx::query("update sampling_point set block_id = $1 where organization_id = $2")
        .bind(block)
        .bind(organization)
        .execute(pool)
        .await
        .unwrap();
    let point = Uuid::now_v7();
    sqlx::query(
        "insert into release_point (id, organization_id, center_id, quadrant_id, code, latitude, longitude)
         values ($1, $2, $3, $4, 'L-1', 0.01, 0.01)",
    )
    .bind(point)
    .bind(organization)
    .bind(center)
    .bind(quadrant)
    .execute(pool)
    .await
    .unwrap();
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
    Setup { boss, organization, center, quadrant, block, point, empty, today }
}

impl Setup {
    async fn read(&mut self, weeks: i64) -> Programme {
        let from = self.today - Duration::weeks(weeks);
        let path = format!("/api/programme?center_id={}&from={from}&to={}", self.center, self.today);
        self.boss.get(&path).await.read()
    }

    async fn csv(&mut self, weeks: i64) -> String {
        let from = self.today - Duration::weeks(weeks);
        let path = format!("/api/programme.csv?center_id={}&from={from}&to={}", self.center, self.today);
        self.boss.get(&path).await.text().to_owned()
    }

    /// A release of the plan, made or only planned.
    async fn release(&self, pool: &PgPool, days_ago: i64, made: bool) {
        sqlx::query(
            "insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity,
                                       created_by)
             select gen_random_uuid(), $1, $2, $3, m.id, $4, 100, m.id from membership m
             where m.organization_id = $1 order by m.id limit 1",
        )
        .bind(self.organization)
        .bind(self.center)
        .bind(self.point)
        .bind(self.today - Duration::days(days_ago))
        .execute(pool)
        .await
        .unwrap();
        if made {
            sqlx::query(
                "insert into release (id, organization_id, center_id, point_id, workday_id, device_id, membership_id,
                                      lot_id, quantity, device_time, clock_offset_s)
                 select gen_random_uuid(), $1, $2, $3, w.id, w.device_id, w.membership_id, l.id, 100, $4, 0
                 from (select * from workday where organization_id = $1 limit 1) w,
                      (select id from capsule_lot where organization_id = $1 limit 1) l",
            )
            .bind(self.organization)
            .bind(self.center)
            .bind(self.point)
            .bind((self.today - Duration::days(days_ago)).with_hms(18, 0, 0).unwrap().assume_utc())
            .execute(pool)
            .await
            .unwrap();
        }
    }

    /// A sample of a week, already tested.
    async fn measure(&mut self, days_ago: i64, positive: i32, negative: i32) {
        let day = self.today - Duration::days(days_ago);
        let sample = json!({ "center_id": self.center, "source": { "quadrant": self.quadrant }, "stage": "adult",
            "collected_on": day, "quantity": positive + negative });
        self.boss.post("/api/pcr/samples", sample).await.read::<String>();
        let id = self
            .boss
            .get(&format!("/api/pcr/samples?center_id={}&state=new", self.center))
            .await
            .read::<aedes_domain::filters::Page<aedes_domain::wolbachia::Sample>>()
            .rows[0]
            .id;
        let tests = json!({ "tests": [{ "sample_id": id, "positive": positive, "negative": negative, "invalid": 0 }],
            "tested_on": self.today });
        self.boss.post("/api/pcr/tests", tests).await.read::<Value>();
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_quadrant_is_listed_with_the_figures_of_its_own_screens(pool: PgPool) {
    let mut one = setup(&pool, "norte").await;
    one.release(&pool, 3, true).await;
    one.release(&pool, 2, false).await;
    one.measure(1, 30, 10).await;
    sqlx::query(
        "insert into dengue_week (id, organization_id, area_id, week_start, epi_year, epi_week, cases, case_kind,
                                  as_of, source, created_by)
         select gen_random_uuid(), $1, $2, $3 - (extract(dow from $3::date)::int), 2026, 40, 5, 'confirmed',
                $3, 'health_authority', m.id
         from membership m where m.organization_id = $1 order by m.id limit 1",
    )
    .bind(one.organization)
    .bind(one.quadrant)
    .bind(one.today)
    .execute(&pool)
    .await
    .unwrap();

    let report = one.read(4).await;
    assert_eq!(report.lines.len(), 2, "both quadrants, the quiet one included");
    let (first, second) = (&report.lines[0], &report.lines[1]);
    assert_eq!((first.code.as_str(), second.code.as_str()), ("C-1", "C-2"));

    assert!((first.area_km2() - 2.0).abs() < 1e-9);
    assert_eq!(first.release_points, 1);
    assert_eq!((first.blocks, first.blocks_with_release), (1, 1));
    assert_eq!((first.planned, first.released), (2, 1));
    assert_eq!(first.adherence(), Some(0.5));
    assert_eq!(first.tested.positive, 30);
    assert_eq!(first.tested.prevalence(), Some(75.0));
    assert_eq!(first.standing, Standing::Above);
    assert_eq!(first.last_measured, Some(one.today - Duration::days(1)));
    assert_eq!((first.traps_read, first.traps_positive), (0, 0), "the paddle of the seed has no count yet");
    assert_eq!(first.sampling_points, 1);
    assert_eq!(first.phase, Phase::Before);
    assert_eq!(first.dengue_cases, Some(5));
    assert!(first.has_work());

    assert!(!second.has_work(), "a quadrant with nothing saved is shown as such, never as zeros");
    assert_eq!(second.tested.total(), 0);
    assert_eq!(second.standing, Standing::NotMeasured);
    assert_eq!(second.dengue_cases, None, "no cases captured is not zero cases");

    assert_eq!(report.quiet(), 1);
    assert_eq!(report.established(), 0);
    assert_eq!(report.tested().prevalence(), Some(75.0));
    assert_eq!(report.adherence(), Some(0.5));
    assert_eq!(report.dengue_cases(), Some(5));
    assert!((report.total_km2() - 3.0).abs() < 1e-9);
    assert_eq!(report.center_name, "C1");
    assert_eq!(report.threshold, 60);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_eggs_of_a_counted_paddle_reach_the_quadrant(pool: PgPool) {
    let mut one = setup(&pool, "sur").await;
    sqlx::query(
        "with shot as (
             insert into photo (id, organization_id, visit_id, width, height, created_by)
             select gen_random_uuid(), $1, v.id, 9, 9, m.id
             from visit v, membership m where v.organization_id = $1 and m.organization_id = $1
             order by m.id limit 1
             returning id, organization_id, visit_id, created_by)
         insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by)
         select gen_random_uuid(), organization_id, visit_id, id, array_fill(1, array[3]), array_fill(1, array[3]),
                created_by
         from shot",
    )
    .bind(one.organization)
    .execute(&pool)
    .await
    .unwrap();
    let report = one.read(4).await;
    let first = &report.lines[0];
    assert_eq!((first.traps_read, first.traps_positive, first.eggs), (1, 1, 3));
    assert_eq!(first.positivity(), Some(1.0));
    assert_eq!(first.eggs_per_positive_trap(), Some(3.0));
    assert_eq!(report.positivity(), Some(1.0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_file_holds_one_row_for_each_quadrant_and_week(pool: PgPool) {
    let mut one = setup(&pool, "centro").await;
    one.release(&pool, 3, true).await;
    let file = one.csv(3).await;
    let lines: Vec<&str> = file.lines().collect();
    assert!(lines[0].contains("Cuadrante"), "a header in the language that was asked for");
    assert_eq!(lines.len(), 1 + 4 * 2, "four weeks of two quadrants, empty weeks included");
    let made: Vec<&&str> = lines.iter().filter(|line| line.contains(",1,100,")).collect();
    assert_eq!(made.len(), 1, "only the week of the release says one release of a hundred capsules");
    assert!(file.contains("C-2,0,0,0"), "a quadrant with nothing saved is still a row of zeros in the file");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_period_that_makes_no_sense_is_refused_and_nothing_crosses_organizations(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let mut two = setup(&pool, "dos").await;
    let backwards =
        format!("/api/programme?center_id={}&from={}&to={}", one.center, one.today, one.today - Duration::days(7));
    one.boss.get(&backwards).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_period");
    let too_long = format!("/api/programme?center_id={}&from=2000-01-01&to={}", one.center, one.today);
    one.boss.get(&too_long).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_period");

    let theirs =
        format!("/api/programme?center_id={}&from={}&to={}", two.center, one.today - Duration::days(7), one.today);
    one.boss.get(&theirs).await.fails(StatusCode::NOT_FOUND, "not_found");
    assert_eq!(two.read(4).await.lines.len(), 2, "each organization sees its own quadrants only");
    assert_eq!(one.read(4).await.lines.len(), 2);
    let _ = (one.block, one.empty);
}

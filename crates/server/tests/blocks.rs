//! Ovitrap indicators by block, as CENAPRECE's guide counts them.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{access::Center, blocks::Report};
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
    /// Two blocks of the same quadrant, with two ovitraps in each.
    blocks: [Uuid; 2],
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
        .bind(format!("M-{}", n + 1))
        .execute(pool)
        .await
        .unwrap();
    }
    for (id, shape) in
        [(quadrant, square(0.0, 0.0, 0.1)), (blocks[0], square(0.0, 0.0, 0.05)), (blocks[1], square(0.05, 0.05, 0.05))]
    {
        sqlx::query(
            "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
             select $1, $2, 1, $3, 1000, 1, m.id from membership m where m.organization_id = $1 order by m.id limit 1",
        )
        .bind(organization)
        .bind(id)
        .bind(&shape)
        .execute(pool)
        .await
        .unwrap();
    }
    let points = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
    for (n, id) in points.iter().enumerate() {
        sqlx::query(
            "insert into sampling_point (id, organization_id, center_id, block_id, code, name, latitude, longitude)
             values ($1, $2, $3, $4, $5, 'Ovitrampa', 0.01, 0.01)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
        .bind(blocks[n / 2])
        .bind(format!("OV-{}", n + 1))
        .execute(pool)
        .await
        .unwrap();
    }
    // The seed leaves a point and a visit of its own; this test counts only its own four ovitraps.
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
    Setup { boss, organization, center, blocks, points, today }
}

impl Setup {
    async fn report(&mut self, on: Date) -> Report {
        self.boss.get(&format!("/api/blocks?center_id={}&on={on}", self.center)).await.read()
    }

    /// The ovitrap was collected that day and the laboratory counted so many eggs in its paddle.
    async fn read(&self, pool: &PgPool, point: Uuid, days_ago: i64, eggs: usize) {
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
        .bind((self.today - Duration::days(days_ago)).with_hms(18, 0, 0).unwrap().assume_utc())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "with made as (
                 insert into photo (id, organization_id, visit_id, width, height, created_by)
                 select $1, $2, $1, 9, 9, m.id from membership m where m.organization_id = $2 order by m.id limit 1
                 returning id, organization_id, created_by)
             insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by)
             select $1, made.organization_id, $1, made.id, array_fill(1, array[$3]), array_fill(1, array[$3]),
                    made.created_by
             from made",
        )
        .bind(visit)
        .bind(self.organization)
        .bind(eggs as i32)
        .execute(pool)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_indicators_of_a_week_follow_the_formulas_of_the_guide(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    // One block with 150 eggs in 2 of its 2 ovitraps; the other read with no eggs at all.
    one.read(&pool, one.points[0], 1, 100).await;
    one.read(&pool, one.points[1], 1, 50).await;
    one.read(&pool, one.points[2], 1, 0).await;
    one.read(&pool, one.points[3], 1, 0).await;
    let today = one.today;
    let report = one.report(today).await;
    let week = report.week;
    assert_eq!((week.traps_reviewed, week.traps_positive, week.eggs), (4, 2, 150));
    assert_eq!((week.blocks_reviewed, week.blocks_positive), (2, 1));
    assert_eq!(week.positivity(), Some(0.5), "IPO: positive ovitraps over reviewed ovitraps");
    assert_eq!(week.eggs_per_positive_trap(), Some(75.0), "PHO: eggs over positive ovitraps");
    assert_eq!(week.eggs_per_reviewed_block(), Some(75.0), "PHMR: eggs over reviewed blocks");
    assert_eq!(week.eggs_per_positive_block(), Some(150.0), "PHMP: eggs over positive blocks");
    assert_eq!(week.positive_blocks(), Some(0.5));
    assert!(report.guide_names, "the seed organization is in Mexico");
    assert!(!report.center_name.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_block_nobody_reviewed_is_missing_from_the_week_and_is_never_a_zero(pool: PgPool) {
    let mut one = setup(&pool, "dos").await;
    one.read(&pool, one.points[0], 1, 60).await;
    let today = one.today;
    let report = one.report(today).await;
    assert_eq!(report.week.blocks_reviewed, 1, "only the block that was read counts in the denominators");
    assert_eq!(report.week.eggs_per_reviewed_block(), Some(60.0));
    assert_eq!(report.ranking.len(), 1);
    assert_eq!(report.unreviewed.len(), 1, "the other block is listed apart, as not reviewed");
    assert_eq!(report.unreviewed[0].code, "M-2");
    assert_eq!(report.unreviewed[0].traps, 2, "it holds two ovitraps, short of the four the guide asks for");
    assert_eq!(report.unreviewed[0].traps_short(), 2);
    assert_eq!(report.blocks(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_nobody_worked_has_no_indicators(pool: PgPool) {
    let mut one = setup(&pool, "tres").await;
    let today = one.today;
    let report = one.report(today).await;
    assert!(!report.week.was_reviewed());
    assert_eq!(report.week.positivity(), None);
    assert_eq!(report.week.eggs_per_reviewed_block(), None);
    assert!(report.ranking.is_empty());
    assert_eq!(report.unreviewed.len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_ranking_orders_the_blocks_by_eggs_and_keeps_last_weeks_place(pool: PgPool) {
    let mut one = setup(&pool, "cuatro").await;
    // Last week the second block led; this week the first one does.
    one.read(&pool, one.points[0], 8, 10).await;
    one.read(&pool, one.points[2], 8, 200).await;
    one.read(&pool, one.points[0], 1, 300).await;
    one.read(&pool, one.points[2], 1, 40).await;
    let today = one.today;
    let report = one.report(today).await;
    let places: Vec<(&str, i64, Option<i64>)> =
        report.ranking.iter().map(|one| (one.block.code.as_str(), one.place, one.place_before)).collect();
    assert_eq!(places, [("M-1", 1, Some(2)), ("M-2", 2, Some(1))]);
    assert_eq!(report.ranking[0].moved(), Some(-1), "it climbed one place since last week");
    // The trend holds both weeks, each with its own figures.
    let eggs: Vec<i64> = report.weeks.iter().map(|week| week.eggs).collect();
    assert_eq!(eggs.iter().sum::<i64>(), 550);
    assert_eq!(eggs[eggs.len() - 1], 340);
    assert_eq!(eggs[eggs.len() - 2], 210);
}

#[sqlx::test(migrations = "../../migrations")]
async fn moving_a_point_to_another_block_leaves_the_weeks_already_reported_alone(pool: PgPool) {
    let mut one = setup(&pool, "cinco").await;
    one.read(&pool, one.points[0], 8, 90).await;
    let today = one.today;
    let before = one.report(today - Duration::days(7)).await;
    assert_eq!(before.ranking[0].block.code, "M-1");
    // The ovitrap is moved to the other block, as happens when a house is redrawn.
    sqlx::query("update sampling_point set block_id = $2 where id = $1")
        .bind(one.points[0])
        .bind(one.blocks[1])
        .execute(&pool)
        .await
        .unwrap();
    let after = one.report(today - Duration::days(7)).await;
    assert_eq!(after.ranking.len(), 1);
    assert_eq!(after.ranking[0].block.code, "M-1", "the reading stays in the block it was made in");
    assert_eq!(after.ranking[0].block.eggs, 90);
    // What it holds today did move, which is what the ovitrap count of each block says.
    assert_eq!(after.ranking[0].block.traps, 1);
    one.read(&pool, one.points[0], 1, 70).await;
    let now = one.report(today).await;
    assert_eq!(now.ranking[0].block.code, "M-2", "the new reading counts in the new block");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_ovitrap_read_twice_in_a_week_counts_once_with_all_its_eggs(pool: PgPool) {
    let mut one = setup(&pool, "seis").await;
    one.read(&pool, one.points[0], 3, 20).await;
    one.read(&pool, one.points[0], 1, 30).await;
    let today = one.today;
    let report = one.report(today).await;
    assert_eq!(report.week.traps_reviewed, 1);
    assert_eq!(report.week.traps_positive, 1);
    assert_eq!(report.week.eggs, 50);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_ovitrap_outside_every_block_counts_in_no_block_indicator(pool: PgPool) {
    let mut one = setup(&pool, "siete").await;
    let loose = Uuid::now_v7();
    sqlx::query(
        "insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude)
         values ($1, $2, $3, 'OV-9', 'Ovitrampa', 0.01, 0.01)",
    )
    .bind(loose)
    .bind(one.organization)
    .bind(one.center)
    .execute(&pool)
    .await
    .unwrap();
    one.read(&pool, loose, 1, 500).await;
    one.read(&pool, one.points[0], 1, 10).await;
    let today = one.today;
    let report = one.report(today).await;
    assert_eq!(report.week.eggs, 10, "the loose ovitrap belongs to no block, so it is in no block figure");
    assert_eq!(report.week.blocks_reviewed, 1);
    assert_eq!(report.loose_traps, 1, "and the screen can say how many were left out");
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_organization_never_sees_the_blocks_of_another(pool: PgPool) {
    let mut one = setup(&pool, "ocho").await;
    let other = setup(&pool, "nueve").await;
    one.read(&pool, one.points[0], 1, 10).await;
    let today = one.today;
    let stolen = one.boss.get(&format!("/api/blocks?center_id={}&on={today}", other.center)).await;
    assert_eq!(stolen.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_field_does_not_read_the_block_indicators(pool: PgPool) {
    let one = setup(&pool, "diez").await;
    let mut hand = Client::new(&pool).await;
    hand.login("campo@diez.test", PASSWORD).await;
    let today = one.today;
    let asked = hand.get(&format!("/api/blocks?center_id={}&on={today}", one.center)).await;
    assert_eq!(asked.status, StatusCode::FORBIDDEN);
}

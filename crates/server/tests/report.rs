//! The report of a center.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    inventory::{Lot, Supply},
    report::{PersonLine, QuadrantLine, Report, SupplyLine, Visits},
    results::Counted,
    wolbachia::Tested,
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, Seed, admin, counted, join};
use serde_json::json;
use sqlx::PgPool;
use time::macros::date;
use uuid::Uuid;

const NOON: &str = "timestamptz '2026-03-10 18:00Z'";

async fn center(client: &mut Client, code: &str) -> Uuid {
    client.get("/api/centers").await.read::<Vec<Center>>().iter().find(|c| c.code == code).unwrap().id
}

/// A quadrant with a block for some points, a release of 200 capsules, a tested sample, an incident and fuel.
async fn march(pool: &PgPool, organization: Uuid, center: Uuid) {
    let sql = format!(
        "create temp table made as
            select '{organization}'::uuid as o, '{center}'::uuid as c, gen_random_uuid() as quadrant,
                   gen_random_uuid() as block, gen_random_uuid() as spot, gen_random_uuid() as lot,
                   gen_random_uuid() as sample, gen_random_uuid() as moto,
                   (select id from membership where organization_id = '{organization}' order by id limit 1) as person;
         insert into area (id, organization_id, center_id, kind, quadrant_id, code)
            select quadrant, o, c, 'quadrant'::area_kind, null, 'C-1' from made
            union all select block, o, c, 'block', quadrant, 'M-1' from made;
         update sampling_point set block_id = block from made where code in ('P-1', 'P-2');
         insert into release_point (id, organization_id, center_id, quadrant_id, code, latitude, longitude)
            select spot, o, c, quadrant, 'R-1', 19, -99 from made;
         insert into incident (id, organization_id, center_id, code, kind, description, happened_at, reported_by, is_urgent)
            select gen_random_uuid(), o, c, 'I-000001', 'other', 'Un perro', {NOON}, person, false from made;
         insert into motorcycle (id, organization_id, center_id, plate, name, first_odometer, registered_on, created_by)
            select moto, o, c, 'ABC-1', 'Moto', 0, '2026-01-01', person from made;
         insert into fuel_load (id, organization_id, motorcycle_id, membership_id, milliliters, cost_cents, odometer,
                                is_full, happened_at)
            select gen_random_uuid(), o, moto, person, 5500, 13000, 100, true, {NOON} from made;
         insert into weather_day (organization_id, center_id, latitude, longitude, day, temperature, lowest, highest,
                                  rain_mm, wind_kmh, wind_from, is_forecast)
            select o, c, 380, -1980, day, 20 + n, 15, 30, 2, 10, 0, n = 2
            from made, (values (0, date '2026-03-10'), (1, date '2026-03-11'), (2, date '2026-03-12')) days (n, day);
         drop table made;"
    );
    // The temporary table belongs to one connection.
    let mut one = pool.acquire().await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql)).execute(&mut *one).await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_report_matches_what_was_calculated_by_hand(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    join(&pool, organization, "sup@norte.test", "supervisor").await;
    let north = center(&mut boss, "C1").await;
    // Two weeks of March, one of February, the first minute of April, and another center.
    for (n, (center, point, at, eggs)) in [
        ("C1", "P-1", NOON, 30),
        ("C1", "P-1", "timestamptz '2026-03-17 18:00Z'", 0),
        ("C1", "P-2", "timestamptz '2026-03-17 18:00Z'", 10),
        ("C1", "P-3", "timestamptz '2026-04-01 05:59Z'", 0),
        ("C1", "P-1", "timestamptz '2026-02-10 18:00Z'", 8),
        ("C1", "P-1", "timestamptz '2026-04-01 06:00Z'", 99),
        ("C2", "P-9", NOON, 99),
    ]
    .into_iter()
    .enumerate()
    {
        let bag = format!("B-{n}");
        let visit = Seed { center, point, bag: Some(&bag), at, ..Seed::default() };
        counted(&pool, visit.save(&pool, organization).await, eggs).await;
    }
    Seed { point: "P-4", at: NOON, ..Seed::default() }.save(&pool, organization).await;
    march(&pool, organization, north).await;

    let path = format!("/api/report?center_id={north}&by=month&on=2026-03-15");
    let report: Report = boss.get(&path).await.read();
    assert_eq!((report.from, report.to, report.is_over), (date!(2026 - 03 - 01), date!(2026 - 03 - 31), true));
    let march = Counted { traps: 4, positive: 2, eggs: 40 };
    assert_eq!(report.now.counted, march);
    assert_eq!(report.before.counted, Counted { traps: 1, positive: 1, eggs: 8 });
    assert_eq!(report.now.visits, Visits { made: 5, closed: 1, ..Visits::default() });
    assert_eq!((report.now.incidents, report.now.open_incidents, report.before.incidents), (1, 1, 0));
    assert_eq!((report.now.fuel_milliliters, report.now.fuel_cents), (5500, 13000));
    let line = |code: Option<&str>, traps, positive, eggs| QuadrantLine {
        code: code.map(str::to_owned),
        counted: Counted { traps, positive, eggs },
        capsules: 0,
        tested: Tested::default(),
    };
    assert_eq!(report.quadrants, [line(Some("C-1"), 3, 2, 40), line(None, 1, 0, 0)]);
    let [PersonLine { days: 3, visits: 5, releases: 0, .. }] = report.people[..] else { panic!("{:?}", report.people) };
    // The day that is a forecast is not weather yet.
    let (weather, days) = report.weather.unwrap();
    assert_eq!((weather.temperature, weather.rain_mm, days), (20.5, 4.0, 2));

    let week: Report = boss.get(&path.replace("month", "week")).await.read();
    assert_eq!((week.from, week.now.counted.traps, week.before.counted.eggs), (date!(2026 - 03 - 15), 2, 30));
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_moved_and_was_undone(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    join(&pool, organization, "sup@norte.test", "supervisor").await;
    let (north, south) = (center(&mut boss, "C1").await, center(&mut boss, "C2").await);
    let new = json!({ "name": "Bolsas", "unit": "piece", "expires": false, "min_stock": null });
    let supply = boss.post("/api/inventory/supplies", new).await.read::<Supply>().id;
    let entry = json!({ "id": Uuid::now_v7(), "center_id": north, "supply_id": supply, "quantity": 100,
                        "maker_code": null, "expires_on": null });
    let lot = boss.post("/api/inventory/entries", entry).await.read::<Lot>().id;
    let transfer = Uuid::now_v7();
    for (id, action) in [
        (transfer, json!({ "kind": "transfer", "to_center_id": south })),
        (Uuid::now_v7(), json!({ "kind": "lose", "reason": "Se mojaron" })),
    ] {
        let body = json!({ "id": id, "center_id": north, "action": action,
                           "items": [{ "lot_id": lot, "quantity": 20 }] });
        boss.post("/api/inventory/operations", body).await.read::<serde_json::Value>();
    }
    let today: String = sqlx::query_scalar("select (now() at time zone time_zone)::date::text from organization")
        .fetch_one(&pool)
        .await
        .unwrap();
    let path = |center| format!("/api/report?center_id={center}&by=week&on={today}");
    let line = |received, lost, sent| SupplyLine {
        name: "Bolsas".into(),
        unit: aedes_domain::inventory::Unit::Piece,
        received,
        used: 0,
        lost,
        sent,
    };
    let report: Report = boss.get(&path(north)).await.read();
    assert!(!report.is_over);
    assert_eq!(report.supplies, [line(100, 20, 20)]);
    assert_eq!(boss.get(&path(south)).await.read::<Report>().supplies, [line(20, 0, 0)]);

    let movement: Uuid =
        sqlx::query_scalar("select id from stock_movement where kind = 'transfer'").fetch_one(&pool).await.unwrap();
    let undo = format!("/api/inventory/movements/{movement}/reverse");
    boss.post(&undo, json!({ "reason": "Era otro centro" })).await.read::<serde_json::Value>();
    assert_eq!(boss.get(&path(north)).await.read::<Report>().supplies, [line(100, 20, 0)]);
    assert!(boss.get(&path(south)).await.read::<Report>().supplies.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_is_in_charge_of_the_center(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    let (mut other, _) = admin(&pool, "sur", "jefa@sur.test").await;
    join(&pool, organization, "sup@norte.test", "supervisor").await;
    let (north, south) = (center(&mut boss, "C1").await, center(&mut boss, "C2").await);
    let path = |center, on: &str| format!("/api/report?center_id={center}&by=month&on={on}");
    for (email, role) in [("sup@norte.test", "supervisor"), ("lab@norte.test", "lab"), ("campo@norte.test", "field")] {
        if role != "supervisor" {
            join(&pool, organization, email, role).await;
        }
        let mut client = Client::new(&pool).await;
        client.login(email, PASSWORD).await;
        let own = client.get(&path(north, "2026-03-15")).await;
        if role == "supervisor" {
            own.read::<Report>();
            assert_ne!(client.get(&path(south, "2026-03-15")).await.status, StatusCode::OK);
        } else {
            own.fails(StatusCode::FORBIDDEN, "forbidden");
        }
    }
    assert_ne!(other.get(&path(north, "2026-03-15")).await.status, StatusCode::OK);
    boss.get(&path(north, "1999-12-31")).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_period");
}

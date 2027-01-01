//! Dengue in people: what is saved for a zone, what the national file leaves, and how the two zones compare.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    dengue::{Imported, Place, Report},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, Duration};
use uuid::Uuid;

struct Setup {
    boss: Client,
    organization: Uuid,
    center: Uuid,
    zone: Uuid,
    control: Uuid,
    today: Date,
}

async fn setup(pool: &PgPool, name: &str) -> Setup {
    let (mut boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    let center = boss.post("/api/centers", json!({ "code": "C1", "name": "N" })).await.read::<Center>().id;
    let (zone, control) = (Uuid::now_v7(), Uuid::now_v7());
    for (id, code) in [(zone, "C-1"), (control, "C-2")] {
        sqlx::query(
            "insert into area (id, organization_id, center_id, kind, code) values ($1, $2, $3, 'quadrant', $4)",
        )
        .bind(id)
        .bind(organization)
        .bind(center)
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
    let today = sqlx::query_scalar("select (now() at time zone time_zone)::date from organization limit 1");
    Setup { boss, organization, center, zone, control, today: today.fetch_one(pool).await.unwrap() }
}

impl Setup {
    async fn report(&mut self) -> Report {
        self.boss.get(&format!("/api/dengue?center_id={}", self.center)).await.read()
    }

    fn week(&self, area: Uuid, weeks_ago: i64, cases: i32) -> Value {
        json!({ "place": { "area": area }, "day": self.today - Duration::weeks(weeks_ago), "cases": cases,
            "residents": 10_000, "case_kind": "confirmed", "as_of": self.today })
    }

    async fn save(&mut self, area: Uuid, weeks_ago: i64, cases: i32) -> StatusCode {
        self.boss.post("/api/dengue/weeks", self.week(area, weeks_ago, cases)).await.status
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_zone_and_its_control_are_compared_around_the_first_release(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let started = one.today - Duration::weeks(2);
    let study = json!({ "is_control": false, "releases_start_on": started });
    assert_eq!(one.boss.put(&format!("/api/dengue/areas/{}", one.zone), study).await.status, StatusCode::OK);
    let control = json!({ "is_control": true, "releases_start_on": null });
    assert_eq!(one.boss.put(&format!("/api/dengue/areas/{}", one.control), control).await.status, StatusCode::OK);
    // Four weeks in each zone: two before the releases and two after.
    for (weeks_ago, zone_cases, control_cases) in [(4, 10, 10), (3, 10, 10), (1, 2, 9), (0, 2, 11)] {
        assert_eq!(one.save(one.zone, weeks_ago, zone_cases).await, StatusCode::OK);
        assert_eq!(one.save(one.control, weeks_ago, control_cases).await, StatusCode::OK);
    }
    let report = one.report().await;
    let zone = report.zone.unwrap();
    assert_eq!(zone.place, Place::Area(one.zone));
    assert_eq!(zone.releases_start_on, Some(started));
    assert_eq!(zone.weeks.len(), 4);
    assert_eq!(zone.total(), 24);
    let change = zone.around(started).unwrap();
    assert_eq!((change.before.cases, change.after.cases), (20, 4));
    assert_eq!(change.percent().unwrap().round(), -80.0);
    let control = report.control.unwrap();
    assert!(control.is_control);
    // The control moved the other way, which is what a control is for.
    assert_eq!(control.around(started).unwrap().percent().unwrap().round(), 0.0);
    assert_eq!(report.places.len(), 2);
    assert_eq!(report.places[0].weeks_with_cases, 4);
}

#[sqlx::test(migrations = "../../migrations")]
async fn saving_the_same_week_again_restates_it(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    assert_eq!(one.save(one.zone, 1, 7).await, StatusCode::OK);
    assert_eq!(one.save(one.zone, 1, 9).await, StatusCode::OK);
    let zone = one.report().await.zone.unwrap();
    assert_eq!(zone.weeks.len(), 1, "the same week of the same zone is one row");
    assert_eq!(zone.weeks[0].cases, 9);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_that_does_not_add_up_is_refused(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let (zone, today) = (one.zone, one.today);
    let base = one.week(zone, 1, 5);
    let bad = |change: Value| {
        let mut week = base.clone();
        let object = week.as_object_mut().unwrap();
        for (key, value) in change.as_object().unwrap() {
            object.insert(key.clone(), value.clone());
        }
        week
    };
    for change in [
        json!({ "cases": -1 }),
        json!({ "local_cases": 4, "imported_cases": 4 }),
        json!({ "hospitalised": 6 }),
        json!({ "day": today + Duration::days(7) }),
        json!({ "residents": 0 }),
    ] {
        let reply = one.boss.post("/api/dengue/weeks", bad(change.clone())).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{change}");
    }
    assert_eq!(
        one.boss.post("/api/dengue/weeks", bad(json!({ "place": { "area": Uuid::now_v7() } }))).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_national_file_is_counted_by_municipality_and_week(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let file =
        b"FECHA_ACTUALIZACION,ENTIDAD_RES,MUNICIPIO_RES,FECHA_SIGN_SINTOMAS,TIPO_PACIENTE,DEFUNCION,ESTATUS_CASO\n\
        2026-12-14,09,015,2026-06-01,1,2,1\n\
        2026-12-14,09,015,2026-06-02,2,2,2\n\
        2026-12-14,09,015,2026-06-02,1,2,3\n\
        2026-12-14,23,005,2026-06-02,1,2,1\n";
    // Without a municipality on the center, the file has nothing to be read against.
    assert_eq!(one.boss.upload("/api/dengue/import", file).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    let change = json!({ "name": "N", "is_active": true, "place": { "municipality": "09015" } });
    assert_eq!(one.boss.put(&format!("/api/centers/{}", one.center), change).await.status, StatusCode::OK);
    let read: Imported = one.boss.upload("/api/dengue/import", file).await.read();
    assert_eq!(read.rows_read, 4);
    assert_eq!(read.rows_elsewhere, 1);
    assert_eq!(read.weeks_saved, 1);
    assert_eq!(read.municipalities, vec!["Cuauhtémoc".to_owned()]);
    assert_eq!(read.as_of, Date::from_calendar_date(2026, time::Month::December, 14).unwrap());
    let report = one.report().await;
    let around = report.municipality.unwrap();
    assert_eq!(around.place, Place::Municipality("09015".to_owned()));
    assert_eq!(around.name, "Cuauhtémoc");
    assert_eq!(around.total(), 2, "the discarded case is not a case");
    assert_eq!(report.municipality_name, Some("Cuauhtémoc".to_owned()));
    // Importing the same file again restates the same weeks instead of adding them up.
    one.boss.upload("/api/dengue/import", file).await.read::<Imported>();
    assert_eq!(one.report().await.municipality.unwrap().total(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_organization_never_sees_the_cases_of_another(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let mut two = setup(&pool, "dos").await;
    assert_eq!(one.save(one.zone, 1, 7).await, StatusCode::OK);
    assert_eq!(two.report().await.zone, None, "the other organization has nothing");
    // And a zone of the other organization cannot be written to, or read.
    assert_eq!(two.save(one.zone, 1, 3).await, StatusCode::NOT_FOUND);
    let path = format!("/api/dengue?center_id={}&area_id={}", two.center, one.zone);
    assert_eq!(two.boss.get(&path).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_an_admin_writes_cases(pool: PgPool) {
    let mut one = setup(&pool, "uno").await;
    let study = json!({ "is_control": true, "releases_start_on": null });
    assert_eq!(one.boss.put(&format!("/api/dengue/areas/{}", one.zone), study).await.status, StatusCode::OK);
    join(&pool, one.organization, "repartidor@uno.test", "field").await;
    let mut other = Client::new(&pool).await;
    other.login("repartidor@uno.test", PASSWORD).await;
    let week = one.week(one.zone, 1, 2);
    assert_eq!(other.post("/api/dengue/weeks", week).await.status, StatusCode::FORBIDDEN);
    assert_eq!(other.get(&format!("/api/dengue?center_id={}", one.center)).await.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_comparison_says_when_one_zone_carries_more_traps_than_the_other(pool: PgPool) {
    let mut one = setup(&pool, "efecto").await;
    one.save(one.zone, 1, 10).await;
    one.save(one.control, 1, 10).await;
    // A block in each zone, with three ovitraps in the treated one and one in its control.
    for (n, (quadrant, traps)) in [(one.zone, 3), (one.control, 1)].into_iter().enumerate() {
        let block = Uuid::now_v7();
        sqlx::query(
            "insert into area (id, organization_id, center_id, kind, quadrant_id, code)
             values ($1, $2, $3, 'block', $4, $5)",
        )
        .bind(block)
        .bind(one.organization)
        .bind(one.center)
        .bind(quadrant)
        .bind(format!("M-{}", n + 1))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
             select $1, $2, 1, '[]', 1, 1, m.id from membership m where m.organization_id = $1 order by m.id limit 1",
        )
        .bind(one.organization)
        .bind(block)
        .execute(&pool)
        .await
        .unwrap();
        for trap in 0..traps {
            sqlx::query(
                "insert into sampling_point (id, organization_id, center_id, block_id, code, name, latitude,
                                             longitude)
                 values (gen_random_uuid(), $1, $2, $3, $4, 'Ovitrampa', 19, -99)",
            )
            .bind(one.organization)
            .bind(one.center)
            .bind(block)
            .bind(format!("OV-{}-{trap}", n + 1))
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    let report = one
        .boss
        .get(&format!("/api/dengue?center_id={}&area_id={}&control_id={}", one.center, one.zone, one.control))
        .await
        .read::<Report>();
    let effort = report.effort;
    assert_eq!(effort.gap_percent, 30, "what the organization calls a material difference");
    let (zone, control) = (effort.zone_per_km2.unwrap(), effort.control_per_km2.unwrap());
    assert!((zone / control - 3.0).abs() < 1e-6, "the treated zone carries three times the traps");
    assert!((effort.unfair_gap().unwrap() - 2.0 / 3.0).abs() < 1e-9);
    assert_eq!(report.zone.as_ref().unwrap().place, Place::Area(one.zone), "the figures are still shown");
}

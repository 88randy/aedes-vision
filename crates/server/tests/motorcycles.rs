//! Motorcycles: the papers signed for them, their services and the fuel that phones send.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Snapshot},
    motorcycles::{DueState, FuelMonth, Loan, Motorcycle, MotorcyclePage},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, connect, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

fn at(minutes: i64) -> String {
    (OffsetDateTime::now_utc() + Duration::minutes(minutes)).format(&Rfc3339).unwrap()
}

async fn send(phone: &mut Client, fuel: Value) -> Vec<String> {
    let body = json!({ "sent_at": at(0), "workdays": [], "visits": [], "track": [], "fuel": fuel });
    let report: BatchReport = phone.post("/api/field/sync", body).await.read();
    report.rejected.into_iter().map(|r| r.code).collect()
}

fn new_one(center: Uuid, plate: &str) -> Value {
    json!({ "center_id": center, "plate": plate, "name": "Cargo 150", "odometer": 1000, "service_km": 3000,
            "service_days": null })
}

async fn page(boss: &mut Client, id: Uuid) -> MotorcyclePage {
    boss.get(&format!("/api/motorcycles/{id}")).await.read()
}

#[sqlx::test(migrations = "../../migrations")]
async fn someone_signs_loads_fuel_and_returns_it(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let person = field_person(&pool, &mut boss, "norte", center).await;
    let (mut phone, _) = connect(&pool, &mut boss, person, "visits").await;
    let id: Uuid = boss.post("/api/motorcycles", new_one(center, "ab-12")).await.read();
    boss.post("/api/motorcycles", new_one(center, "AB-12")).await.fails(StatusCode::CONFLICT, "plate_taken");
    let load = |odometer: i32, minutes: i64| {
        json!({ "id": Uuid::now_v7(), "motorcycle_id": id, "milliliters": 5000, "cost_cents": 12000,
                "odometer": odometer, "is_full": true, "device_time": at(minutes) })
    };
    assert_eq!(send(&mut phone, json!([load(1010, -9)])).await, ["unknown_motorcycle"]);

    let lend = format!("/api/motorcycles/{id}/loan");
    let to = json!({ "person_id": person, "odometer": 1005, "note": "Espejo roto" });
    let folio: i32 = boss.post(&lend, to.clone()).await.read();
    boss.post(&lend, to).await.fails(StatusCode::CONFLICT, "motorcycle_lent");
    let retire = format!("/api/motorcycles/{id}/retire");
    boss.post(&retire, json!({ "reason": "Vendida" })).await.fails(StatusCode::CONFLICT, "motorcycle_lent");
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    assert_eq!((snapshot.motorcycles[0].plate.as_str(), snapshot.motorcycles[0].odometer), ("AB-12", 1005));

    let mut empty = load(1300, 0);
    empty["milliliters"] = json!(0);
    let first = load(1010, 1);
    assert_eq!(send(&mut phone, json!([first, load(1210, 2), empty])).await, ["invalid_liters"]);
    assert!(send(&mut phone, json!([first])).await.is_empty());

    let give_back = format!("/api/motorcycles/{id}/return");
    boss.post(&give_back, json!({ "odometer": 900, "note": "" })).await.fails(WRONG, "odometer_went_back");
    sqlx::query("update fuel_load set happened_at = happened_at - interval '1 hour'").execute(&pool).await.unwrap();
    boss.post(&give_back, json!({ "odometer": 1220, "note": "" })).await.read::<()>();
    boss.post(&give_back, json!({ "odometer": 1220, "note": "" }))
        .await
        .fails(StatusCode::CONFLICT, "already_resolved");
    let loan: Loan = boss.get(&format!("/api/motorcycle-loans/{folio}")).await.read();
    assert_eq!((loan.given_note.as_deref(), loan.returned.unwrap().odometer), (Some("Espejo roto"), 1220));

    // Each organization writes what is signed, and a paper keeps the words it had.
    let mut settings = boss.get("/api/settings").await.body;
    assert_eq!(settings["loan_terms"], json!(loan.terms));
    settings["loan_terms"] = json!(" ");
    boss.put("/api/settings", settings.clone()).await.fails(WRONG, "invalid_settings");
    settings["loan_terms"] = json!("  La cuido.\n\nLa devuelvo.  ");
    boss.put("/api/settings", settings).await.read::<()>();
    let again: i32 = boss.post(&lend, json!({ "person_id": person, "odometer": 1220, "note": "" })).await.read();
    let next: Loan = boss.get(&format!("/api/motorcycle-loans/{again}")).await.read();
    let old: Loan = boss.get(&format!("/api/motorcycle-loans/{folio}")).await.read();
    assert_eq!((next.terms.as_str(), old.terms), ("La cuido.\n\nLa devuelvo.", loan.terms));
    boss.post(&give_back, json!({ "odometer": 1220, "note": "" })).await.read::<()>();

    let seen = page(&mut boss, id).await;
    assert_eq!((seen.motorcycle.odometer, seen.motorcycle.rate, seen.motorcycle.holder), (1220, Some(40.0), None));
    assert_eq!(seen.fuel.iter().map(|f| f.trip).collect::<Vec<_>>(), [Some((200, 5000)), None]);
    // The day of the organization, which is not always the day in UTC.
    let today: time::Date =
        sqlx::query_scalar("select (now() at time zone (select time_zone from organization limit 1))::date")
            .fetch_one(&pool)
            .await
            .unwrap();
    let month: FuelMonth = boss.get(&format!("/api/fuel?center_id={center}&on={today}")).await.read();
    assert_eq!((month.trend.len(), month.trend.iter().map(|t| t.1).sum::<i64>()), (12, 10_000));

    let motorcycle = month.loads[0].motorcycle_id;
    for (filter, loads, used) in
        [(format!("&motorcycle={motorcycle}"), month.loads.len(), 10_000), (format!("&person={}", Uuid::nil()), 0, 0)]
    {
        let part: FuelMonth = boss.get(&format!("/api/fuel?center_id={center}&on={today}{filter}")).await.read();
        assert_eq!((part.loads.len(), part.trend.iter().map(|t| t.1).sum::<i64>()), (loads, used), "{filter}");
    }
    let void = format!("/api/fuel/{}/void", seen.fuel[0].id);
    boss.post(&void, json!({ "reason": "Otra moto" })).await.read::<()>();
    boss.post(&void, json!({ "reason": "Otra moto" })).await.fails(StatusCode::CONFLICT, "already_resolved");
    assert_eq!(page(&mut boss, id).await.motorcycle.rate, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_service_starts_the_count_again(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let id: Uuid = boss.post("/api/motorcycles", new_one(center, "A1")).await.read();
    let (path, today) = (format!("/api/motorcycles/{id}"), OffsetDateTime::now_utc().date() - Duration::days(1));
    let service = |kind: &str, odometer: i32| json!({ "kind": kind, "done_on": today, "odometer": odometer, "cost_cents": 50000, "note": "Aceite" });
    let services = format!("{path}/services");
    let fuel = json!({ "milliliters": 5000, "cost_cents": 1, "odometer": 4100, "is_full": true });
    boss.post(&format!("{path}/fuel"), fuel).await.read::<()>();
    boss.post(&services, service("repair", 4000)).await.read::<()>();
    let due = page(&mut boss, id).await.motorcycle.due.unwrap();
    assert_eq!((due.km, due.state()), (Some(-100), DueState::Late));
    boss.post(&services, service("maintenance", 4000)).await.read::<()>();
    let seen = page(&mut boss, id).await;
    assert_eq!((seen.motorcycle.due.unwrap().km, seen.motorcycle.odometer), (Some(2900), 4100));
    let void = format!("/api/motorcycle-services/{}/void", seen.services[0].id);
    boss.post(&void, json!({ "reason": "Era de otra" })).await.read::<()>();
    assert_eq!(page(&mut boss, id).await.motorcycle.due.unwrap().km, Some(-100));

    let mut future = service("repair", 4000);
    future["done_on"] = json!(today + Duration::days(9));
    boss.post(&services, future).await.fails(WRONG, "invalid_past_date");
    let mut plan = json!({ "plate": "A2", "name": "Moto", "service_km": 5, "service_days": null });
    boss.post(&path, plan.clone()).await.fails(WRONG, "invalid_service_plan");
    plan["service_km"] = json!(null);
    boss.post(&path, plan).await.read::<()>();
    assert_eq!(page(&mut boss, id).await.motorcycle.due, None);
    boss.post(&format!("{path}/retire"), json!({ "reason": "Vendida" })).await.read::<()>();
    boss.post(&services, service("repair", 4000)).await.fails(StatusCode::CONFLICT, "motorcycle_retired");

    // Nobody from outside sees or touches it.
    let (mut other, _) = admin(&pool, "sur", "jefa@sur.test").await;
    other.get(&path).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.post(&void, json!({ "reason": "Ajena" })).await.fails(StatusCode::NOT_FOUND, "not_found");
    for (email, role) in [("sup@norte.test", "supervisor"), ("lab@norte.test", "lab")] {
        join(&pool, organization, email, role).await;
        let mut person = Client::new(&pool).await;
        person.login(email, PASSWORD).await;
        assert_ne!(person.get(&path).await.status, StatusCode::OK, "{role}");
        assert_ne!(person.get(&format!("/api/motorcycles?center_id={center}")).await.status, StatusCode::OK);
    }
    let all: Vec<Motorcycle> = boss.get(&format!("/api/motorcycles?center_id={center}")).await.read();
    assert_eq!((all.len(), all[0].retired.as_deref()), (1, Some("Vendida")));
}

/// The day of the organization is always before the one of this center.
#[sqlx::test(migrations = "../../migrations")]
async fn the_odometer_follows_the_day_of_its_center(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    sqlx::query("update organization set time_zone = 'Pacific/Pago_Pago'").execute(&pool).await.unwrap();
    let place = json!({ "time_zone": "Pacific/Kiritimati" });
    let center = json!({ "code": "N1", "name": "N", "place": place });
    let center = boss.post("/api/centers", center).await.read::<Center>().id;
    let person = field_person(&pool, &mut boss, "norte", center).await;
    let id: Uuid = boss.post("/api/motorcycles", new_one(center, "AB-12")).await.read();
    let lend = json!({ "person_id": person, "odometer": 1005, "note": "" });
    boss.post(&format!("/api/motorcycles/{id}/loan"), lend).await.read::<i32>();
    sqlx::query(
        "insert into motorcycle_service (id, organization_id, motorcycle_id, kind, done_on, odometer, note, created_by)
         select gen_random_uuid(), $1, $2, 'repair', (now() at time zone 'Pacific/Pago_Pago')::date, 9000, 'Frenos', id
         from membership where organization_id = $1 limit 1",
    )
    .bind(organization)
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    // The service was the day before, with a number that was written wrong.
    assert_eq!(page(&mut boss, id).await.motorcycle.odometer, 1005);
}

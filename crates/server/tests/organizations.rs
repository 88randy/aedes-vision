//! Organizations of different countries, and centers with their own time.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::{Center, CenterPlace, Home, Me, Role},
    board::Board,
    field::Snapshot,
    inventory::Stock,
    region::{Language, Organization, Progress, Region, Units},
    results::Settings,
    week::WeekStart,
};
use aedes_server::admin;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Client, PASSWORD, admin, connect, field_person, join};
use image::{DynamicImage, ImageFormat};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Date, OffsetDateTime};

fn colombia() -> Region {
    Region {
        country: "CO".into(),
        time_zone: "America/Bogota".into(),
        language: Language::Es,
        units: Units::Metric,
        currency: "COP".into(),
        week_start: WeekStart::Monday,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_operates_the_server_creates_organizations(pool: PgPool) {
    let (mut first, _) = admin(&pool, "Norte", "jefa@norte.test").await;
    let (mut second, _) = admin(&pool, "Sur", "jefe@sur.test").await;
    let new = |name: &str| json!({ "name": name, "region": colombia() });
    assert!(!second.get("/api/me").await.read::<Me>().can_create_organizations);
    second.post("/api/organizations", new("Este")).await.fails(StatusCode::FORBIDDEN, "forbidden");

    let me: Me = first.post("/api/organizations", new(" Este ")).await.read();
    assert!(me.can_create_organizations);
    let active = me.organizations.iter().find(|o| Some(o.id) == me.active_organization).unwrap();
    assert_eq!((&*active.name, active.role, &active.region), ("Este", Role::Admin, &colombia()));
    // It starts empty, and the other one keeps its own country.
    assert!(first.get("/api/centers").await.read::<Vec<Center>>().is_empty());
    assert_eq!(first.get("/api/organization/progress").await.read::<Progress>(), Progress::default());
    assert_eq!(me.organizations.iter().find(|o| o.name == "Norte").unwrap().region, Region::default());

    let mut wrong = new("Oeste");
    wrong["region"]["time_zone"] = json!("America/Narnia");
    first.post("/api/organizations", wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_time_zone");
    let names: Vec<String> =
        sqlx::query_scalar("select name from organization order by name").fetch_all(&pool).await.unwrap();
    assert_eq!(names, ["Este", "Norte", "Sur"], "nothing is left of the wrong one");

    admin::set_operator(&pool, "Jefe@Sur.test", true).await.unwrap();
    second.post("/api/organizations", new("Oeste")).await.read::<Me>();
    admin::set_operator(&pool, "jefe@sur.test", false).await.unwrap();
    second.post("/api/organizations", new("Otra")).await.fails(StatusCode::FORBIDDEN, "forbidden");
    assert!(admin::set_operator(&pool, "nadie@sur.test", true).await.is_err());
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_region_reaches_every_person_and_phone(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut boss, "norte", center).await;
    let (mut phone, _) = connect(&pool, &mut boss, leo, "full").await;
    assert_eq!(phone.get("/api/field/snapshot").await.read::<Snapshot>().region, Region::default());

    // Browsers still say the old name of this time zone.
    let region = Region {
        country: "IN".into(),
        time_zone: "Asia/Calcutta".into(),
        language: Language::En,
        units: Units::Imperial,
        currency: "INR".into(),
        week_start: WeekStart::Monday,
    };
    boss.put("/api/organization", json!({ "name": "North", "region": region })).await.read::<()>();
    let saved = Region { time_zone: "Asia/Kolkata".into(), ..region.clone() };
    let organization: Organization = boss.get("/api/organization").await.read();
    assert_eq!(organization, Organization { name: "North".into(), region: saved.clone(), has_logo: false });
    let settings: Settings = boss.get("/api/settings").await.read();
    assert_eq!(settings.loan_terms, Language::En.loan_terms());
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    assert_eq!((snapshot.organization, snapshot.region), ("North".into(), saved));

    for (field, value) in [("country", "mx"), ("currency", "PESOS"), ("time_zone", "")] {
        let mut wrong = json!({ "name": "North", "region": region });
        wrong["region"][field] = json!(value);
        boss.put("/api/organization", wrong).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_region");
    }
}

/// Its own words are never replaced.
#[sqlx::test(migrations = "../../migrations")]
async fn the_first_words_follow_the_language(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let mut settings: Settings = boss.get("/api/settings").await.read();
    assert_eq!(settings.loan_terms, Language::Es.loan_terms());
    settings.loan_terms = "La cuido y la devuelvo.".into();
    boss.put("/api/settings", json!(settings)).await.read::<()>();
    let region = Region { language: Language::En, ..Region::default() };
    boss.put("/api/organization", json!({ "name": "North", "region": region })).await.read::<()>();
    assert_eq!(boss.get("/api/settings").await.read::<Settings>(), settings);
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let stock: Stock = boss.get(&format!("/api/inventory/stock?center_id={center}")).await.read();
    assert_eq!(stock.warehouses[0].name, "Main");
}

fn day_in(offset_hours: i64) -> Date {
    (OffsetDateTime::now_utc() + time::Duration::hours(offset_hours)).date()
}

/// There are always two different days between these two time zones.
#[sqlx::test(migrations = "../../migrations")]
async fn each_center_lives_in_its_own_day(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let far = |zone: &str| CenterPlace { time_zone: Some(zone.into()), ..CenterPlace::default() };
    let new = |code, place| json!({ "code": code, "name": code, "place": place });
    let east: Center = boss.post("/api/centers", new("E1", far("Pacific/Kiritimati"))).await.read();
    let west: Center = boss.post("/api/centers", new("O1", far("Pacific/Pago_Pago"))).await.read();
    let on = day_in(0);
    let mut days = Vec::new();
    for (center, offset) in [(&east, 14), (&west, -11)] {
        let board: Board = boss.get(&format!("/api/board?center_id={}&on={on}", center.id)).await.read();
        assert_eq!(board.today, day_in(offset));
        days.push(board.today);
    }
    assert_ne!(days[0], days[1]);
    boss.post("/api/centers", new("X1", far("Mars/Base")))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_time_zone");
}

#[sqlx::test(migrations = "../../migrations")]
async fn weeks_start_when_the_country_says(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let path = format!("/api/board?center_id={center}&on=2026-06-14");
    assert_eq!(boss.get(&path).await.read::<Board>().start.to_string(), "2026-06-14");
    boss.put("/api/organization", json!({ "name": "Norte", "region": colombia() })).await.read::<()>();
    assert_eq!(boss.get(&path).await.read::<Board>().start.to_string(), "2026-06-08");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_center_can_differ_from_its_organization(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    let center: Center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read();
    assert_eq!(center.place, CenterPlace::default());
    let place = CenterPlace {
        time_zone: Some("America/Tijuana".into()),
        daily_goal: Some(12),
        work_days: Some(vec![2, 3, 4, 5, 6]),
        home: Some(Home { latitude: 32.5, longitude: -117.0, zoom: 12.0 }),
    };
    let path = format!("/api/centers/{}", center.id);
    let change = |place: &CenterPlace| json!({ "name": "Tijuana", "is_active": true, "place": place });
    boss.put(&path, change(&place)).await.read::<()>();
    assert_eq!(boss.get("/api/centers").await.read::<Vec<Center>>()[0].place, place);
    let board: Board = boss.get(&format!("/api/board?center_id={}&on=2026-06-14", center.id)).await.read();
    assert_eq!((board.goal, board.work_days), (12, vec![2, 3, 4, 5, 6]));

    for wrong in [
        CenterPlace { daily_goal: Some(0), ..place.clone() },
        CenterPlace { work_days: Some(vec![]), ..place.clone() },
        CenterPlace { home: Some(Home { latitude: 91.0, longitude: 0.0, zoom: 4.0 }), ..place.clone() },
    ] {
        boss.put(&path, change(&wrong)).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_center");
    }
    boss.put(&path, change(&CenterPlace::default())).await.read::<()>();
    assert_eq!(boss.get("/api/centers").await.read::<Vec<Center>>()[0].place, CenterPlace::default());

    // The others see where they work, and cannot change it.
    join(&pool, organization, "sup@norte.test", "supervisor").await;
    let mut supervisor = Client::new(&pool).await;
    supervisor.login("sup@norte.test", PASSWORD).await.read::<Me>();
    supervisor.put(&path, change(&place)).await.fails(StatusCode::FORBIDDEN, "forbidden");
}

fn picture(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let mut file = std::io::Cursor::new(Vec::new());
    DynamicImage::new_rgb8(width, height).write_to(&mut file, format).unwrap();
    file.into_inner()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_logo_is_an_image_and_nothing_else(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let upload = || Request::put("/api/organization/logo").header("x-aedes", "1");
    let mut dirty = picture(300, 100, ImageFormat::Png);
    dirty.extend(b"<script>alert(1)</script>");
    boss.get("/api/organization/logo").await.fails(StatusCode::NOT_FOUND, "not_found");
    boss.send(upload(), Body::from(dirty)).await.read::<()>();
    assert!(boss.get("/api/organization").await.read::<Organization>().has_logo);
    let kept: Vec<u8> = sqlx::query_scalar("select png from organization_logo").fetch_one(&pool).await.unwrap();
    assert!(kept.starts_with(b"\x89PNG") && !kept.windows(7).any(|w| w == b"<script"));

    for wrong in [picture(2000, 10, ImageFormat::Png), picture(30, 10, ImageFormat::Jpeg), b"<svg/>".to_vec()] {
        boss.send(upload(), Body::from(wrong)).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_logo");
    }
    let (mut other, _) = admin(&pool, "sur", "jefe@sur.test").await;
    other.get("/api/organization/logo").await.fails(StatusCode::NOT_FOUND, "not_found");
    other.send(Request::delete("/api/organization/logo").header("x-aedes", "1"), Body::empty()).await.read::<Value>();
    assert_eq!(boss.get("/api/organization/logo").await.status, StatusCode::OK);
    boss.send(Request::delete("/api/organization/logo").header("x-aedes", "1"), Body::empty()).await.read::<Value>();
    boss.get("/api/organization/logo").await.fails(StatusCode::NOT_FOUND, "not_found");
}

//! The weather that a service gives, and what it says next to eggs and releases.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use aedes_domain::{access::Center, weather::WeatherReport, week::WeekStart};
use aedes_server::weather::{Service, update};
use axum::{Json, Router, extract::Query, http::StatusCode, routing::get};
use common::{Seed, admin, counted, join};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

type Asked = Arc<Mutex<Vec<HashMap<String, String>>>>;

/// Speaks like Open-Meteo: warmer to the north, with 1 mm of rain every day, and a day without wind yet.
async fn service() -> (Service, Asked) {
    let asked = Asked::default();
    let seen = asked.clone();
    let answer = async move |Query(query): Query<HashMap<String, String>>| {
        let past: i64 = query["past_days"].parse().unwrap();
        let next: i64 = query["forecast_days"].parse().unwrap();
        let days: Vec<Date> = (-past..next).map(|n| today() + Duration::days(n)).collect();
        let all = |value: f64| vec![Some(value); days.len()];
        let place = |latitude: &str| {
            let latitude: f64 = latitude.parse().unwrap();
            let mut wind = all(12.0);
            *wind.last_mut().unwrap() = None;
            json!({ "latitude": latitude, "daily": {
                "time": days, "temperature_2m_mean": all(latitude), "temperature_2m_min": all(latitude - 6.0),
                "temperature_2m_max": all(latitude + 6.0), "precipitation_sum": all(1.0),
                "wind_speed_10m_max": wind, "wind_direction_10m_dominant": all(360.0) } })
        };
        let places: Vec<Value> = query["latitude"].split(',').map(place).collect();
        seen.lock().unwrap().push(query);
        Json(json!(places))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/forecast", listener.local_addr().unwrap());
    let router = Router::new().route("/v1/forecast", get(answer));
    tokio::spawn(async move { axum::serve(listener, router).await });
    (Service::new(&url, Some("secret".to_owned())).unwrap(), asked)
}

fn today() -> Date {
    (OffsetDateTime::now_utc() - Duration::hours(6)).date()
}

/// The server never connects as the owner.
async fn as_server(pool: &PgPool) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|conn, _| Box::pin(async { sqlx::query("set role aedes_app").execute(conn).await.map(|_| ()) }))
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn weather_is_brought_once_and_kept(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    let (mut other, elsewhere) = admin(&pool, "sur", "jefa@sur.test").await;
    for (id, email) in [(organization, "campo@norte.test"), (elsewhere, "campo@sur.test")] {
        join(&pool, id, email, "field").await;
    }
    // The points of the tests are at 19, -99: a corner of the grid, which is also the corner of its square.
    let visit = Seed { bag: Some("B-1"), at: "now() - interval '14 days'", ..Seed::default() };
    counted(&pool, visit.save(&pool, organization).await, 30).await;
    let center = boss.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let path = |on: Date| format!("/api/weather?center_id={center}&on={on}");
    let empty: WeatherReport = boss.get(&path(today())).await.read();
    assert_eq!((empty.is_on, empty.has_points, empty.spots.len(), empty.weeks.len()), (false, true, 0, 52));

    let (service, asked) = service().await;
    let server = as_server(&pool).await;
    update(&server, &service).await.unwrap();
    let first = asked.lock().unwrap().len();
    update(&server, &service).await.unwrap();
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), first, "the second turn has nothing to ask");
        // The square of the point, and what the map shows around it.
        let places: Vec<_> =
            asked.iter().flat_map(|ask| ask["latitude"].split(',').zip(ask["longitude"].split(','))).collect();
        for place in [("19.00", "-99.00"), ("19.05", "-98.95"), ("18.95", "-99.10"), ("19.10", "-98.85")] {
            assert!(places.contains(&place), "{place:?} in {places:?}");
        }
        for ask in asked.iter() {
            assert_eq!((&*ask["past_days"], &*ask["apikey"]), ("92", "secret"));
            assert_eq!(ask["timezone"], "America/Mexico_City");
        }
    }

    let report: WeatherReport = boss.get(&path(today())).await.read();
    let (conditions, is_forecast) = report.day(today()).unwrap();
    assert!(is_forecast, "today has not ended");
    assert_eq!((conditions.temperature * 1000.0).round(), 19025.0);
    assert_eq!((conditions.rain_mm, conditions.wind_from), (1.0, 0.0));
    let last = report.weeks.last().unwrap();
    assert_eq!((last.start, last.weather), (WeekStart::Sunday.of(today()), None), "the week has not ended");
    let then = report.weeks.iter().find(|w| w.start == WeekStart::Sunday.of(today() - Duration::days(14))).unwrap();
    assert_eq!((then.weather.unwrap().rain_mm, then.counted.eggs), (7.0, 30));
    let traps = |report: WeatherReport| report.traps.into_iter().map(|t| t.eggs).collect::<Vec<_>>();
    assert_eq!(traps(report), [None]);
    assert_eq!(traps(boss.get(&path(today() - Duration::days(14))).await.read()), [Some(30)]);
    // The last day has no wind, and it is not guessed.
    let until: Date = sqlx::query_scalar("select max(day) from weather_day").fetch_one(&pool).await.unwrap();
    assert_eq!(until, today() + Duration::days(5));

    // After three days off, it asks for those days and replaces the forecast.
    sqlx::query("update weather_day set brought_at = brought_at - interval '3 days', is_forecast = true, rain_mm = 9")
        .execute(&pool)
        .await
        .unwrap();
    update(&server, &service).await.unwrap();
    assert_eq!(asked.lock().unwrap()[first]["past_days"], "5");
    let yesterday = today() - Duration::days(1);
    let report: WeatherReport = boss.get(&path(yesterday)).await.read();
    let (conditions, is_forecast) = report.day(yesterday).unwrap();
    assert_eq!((conditions.rain_mm, is_forecast), (1.0, false));

    other.get(&path(today())).await.fails(StatusCode::NOT_FOUND, "not_found");
    boss.get(&path(Date::MIN)).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_period");
}

#[sqlx::test(migrations = "../../migrations")]
async fn releases_stopped_by_the_weather_are_counted(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    join(&pool, organization, "campo@norte.test", "field").await;
    Seed::default().save(&pool, organization).await;
    let center = boss.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let (area, lot) = (Uuid::now_v7(), Uuid::now_v7());
    for statement in [
        "insert into area (id, organization_id, center_id, kind, code) values ($1, $2, $3, 'quadrant', 'Q-1')",
        "insert into release_point (id, organization_id, center_id, quadrant_id, code, latitude, longitude)
         select gen_random_uuid(), $2, $3, $1, 'R-' || n, 19, -99 from generate_series(1, 4) n",
    ] {
        sqlx::query(statement).bind(area).bind(organization).bind(center).execute(&pool).await.unwrap();
    }
    let day = WeekStart::Sunday.of(today()) - Duration::days(3);
    for statement in [
        "insert into capsule_lot (id, organization_id, center_id, code, made_on, quantity, created_by)
         select $1, $2, $3, 'M-000001', $4, 900, id from membership where organization_id = $2 limit 1",
        "insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity, created_by)
         select p.id, $2, $3, p.id, m.id, $4, 9, m.id from release_point p, (select id from membership
         where organization_id = $2 limit 1) m where $1::uuid is not null",
        // One done, one stopped, one that was done after being stopped, and one that nobody tried.
        "insert into release (id, organization_id, center_id, point_id, plan_id, workday_id, device_id, membership_id,
                              lot_id, quantity, skipped, device_time, clock_offset_s)
         select gen_random_uuid(), $2, $3, p.id, p.id, w.id, w.device_id, w.membership_id,
                case when t.done then $1 end, case when t.done then 9 end,
                case when not t.done then 'weather'::release_skip end, $4::date + interval '18 hours', 0
         from (values ('R-1', true), ('R-2', false), ('R-3', false), ('R-3', true)) t (code, done)
         join release_point p on p.code = t.code cross join (select * from workday limit 1) w",
    ] {
        sqlx::query(statement).bind(lot).bind(organization).bind(center).bind(day).execute(&pool).await.unwrap();
    }
    let report: WeatherReport = boss.get(&format!("/api/weather?center_id={center}&on={day}")).await.read();
    let (on, released) = report.releases[0];
    assert_eq!((on, released.planned, released.done, released.stopped), (day, 4, 2, 1));
    assert_eq!(report.weeks.last().unwrap().released, released);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_service_that_refuses_says_why(pool: PgPool) {
    let (_, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    join(&pool, organization, "campo@norte.test", "field").await;
    Seed::default().save(&pool, organization).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let router = Router::new().fallback(async || (StatusCode::TOO_MANY_REQUESTS, "Try again tomorrow"));
    tokio::spawn(async move { axum::serve(listener, router).await });
    let service = Service::new(&url, Some("secret".to_owned())).unwrap();
    let error = update(&as_server(&pool).await, &service).await.unwrap_err();
    assert_eq!(error, "429 Too Many Requests: Try again tomorrow");
}

/// Results and releases of the same week go together, whatever day it starts.
#[sqlx::test(migrations = "../../migrations")]
async fn a_week_that_starts_on_monday_keeps_its_wolbachia(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    sqlx::query("update organization set week_start = 1").execute(&pool).await.unwrap();
    let (area, sample) = (Uuid::now_v7(), Uuid::now_v7());
    let sunday = WeekStart::Sunday.of(today()) - Duration::weeks(1);
    for statement in [
        "insert into area (id, organization_id, center_id, kind, code) select $1, $2, $3, 'quadrant', 'Q-1' where $4::date is not null and $5::uuid is not null",
        "insert into pcr_sample (id, organization_id, center_id, quadrant_id, code, stage, collected_on, quantity, created_by, method)
         select $5, $2, $3, $1, 'W-000001', 'adult', $4, 10, id, 'trapped_adults'
         from membership where organization_id = $2 limit 1",
        "insert into pcr_test (sample_id, attempt, organization_id, positive, negative, invalid, tested_on, recorded_by)
         select $5, 1, $2, 8, 2, 0, $4, id from membership
         where organization_id = $2 and $1::uuid is not null and $3::uuid is not null limit 1",
    ] {
        let query = sqlx::query(statement).bind(area).bind(organization).bind(center).bind(sunday).bind(sample);
        query.execute(&pool).await.unwrap();
    }
    let report: WeatherReport = boss.get(&format!("/api/weather?center_id={center}&on={sunday}")).await.read();
    let week = report.weeks.last().unwrap();
    assert_eq!((week.start, week.tested.positive, week.tested.negative), (sunday - Duration::days(6), 8, 2));
}

//! Brings the weather around the points of each center, and puts it next to eggs and releases.

use std::{
    collections::{BTreeSet, HashMap},
    time::Duration as Wait,
};

use aedes_domain::{
    access::Role,
    weather::{CORNERS, Conditions, Released, Spot, Trap, WeatherReport, WeekFacts, corners, region, whole_week},
    week::WeekStart,
    wolbachia::Tested,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;
use sqlx::{PgConnection, PgPool};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
    filters::Part,
    results::counted,
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];
const WEEKS: i64 = 52;
/// New points are noticed this often. The service is asked only for what is missing or old.
const TURN: Wait = Wait::from_secs(10 * 60);
const FRESH: Duration = Duration::hours(6);
/// The most that the service gives.
const PAST_DAYS: i64 = 92;
const FORECAST_DAYS: &str = "7";
const PLACES_IN_REQUEST: usize = 50;
/// A center larger than this has a point in the wrong place.
const MAX_CORNERS: usize = 200;

/// Any server that speaks like Open-Meteo.
#[derive(Clone)]
pub struct Service {
    client: Client,
    url: Url,
    key: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    Many(Vec<Place>),
    One(Place),
}

#[derive(Deserialize)]
struct Place {
    daily: Daily,
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<Date>,
    temperature_2m_mean: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
    temperature_2m_max: Vec<Option<f64>>,
    precipitation_sum: Vec<Option<f64>>,
    wind_speed_10m_max: Vec<Option<f64>>,
    wind_direction_10m_dominant: Vec<Option<f64>>,
}

const DAILY: &str = "temperature_2m_mean,temperature_2m_min,temperature_2m_max,precipitation_sum,\
                     wind_speed_10m_max,wind_direction_10m_dominant";

impl Daily {
    /// Days without some value are left out, and never completed with a guess.
    fn days(self) -> Vec<(Date, Conditions)> {
        let read = |values: &[Option<f64>], i: usize| values.get(i).copied().flatten().filter(|v| v.is_finite());
        let day = |i: usize| {
            Some(Conditions {
                temperature: read(&self.temperature_2m_mean, i)?,
                lowest: read(&self.temperature_2m_min, i)?,
                highest: read(&self.temperature_2m_max, i)?,
                rain_mm: read(&self.precipitation_sum, i)?.max(0.0),
                wind_kmh: read(&self.wind_speed_10m_max, i)?.max(0.0),
                wind_from: read(&self.wind_direction_10m_dominant, i)?.rem_euclid(360.0),
            })
        };
        self.time.iter().enumerate().filter_map(|(i, on)| Some((*on, day(i)?))).collect()
    }
}

impl Service {
    pub fn new(url: &str, key: Option<String>) -> std::result::Result<Self, String> {
        let url = Url::parse(url).map_err(|_| "WEATHER_URL is not an address")?;
        // Our own copy of the service needs about a minute when its cache is empty.
        // A redirect could take the key to another server.
        let client = Client::builder().timeout(Wait::from_secs(120)).redirect(Policy::none()).build();
        Ok(Self { client: client.map_err(|e| e.to_string())?, url, key })
    }

    async fn ask(
        &self,
        places: &[(i16, i16)],
        past_days: i64,
        time_zone: &str,
    ) -> std::result::Result<Vec<Vec<(Date, Conditions)>>, String> {
        let list = |read: fn(&(i16, i16)) -> i16| {
            places.iter().map(|p| format!("{:.2}", f64::from(read(p)) / CORNERS)).collect::<Vec<_>>().join(",")
        };
        let mut url = self.url.clone();
        url.query_pairs_mut()
            .append_pair("latitude", &list(|p| p.0))
            .append_pair("longitude", &list(|p| p.1))
            .append_pair("daily", DAILY)
            .append_pair("timezone", time_zone)
            .append_pair("past_days", &past_days.to_string())
            .append_pair("forecast_days", FORECAST_DAYS);
        if let Some(key) = &self.key {
            url.query_pairs_mut().append_pair("apikey", key);
        }
        // The address holds the key, so it stays out of the errors.
        let hide = |e: reqwest::Error| e.without_url().to_string();
        let answer = self.client.get(url).send().await.map_err(hide)?;
        let status = answer.status();
        let answer = answer.bytes().await.map_err(hide)?;
        if !status.is_success() {
            // It says why, for example that the free requests of the day are over.
            let why: String = String::from_utf8_lossy(&answer).chars().take(200).collect();
            return Err(format!("{status}: {why}"));
        }
        let found = match serde_json::from_slice(&answer).map_err(|e| e.to_string())? {
            Answer::Many(found) => found,
            Answer::One(place) => vec![place],
        };
        if found.len() != places.len() {
            return Err(format!("asked for {} places and got {}", places.len(), found.len()));
        }
        Ok(found.into_iter().map(|place| place.daily.days()).collect())
    }
}

/// Without a service there is nothing to do.
pub async fn keep_current(app: App) {
    let Some(service) = &app.weather else { return };
    loop {
        if let Err(error) = update(&app.pool, service).await {
            tracing::error!(%error, "the weather was not brought");
        }
        tokio::time::sleep(TURN).await;
    }
}

/// Brings what is missing or old. A center that fails does not stop the others.
pub async fn update(pool: &PgPool, service: &Service) -> std::result::Result<(), String> {
    let text = |e: sqlx::Error| e.to_string();
    let organizations: Vec<Uuid> =
        sqlx::query_scalar("select organization_ids()").fetch_all(pool).await.map_err(text)?;
    let mut failed = Ok(());
    for organization in organizations {
        let mut tx = db::begin(pool, Uuid::nil(), Some(organization)).await.map_err(text)?;
        let centers: Vec<Uuid> =
            sqlx::query_scalar("select id from center where is_active").fetch_all(&mut *tx).await.map_err(text)?;
        tx.commit().await.map_err(text)?;
        for center in centers {
            if let Err(error) = update_center(pool, service, organization, center).await {
                failed = Err(error);
            }
        }
    }
    failed
}

async fn update_center(
    pool: &PgPool,
    service: &Service,
    organization: Uuid,
    center: Uuid,
) -> std::result::Result<(), String> {
    let text = |e: sqlx::Error| e.to_string();
    let mut tx = db::begin(pool, Uuid::nil(), Some(organization)).await.map_err(text)?;
    let time_zone: String = sqlx::query_scalar("select time_zone from center_calendar where center_id = $1")
        .bind(center)
        .fetch_one(&mut *tx)
        .await
        .map_err(text)?;
    let today: Date =
        sqlx::query_scalar("select app_today($1)").bind(center).fetch_one(&mut *tx).await.map_err(text)?;
    let mut needed = needed(&mut tx, center).await.map_err(text)?;
    // The map shows more than the squares with points.
    needed.append(&mut region(&needed).1);
    let known: HashMap<(i16, i16), OffsetDateTime> = sqlx::query_as::<_, (i16, i16, OffsetDateTime)>(
        "select latitude, longitude, max(brought_at) from weather_day
         where center_id = $1 and day >= current_date - $2::integer group by 1, 2",
    )
    .bind(center)
    .bind(PAST_DAYS as i32)
    .fetch_all(&mut *tx)
    .await
    .map_err(text)?
    .into_iter()
    .map(|(latitude, longitude, at)| ((latitude, longitude), at))
    .collect();
    // Nothing is kept waiting while the service answers.
    tx.commit().await.map_err(text)?;

    let now = OffsetDateTime::now_utc();
    let mut by_past = HashMap::<i64, Vec<(i16, i16)>>::new();
    for place in needed {
        let past_days = match known.get(&place) {
            Some(at) if now - *at < FRESH => continue,
            // Two more, because the last days were still a forecast.
            Some(at) => ((now - *at).whole_days() + 2).min(PAST_DAYS),
            None => PAST_DAYS,
        };
        by_past.entry(past_days).or_default().push(place);
    }
    for (past_days, places) in by_past {
        for places in places.chunks(PLACES_IN_REQUEST) {
            let found = service.ask(places, past_days, &time_zone).await?;
            let mut tx = db::begin(pool, Uuid::nil(), Some(organization)).await.map_err(text)?;
            for (place, days) in places.iter().zip(found) {
                save(&mut tx, (organization, center), *place, &days, today).await.map_err(text)?;
            }
            tx.commit().await.map_err(text)?;
            tracing::info!(%center, places = places.len(), past_days, "weather brought");
        }
    }
    // The days just brought may have completed a heat spell the supervisors have not heard about.
    crate::heat::note(pool, organization, center).await
}

async fn needed(conn: &mut PgConnection, center: Uuid) -> sqlx::Result<BTreeSet<(i16, i16)>> {
    let positions: Vec<(f64, f64)> = sqlx::query_as(
        "select latitude, longitude from sampling_point where center_id = $1 and is_active
         union all select latitude, longitude from release_point where center_id = $1 and is_active",
    )
    .bind(center)
    .fetch_all(conn)
    .await?;
    let mut needed = corners(positions);
    if needed.len() > MAX_CORNERS {
        tracing::warn!(%center, corners = needed.len(), "the points are too far apart, some have no weather");
        needed = needed.into_iter().take(MAX_CORNERS).collect();
    }
    Ok(needed)
}

async fn save(
    conn: &mut PgConnection,
    (organization, center): (Uuid, Uuid),
    (latitude, longitude): (i16, i16),
    days: &[(Date, Conditions)],
    today: Date,
) -> sqlx::Result<()> {
    let read = |value: fn(&Conditions) -> f64| days.iter().map(|(_, c)| value(c)).collect::<Vec<f64>>();
    sqlx::query(
        "insert into weather_day (organization_id, center_id, latitude, longitude, day, temperature, lowest, highest,
                                  rain_mm, wind_kmh, wind_from, is_forecast)
         select $1, $2, $3, $4, d.day, d.temperature, d.lowest, d.highest, d.rain, d.wind, d.wind_from, d.day >= $5
         from unnest($6::date[], $7::float8[], $8::float8[], $9::float8[], $10::float8[], $11::float8[], $12::float8[])
              as d (day, temperature, lowest, highest, rain, wind, wind_from)
         on conflict (organization_id, center_id, day, latitude, longitude) do update
         set temperature = excluded.temperature, lowest = excluded.lowest, highest = excluded.highest,
             rain_mm = excluded.rain_mm, wind_kmh = excluded.wind_kmh, wind_from = excluded.wind_from,
             is_forecast = excluded.is_forecast, brought_at = now()",
    )
    .bind(organization)
    .bind(center)
    .bind(latitude)
    .bind(longitude)
    .bind(today)
    .bind(days.iter().map(|d| d.0).collect::<Vec<_>>())
    .bind(read(|c| c.temperature))
    .bind(read(|c| c.lowest))
    .bind(read(|c| c.highest))
    .bind(read(|c| c.rain_mm))
    .bind(read(|c| c.wind_kmh))
    .bind(read(|c| c.wind_from))
    .execute(conn)
    .await?;
    Ok(())
}

pub fn routes() -> Router<App> {
    Router::new().route("/weather", get(report))
}

#[derive(Deserialize)]
struct InWeek {
    center_id: Uuid,
    /// Any day of the week.
    on: Date,
}

#[derive(sqlx::FromRow)]
struct DayRow {
    latitude: i16,
    longitude: i16,
    day: Date,
    temperature: f32,
    lowest: f32,
    highest: f32,
    rain_mm: f32,
    wind_kmh: f32,
    wind_from: f32,
    is_forecast: bool,
}

impl DayRow {
    fn conditions(&self) -> Conditions {
        Conditions {
            temperature: self.temperature.into(),
            lowest: self.lowest.into(),
            highest: self.highest.into(),
            rain_mm: self.rain_mm.into(),
            wind_kmh: self.wind_kmh.into(),
            wind_from: self.wind_from.into(),
        }
    }
}

async fn report(
    State(app): State<App>,
    member: Member,
    Query(InWeek { center_id, on }): Query<InWeek>,
) -> Result<Json<WeatherReport>> {
    member.require(READERS)?;
    if !(2000..2200).contains(&on.year()) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let first_day = db::week_start(&mut tx).await?;
    let last = first_day.of(on);
    let first = last - Duration::weeks(WEEKS - 1);
    let near = needed(&mut tx, center_id).await?;
    let (near_latitudes, near_longitudes): (Vec<i16>, Vec<i16>) = near.iter().copied().unzip();
    let rows: Vec<DayRow> = sqlx::query_as(
        "select latitude, longitude, day, temperature, lowest, highest, rain_mm, wind_kmh, wind_from, is_forecast
         from weather_day where center_id = $1 and day between $2 and $3 + 6
           and (day >= $3 or (latitude, longitude) in (select * from unnest($4::smallint[], $5::smallint[])))
         order by day, latitude, longitude",
    )
    .bind(center_id)
    .bind(first)
    .bind(last)
    .bind(near_latitudes)
    .bind(near_longitudes)
    .fetch_all(&mut *tx)
    .await?;
    let is_near = |row: &DayRow| near.contains(&(row.latitude, row.longitude));
    let days = as_they_were(&rows.iter().filter(|row| is_near(row)).collect::<Vec<_>>());
    let spots = rows
        .iter()
        .filter(|row| row.day >= last)
        .map(|row| Spot {
            latitude: f64::from(row.latitude) / CORNERS,
            longitude: f64::from(row.longitude) / CORNERS,
            on: row.day,
            is_forecast: row.is_forecast,
            is_near: is_near(row),
            conditions: row.conditions(),
        })
        .collect();
    let traps = traps(&mut tx, center_id, last).await?;
    let releases = releases(&mut tx, center_id, first, last).await?;
    let counted = counted(&mut tx, center_id, first, last, Part::default()).await?;
    let tested = tested(&mut tx, center_id, first_day, first, last).await?;
    let weeks = (0..WEEKS)
        .map(|n| first + Duration::weeks(n))
        .map(|start| WeekFacts {
            start,
            weather: whole_week(start, &days),
            counted: counted.get(&start).copied().unwrap_or_default(),
            released: releases
                .iter()
                .filter(|(day, _)| first_day.of(*day) == start)
                .fold(Released::default(), |sum, (_, day)| sum + *day),
            tested: tested.get(&start).copied().unwrap_or_default(),
        })
        .collect();
    let releases = releases.into_iter().filter(|(day, _)| *day >= last).collect();
    Ok(Json(WeatherReport {
        step: region(&near).0,
        is_on: app.weather.is_some(),
        has_points: !near.is_empty(),
        spots,
        traps,
        releases,
        weeks,
    }))
}

/// The center as a whole on each day that ended, oldest first.
pub(crate) async fn known(
    conn: &mut PgConnection,
    center: Uuid,
    from: Date,
    to: Date,
) -> Result<Vec<(Date, Conditions)>> {
    let (latitudes, longitudes): (Vec<i16>, Vec<i16>) = needed(conn, center).await?.into_iter().unzip();
    let rows: Vec<DayRow> = sqlx::query_as(
        "select latitude, longitude, day, temperature, lowest, highest, rain_mm, wind_kmh, wind_from, is_forecast
         from weather_day where center_id = $1 and day between $2 and $3
           and (latitude, longitude) in (select * from unnest($4::smallint[], $5::smallint[])) order by day",
    )
    .bind(center)
    .bind(from)
    .bind(to)
    .bind(latitudes)
    .bind(longitudes)
    .fetch_all(conn)
    .await?;
    Ok(as_they_were(&rows.iter().collect::<Vec<_>>()))
}

/// Of rows sorted by day.
fn as_they_were(rows: &[&DayRow]) -> Vec<(Date, Conditions)> {
    rows.chunk_by(|a, b| a.day == b.day)
        .filter(|day| day.iter().all(|row| !row.is_forecast))
        .filter_map(|day| {
            let places: Vec<_> = day.iter().map(|row| row.conditions()).collect();
            Some((day[0].day, Conditions::across(&places)?))
        })
        .collect()
}

async fn traps(conn: &mut PgConnection, center: Uuid, start: Date) -> Result<Vec<Trap>> {
    let traps: Vec<(String, f64, f64, Option<i64>)> = sqlx::query_as(
        "select p.code, p.latitude, p.longitude, e.eggs
         from sampling_point p
         left join (select v.point_id, sum(c.eggs)::bigint as eggs
                    from center_calendar o
                    join visit v on v.center_id = o.center_id
                     and v.happened_at >= $2::date::timestamp at time zone o.time_zone
                     and v.happened_at < ($2::date + 7)::timestamp at time zone o.time_zone
                    join egg_count c on c.visit_id = v.id and c.voided_at is null
                    where o.center_id = $1 and v.voided_at is null
                    group by 1) e on e.point_id = p.id
         where p.center_id = $1 and (p.is_active or e.eggs is not null)
         order by p.code",
    )
    .bind(center)
    .bind(start)
    .fetch_all(conn)
    .await?;
    Ok(traps.into_iter().map(|(code, latitude, longitude, eggs)| Trap { code, latitude, longitude, eggs }).collect())
}

/// By the day they were due. Those of today and later can still be done, so they count only when they are.
async fn releases(conn: &mut PgConnection, center: Uuid, first: Date, last: Date) -> Result<Vec<(Date, Released)>> {
    let days: Vec<(Date, i64, i64, i64)> = sqlx::query_as(
        "select p.due_on, count(*), count(*) filter (where r.is_done), count(*) filter (where r.is_stopped)
         from release_plan p
         cross join lateral (
             select coalesce(bool_or(r.quantity is not null), false) as is_done,
                    coalesce(bool_or(r.skipped = 'weather') and not bool_or(r.quantity is not null), false) as is_stopped
             from release r where r.plan_id = p.id and r.voided_at is null) r
         where p.center_id = $1 and p.cancelled_at is null and p.due_on between $2 and $3 + 6
           and (p.due_on < app_today($1) or r.is_done or r.is_stopped)
         group by 1 order by 1",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .fetch_all(conn)
    .await?;
    Ok(days.into_iter().map(|(day, planned, done, stopped)| (day, Released { planned, done, stopped })).collect())
}

async fn tested(
    conn: &mut PgConnection,
    center: Uuid,
    first_day: WeekStart,
    first: Date,
    last: Date,
) -> Result<HashMap<Date, Tested>> {
    let days: Vec<(Date, i64, i64)> = sqlx::query_as(
        "select collected_on, sum(positive)::bigint, sum(negative)::bigint
         from pcr_result where center_id = $1 and collected_on between $2 and $3 + 6 group by 1",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .fetch_all(conn)
    .await?;
    let mut weeks = HashMap::<Date, Tested>::new();
    for (day, positive, negative) in days {
        let week = weeks.entry(first_day.of(day)).or_default();
        week.positive += positive;
        week.negative += negative;
    }
    Ok(weeks)
}

//! What a suppression programme is read by: how many eggs hatch, what the adult traps catch, how many males
//! were released, and how each figure compares with the control zone.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    suppression::{AdultTrap, Catch, NewCatch, Quadrant, Report, Species, Strategy, ZoneWeek},
    text,
    week::WeekStart,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];
/// The lab records what a trap caught and what was released.
const WRITERS: &[Role] = &[Role::Lab, Role::Supervisor, Role::Admin];
/// Weeks a screen asks for at once: a season, which is what a suppression programme is read over.
const SHOWN_WEEKS: i64 = 12;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/suppression", get(report))
        .route("/suppression/traps", post(add_trap))
        .route("/suppression/catches", post(add_catch))
        .route("/suppression/catches/{id}/void", post(void_catch))
        .route("/suppression/releases", post(add_release))
        .route("/suppression/releases/{id}/void", post(void_release))
}

#[derive(Deserialize)]
struct Asked {
    center_id: Uuid,
}

async fn report(
    State(app): State<App>,
    member: Member,
    Query(Asked { center_id }): Query<Asked>,
) -> Result<Json<Report>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let start: WeekStart = db::week_start(&mut tx).await?;
    let last = start.of(OffsetDateTime::now_utc().date());
    let first = last - Duration::weeks(SHOWN_WEEKS - 1);

    let center: (String, String) = sqlx::query_as("select name, strategy::text from center where id = $1")
        .bind(center_id)
        .fetch_one(&mut *tx)
        .await?;

    // The ground of the quadrants that receive releases, and of the ones kept as control.
    let ground: (Option<f64>, Option<f64>, i64) = sqlx::query_as(
        "select sum(area_m2) filter (where not is_control), sum(area_m2) filter (where is_control),
                count(*) filter (where is_control)
         from area_now where center_id = $1 and kind = 'quadrant' and is_active",
    )
    .bind(center_id)
    .fetch_one(&mut *tx)
    .await?;

    let zone = weeks_of(&mut tx, center_id, false, first, last, start).await?;
    let control = weeks_of(&mut tx, center_id, true, first, last, start).await?;

    let areas: Vec<(Uuid, String, bool)> = sqlx::query_as(
        "select id, code, is_control from area_now
         where center_id = $1 and kind = 'quadrant' and is_active order by length(code), code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;

    let traps: Vec<TrapRow> = sqlx::query_as(
        "select t.id, t.code, t.name, t.area_id, a.code as area_code, t.latitude, t.longitude, t.is_active,
                max(c.collected_at) as last_collected_at
         from adult_trap t
         left join area a on a.id = t.area_id
         left join adult_catch c on c.trap_id = t.id and c.voided_at is null
         where t.center_id = $1
         group by t.id, t.code, t.name, t.area_id, a.code, t.latitude, t.longitude, t.is_active
         order by length(t.code), t.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;

    let catches: Vec<CatchRow> = sqlx::query_as(
        "select c.id, t.code as trap_code, a.code as area_code, c.set_at, c.collected_at, c.species::text as species,
                c.females, c.males, p.name as recorded_by, c.note, c.void_reason
         from adult_catch c
         join adult_trap t on t.id = c.trap_id and t.center_id = $1
         left join area a on a.id = t.area_id
         join person p on p.id = c.created_by
         order by c.collected_at desc, c.created_at desc
         limit 100",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;

    // Counts of this center whose hatching nobody recorded, so the screen can say what the rate is missing.
    let (without,): (i64,) = sqlx::query_as(
        "select count(*) from egg_count e
         join visit v on v.id = e.visit_id
         where v.center_id = $1 and e.voided_at is null and e.hatched is null
           and e.counted_at >= now() - interval '12 weeks'",
    )
    .bind(center_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(Report {
        center_name: center.0,
        strategy: Strategy::parse(&center.1).unwrap_or_default(),
        zone,
        control,
        zone_km2: ground.0.unwrap_or_default() / 1_000_000.0,
        control_km2: ground.1.unwrap_or_default() / 1_000_000.0,
        control_areas: ground.2,
        areas: areas.into_iter().map(|(id, code, is_control)| Quadrant { id, code, is_control }).collect(),
        traps: traps.into_iter().map(AdultTrap::from).collect(),
        catches: catches.into_iter().map(Catch::from).collect(),
        counts_without_hatching: without,
    }))
}

#[derive(sqlx::FromRow)]
struct TrapRow {
    id: Uuid,
    code: String,
    name: String,
    area_id: Option<Uuid>,
    area_code: Option<String>,
    latitude: f64,
    longitude: f64,
    is_active: bool,
    last_collected_at: Option<OffsetDateTime>,
}

impl From<TrapRow> for AdultTrap {
    fn from(row: TrapRow) -> Self {
        Self {
            id: row.id,
            code: row.code,
            name: row.name,
            area_id: row.area_id,
            area_code: row.area_code,
            latitude: row.latitude,
            longitude: row.longitude,
            is_active: row.is_active,
            last_collected_on: row.last_collected_at.map(|at| at.date()),
        }
    }
}

/// Every week of the period for one side of the comparison: the treated quadrants, or the control ones.
async fn weeks_of(
    conn: &mut PgConnection,
    center_id: Uuid,
    control: bool,
    first: Date,
    last: Date,
    start: WeekStart,
) -> Result<Vec<ZoneWeek>> {
    let rows: Vec<WeekRow> = sqlx::query_as(
        "with weeks as (select $3::date + n * 7 as first from generate_series(0, ($4 - $3) / 7) n),
              side as (select id from area_now
                       where center_id = $1 and kind = 'quadrant' and is_active and is_control = $2),
              eggs as (
                  select w.first,
                         coalesce(sum(cardinality(e.mark_x)), 0)::bigint as watched,
                         coalesce(sum(e.hatched), 0)::bigint as hatched
                  from weeks w
                  join center_calendar o on o.center_id = $1
                  join visit v on v.center_id = $1 and v.voided_at is null
                   and (v.device_time at time zone o.time_zone)::date between w.first and w.first + 6
                  join area b on b.id = coalesce(v.block_id, (select block_id from sampling_point p where p.id = v.point_id))
                  join egg_count e on e.visit_id = v.id and e.voided_at is null and e.hatched is not null
                  where b.quadrant_id in (select id from side)
                  group by 1),
              caught as (
                  select w.first,
                         count(distinct c.trap_id)::bigint as traps,
                         coalesce(sum(extract(epoch from (c.collected_at - c.set_at)) / 3600.0), 0)::float8 as hours,
                         coalesce(sum(c.females), 0)::bigint as females,
                         coalesce(sum(c.males), 0)::bigint as males
                  from weeks w
                  join adult_catch c on c.week_start = w.first and c.voided_at is null
                  join adult_trap t on t.id = c.trap_id and t.center_id = $1
                  where t.area_id in (select id from side)
                  group by 1),
              released as (
                  select w.first, coalesce(sum(r.males), 0)::bigint as males
                  from weeks w
                  join male_release r on r.week_start = w.first and r.voided_at is null and r.center_id = $1
                  where r.area_id in (select id from side)
                  group by 1)
         select w.first as week_start,
                coalesce(e.watched, 0) as eggs_watched, coalesce(e.hatched, 0) as hatched,
                coalesce(c.traps, 0) as traps, coalesce(c.hours, 0) as trap_hours,
                coalesce(c.females, 0) as females, coalesce(c.males, 0) as males,
                coalesce(r.males, 0) as released_males
         from weeks w
         left join eggs e on e.first = w.first
         left join caught c on c.first = w.first
         left join released r on r.first = w.first
         order by w.first",
    )
    .bind(center_id)
    .bind(control)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let week = start.week(row.week_start);
            ZoneWeek {
                week_start: row.week_start,
                epi_year: week.year as i16,
                epi_week: week.number as i16,
                eggs_watched: row.eggs_watched,
                hatched: row.hatched,
                traps: row.traps,
                trap_hours: row.trap_hours,
                females: row.females,
                males: row.males,
                released_males: row.released_males,
            }
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct WeekRow {
    week_start: Date,
    eggs_watched: i64,
    hatched: i64,
    traps: i64,
    trap_hours: f64,
    females: i64,
    males: i64,
    released_males: i64,
}

#[derive(sqlx::FromRow)]
struct CatchRow {
    id: Uuid,
    trap_code: String,
    area_code: Option<String>,
    set_at: OffsetDateTime,
    collected_at: OffsetDateTime,
    species: String,
    females: i32,
    males: i32,
    recorded_by: String,
    note: Option<String>,
    void_reason: Option<String>,
}

impl From<CatchRow> for Catch {
    fn from(row: CatchRow) -> Self {
        Self {
            id: row.id,
            trap_code: row.trap_code,
            area_code: row.area_code,
            set_at: row.set_at,
            collected_at: row.collected_at,
            species: Species::parse(&row.species).unwrap_or(Species::Unknown),
            females: row.females,
            males: row.males,
            recorded_by: row.recorded_by,
            note: row.note,
            void_reason: row.void_reason,
        }
    }
}

#[derive(Deserialize)]
struct NewTrap {
    center_id: Uuid,
    code: String,
    name: String,
    #[serde(default)]
    area_id: Option<Uuid>,
    latitude: f64,
    longitude: f64,
}

#[derive(Serialize)]
struct Made {
    id: Uuid,
}

async fn add_trap(State(app): State<App>, member: Member, Json(new): Json<NewTrap>) -> Result<Json<Made>> {
    member.require(WRITERS)?;
    let code = text::code(&new.code).map_err(ApiError::Invalid)?;
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    if !(-90.0..=90.0).contains(&new.latitude) || !(-180.0..=180.0).contains(&new.longitude) {
        return Err(ApiError::Invalid("invalid_place"));
    }
    let id = Uuid::now_v7();
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    sqlx::query(
        "insert into adult_trap (id, organization_id, center_id, area_id, code, name, latitude, longitude,
                                 created_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.center_id)
    .bind(new.area_id)
    .bind(&code)
    .bind(&name)
    .bind(new.latitude)
    .bind(new.longitude)
    .bind(member.membership)
    .execute(&mut *tx)
    .await
    .map_err(taken("code_taken"))?;
    member.did_to(&mut tx, Deed::AdultTrapSaved, &code).await?;
    tx.commit().await?;
    Ok(Json(Made { id }))
}

async fn add_catch(State(app): State<App>, member: Member, Json(new): Json<NewCatch>) -> Result<Json<Made>> {
    member.require(WRITERS)?;
    if !new.is_valid(OffsetDateTime::now_utc()) {
        return Err(ApiError::Invalid("invalid_catch"));
    }
    let mut tx = member.begin(&app).await?;
    let start: WeekStart = db::week_start(&mut tx).await?;
    // The trap says which center the catch belongs to, and the member must be allowed in it.
    let trap: Option<(Uuid, String)> =
        sqlx::query_as("select center_id, code from adult_trap where id = $1 and is_active")
            .bind(new.trap_id)
            .fetch_optional(&mut *tx)
            .await?;
    let (center_id, code) = trap.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center_id).await?;
    // The day the catch belongs to is the day of the center, not of whoever types it in.
    let day: Date = sqlx::query_scalar(
        "select ($2::timestamptz at time zone time_zone)::date from center_calendar where center_id = $1",
    )
    .bind(center_id)
    .bind(new.collected_at)
    .fetch_one(&mut *tx)
    .await?;
    let week_start = start.of(day);
    let week = start.week(day);
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into adult_catch (id, organization_id, trap_id, set_at, collected_at, week_start, epi_year,
                                  epi_week, species, females, males, note, created_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9::mosquito_species, $10, $11, $12, $13)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.trap_id)
    .bind(new.set_at)
    .bind(new.collected_at)
    .bind(week_start)
    .bind(week.year as i16)
    .bind(week.number as i16)
    .bind(new.species.as_str())
    .bind(new.females)
    .bind(new.males)
    .bind(new.note.as_deref().map(str::trim))
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_to(&mut tx, Deed::CatchSaved, &code).await?;
    tx.commit().await?;
    Ok(Json(Made { id }))
}

#[derive(Deserialize)]
struct NewRelease {
    area_id: Uuid,
    released_on: Date,
    males: i32,
    #[serde(default)]
    note: Option<String>,
}

async fn add_release(State(app): State<App>, member: Member, Json(new): Json<NewRelease>) -> Result<Json<Made>> {
    member.require(WRITERS)?;
    if !(1..=100_000_000).contains(&new.males) {
        return Err(ApiError::Invalid("invalid_release"));
    }
    let mut tx = member.begin(&app).await?;
    let start: WeekStart = db::week_start(&mut tx).await?;
    let area: Option<(Uuid, String, bool)> =
        sqlx::query_as("select center_id, code, is_control from area_now where id = $1 and kind = 'quadrant'")
            .bind(new.area_id)
            .fetch_optional(&mut *tx)
            .await?;
    let (center_id, code, is_control) = area.ok_or(ApiError::NotFound)?;
    if is_control {
        // A control zone is only a control while nothing is released in it.
        return Err(ApiError::Invalid("area_is_control"));
    }
    member.require_center(&mut tx, center_id).await?;
    let week = start.week(new.released_on);
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into male_release (id, organization_id, center_id, area_id, released_on, week_start, epi_year,
                                   epi_week, males, note, created_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(center_id)
    .bind(new.area_id)
    .bind(new.released_on)
    .bind(start.of(new.released_on))
    .bind(week.year as i16)
    .bind(week.number as i16)
    .bind(new.males)
    .bind(new.note.as_deref().map(str::trim))
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_to(&mut tx, Deed::MaleReleaseSaved, &code).await?;
    tx.commit().await?;
    Ok(Json(Made { id }))
}

#[derive(Deserialize)]
struct Void {
    reason: String,
}

/// Nothing is deleted: a wrong catch stays, marked with who undid it and why.
async fn void_catch(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(void): Json<Void>,
) -> Result<Json<()>> {
    member.require(WRITERS)?;
    let reason = text::reason(&void.reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let done = sqlx::query(
        "update adult_catch set voided_at = now(), voided_by = $2, void_reason = $3
         where id = $1 and voided_at is null",
    )
    .bind(id)
    .bind(member.membership)
    .bind(&reason)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_to(&mut tx, Deed::CatchVoided, &reason).await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn void_release(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(void): Json<Void>,
) -> Result<Json<()>> {
    member.require(WRITERS)?;
    let reason = text::reason(&void.reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let done = sqlx::query(
        "update male_release set voided_at = now(), voided_by = $2, void_reason = $3
         where id = $1 and voided_at is null",
    )
    .bind(id)
    .bind(member.membership)
    .bind(&reason)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_to(&mut tx, Deed::MaleReleaseVoided, &reason).await?;
    tx.commit().await?;
    Ok(Json(()))
}

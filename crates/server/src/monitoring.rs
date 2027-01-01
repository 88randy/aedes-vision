//! Monitoring quality: how dense the trap network is, how much of it is actually read, and how much work is
//! behind each week of figures.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    monitoring::{AreaMonitoring, Frequency, NewPhase, Phase, Report, StalePoint, Week},
    week::WeekStart,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, put},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];
const WRITERS: &[Role] = &[Role::Admin];
/// Weeks a screen asks for at once.
const SHOWN_WEEKS: i32 = 52;
/// Stale points a screen lists: the worst ones, which are the ones somebody acts on.
const SHOWN_STALE: usize = 100;

pub fn routes() -> Router<App> {
    Router::new().route("/monitoring", get(report)).route("/monitoring/areas/{id}", put(set_phase))
}

#[derive(Deserialize)]
struct Asked {
    center_id: Uuid,
    /// One quadrant, or the whole center when it is left out.
    #[serde(default)]
    area_id: Option<Uuid>,
}

async fn report(
    State(app): State<App>,
    member: Member,
    Query(Asked { center_id, area_id }): Query<Asked>,
) -> Result<Json<Report>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let start: WeekStart = db::week_start(&mut tx).await?;
    let today = OffsetDateTime::now_utc().date();
    let last = start.of(today);
    let first = last - Duration::weeks(i64::from(SHOWN_WEEKS) - 1);

    let days: (i32, i32, i32, i32) = sqlx::query_as(
        "select read_before_days, read_releasing_days, read_after_days, read_established_days
         from organization where organization_id = $1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    let frequency =
        Frequency { before_days: days.0, releasing_days: days.1, after_days: days.2, established_days: days.3 };

    let rows: Vec<AreaRow> = sqlx::query_as(
        "select a.id, a.code, a.area_m2, a.phase::text as phase,
                count(p.id)::int as all_points,
                count(p.id) filter (where p.is_active)::int as points
         from area_now a
         left join area b on b.quadrant_id = a.id
         left join sampling_point p on p.block_id = b.id
         where a.center_id = $1 and a.kind = 'quadrant' and a.is_active
         group by a.id, a.code, a.area_m2, a.phase
         order by length(a.code), a.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    if let Some(id) = area_id
        && !rows.iter().any(|row| row.id == id)
    {
        return Err(ApiError::NotFound);
    }

    // The days between readings of a point, and the last day anybody read one of the area's points.
    let intervals: Vec<(Uuid, Option<i32>, Option<Date>)> = sqlx::query_as(
        "with days as (
             select b.quadrant_id, v.point_id, (v.device_time at time zone o.time_zone)::date as day
             from center_calendar o
             join visit v on v.center_id = o.center_id and o.center_id = $1 and v.voided_at is null
             join sampling_point p on p.id = v.point_id
             join area b on b.id = p.block_id
             group by 1, 2, 3),
         gaps as (
             select quadrant_id, day,
                    day - lag(day) over (partition by point_id order by day) as gap
             from days)
         select quadrant_id, percentile_disc(0.5) within group (order by gap) filter (where gap is not null),
                max(day)
         from gaps group by 1",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;

    let points: Vec<PointRow> = sqlx::query_as(
        "select p.id, p.code, p.name, b.quadrant_id, q.code as area_code,
                max((v.device_time at time zone o.time_zone)::date) as last_read_on
         from center_calendar o
         join sampling_point p on p.center_id = o.center_id and o.center_id = $1 and p.is_active
         left join area b on b.id = p.block_id
         left join area q on q.id = b.quadrant_id
         left join visit v on v.point_id = p.id and v.voided_at is null
         group by p.id, p.code, p.name, b.quadrant_id, q.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;

    let weeks = weeks_of(&mut tx, center_id, area_id, first, last, start).await?;
    tx.commit().await?;

    let mut areas: Vec<AreaMonitoring> = Vec::new();
    for row in &rows {
        if area_id.is_some_and(|id| id != row.id) {
            continue;
        }
        let interval = intervals.iter().find(|(id, _, _)| *id == row.id);
        let phase = Phase::parse(&row.phase).unwrap_or(Phase::Before);
        let stale_points = points
            .iter()
            .filter(|point| point.quadrant_id == Some(row.id) && point.is_stale(today, frequency.every_days(phase)))
            .count() as i32;
        areas.push(AreaMonitoring {
            id: row.id,
            code: row.code.clone(),
            area_m2: row.area_m2,
            phase,
            points: row.points,
            all_points: row.all_points,
            stale_points,
            last_read_on: interval.and_then(|(_, _, day)| *day),
            median_interval_days: interval.and_then(|(_, days, _)| *days),
        });
    }

    // A point with no block belongs to no quadrant, so it follows the frequency of the phase before releases.
    let phase_of = |point: &PointRow| {
        areas.iter().find(|area| Some(area.id) == point.quadrant_id).map_or(Phase::Before, |area| area.phase)
    };
    let mut stale: Vec<&PointRow> = points
        .iter()
        .filter(|point| area_id.is_none_or(|id| point.quadrant_id == Some(id)))
        .filter(|point| point.is_stale(today, frequency.every_days(phase_of(point))))
        .collect();
    stale.sort_by_key(|point| (point.last_read_on, point.code.clone()));
    let stale = stale
        .into_iter()
        .take(SHOWN_STALE)
        .map(|point| StalePoint {
            id: point.id,
            code: point.code.clone(),
            name: point.name.clone(),
            area_code: point.area_code.clone(),
            last_read_on: point.last_read_on,
        })
        .collect();

    let loose_points =
        if area_id.is_some() { 0 } else { points.iter().filter(|point| point.quadrant_id.is_none()).count() as i32 };
    Ok(Json(Report { areas, weeks, stale, loose_points, frequency, area_id, today }))
}

#[derive(sqlx::FromRow)]
struct AreaRow {
    id: Uuid,
    code: String,
    area_m2: f64,
    phase: String,
    all_points: i32,
    points: i32,
}

#[derive(sqlx::FromRow)]
struct PointRow {
    id: Uuid,
    code: String,
    name: String,
    quadrant_id: Option<Uuid>,
    area_code: Option<String>,
    last_read_on: Option<Date>,
}

impl PointRow {
    /// Read longer ago than its phase intends, or never read at all.
    fn is_stale(&self, today: Date, every_days: i32) -> bool {
        self.last_read_on.is_none_or(|day| (today - day).whole_days() > i64::from(every_days))
    }
}

/// Every week of the period, whether or not anybody read anything in it.
async fn weeks_of(
    conn: &mut PgConnection,
    center_id: Uuid,
    of_area: Option<Uuid>,
    first: Date,
    last: Date,
    start: WeekStart,
) -> Result<Vec<Week>> {
    let rows: Vec<WeekRow> = sqlx::query_as(
        "with weeks as (select $3::date + n * 7 as first from generate_series(0, ($4 - $3) / 7) n),
              mine as (
                  select p.id, p.created_at, p.is_active
                  from sampling_point p
                  left join area b on b.id = p.block_id
                  where p.center_id = $1 and ($2::uuid is null or b.quadrant_id = $2)),
              reads as (
                  select w.first, v.point_id,
                         count(*)::int as visits,
                         count(*) filter (where v.result = 'collected')::int as collected
                  from weeks w
                  join center_calendar o on o.center_id = $1
                  join visit v on v.center_id = $1 and v.voided_at is null
                   and v.point_id in (select id from mine)
                   and (v.device_time at time zone o.time_zone)::date between w.first and w.first + 6
                  group by 1, 2),
              screened as (
                  select w.first, count(distinct s.id)::int as samples,
                         coalesce(sum(t.positive + t.negative + t.invalid), 0)::bigint as mosquitoes
                  from weeks w
                  join pcr_sample s on s.center_id = $1 and s.voided_at is null
                   and ($2::uuid is null or s.quadrant_id = $2)
                   and s.collected_on between w.first and w.first + 6
                  left join pcr_test t on t.sample_id = s.id
                  group by 1)
         select w.first as week_start,
                (select count(*) from mine m
                 where m.created_at < (w.first + 7)::timestamptz
                   and (m.is_active or exists (select 1 from reads r where r.first = w.first
                                               and r.point_id = m.id)))::int as points,
                (select count(*) from reads r where r.first = w.first)::int as read,
                coalesce((select sum(r.visits) from reads r where r.first = w.first), 0)::int as visits,
                coalesce((select sum(r.collected) from reads r where r.first = w.first), 0)::int as collected,
                coalesce(s.samples, 0) as samples, coalesce(s.mosquitoes, 0) as mosquitoes
         from weeks w left join screened s on s.first = w.first
         order by w.first",
    )
    .bind(center_id)
    .bind(of_area)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let week = start.week(row.week_start);
            Week {
                week_start: row.week_start,
                epi_year: week.year as i16,
                epi_week: week.number as i16,
                points: row.points,
                read: row.read,
                visits: row.visits,
                collected: row.collected,
                samples: row.samples,
                mosquitoes: row.mosquitoes,
            }
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct WeekRow {
    week_start: Date,
    points: i32,
    read: i32,
    visits: i32,
    collected: i32,
    samples: i32,
    mosquitoes: i64,
}

/// The phase a quadrant is monitored in, which says how often its traps mean to be read.
async fn set_phase(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(NewPhase { phase }): Json<NewPhase>,
) -> Result<Json<()>> {
    member.require(WRITERS)?;
    let mut tx = member.begin(&app).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    let done = sqlx::query("update area set phase = $2::monitoring_phase where id = $1 and kind = 'quadrant'")
        .bind(id)
        .bind(phase.as_str())
        .execute(&mut *tx)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_with(&mut tx, Deed::PhaseSet, "select code from area where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

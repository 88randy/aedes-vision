//! Coverage: how much ground a center has, how much of it the releases reach, and how closely the rounds that
//! were made follow the plan that was written.

use aedes_domain::{
    access::Role,
    coverage::{AreaCoverage, NewPeople, People, Report, Week},
    deeds::Deed,
    releases::Skip,
    shapes::{Position, Shape},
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

pub fn routes() -> Router<App> {
    Router::new().route("/coverage", get(report)).route("/coverage/areas/{id}", put(set_people))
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

    let rows: Vec<AreaRow> = sqlx::query_as(
        "select a.id, a.code, a.kind::text as kind, a.quadrant_id, a.area_m2, a.shape,
                a.residents, a.households, a.people_source, a.people_year
         from area_now a where a.center_id = $1 and a.is_active order by length(a.code), a.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    if let Some(id) = area_id
        && !rows.iter().any(|row| row.id == id && row.quadrant_id.is_none())
    {
        return Err(ApiError::NotFound);
    }
    let points: Vec<PointRow> = sqlx::query_as(
        "select quadrant_id, latitude, longitude, is_active, true as is_release
         from release_point where center_id = $1
         union all
         select b.quadrant_id, p.latitude, p.longitude, p.is_active, false as is_release
         from sampling_point p left join area b on b.id = p.block_id where p.center_id = $1",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let intervals: Vec<(Uuid, Option<i32>, Option<Date>)> = sqlx::query_as(
        "with days as (
             select p.quadrant_id, r.point_id,
                    (r.happened_at at time zone o.time_zone)::date as day
             from center_calendar o
             join release r on r.center_id = o.center_id and o.center_id = $1
              and r.voided_at is null and r.skipped is null
             join release_point p on p.id = r.point_id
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

    let of_area = area_id;
    let weeks = weeks_of(&mut tx, center_id, of_area, first, last).await?;
    let release_every_days: i32 =
        sqlx::query_scalar("select release_every_days from organization where organization_id = $1")
            .bind(member.organization)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;

    let areas = coverage_of(rows, &points, &intervals, start, of_area)?;
    Ok(Json(Report { areas, weeks, release_every_days, area_id, today }))
}

/// A row of `area_now`, with the shape it was drawn with.
#[derive(sqlx::FromRow)]
struct AreaRow {
    id: Uuid,
    code: String,
    kind: String,
    quadrant_id: Option<Uuid>,
    area_m2: f64,
    shape: sqlx::types::Json<Shape>,
    residents: Option<i32>,
    households: Option<i32>,
    people_source: Option<String>,
    people_year: Option<i16>,
}

impl AreaRow {
    fn people(&self) -> Option<People> {
        let (source, year) = (self.people_source.clone()?, self.people_year?);
        let has = self.residents.is_some() || self.households.is_some();
        has.then_some(People { residents: self.residents, households: self.households, source, year })
    }
}

#[derive(sqlx::FromRow)]
struct PointRow {
    quadrant_id: Option<Uuid>,
    latitude: f64,
    longitude: f64,
    is_active: bool,
    is_release: bool,
}

impl PointRow {
    fn at(&self) -> Position {
        [self.longitude, self.latitude]
    }
}

/// Counts every area's points and, for a quadrant, the blocks of its own that hold one.
fn coverage_of(
    rows: Vec<AreaRow>,
    points: &[PointRow],
    intervals: &[(Uuid, Option<i32>, Option<Date>)],
    _start: WeekStart,
    of_area: Option<Uuid>,
) -> Result<Vec<AreaCoverage>> {
    // A release point says which quadrant it belongs to but not which block, so the block is the one that holds it.
    let blocks: Vec<(Uuid, Option<Uuid>, &Shape)> =
        rows.iter().filter(|row| row.kind == "block").map(|row| (row.id, row.quadrant_id, &*row.shape)).collect();
    let block_of = |point: &PointRow| {
        blocks.iter().find(|(_, quadrant_id, shape)| *quadrant_id == point.quadrant_id && shape.holds(point.at()))
    };
    let mut areas = Vec::new();
    for row in rows.iter().filter(|row| row.kind == "quadrant") {
        if of_area.is_some_and(|id| id != row.id) {
            continue;
        }
        let mine = points.iter().filter(|point| point.quadrant_id == Some(row.id));
        let (mut release_points, mut active_release_points) = (0, 0);
        let (mut sampling_points, mut active_sampling_points) = (0, 0);
        let (mut with_release, mut with_sampling) = (Vec::new(), Vec::new());
        for point in mine {
            let counts = if point.is_release {
                (&mut release_points, &mut active_release_points, &mut with_release)
            } else {
                (&mut sampling_points, &mut active_sampling_points, &mut with_sampling)
            };
            *counts.0 += 1;
            if !point.is_active {
                continue;
            }
            *counts.1 += 1;
            if let Some((block, _, _)) = block_of(point)
                && !counts.2.contains(block)
            {
                counts.2.push(*block);
            }
        }
        let interval = intervals.iter().find(|(id, _, _)| *id == row.id);
        let median_interval_days = interval.and_then(|(_, days, _)| *days);
        areas.push(AreaCoverage {
            id: row.id,
            code: row.code.clone(),
            quadrant_id: None,
            area_m2: row.area_m2,
            people: row.people(),
            release_points,
            active_release_points,
            sampling_points,
            active_sampling_points,
            blocks: blocks.iter().filter(|(_, quadrant_id, _)| *quadrant_id == Some(row.id)).count() as i32,
            blocks_with_release: with_release.len() as i32,
            blocks_with_sampling: with_sampling.len() as i32,
            last_release_on: interval.and_then(|(_, _, day)| *day),
            median_interval_days,
        });
    }
    Ok(areas)
}

/// Every week of the period, whether or not anything happened in it.
async fn weeks_of(
    conn: &mut PgConnection,
    center_id: Uuid,
    of_area: Option<Uuid>,
    first: Date,
    last: Date,
) -> Result<Vec<Week>> {
    let rows: Vec<WeekRow> = sqlx::query_as(
        "with weeks as (select $3::date + n * 7 as first from generate_series(0, ($4 - $3) / 7) n),
              mine as (select id from release_point where center_id = $1 and ($2::uuid is null or quadrant_id = $2)),
              planned as (
                  select w.first, count(*)::int as planned
                  from weeks w
                  join release_plan p on p.center_id = $1 and p.cancelled_at is null
                   and p.point_id in (select id from mine) and p.due_on between w.first and w.first + 6
                  group by 1),
              made as (
                  select w.first,
                         count(*) filter (where r.skipped is null)::int as released,
                         count(distinct r.point_id) filter (where r.skipped is null)::int as points_reached,
                         coalesce(sum(r.quantity) filter (where r.skipped is null), 0)::bigint as capsules,
                         coalesce(sum(r.quantity * l.eggs_per_capsule)
                                  filter (where r.skipped is null), 0)::bigint as eggs,
                         coalesce(sum(r.quantity)
                                  filter (where r.skipped is null and l.eggs_per_capsule is null), 0)::bigint
                                  as capsules_without_eggs,
                         count(*) filter (where r.skipped is not null)::int as skipped
                  from weeks w
                  join center_calendar o on o.center_id = $1
                  join release r on r.center_id = $1 and r.voided_at is null and r.point_id in (select id from mine)
                   and (r.happened_at at time zone o.time_zone)::date between w.first and w.first + 6
                  left join capsule_lot l on l.id = r.lot_id
                  group by 1)
         select w.first as week_start, coalesce(p.planned, 0) as planned, coalesce(m.released, 0) as released,
                coalesce(m.points_reached, 0) as points_reached, coalesce(m.capsules, 0) as capsules,
                coalesce(m.eggs, 0) as eggs, coalesce(m.capsules_without_eggs, 0) as capsules_without_eggs,
                coalesce(m.skipped, 0) as skipped
         from weeks w left join planned p on p.first = w.first left join made m on m.first = w.first
         order by w.first",
    )
    .bind(center_id)
    .bind(of_area)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;
    let reasons: Vec<(Date, String, i32)> = sqlx::query_as(
        "select (select w.first from (select $3::date + n * 7 as first from generate_series(0, ($4 - $3) / 7) n) w
                 where (r.happened_at at time zone o.time_zone)::date between w.first and w.first + 6),
                r.skipped::text, count(*)::int
         from center_calendar o
         join release r on r.center_id = o.center_id and o.center_id = $1 and r.voided_at is null
          and r.skipped is not null
          and r.point_id in (select id from release_point where center_id = $1 and ($2::uuid is null or quadrant_id = $2))
         group by 1, 2 having (select w.first from (select $3::date + n * 7 as first
                                                    from generate_series(0, ($4 - $3) / 7) n) w
                               where (r.happened_at at time zone o.time_zone)::date between w.first and w.first + 6)
                              is not null",
    )
    .bind(center_id)
    .bind(of_area)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;
    let start = db::week_start(&mut *conn).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut skips: Vec<(Skip, i32)> = reasons
                .iter()
                .filter(|(week, _, _)| *week == row.week_start)
                .filter_map(|(_, reason, count)| Some((Skip::parse(reason)?, *count)))
                .collect();
            skips.sort_by_key(|(_, count)| -count);
            let week = start.week(row.week_start);
            Week {
                week_start: row.week_start,
                epi_year: week.year as i16,
                epi_week: week.number as i16,
                planned: row.planned,
                released: row.released,
                points_reached: row.points_reached,
                capsules: row.capsules,
                eggs: row.eggs,
                capsules_without_eggs: row.capsules_without_eggs,
                skipped: row.skipped,
                skips,
            }
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct WeekRow {
    week_start: Date,
    planned: i32,
    released: i32,
    points_reached: i32,
    capsules: i64,
    eggs: i64,
    capsules_without_eggs: i64,
    skipped: i32,
}

/// The people of an area, with where the figure comes from. Saving nothing clears it.
async fn set_people(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(asked): Json<NewPeople>,
) -> Result<Json<()>> {
    member.require(WRITERS)?;
    if !asked.is_valid() {
        return Err(ApiError::Invalid("invalid_people"));
    }
    let people = asked.people;
    let mut tx = member.begin(&app).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    let done = sqlx::query(
        "update area set residents = $2, households = $3, people_source = $4, people_year = $5 where id = $1",
    )
    .bind(id)
    .bind(people.as_ref().and_then(|people| people.residents))
    .bind(people.as_ref().and_then(|people| people.households))
    .bind(people.as_ref().map(|people| people.source.trim()))
    .bind(people.as_ref().map(|people| people.year))
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_with(&mut tx, Deed::PeopleSet, "select code from area where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

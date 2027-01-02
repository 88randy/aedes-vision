//! The programme of a center on one page, and the same figures as a file for whoever wants to analyse them.
//!
//! Every figure comes from the screen that owns it; this module only gathers them over one period so that a
//! health authority can read them together. A quadrant with nothing saved is returned all the same, empty.

use std::collections::HashMap;

use aedes_domain::shapes::Shape;
use aedes_domain::{
    access::Role,
    coverage::People,
    deeds::Deed,
    monitoring::Phase,
    programme::{AreaWeek, MAX_WEEKS, Programme, QuadrantLine},
    region::Language,
    wolbachia::{Establishment, Standing, Tested},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    response::Response,
    routing::get,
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
    sheet,
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new().route("/programme", get(report)).route("/programme.csv", get(download))
}

#[derive(Deserialize)]
struct Asked {
    center_id: Uuid,
    from: Date,
    to: Date,
    #[serde(default)]
    language: Language,
}

/// The period has to be whole weeks of this organization, and short enough to answer quickly.
fn period(from: Date, to: Date) -> Result<()> {
    let sane = (2000..2200).contains(&from.year()) && (2000..2200).contains(&to.year());
    if !sane || to < from || (to - from).whole_days() / 7 > MAX_WEEKS {
        return Err(ApiError::Invalid("invalid_period"));
    }
    Ok(())
}

async fn report(
    State(app): State<App>,
    member: Member,
    Query(Asked { center_id, from, to, .. }): Query<Asked>,
) -> Result<Json<Programme>> {
    member.require(READERS)?;
    period(from, to)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let start = db::week_start(&mut tx).await?;
    let (first, last) = (start.of(from), start.of(to));
    let center_name: String =
        sqlx::query_scalar("select name from center where id = $1").bind(center_id).fetch_one(&mut *tx).await?;
    let rule = crate::wolbachia::read_rule(&mut tx).await?;
    let lines = lines(&mut tx, center_id, first, last).await?;
    let cut_off = OffsetDateTime::now_utc();
    tx.commit().await?;
    Ok(Json(Programme {
        center_name,
        from: first,
        to: last + Duration::days(6),
        lines,
        cut_off,
        threshold: rule.threshold,
        periods: rule.periods,
        sample_size: rule.sample_size,
    }))
}

async fn download(
    State(app): State<App>,
    member: Member,
    Query(Asked { center_id, from, to, language }): Query<Asked>,
) -> Result<Response> {
    let say = |es, en| language.pick(es, en);
    member.require(READERS)?;
    period(from, to)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let start = db::week_start(&mut tx).await?;
    let (first, last) = (start.of(from), start.of(to));
    let rows = weeks(&mut tx, center_id, first, last).await?;
    member.did_with(&mut tx, Deed::ProgrammeExported, "select name from center where id = $1", center_id).await?;
    tx.commit().await?;

    let header = [
        say("Año epidemiológico", "Epi year"),
        say("Semana", "Week"),
        say("Inicio de semana", "Week start"),
        say("Cuadrante", "Quadrant"),
        say("Liberaciones planeadas", "Releases planned"),
        say("Liberaciones hechas", "Releases made"),
        say("Cápsulas", "Capsules"),
        say("Puntos leídos", "Points read"),
        say("Ovitrampas revisadas", "Ovitraps read"),
        say("Ovitrampas con huevos", "Ovitraps with eggs"),
        say("Huevos", "Eggs"),
        say("Mosquitos analizados", "Mosquitoes tested"),
        say("Mosquitos con Wolbachia", "Mosquitoes with Wolbachia"),
        say("Casos de dengue", "Dengue cases"),
    ];
    let rows = rows.into_iter().map(|row| {
        vec![
            row.epi_year.to_string(),
            row.epi_week.to_string(),
            row.week_start.to_string(),
            sheet::plain(row.code),
            row.planned.to_string(),
            row.released.to_string(),
            row.capsules.to_string(),
            row.points_read.to_string(),
            row.traps_read.to_string(),
            row.traps_positive.to_string(),
            row.eggs.to_string(),
            row.tested.total().to_string(),
            row.tested.positive.to_string(),
            row.dengue_cases.map(|cases| cases.to_string()).unwrap_or_default(),
        ]
    });
    sheet::sheet(&format!("{}-{first}-{last}", say("programa", "programme")), &header, rows)
}

/// Everything known about each quadrant of the center between two weeks.
async fn lines(conn: &mut PgConnection, center: Uuid, first: Date, last: Date) -> Result<Vec<QuadrantLine>> {
    let areas: Vec<AreaRow> = sqlx::query_as(
        "select a.id, a.code, a.area_m2, a.residents, a.households, a.people_source, a.people_year,
                a.is_control, a.phase::text as phase
         from area_now a
         where a.center_id = $1 and a.kind = 'quadrant' and a.is_active
         order by length(a.code), a.code",
    )
    .bind(center)
    .fetch_all(&mut *conn)
    .await?;

    let coverage: Vec<(Uuid, i32, i32)> = sqlx::query_as(
        "select q.id,
                (select count(*) from release_point r where r.quadrant_id = q.id and r.is_active)::int,
                (select count(*) from area b where b.quadrant_id = q.id and b.kind = 'block')::int
         from area q where q.center_id = $1 and q.kind = 'quadrant'",
    )
    .bind(center)
    .fetch_all(&mut *conn)
    .await?;
    // Which blocks hold an active release point is geometry, as on the coverage screen.
    let blocks: Vec<(Uuid, Uuid, sqlx::types::Json<Shape>)> = sqlx::query_as(
        "select b.id, b.quadrant_id, b.shape from area_now b
         where b.center_id = $1 and b.kind = 'block' and b.quadrant_id is not null",
    )
    .bind(center)
    .fetch_all(&mut *conn)
    .await?;
    let placed: Vec<(f64, f64)> =
        sqlx::query_as("select longitude, latitude from release_point where center_id = $1 and is_active")
            .bind(center)
            .fetch_all(&mut *conn)
            .await?;
    let mut reached: HashMap<Uuid, i32> = HashMap::new();
    for (_, quadrant, _) in blocks
        .iter()
        .filter(|(_, _, shape)| placed.iter().any(|(longitude, latitude)| shape.holds([*longitude, *latitude])))
    {
        *reached.entry(*quadrant).or_default() += 1;
    }

    let releases: Vec<(Uuid, i32, i32, Option<Date>)> = sqlx::query_as(
        "with mine as (select id, quadrant_id from release_point where center_id = $1),
              planned as (
                  select m.quadrant_id, count(*)::int as planned
                  from release_plan p join mine m on m.id = p.point_id
                  where p.center_id = $1 and p.cancelled_at is null and p.due_on between $2 and $3 + 6
                  group by 1),
              made as (
                  select m.quadrant_id, count(*)::int as released,
                         max((r.happened_at at time zone o.time_zone)::date) as last_on
                  from center_calendar o
                  join release r on r.center_id = o.center_id and o.center_id = $1 and r.voided_at is null
                   and r.skipped is null
                   and (r.happened_at at time zone o.time_zone)::date between $2 and $3 + 6
                  join mine m on m.id = r.point_id
                  group by 1)
         select q.id, coalesce(p.planned, 0), coalesce(m.released, 0), m.last_on
         from area q left join planned p on p.quadrant_id = q.id left join made m on m.quadrant_id = q.id
         where q.center_id = $1 and q.kind = 'quadrant'",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;

    let tested: Vec<(Uuid, i64, i64, i64, Option<Date>)> = sqlx::query_as(
        "select quadrant_id, sum(positive)::bigint, sum(negative)::bigint, sum(pending)::bigint,
                max(collected_on) filter (where positive + negative > 0)
         from pcr_result where center_id = $1 and collected_on between $2 and $3 + 6 group by 1",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;
    // Week by week, which is what says whether a quadrant stayed above the threshold long enough.
    let by_week: Vec<(Uuid, Date, i64, i64)> = sqlx::query_as(
        "select r.quadrant_id, w.first, sum(r.positive)::bigint, sum(r.negative)::bigint
         from (select $2::date + n * 7 as first from generate_series(0, ($3 - $2) / 7) n) w
         join pcr_result r on r.center_id = $1 and r.collected_on between w.first and w.first + 6
         group by 1, 2 order by 1, 2",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;

    let ovitraps: Vec<(Uuid, i64, i64, i64, i32)> = sqlx::query_as(
        "with readings as (
             select b.quadrant_id, v.point_id, coalesce(sum(c.eggs), 0) as eggs,
                    count(c.id) as counts
             from center_calendar o
             join visit v on v.center_id = o.center_id and o.center_id = $1 and v.voided_at is null
              and (v.device_time at time zone o.time_zone)::date between $2 and $3 + 6
             join sampling_point p on p.id = v.point_id
             join area b on b.id = coalesce(v.block_id, p.block_id)
             left join egg_count c on c.visit_id = v.id and c.voided_at is null
             group by 1, 2)
         select quadrant_id, count(*) filter (where counts > 0)::bigint as read,
                count(*) filter (where eggs > 0)::bigint as positive,
                sum(eggs)::bigint as eggs, count(*)::int as points_read
         from readings group by 1",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;

    let points: Vec<(Uuid, i32, i32)> = sqlx::query_as(
        "select b.quadrant_id, count(*)::int,
                count(*) filter (where last.day is null or last.day < o.today - every.days)::int
         from sampling_point p
         join area_now b on b.id = p.block_id
         join area_now q on q.id = b.quadrant_id
         join (select center_id, (now() at time zone time_zone)::date as today from center_calendar) o
           on o.center_id = p.center_id
         cross join lateral (
             select case q.phase
                        when 'before' then read_before_days
                        when 'releasing' then read_releasing_days
                        when 'after' then read_after_days
                        else read_established_days
                    end as days
             from organization) every
         left join lateral (
             select max((v.device_time at time zone c.time_zone)::date) as day
             from visit v join center_calendar c on c.center_id = v.center_id
             where v.point_id = p.id and v.voided_at is null) last on true
         where p.center_id = $1 and p.is_active
         group by 1",
    )
    .bind(center)
    .fetch_all(&mut *conn)
    .await?;

    let dengue: Vec<(Uuid, i64)> = sqlx::query_as(
        "select area_id, sum(cases)::bigint from dengue_week
         where area_id is not null and week_start between $1 and $2 group by 1",
    )
    .bind(first)
    .bind(last)
    .fetch_all(&mut *conn)
    .await?;

    let rule = crate::wolbachia::read_rule(&mut *conn).await?;
    let mut weeks_of: HashMap<Uuid, Vec<(Date, Tested)>> = HashMap::new();
    for (quadrant, week, positive, negative) in by_week {
        weeks_of.entry(quadrant).or_default().push((week, Tested { positive, negative }));
    }

    Ok(areas
        .into_iter()
        .map(|area| {
            let (release_points, blocks) =
                coverage.iter().find(|row| row.0 == area.id).map_or((0, 0), |row| (row.1, row.2));
            let blocks_with_release = reached.get(&area.id).copied().unwrap_or_default();
            let (planned, released, last_release_on) =
                releases.iter().find(|row| row.0 == area.id).map_or((0, 0, None), |row| (row.1, row.2, row.3));
            let (positive, negative, pending, last_measured) =
                tested.iter().find(|row| row.0 == area.id).map_or((0, 0, 0, None), |row| (row.1, row.2, row.3, row.4));
            let (traps_read, traps_positive, eggs, points_read) =
                ovitraps.iter().find(|row| row.0 == area.id).map_or((0, 0, 0, 0), |row| (row.1, row.2, row.3, row.4));
            let (sampling_points, stale_points) =
                points.iter().find(|row| row.0 == area.id).map_or((0, 0), |row| (row.1, row.2));
            let weeks = weeks_of.get(&area.id).map_or(&[][..], Vec::as_slice);
            let establishment = Establishment::of(weeks, rule);
            let people = area.people();
            QuadrantLine {
                id: area.id,
                code: area.code,
                area_m2: area.area_m2,
                people,
                is_control: area.is_control,
                release_points,
                blocks,
                blocks_with_release,
                planned,
                released,
                last_release_on,
                tested: Tested { positive, negative },
                pending,
                standing: if establishment.standing == Standing::NotMeasured && positive + negative > 0 {
                    Standing::Below
                } else {
                    establishment.standing
                },
                last_measured,
                traps_read,
                traps_positive,
                eggs,
                phase: Phase::parse(&area.phase).unwrap_or(Phase::Before),
                sampling_points,
                stale_points,
                points_read,
                dengue_cases: dengue
                    .iter()
                    .find(|row| row.0 == area.id)
                    .map(|row| i32::try_from(row.1).unwrap_or(i32::MAX)),
            }
        })
        .collect())
}

/// One row for each quadrant and week of the period, which is the grain the export is asked for.
async fn weeks(conn: &mut PgConnection, center: Uuid, first: Date, last: Date) -> Result<Vec<AreaWeek>> {
    let rows: Vec<WeekRow> = sqlx::query_as(
        "with weeks as (select $2::date + n * 7 as first from generate_series(0, ($3 - $2) / 7) n),
              quadrants as (
                  select id, code from area_now
                  where center_id = $1 and kind = 'quadrant' and is_active),
              planned as (
                  select p.point_id, r.quadrant_id, w.first, count(*)::int as planned
                  from weeks w
                  join release_plan p on p.center_id = $1 and p.cancelled_at is null
                   and p.due_on between w.first and w.first + 6
                  join release_point r on r.id = p.point_id
                  group by 1, 2, 3),
              made as (
                  select p.quadrant_id, w.first, count(*)::int as released,
                         coalesce(sum(r.quantity), 0)::bigint as capsules
                  from weeks w
                  join center_calendar o on o.center_id = $1
                  join release r on r.center_id = $1 and r.voided_at is null and r.skipped is null
                   and (r.happened_at at time zone o.time_zone)::date between w.first and w.first + 6
                  join release_point p on p.id = r.point_id
                  group by 1, 2),
              readings as (
                  select b.quadrant_id, w.first, v.point_id, coalesce(sum(c.eggs), 0) as eggs, count(c.id) as counts
                  from weeks w
                  join center_calendar o on o.center_id = $1
                  join visit v on v.center_id = $1 and v.voided_at is null
                   and (v.device_time at time zone o.time_zone)::date between w.first and w.first + 6
                  join sampling_point p on p.id = v.point_id
                  join area b on b.id = coalesce(v.block_id, p.block_id)
                  left join egg_count c on c.visit_id = v.id and c.voided_at is null
                  group by 1, 2, 3),
              ovitraps as (
                  select quadrant_id, first, count(*)::int as points_read,
                         count(*) filter (where counts > 0)::bigint as traps_read,
                         count(*) filter (where eggs > 0)::bigint as traps_positive,
                         sum(eggs)::bigint as eggs
                  from readings group by 1, 2),
              screened as (
                  select r.quadrant_id, w.first, sum(r.positive)::bigint as positive,
                         sum(r.negative)::bigint as negative
                  from weeks w
                  join pcr_result r on r.center_id = $1 and r.collected_on between w.first and w.first + 6
                  group by 1, 2),
              cases as (
                  select d.area_id, w.first, sum(d.cases)::int as cases
                  from weeks w join dengue_week d on d.area_id is not null and d.week_start = w.first
                  group by 1, 2)
         select q.id as area_id, q.code, w.first as week_start,
                coalesce((select sum(p.planned) from planned p
                          where p.quadrant_id = q.id and p.first = w.first), 0)::int as planned,
                coalesce(m.released, 0) as released, coalesce(m.capsules, 0) as capsules,
                coalesce(o.points_read, 0) as points_read, coalesce(o.traps_read, 0) as traps_read,
                coalesce(o.traps_positive, 0) as traps_positive, coalesce(o.eggs, 0) as eggs,
                coalesce(s.positive, 0) as positive, coalesce(s.negative, 0) as negative,
                c.cases as dengue_cases
         from quadrants q
         cross join weeks w
         left join made m on m.quadrant_id = q.id and m.first = w.first
         left join ovitraps o on o.quadrant_id = q.id and o.first = w.first
         left join screened s on s.quadrant_id = q.id and s.first = w.first
         left join cases c on c.area_id = q.id and c.first = w.first
         order by w.first, length(q.code), q.code
         limit $4",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .bind(i64::try_from(sheet::ENOUGH).unwrap_or(i64::MAX))
    .fetch_all(&mut *conn)
    .await?;
    let start = db::week_start(&mut *conn).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let week = start.week(row.week_start);
            AreaWeek {
                area_id: row.area_id,
                code: row.code,
                week_start: row.week_start,
                epi_year: week.year as i16,
                epi_week: week.number as i16,
                planned: row.planned,
                released: row.released,
                capsules: row.capsules,
                points_read: row.points_read,
                traps_read: row.traps_read,
                traps_positive: row.traps_positive,
                eggs: row.eggs,
                tested: Tested { positive: row.positive, negative: row.negative },
                dengue_cases: row.dengue_cases,
            }
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct AreaRow {
    id: Uuid,
    code: String,
    area_m2: f64,
    residents: Option<i32>,
    households: Option<i32>,
    people_source: Option<String>,
    people_year: Option<i16>,
    is_control: bool,
    phase: String,
}

impl AreaRow {
    fn people(&self) -> Option<People> {
        let (source, year) = (self.people_source.clone()?, self.people_year?);
        let has = self.residents.is_some() || self.households.is_some();
        has.then_some(People { residents: self.residents, households: self.households, source, year })
    }
}

#[derive(sqlx::FromRow)]
struct WeekRow {
    area_id: Uuid,
    code: String,
    week_start: Date,
    planned: i32,
    released: i32,
    capsules: i64,
    points_read: i32,
    traps_read: i64,
    traps_positive: i64,
    eggs: i64,
    positive: i64,
    negative: i64,
    dengue_cases: Option<i32>,
}

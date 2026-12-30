//! The report of a center: one week or one month beside the one before.

use std::collections::{BTreeMap, HashMap};

use aedes_domain::{
    access::Role,
    inventory::Unit,
    releases::{ReleaseState, ReleaseTotals},
    report::{PersonLine, QuadrantLine, Report, Span, SupplyLine, Totals, Visits, by_week},
    results::ResultRow,
    weather::Conditions,
    wolbachia::{DengueSamples, Tested},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
    filters::Part,
    releases, results, weather,
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new().route("/report", get(report))
}

#[derive(Deserialize)]
struct Period {
    center_id: Uuid,
    by: Span,
    /// Any day of the week or the month.
    on: Date,
}

async fn report(
    State(app): State<App>,
    member: Member,
    Query(Period { center_id, by, on }): Query<Period>,
) -> Result<Json<Report>> {
    member.require(READERS)?;
    if !(2000..2200).contains(&on.year()) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let first_day = db::week_start(&mut tx).await?;
    let (from, to) = by.around(on, first_day);
    let (first, last) = by.before(on, first_day);
    let (center_name, is_over): (String, bool) =
        sqlx::query_as("select name, $2 < app_today($1) from center where id = $1")
            .bind(center_id)
            .bind(to)
            .fetch_one(&mut *tx)
            .await?;
    let now = Facts::read(&mut tx, center_id, from, to).await?;
    let before = Facts::read(&mut tx, center_id, first, last).await?;
    let days: Vec<Conditions> =
        weather::known(&mut tx, center_id, from, to).await?.into_iter().map(|(_, day)| day).collect();
    Ok(Json(Report {
        center_name,
        from,
        to,
        is_over,
        now: now.totals,
        before: before.totals,
        weather: Conditions::along(&days).map(|weather| (weather, days.len() as i64)),
        quadrants: quadrants(&mut tx, center_id, now).await?,
        people: people(&mut tx, center_id, from, to).await?,
        supplies: supplies(&mut tx, center_id, from, to).await?,
    }))
}

struct Facts {
    totals: Totals,
    rows: Vec<ResultRow>,
    /// Capsules by release point.
    released: HashMap<Uuid, i64>,
    /// By quadrant.
    tested: Vec<(Uuid, Tested)>,
}

impl Facts {
    /// From the same rows that the pages show, so a report never says something else.
    async fn read(conn: &mut PgConnection, center: Uuid, from: Date, to: Date) -> Result<Self> {
        let rows = results::read(conn, center, from, to, Part::default()).await?;
        let releases = releases::read(conn, center, from, to, None, None).await?;
        let made = ReleaseTotals::of(&releases);
        let mut released = HashMap::new();
        for row in releases.iter().filter(|row| row.void_reason.is_none()) {
            if let ReleaseState::Released { quantity, .. } = row.state {
                *released.entry(row.point_id).or_default() += i64::from(quantity);
            }
        }
        let tested: Vec<(Uuid, i64, i64)> = sqlx::query_as(
            "select quadrant_id, sum(positive)::bigint, sum(negative)::bigint
             from pcr_result where center_id = $1 and collected_on between $2 and $3 group by 1",
        )
        .bind(center)
        .bind(from)
        .bind(to)
        .fetch_all(&mut *conn)
        .await?;
        let tested: Vec<_> =
            tested.into_iter().map(|(id, positive, negative)| (id, Tested { positive, negative })).collect();
        let (positive, looked): (i64, i64) = sqlx::query_as(
            "select count(*) filter (where dengue <> 'negative'), count(*) from pcr_result
             where center_id = $1 and collected_on between $2 and $3 and dengue <> 'invalid'",
        )
        .bind(center)
        .bind(from)
        .bind(to)
        .fetch_one(&mut *conn)
        .await?;
        let (since, until) = moments(conn, center, from, to).await?;
        let (incidents, open_incidents): (i64, i64) = sqlx::query_as(
            "select count(*), count(*) filter (where closed_at is null)
             from incident where center_id = $1 and happened_at >= $2 and happened_at < $3",
        )
        .bind(center)
        .bind(since)
        .bind(until)
        .fetch_one(&mut *conn)
        .await?;
        let (fuel_milliliters, fuel_cents): (i64, i64) = sqlx::query_as(
            "select coalesce(sum(f.milliliters), 0)::bigint, coalesce(sum(f.cost_cents), 0)::bigint
             from fuel_load f join motorcycle m on m.id = f.motorcycle_id
             where m.center_id = $1 and f.happened_at >= $2 and f.happened_at < $3 and f.voided_at is null",
        )
        .bind(center)
        .bind(since)
        .bind(until)
        .fetch_one(&mut *conn)
        .await?;
        let first_day = db::week_start(conn).await?;
        let totals = Totals {
            visits: Visits::of(&rows),
            counted: by_week(&rows, first_day),
            capsules: made.capsules,
            released_eggs: made.eggs,
            releases_made: made.made as i64,
            releases_missed: made.missed as i64,
            tested: tested.iter().fold(Tested::default(), |all, (_, more)| all + *more),
            dengue: DengueSamples { positive, tested: looked },
            incidents,
            open_incidents,
            fuel_milliliters,
            fuel_cents,
        };
        Ok(Self { totals, rows, released, tested })
    }
}

/// When the period starts and ends in the time zone of the center.
async fn moments(
    conn: &mut PgConnection,
    center: Uuid,
    from: Date,
    to: Date,
) -> Result<(OffsetDateTime, OffsetDateTime)> {
    let moments = sqlx::query_as(
        "select $1::date::timestamp at time zone time_zone, ($2::date + 1)::timestamp at time zone time_zone
         from center_calendar where center_id = $3",
    );
    Ok(moments.bind(from).bind(to).bind(center).fetch_one(conn).await?)
}

async fn quadrants(conn: &mut PgConnection, center: Uuid, facts: Facts) -> Result<Vec<QuadrantLine>> {
    // Everything that has a quadrant: its own id, its sampling points and its release points.
    let places: Vec<(Uuid, String)> = sqlx::query_as(
        "select id, code from area where center_id = $1 and kind = 'quadrant'
         union all
         select p.id, q.code from sampling_point p join area b on b.id = p.block_id join area q on q.id = b.quadrant_id
         where p.center_id = $1
         union all
         select p.id, q.code from release_point p join area q on q.id = p.quadrant_id where p.center_id = $1",
    )
    .bind(center)
    .fetch_all(&mut *conn)
    .await?;
    let places: HashMap<Uuid, String> = places.into_iter().collect();
    let place = |id: &Uuid| places.get(id).cloned();
    let first_day = db::week_start(conn).await?;
    let mut lines: BTreeMap<Option<String>, (Vec<&ResultRow>, i64, Tested)> = BTreeMap::new();
    for row in &facts.rows {
        lines.entry(place(&row.point_id)).or_default().0.push(row);
    }
    for (point, capsules) in &facts.released {
        lines.entry(place(point)).or_default().1 += capsules;
    }
    for (quadrant, tested) in &facts.tested {
        let line = lines.entry(place(quadrant)).or_default();
        line.2 = line.2 + *tested;
    }
    let mut lines: Vec<_> = lines
        .into_iter()
        .map(|(code, (rows, capsules, tested))| QuadrantLine {
            code,
            counted: by_week(rows, first_day),
            capsules,
            tested,
        })
        .filter(|line| line.counted.traps > 0 || line.capsules > 0 || line.tested.total() > 0)
        .collect();
    // The points outside any quadrant go last.
    lines.sort_by_key(|line| line.code.is_none());
    Ok(lines)
}

async fn people(conn: &mut PgConnection, center: Uuid, from: Date, to: Date) -> Result<Vec<PersonLine>> {
    let (since, until) = moments(conn, center, from, to).await?;
    let people: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "select p.name, count(distinct (w.at at time zone o.time_zone)::date),
                count(*) filter (where w.is_visit), count(*) filter (where w.is_release)
         from center_calendar o
         cross join (select membership_id, happened_at as at, true as is_visit, false as is_release
                     from visit where center_id = $1 and happened_at >= $2 and happened_at < $3 and voided_at is null
                     union all
                     select membership_id, happened_at, false, skipped is null
                     from release where center_id = $1 and happened_at >= $2 and happened_at < $3 and voided_at is null) w
         join person p on p.id = w.membership_id
         where o.center_id = $1
         group by p.id, p.name order by p.name, p.id",
    )
    .bind(center)
    .bind(since)
    .bind(until)
    .fetch_all(conn)
    .await?;
    Ok(people.into_iter().map(|(name, days, visits, releases)| PersonLine { name, days, visits, releases }).collect())
}

/// What was undone does not count.
async fn supplies(conn: &mut PgConnection, center: Uuid, from: Date, to: Date) -> Result<Vec<SupplyLine>> {
    let (since, until) = moments(conn, center, from, to).await?;
    let lines: Vec<(String, String, i64, i64, i64, i64)> = sqlx::query_as(
        "select * from (
             select s.name, s.unit::text,
                    coalesce(sum(m.quantity) filter (where m.kind in ('entry', 'transfer') and m.to_center_id = $1
                                                        and m.from_center_id is distinct from $1), 0)::bigint as received,
                    coalesce(sum(m.quantity) filter (where m.kind = 'use' and m.from_center_id = $1), 0)::bigint as used,
                    coalesce(sum(m.quantity) filter (where m.kind = 'loss' and m.from_center_id = $1), 0)::bigint as lost,
                    coalesce(sum(m.quantity) filter (where m.kind = 'transfer' and m.from_center_id = $1 and m.to_center_id <> $1), 0)::bigint as sent
             from stock_movement m join supply_lot l on l.id = m.lot_id join supply s on s.id = l.supply_id
             where m.happened_at >= $2 and m.happened_at < $3 and $1 in (m.from_center_id, m.to_center_id)
               and not exists (select 1 from stock_movement r where r.reverses_id = m.id)
             group by s.id, s.name, s.unit) moved
         where received + used + lost + sent > 0 order by name",
    )
    .bind(center)
    .bind(since)
    .bind(until)
    .fetch_all(conn)
    .await?;
    lines
        .into_iter()
        .map(|(name, unit, received, used, lost, sent)| {
            let unit = Unit::parse(&unit).ok_or(ApiError::Internal("unknown unit"))?;
            Ok(SupplyLine { name, unit, received, used, lost, sent })
        })
        .collect()
}

//! Ovitrap indicators counted by block, as CENAPRECE's guide defines them, for one week of one center.

use std::collections::HashMap;

use aedes_domain::{
    access::Role,
    blocks::{BlockWeek, Indicators, Report, rank, uses_guide_names},
    week::WeekStart,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];
/// Weeks the trend shows, as the other charts of the app do.
const TREND_WEEKS: i64 = 12;

pub fn routes() -> Router<App> {
    Router::new().route("/blocks", get(report))
}

#[derive(Deserialize)]
struct Asked {
    center_id: Uuid,
    /// Any day of the week on screen.
    on: Date,
}

async fn report(
    State(app): State<App>,
    member: Member,
    Query(Asked { center_id, on }): Query<Asked>,
) -> Result<Json<Report>> {
    member.require(READERS)?;
    if !(2000..2200).contains(&on.year()) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let start: WeekStart = db::week_start(&mut tx).await?;
    let week_start = start.of(on);
    let first = week_start - Duration::weeks(TREND_WEEKS - 1);
    let (center_name, country): (String, String) = sqlx::query_as(
        "select c.name, o.country from center c join organization o on o.organization_id = c.organization_id
         where c.id = $1",
    )
    .bind(center_id)
    .fetch_one(&mut *tx)
    .await?;

    // Every block of the center, with the ovitraps it holds today.
    let blocks: Vec<BlockRow> = sqlx::query_as(
        "select b.id, b.code, q.code as quadrant_code,
                (select count(*) from sampling_point p where p.block_id = b.id and p.is_active) as traps
         from area_now b left join area q on q.id = b.quadrant_id
         where b.center_id = $1 and b.kind = 'block' and b.is_active
         order by length(b.code), b.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;

    // What each block left in each week: an ovitrap counts once a week, however many visits it had.
    let counted = counted(&mut tx, center_id, first, week_start).await?;
    let loose = loose(&mut tx, center_id, week_start).await?;
    tx.commit().await?;

    let of_week = |week: Date| -> Vec<BlockWeek> {
        blocks
            .iter()
            .filter_map(|block| {
                let found = counted.get(&(week, block.id))?;
                Some(block.week(found))
            })
            .collect()
    };
    let weeks: Vec<Indicators> = (0..TREND_WEEKS)
        .map(|n| first + Duration::weeks(n))
        .map(|week| {
            let of = start.week(week);
            add_up(Indicators::none(week, of.year as i16, of.number as i16), &of_week(week))
        })
        .collect();
    let this_week = of_week(week_start);
    let ranking = rank(this_week.clone(), &of_week(week_start - Duration::weeks(1)));
    let unreviewed = blocks
        .iter()
        .filter(|block| !this_week.iter().any(|one| one.id == block.id))
        .map(|block| block.week(&Counted::default()))
        .collect();
    let week = weeks.last().copied().unwrap_or_else(|| Indicators::none(week_start, 0, 0));
    Ok(Json(Report {
        week,
        weeks,
        ranking,
        unreviewed,
        loose_traps: loose,
        center_name,
        guide_names: uses_guide_names(&country),
    }))
}

/// The indicators of a week, over the blocks that were reviewed in it.
fn add_up(empty: Indicators, blocks: &[BlockWeek]) -> Indicators {
    Indicators {
        traps_reviewed: blocks.iter().map(|one| one.reviewed).sum(),
        traps_positive: blocks.iter().map(|one| one.positive).sum(),
        eggs: blocks.iter().map(|one| one.eggs).sum(),
        blocks_reviewed: blocks.len() as i64,
        blocks_positive: blocks.iter().filter(|one| one.is_positive()).count() as i64,
        ..empty
    }
}

#[derive(Default, Clone, Copy)]
struct Counted {
    reviewed: i64,
    positive: i64,
    eggs: i64,
}

#[derive(sqlx::FromRow)]
struct BlockRow {
    id: Uuid,
    code: String,
    quadrant_code: Option<String>,
    traps: i64,
}

impl BlockRow {
    fn week(&self, found: &Counted) -> BlockWeek {
        BlockWeek {
            id: self.id,
            code: self.code.clone(),
            quadrant_code: self.quadrant_code.clone(),
            reviewed: found.reviewed,
            positive: found.positive,
            eggs: found.eggs,
            traps: self.traps,
        }
    }
}

/// Ovitraps reviewed, positive and their eggs, by week and block. A week a block was never read is absent.
///
/// A reading belongs to the block the visit was made in, which is the block the point had at the time: moving
/// a point afterwards leaves the weeks already reported as they were.
async fn counted(
    conn: &mut PgConnection,
    center: Uuid,
    first: Date,
    last: Date,
) -> Result<HashMap<(Date, Uuid), Counted>> {
    let rows: Vec<(Date, Uuid, i64, i64, i64)> = sqlx::query_as(
        "select week, block_id, count(*), count(*) filter (where eggs > 0), sum(eggs)::bigint
         from (select day - (extract(dow from day)::integer - week_start + 7) % 7 as week, block_id, point_id,
                      sum(eggs) as eggs
               from (select (v.happened_at at time zone o.time_zone)::date as day, o.week_start, v.point_id,
                            coalesce(v.block_id, p.block_id) as block_id, c.eggs
                     from center_calendar o
                     join visit v on v.center_id = o.center_id
                      and v.happened_at >= $2::date::timestamp at time zone o.time_zone
                      and v.happened_at < ($3::date + 7)::timestamp at time zone o.time_zone
                     join egg_count c on c.visit_id = v.id and c.voided_at is null
                     join sampling_point p on p.id = v.point_id
                     where o.center_id = $1 and v.voided_at is null) readings
               where block_id is not null
               group by 1, 2, 3) ovitraps
         group by 1, 2",
    )
    .bind(center)
    .bind(first)
    .bind(last)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(week, block, reviewed, positive, eggs)| ((week, block), Counted { reviewed, positive, eggs }))
        .collect())
}

/// Ovitraps read this week that belong to no block, and so count in no block indicator.
async fn loose(conn: &mut PgConnection, center: Uuid, week: Date) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "select count(distinct v.point_id)
         from center_calendar o
         join visit v on v.center_id = o.center_id
          and v.happened_at >= $2::date::timestamp at time zone o.time_zone
          and v.happened_at < ($2::date + 7)::timestamp at time zone o.time_zone
         join egg_count c on c.visit_id = v.id and c.voided_at is null
         join sampling_point p on p.id = v.point_id
         where o.center_id = $1 and v.voided_at is null and coalesce(v.block_id, p.block_id) is null",
    )
    .bind(center)
    .bind(week)
    .fetch_one(conn)
    .await?)
}

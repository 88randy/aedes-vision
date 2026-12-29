//! Samples of mosquitoes, their PCR results, and the prevalence of Wolbachia.

use std::collections::HashMap;

use aedes_domain::{
    access::Role,
    results::Reason,
    text,
    wolbachia::{
        MAX_IN_SAMPLE, MAX_SAMPLES, NewSample, NewShipment, NewTests, PERIODS, Prevalence, QuadrantPrevalence, Sample,
        Samples, Source, Stage, Tested,
    },
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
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

const TESTERS: &[Role] = &[Role::Lab, Role::Admin];
const READERS: &[Role] = &[Role::Supervisor, Role::Admin];
const TREND_WEEKS: i32 = 12;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/pcr/samples", get(samples).post(add_sample))
        .route("/pcr/samples/{id}/void", post(void))
        .route("/pcr/shipments", post(ship))
        .route("/pcr/tests", post(save_tests))
        .route("/prevalence", get(prevalence))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

#[derive(sqlx::FromRow)]
struct SampleRow {
    id: Uuid,
    code: String,
    quadrant_code: String,
    bag_code: Option<String>,
    is_adult: bool,
    collected_on: Date,
    quantity: i32,
    positive: i32,
    negative: i32,
    attempts: i32,
    shipment: Option<String>,
}

async fn samples(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Samples>> {
    member.require(TESTERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let rows: Vec<SampleRow> = sqlx::query_as(
        "select s.id, s.code, a.code as quadrant_code, v.bag_code, s.stage = 'adult' as is_adult, s.collected_on,
                s.quantity, r.positive, r.negative, r.attempts,
                (select e.code from pcr_shipment_sample es join pcr_shipment e on e.id = es.shipment_id
                 where es.sample_id = s.id and not exists (
                     select 1 from pcr_test t where t.sample_id = s.id and t.recorded_at >= e.created_at)
                 order by e.created_at desc limit 1) as shipment
         from pcr_sample s
         join pcr_result r on r.sample_id = s.id
         join area a on a.id = s.quadrant_id
         left join visit v on v.id = s.visit_id
         where s.center_id = $1
         order by r.pending = 0, s.created_at desc, s.id desc limit 1000",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let quadrants = sqlx::query_as(
        "select id, code from area_now where center_id = $1 and kind = 'quadrant' and is_active order by code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let laboratories = sqlx::query_scalar(
        "select laboratory from pcr_shipment group by laboratory order by max(sent_on) desc limit 20",
    )
    .fetch_all(&mut *tx)
    .await?;
    let samples = rows.into_iter().map(|row| Sample {
        id: row.id,
        code: row.code,
        quadrant_code: row.quadrant_code,
        bag_code: row.bag_code,
        stage: if row.is_adult { Stage::Adult } else { Stage::Larva },
        collected_on: row.collected_on,
        quantity: row.quantity,
        tested: Tested { positive: row.positive.into(), negative: row.negative.into() },
        attempts: row.attempts,
        shipment: row.shipment,
    });
    Ok(Json(Samples { samples: samples.collect(), quadrants, laboratories }))
}

/// Records of the past, up to today in this center, or in any of them when the record has none.
async fn check_day(conn: &mut PgConnection, center: Option<Uuid>, day: Date) -> Result<()> {
    let is_recent: bool = sqlx::query_scalar(
        "select exists (select 1 from center where ($1::uuid is null or id = $1)
                                               and $2 between app_today(id) - 366 and app_today(id))",
    )
    .bind(center)
    .bind(day)
    .fetch_one(conn)
    .await?;
    if is_recent { Ok(()) } else { Err(ApiError::Invalid("invalid_past_date")) }
}

async fn add_sample(State(app): State<App>, member: Member, Json(new): Json<NewSample>) -> Result<Json<String>> {
    member.require(TESTERS)?;
    if !(1..=MAX_IN_SAMPLE).contains(&new.quantity) {
        return Err(ApiError::Invalid("invalid_sample_quantity"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    check_day(&mut tx, Some(new.center_id), new.collected_on).await?;
    let (visit, quadrant) = match new.source {
        Source::Bag(code) => {
            let code = text::code(&code).map_err(ApiError::Invalid)?;
            let found: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
                "select v.id, b.quadrant_id from visit v
                 join sampling_point p on p.id = v.point_id left join area b on b.id = p.block_id
                 where v.bag_code = $1 and v.center_id = $2 and v.voided_at is null",
            )
            .bind(code)
            .bind(new.center_id)
            .fetch_optional(&mut *tx)
            .await?;
            let (visit, quadrant) = found.ok_or(ApiError::Invalid("unknown_bag"))?;
            (Some(visit), quadrant.ok_or(ApiError::Invalid("bag_without_quadrant"))?)
        }
        Source::Quadrant(id) => {
            let known: bool = sqlx::query_scalar(
                "select exists (select 1 from area_now
                                where id = $1 and center_id = $2 and kind = 'quadrant' and is_active)",
            )
            .bind(id)
            .bind(new.center_id)
            .fetch_one(&mut *tx)
            .await?;
            if !known {
                return Err(ApiError::Invalid("unknown_quadrant"));
            }
            (None, id)
        }
    };
    let number: i32 = sqlx::query_scalar(
        "update organization set next_pcr_sample = next_pcr_sample + 1 where organization_id = $1
         returning next_pcr_sample - 1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    let code = format!("W-{number:06}");
    sqlx::query(
        "insert into pcr_sample (id, organization_id, center_id, quadrant_id, code, visit_id, stage, collected_on,
                                 quantity, created_by)
         values ($1, $2, $3, $4, $5, $6, $7::pcr_stage, $8, $9, $10)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(new.center_id)
    .bind(quadrant)
    .bind(&code)
    .bind(visit)
    .bind(new.stage.as_str())
    .bind(new.collected_on)
    .bind(new.quantity)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "pcr_sample_added").await?;
    tx.commit().await?;
    Ok(Json(code))
}

/// Locks these samples and says how many mosquitoes of each one have no valid result.
async fn lock_samples(conn: &mut PgConnection, member: &Member, ids: &[Uuid]) -> Result<HashMap<Uuid, i32>> {
    if ids.is_empty() || ids.len() > MAX_SAMPLES {
        return Err(ApiError::Invalid("no_samples"));
    }
    let centers: Vec<Uuid> =
        sqlx::query_scalar("select center_id from pcr_sample where id = any($1) order by id for update")
            .bind(ids)
            .fetch_all(&mut *conn)
            .await?;
    for center in centers {
        member.require_center(&mut *conn, center).await?;
    }
    let pending: Vec<(Uuid, i32)> =
        sqlx::query_as("select sample_id, pending from pcr_result where sample_id = any($1) and pending > 0")
            .bind(ids)
            .fetch_all(conn)
            .await?;
    // Repeated, voided, finished or from someone else.
    if pending.len() != ids.len() {
        return Err(ApiError::Conflict("samples_changed"));
    }
    Ok(pending.into_iter().collect())
}

async fn ship(State(app): State<App>, member: Member, Json(new): Json<NewShipment>) -> Result<Json<String>> {
    member.require(TESTERS)?;
    let laboratory = text::name(&new.laboratory).map_err(ApiError::Invalid)?;
    let tracking = new.tracking.trim();
    if tracking.chars().count() > 60 || tracking.chars().any(char::is_control) {
        return Err(ApiError::Invalid("invalid_tracking"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    check_day(&mut tx, Some(new.center_id), new.sent_on).await?;
    lock_samples(&mut tx, &member, &new.sample_ids).await?;
    let elsewhere: bool = sqlx::query_scalar(
        "select exists (select 1 from pcr_sample where id = any($1) and center_id <> $2)
             or exists (select 1 from pcr_shipment_sample es join pcr_shipment e on e.id = es.shipment_id
                        where es.sample_id = any($1) and not exists (
                            select 1 from pcr_test t where t.sample_id = es.sample_id and t.recorded_at >= e.created_at))",
    )
    .bind(&new.sample_ids)
    .bind(new.center_id)
    .fetch_one(&mut *tx)
    .await?;
    if elsewhere {
        return Err(ApiError::Conflict("samples_changed"));
    }
    let number: i32 = sqlx::query_scalar(
        "update organization set next_pcr_shipment = next_pcr_shipment + 1 where organization_id = $1
         returning next_pcr_shipment - 1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    let (id, code) = (Uuid::now_v7(), format!("E-{number:06}"));
    sqlx::query(
        "insert into pcr_shipment (id, organization_id, center_id, code, laboratory, tracking, sent_on, created_by)
         values ($1, $2, $3, $4, $5, nullif($6, ''), $7, $8)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.center_id)
    .bind(&code)
    .bind(laboratory)
    .bind(tracking)
    .bind(new.sent_on)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "insert into pcr_shipment_sample (shipment_id, sample_id, organization_id)
         select $1, sample_id, $2 from unnest($3::uuid[]) as t (sample_id)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(&new.sample_ids)
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "pcr_samples_sent").await?;
    tx.commit().await?;
    Ok(Json(code))
}

/// All the results of the screen, or none.
async fn save_tests(State(app): State<App>, member: Member, Json(new): Json<NewTests>) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let mut tx = member.begin(&app).await?;
    check_day(&mut tx, None, new.tested_on).await?;
    let ids: Vec<Uuid> = new.tests.iter().map(|t| t.sample_id).collect();
    let pending = lock_samples(&mut tx, &member, &ids).await?;
    if !new.tests.iter().all(|t| pending.get(&t.sample_id).is_some_and(|pending| t.fits(*pending))) {
        return Err(ApiError::Invalid("result_mismatch"));
    }
    sqlx::query(
        "insert into pcr_test (sample_id, attempt, organization_id, positive, negative, invalid, tested_on, recorded_by)
         select t.id, 1 + (select count(*) from pcr_test done where done.sample_id = t.id), $1,
                t.positive, t.negative, t.invalid, $2, $3
         from unnest($4::uuid[], $5::int[], $6::int[], $7::int[]) as t (id, positive, negative, invalid)",
    )
    .bind(member.organization)
    .bind(new.tested_on)
    .bind(member.membership)
    .bind(&ids)
    .bind(new.tests.iter().map(|t| t.positive).collect::<Vec<_>>())
    .bind(new.tests.iter().map(|t| t.negative).collect::<Vec<_>>())
    .bind(new.tests.iter().map(|t| t.invalid).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "pcr_results_saved").await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// A wrong result is corrected by voiding its sample and adding it again.
async fn void(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let found: Option<(Uuid, bool)> =
        sqlx::query_as("select center_id, voided_at is not null from pcr_sample where id = $1 for update")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (center, is_void) = found.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center).await?;
    if is_void {
        return Err(ApiError::Conflict("already_resolved"));
    }
    sqlx::query("update pcr_sample set voided_at = now(), voided_by = $2, void_reason = $3 where id = $1")
        .bind(id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "pcr_sample_voided").await?;
    tx.commit().await?;
    Ok(Json(()))
}

#[derive(Deserialize)]
struct Period {
    center_id: Uuid,
    /// Any day of the last week.
    on: Date,
    weeks: u8,
}

async fn prevalence(
    State(app): State<App>,
    member: Member,
    Query(Period { center_id, on, weeks }): Query<Period>,
) -> Result<Json<Prevalence>> {
    member.require(READERS)?;
    if !(2000..2200).contains(&on.year()) || !PERIODS.contains(&weeks) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let last = db::week_start(&mut tx).await?.of(on);
    let first = last - Duration::weeks(i64::from(weeks) - 1);
    let quadrants: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(
        "with tested as (
             select quadrant_id, sum(positive)::bigint as positive, sum(negative)::bigint as negative,
                    sum(pending)::bigint as pending
             from pcr_result where center_id = $1 and collected_on between $2 and $3 + 6 group by 1),
         released as (
             select p.quadrant_id, sum(r.quantity)::bigint as total
             from center_calendar o
             join release r on r.center_id = o.center_id and o.center_id = $1 and r.voided_at is null
              and r.happened_at >= $2::date::timestamp at time zone o.time_zone
              and r.happened_at < ($3::date + 7)::timestamp at time zone o.time_zone
             join release_point p on p.id = r.point_id group by 1)
         select a.code, coalesce(t.positive, 0), coalesce(t.negative, 0), coalesce(t.pending, 0), coalesce(r.total, 0)
         from area a left join tested t on t.quadrant_id = a.id left join released r on r.quadrant_id = a.id
         where a.center_id = $1 and a.kind = 'quadrant' and (t.quadrant_id is not null or r.total > 0)
         order by a.code",
    )
    .bind(center_id)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *tx)
    .await?;
    let trend: Vec<(Date, i64, i64)> = sqlx::query_as(
        "select w.first, coalesce(sum(r.positive), 0)::bigint, coalesce(sum(r.negative), 0)::bigint
         from (select $2::date - n * 7 as first from generate_series(0, $3 - 1) n) w
         left join pcr_result r on r.center_id = $1 and r.collected_on between w.first and w.first + 6
         group by 1 order by 1",
    )
    .bind(center_id)
    .bind(last)
    .bind(TREND_WEEKS)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Prevalence {
        quadrants: quadrants
            .into_iter()
            .map(|(code, positive, negative, pending, released)| QuadrantPrevalence {
                code,
                tested: Tested { positive, negative },
                pending,
                released,
            })
            .collect(),
        trend: trend.into_iter().map(|(week, positive, negative)| (week, Tested { positive, negative })).collect(),
    }))
}

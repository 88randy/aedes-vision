//! Samples of mosquitoes, their PCR results, and the prevalence of Wolbachia.

mod papers;
mod shipments;

use std::collections::HashMap;

use aedes_domain::{
    access::Role,
    deeds::Deed,
    filters::Page,
    results::Reason,
    text,
    wolbachia::{
        Answer, Dengue, DengueSamples, Establishment, Found, MAX_IN_SAMPLE, MAX_SAMPLES, Method, NewSample,
        NewShipment, NewTests, PERIODS, Prevalence, QuadrantPrevalence, Rule, Sample, SampleChoices, SampleDetail,
        SampleMoment, SampleState, SampleStep, Source, Stage, Tested,
    },
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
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

const TESTERS: &[Role] = &[Role::Lab, Role::Admin];
const READERS: &[Role] = &[Role::Lab, Role::Supervisor, Role::Admin];
const TREND_WEEKS: i32 = 12;

pub use papers::upload_route;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/pcr/samples", get(samples).post(add_sample))
        .route("/pcr/choices", get(choices))
        .route("/pcr/samples/{id}", get(sample))
        .route("/pcr/samples/{id}/void", post(void))
        .route("/pcr/samples/{id}/undo", post(undo_result))
        .route("/pcr/shipments", get(shipments::list).post(ship))
        .route("/pcr/shipments/{id}", get(shipments::detail))
        .route("/pcr/shipments/{id}/arrival", post(shipments::arrive))
        .route("/pcr/shipments/{id}/void", post(shipments::void))
        .route("/pcr/shipments/{id}/template", get(shipments::template))
        .route("/pcr/papers/{id}", get(papers::read))
        .route("/pcr/papers/{id}/void", post(papers::void))
        .route("/pcr/tests", post(save_tests))
        .route("/prevalence", get(prevalence))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

async fn choices(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<SampleChoices>> {
    member.require(TESTERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let quadrants = sqlx::query_as(
        "select id, code from area_now where center_id = $1 and kind = 'quadrant' and is_active
         order by length(code), code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let laboratories = sqlx::query_scalar(
        "select laboratory from pcr_shipment where voided_at is null
         group by laboratory order by max(sent_on) desc limit 20",
    )
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(SampleChoices { quadrants, laboratories }))
}

#[derive(sqlx::FromRow)]
struct SampleRow {
    id: Uuid,
    code: String,
    quadrant_code: String,
    bag_code: Option<String>,
    is_adult: bool,
    method: String,
    collected_on: Date,
    quantity: i32,
    positive: i32,
    negative: i32,
    attempts: i32,
    dengue: Option<String>,
    shipment_id: Option<Uuid>,
    shipment: Option<String>,
}

impl From<SampleRow> for Sample {
    fn from(row: SampleRow) -> Self {
        Self {
            id: row.id,
            code: row.code,
            quadrant_code: row.quadrant_code,
            bag_code: row.bag_code,
            stage: if row.is_adult { Stage::Adult } else { Stage::Larva },
            method: Method::parse(&row.method).unwrap_or(Method::RearedEggs),
            collected_on: row.collected_on,
            quantity: row.quantity,
            tested: Tested { positive: row.positive.into(), negative: row.negative.into() },
            attempts: row.attempts,
            dengue: row.dengue.as_deref().and_then(Dengue::parse),
            shipment: row.shipment_id.zip(row.shipment),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DengueIs {
    Positive,
    Negative,
    /// Never looked for, or without a valid result.
    Unknown,
}

#[derive(Deserialize)]
struct Search {
    center_id: Uuid,
    text: Option<String>,
    state: Option<SampleState>,
    stage: Option<Stage>,
    quadrant: Option<Uuid>,
    dengue: Option<DengueIs>,
    /// When they were collected.
    from: Option<Date>,
    to: Option<Date>,
    after: Option<Uuid>,
}

/// Newest first.
async fn samples(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Json<Page<Sample>>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let state = search.state.map(|state| match state {
        SampleState::New => "new",
        SampleState::Sent => "sent",
        SampleState::Repeat => "repeat",
        SampleState::Done => "done",
    });
    let dengue = search.dengue.map(|dengue| match dengue {
        DengueIs::Positive => "positive",
        DengueIs::Negative => "negative",
        DengueIs::Unknown => "unknown",
    });
    let rows: Vec<SampleRow> = sqlx::query_as(
        "select s.id, s.code, a.code as quadrant_code, v.bag_code, s.stage = 'adult' as is_adult, s.method::text,
                s.collected_on, s.quantity, r.positive, r.negative, r.attempts, r.dengue::text, w.shipment_id, w.code as shipment
         from pcr_sample s
         join pcr_result r on r.sample_id = s.id
         join area a on a.id = s.quadrant_id
         left join visit v on v.id = s.visit_id
         left join pcr_away w on w.sample_id = s.id
         where s.center_id = $1 and is_found($2, s.code, a.code, v.bag_code, w.code)
           and ($3::text is null or $3 = case when w.sample_id is not null then 'sent' when r.pending = 0 then 'done'
                                              when r.attempts > 0 then 'repeat' else 'new' end)
           and ($4::text is null or s.stage = $4::pcr_stage)
           and ($5::uuid is null or s.quadrant_id = $5)
           and ($6::date is null or s.collected_on >= $6) and ($7::date is null or s.collected_on <= $7)
           and ($8::uuid is null or (s.created_at, s.id) < (select created_at, id from pcr_sample where id = $8))
           and ($10::text is null or $10 = case when coalesce(r.dengue, 'invalid') = 'invalid' then 'unknown'
                                                when r.dengue = 'negative' then 'negative' else 'positive' end)
         order by s.created_at desc, s.id desc limit $9",
    )
    .bind(search.center_id)
    .bind(search.text)
    .bind(state)
    .bind(search.stage.map(Stage::as_str))
    .bind(search.quadrant)
    .bind(search.from)
    .bind(search.to)
    .bind(search.after)
    .bind(i64::try_from(Page::<Sample>::SIZE + 1).unwrap_or(i64::MAX))
    .bind(dengue)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Page::of(rows.into_iter().map(Sample::from).collect(), |sample| sample.id)))
}

#[derive(sqlx::FromRow)]
pub struct FoundRow {
    positive: i32,
    negative: i32,
    invalid: i32,
    ct: Option<i32>,
    dengue: Option<String>,
    dengue_ct: Option<i32>,
}

impl From<FoundRow> for Found {
    fn from(row: FoundRow) -> Self {
        Self {
            positive: row.positive,
            negative: row.negative,
            invalid: row.invalid,
            ct: row.ct,
            dengue: row.dengue.as_deref().and_then(Dengue::parse),
            dengue_ct: row.dengue_ct,
        }
    }
}

#[derive(sqlx::FromRow)]
struct AnswerRow {
    recorded_at: OffsetDateTime,
    recorded_by: String,
    #[sqlx(flatten)]
    found: FoundRow,
    tested_on: Date,
    voided_at: Option<OffsetDateTime>,
    voided_by: Option<String>,
    void_reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct TripRow {
    id: Uuid,
    code: String,
    laboratory: String,
    created_at: OffsetDateTime,
    created_by: String,
    voided_at: Option<OffsetDateTime>,
    voided_by: Option<String>,
    void_reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct OriginRow {
    #[sqlx(flatten)]
    sample: SampleRow,
    center_id: Uuid,
    created_at: OffsetDateTime,
    created_by: String,
    voided_at: Option<OffsetDateTime>,
    voided_by: Option<String>,
    void_reason: Option<String>,
}

async fn sample(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<SampleDetail>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    // The view of results leaves out the voided ones, which are read here too.
    let found: Option<OriginRow> = sqlx::query_as(
        "select s.id, s.code, a.code as quadrant_code, v.bag_code, s.stage = 'adult' as is_adult, s.method::text,
                s.collected_on, s.quantity, coalesce(r.positive, 0) as positive, coalesce(r.negative, 0) as negative,
                coalesce(r.attempts, 0) as attempts, r.dengue::text, w.shipment_id, w.code as shipment, s.center_id, s.created_at,
                who.name as created_by, s.voided_at, undo.name as voided_by, s.void_reason
         from pcr_sample s
         join area a on a.id = s.quadrant_id
         join person who on who.id = s.created_by
         left join person undo on undo.id = s.voided_by
         left join pcr_result r on r.sample_id = s.id
         left join visit v on v.id = s.visit_id
         left join pcr_away w on w.sample_id = s.id
         where s.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let origin = found.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, origin.center_id).await?;
    let answers: Vec<AnswerRow> = sqlx::query_as(
        "select t.recorded_at, who.name as recorded_by, t.positive, t.negative, t.invalid, t.ct,
                t.dengue::text, t.dengue_ct, t.tested_on, t.voided_at, undo.name as voided_by, t.void_reason
         from pcr_test t join person who on who.id = t.recorded_by left join person undo on undo.id = t.voided_by
         where t.sample_id = $1 order by t.attempt",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let trips: Vec<TripRow> = sqlx::query_as(
        "select e.id, e.code, e.laboratory, e.created_at, who.name as created_by, e.voided_at, undo.name as voided_by,
                e.void_reason
         from pcr_shipment_sample es join pcr_shipment e on e.id = es.shipment_id
         join person who on who.id = e.created_by left join person undo on undo.id = e.voided_by
         where es.sample_id = $1",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let sample = Sample::from(origin.sample);
    let can_undo =
        origin.voided_at.is_none() && sample.shipment.is_none() && answers.iter().any(|a| a.voided_at.is_none());
    let mut story =
        vec![SampleMoment { at: origin.created_at, person_name: origin.created_by, step: SampleStep::Added }];
    let mut add = |at: Option<OffsetDateTime>, by: Option<String>, step: SampleStep| {
        story.extend(at.zip(by).map(|(at, person_name)| SampleMoment { at, person_name, step }));
    };
    let reason = origin.void_reason.unwrap_or_default();
    add(origin.voided_at, origin.voided_by, SampleStep::Voided { reason });
    for a in answers {
        let answer = Answer { found: a.found.into(), tested_on: a.tested_on };
        add(Some(a.recorded_at), Some(a.recorded_by), SampleStep::Tested(answer));
        add(a.voided_at, a.voided_by, SampleStep::Undone { reason: a.void_reason.unwrap_or_default() });
    }
    for e in trips {
        let sent = SampleStep::Sent { shipment_id: e.id, code: e.code.clone(), laboratory: e.laboratory };
        add(Some(e.created_at), Some(e.created_by), sent);
        let reason = e.void_reason.unwrap_or_default();
        add(e.voided_at, e.voided_by, SampleStep::NotSent { shipment_id: e.id, code: e.code, reason });
    }
    story.sort_by_key(|moment| moment.at);
    Ok(Json(SampleDetail { sample, is_void: origin.voided_at.is_some(), can_undo, story }))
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
    // Eggs that were raised come in a bag; without one, a grown mosquito came from a trap and a larva from water.
    let method = match (visit, new.method) {
        (Some(_), Some(Method::RearedEggs) | None) => Method::RearedEggs,
        (Some(_), Some(_)) => return Err(ApiError::Invalid("bag_is_reared_eggs")),
        (None, Some(Method::RearedEggs)) => return Err(ApiError::Invalid("reared_eggs_need_a_bag")),
        (None, Some(method)) => method,
        (None, None) if new.stage == Stage::Adult => Method::TrappedAdults,
        (None, None) => Method::HabitatLarvae,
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
                                 quantity, created_by, method)
         values ($1, $2, $3, $4, $5, $6, $7::pcr_stage, $8, $9, $10, $11::pcr_method)",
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
    .bind(method.as_str())
    .execute(&mut *tx)
    .await?;
    member.did_to(&mut tx, Deed::SampleAdded, &code).await?;
    tx.commit().await?;
    Ok(Json(code))
}

/// Locks these samples and says how many mosquitoes of each one have no valid result, and whether dengue is known.
async fn lock_samples(conn: &mut PgConnection, member: &Member, ids: &[Uuid]) -> Result<HashMap<Uuid, (i32, bool)>> {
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
    let pending: Vec<(Uuid, i32, bool)> = sqlx::query_as(
        "select sample_id, pending, coalesce(dengue, 'invalid') <> 'invalid' from pcr_result
         where sample_id = any($1) and (pending > 0 or coalesce(dengue, 'invalid') = 'invalid')",
    )
    .bind(ids)
    .fetch_all(conn)
    .await?;
    // Repeated, voided, finished or from someone else.
    if pending.len() != ids.len() {
        return Err(ApiError::Conflict("samples_changed"));
    }
    Ok(pending.into_iter().map(|(id, pending, knows_dengue)| (id, (pending, knows_dengue))).collect())
}

async fn ship(State(app): State<App>, member: Member, Json(new): Json<NewShipment>) -> Result<Json<(Uuid, String)>> {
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
             or exists (select 1 from pcr_away where sample_id = any($1))",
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
        "insert into pcr_shipment (id, organization_id, center_id, code, laboratory, tracking, sent_on, created_by,
                                   asks_dengue)
         values ($1, $2, $3, $4, $5, nullif($6, ''), $7, $8, $9)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.center_id)
    .bind(&code)
    .bind(laboratory)
    .bind(tracking)
    .bind(new.sent_on)
    .bind(member.membership)
    .bind(new.asks_dengue)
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
    member.did_to(&mut tx, Deed::SamplesSent, &code).await?;
    tx.commit().await?;
    Ok(Json((id, code)))
}

/// All the results of the screen, or none.
async fn save_tests(State(app): State<App>, member: Member, Json(new): Json<NewTests>) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let mut tx = member.begin(&app).await?;
    check_day(&mut tx, None, new.tested_on).await?;
    let ids: Vec<Uuid> = new.tests.iter().map(|t| t.sample_id).collect();
    let pending = lock_samples(&mut tx, &member, &ids).await?;
    for test in &new.tests {
        let (found, (pending, knows_dengue)) = (test.found, pending.get(&test.sample_id).copied().unwrap_or_default());
        // Someone else already saved it.
        if (found.mosquitoes() > 0 && pending == 0) || (found.dengue.is_some() && knows_dengue) {
            return Err(ApiError::Conflict("samples_changed"));
        }
        if !found.fits(pending) {
            return Err(ApiError::Invalid("result_mismatch"));
        }
    }
    let all = || new.tests.iter().map(|test| test.found);
    sqlx::query(
        "insert into pcr_test (sample_id, attempt, organization_id, positive, negative, invalid, tested_on, recorded_by,
                               shipment_id, ct, dengue, dengue_ct)
         select t.id, 1 + (select count(*) from pcr_test done where done.sample_id = t.id), $1,
                t.positive, t.negative, t.invalid, $2, $3, (select w.shipment_id from pcr_away w where w.sample_id = t.id),
                t.ct, t.dengue::dengue_result, t.dengue_ct
         from unnest($4::uuid[], $5::int[], $6::int[], $7::int[], $8::int[], $9::text[], $10::int[])
              as t (id, positive, negative, invalid, ct, dengue, dengue_ct)",
    )
    .bind(member.organization)
    .bind(new.tested_on)
    .bind(member.membership)
    .bind(&ids)
    .bind(all().map(|f| f.positive).collect::<Vec<_>>())
    .bind(all().map(|f| f.negative).collect::<Vec<_>>())
    .bind(all().map(|f| f.invalid).collect::<Vec<_>>())
    .bind(all().map(|f| f.ct).collect::<Vec<_>>())
    .bind(all().map(|f| f.dengue.map(Dengue::as_str)).collect::<Vec<_>>())
    .bind(all().map(|f| f.dengue_ct).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await?;
    member.did(&mut tx, Deed::ResultsSaved).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// Takes back the last result of a sample, which waits for the right one in the shipment it came from.
async fn undo_result(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let center: Option<Uuid> =
        sqlx::query_scalar("select center_id from pcr_sample where id = $1 and voided_at is null for update")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    member.require_center(&mut tx, center.ok_or(ApiError::NotFound)?).await?;
    let is_away: bool = sqlx::query_scalar("select exists (select 1 from pcr_away where sample_id = $1)")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if is_away {
        return Err(ApiError::Conflict("sample_sent_again"));
    }
    let undone = sqlx::query(
        "update pcr_test set voided_at = now(), voided_by = $2, void_reason = $3
         where sample_id = $1 and voided_at is null
           and attempt = (select max(attempt) from pcr_test where sample_id = $1 and voided_at is null)",
    )
    .bind(id)
    .bind(member.membership)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    if undone.rows_affected() == 0 {
        return Err(ApiError::Conflict("already_resolved"));
    }
    member.did_with(&mut tx, Deed::ResultUndone, "select code from pcr_sample where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// A sample that should not exist. One wrong result is undone instead.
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
    member.did_with(&mut tx, Deed::SampleVoided, "select code from pcr_sample where id = $1", id).await?;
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

#[derive(sqlx::FromRow)]
struct QuadrantRow {
    id: Uuid,
    code: String,
    positive: i64,
    negative: i64,
    pending: i64,
    released: i64,
    dengue_tested: i64,
    dengue_positive: i64,
}

async fn prevalence(
    State(app): State<App>,
    member: Member,
    Query(Period { center_id, on, weeks }): Query<Period>,
) -> Result<Json<Prevalence>> {
    member.require(&[Role::Supervisor, Role::Admin])?;
    if !(2000..2200).contains(&on.year()) || !PERIODS.contains(&weeks) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let last = db::week_start(&mut tx).await?.of(on);
    let first = last - Duration::weeks(i64::from(weeks) - 1);
    let quadrants: Vec<QuadrantRow> = sqlx::query_as(
        "with tested as (
             select quadrant_id, sum(positive)::bigint as positive, sum(negative)::bigint as negative,
                    sum(pending)::bigint as pending,
                    count(*) filter (where dengue <> 'invalid') as dengue_tested,
                    count(*) filter (where dengue not in ('negative', 'invalid')) as dengue_positive
             from pcr_result where center_id = $1 and collected_on between $2 and $3 + 6 group by 1),
         released as (
             select p.quadrant_id, sum(r.quantity)::bigint as total
             from center_calendar o
             join release r on r.center_id = o.center_id and o.center_id = $1 and r.voided_at is null
              and r.happened_at >= $2::date::timestamp at time zone o.time_zone
              and r.happened_at < ($3::date + 7)::timestamp at time zone o.time_zone
             join release_point p on p.id = r.point_id group by 1)
         select a.id, a.code, coalesce(t.positive, 0) as positive, coalesce(t.negative, 0) as negative,
                coalesce(t.pending, 0) as pending, coalesce(r.total, 0) as released,
                coalesce(t.dengue_tested, 0) as dengue_tested, coalesce(t.dengue_positive, 0) as dengue_positive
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
    // Each quadrant week by week, to see whether it stayed above the threshold long enough.
    let by_week: Vec<(Uuid, Date, i64, i64)> = sqlx::query_as(
        "select r.quadrant_id, w.first, sum(r.positive)::bigint, sum(r.negative)::bigint
         from (select $3::date - n * 7 as first from generate_series(0, $4 - 1) n) w
         join pcr_result r on r.center_id = $1 and r.collected_on between w.first and w.first + 6
         where w.first >= $2 group by 1, 2 order by 1, 2",
    )
    .bind(center_id)
    .bind(first)
    .bind(last)
    .bind(i32::from(weeks))
    .fetch_all(&mut *tx)
    .await?;
    let methods: Vec<(Uuid, String, i64)> = sqlx::query_as(
        "select quadrant_id, method::text, sum(positive + negative)::bigint
         from pcr_result where center_id = $1 and collected_on between $2 and $3 + 6
         group by 1, 2 having sum(positive + negative) > 0 order by 1, 3 desc",
    )
    .bind(center_id)
    .bind(first)
    .bind(last)
    .fetch_all(&mut *tx)
    .await?;
    let rule = read_rule(&mut tx).await?;
    let heat_rule = crate::heat::read_rule(&mut tx).await?;
    // A spell from before the first week on screen can still watch it, so the older ones are read too.
    let first_on_screen = last - Duration::weeks(i64::from(TREND_WEEKS) - 1);
    let heat: Vec<aedes_domain::heat::HeatSpell> = crate::heat::seen(&mut tx, center_id)
        .await?
        .into_iter()
        .filter(|spell| {
            spell.watched_until(heat_rule) >= first_on_screen && spell.started_on <= last + Duration::days(6)
        })
        .collect();
    tx.commit().await?;
    let mut weeks_of: HashMap<Uuid, Vec<(Date, Tested)>> = HashMap::new();
    for (quadrant, week, positive, negative) in by_week {
        weeks_of.entry(quadrant).or_default().push((week, Tested { positive, negative }));
    }
    let mut methods_of: HashMap<Uuid, Vec<(Method, i64)>> = HashMap::new();
    for (quadrant, method, mosquitoes) in methods {
        if let Some(method) = Method::parse(&method) {
            methods_of.entry(quadrant).or_default().push((method, mosquitoes));
        }
    }
    Ok(Json(Prevalence {
        quadrants: quadrants
            .into_iter()
            .map(|row| QuadrantPrevalence {
                establishment: Establishment::of(weeks_of.get(&row.id).map_or(&[], Vec::as_slice), rule),
                methods: methods_of.remove(&row.id).unwrap_or_default(),
                id: row.id,
                code: row.code,
                tested: Tested { positive: row.positive, negative: row.negative },
                dengue: DengueSamples { positive: row.dengue_positive, tested: row.dengue_tested },
                pending: row.pending,
                released: row.released,
            })
            .collect(),
        trend: trend.into_iter().map(|(week, positive, negative)| (week, Tested { positive, negative })).collect(),
        rule,
        heat_rule,
        heat,
        last_week: last,
    }))
}

/// What this organization asks before calling a quadrant established.
pub async fn read_rule(tx: &mut PgConnection) -> Result<Rule> {
    let (threshold, periods, sample_size, stale_weeks) = sqlx::query_as(
        "select wolbachia_threshold, wolbachia_periods, wolbachia_sample_size, wolbachia_stale_weeks
         from organization",
    )
    .fetch_one(&mut *tx)
    .await?;
    Ok(Rule { threshold, periods, sample_size, stale_weeks })
}

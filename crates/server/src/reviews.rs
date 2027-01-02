//! Visits that need attention, and what the organization considers a problem.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    filters::Page,
    monitoring::Frequency,
    results::{AcceptProblem, Problem, ProblemKind, Reason, Review, Settings},
    text,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    error::{ApiError, Result, taken},
    filters::OrNone,
    history,
};

const REVIEWERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/problems", get(list))
        .route("/problems/count", get(waiting))
        .route("/problems/accept", post(accept))
        .route("/problems/{visit}", get(one))
        .route("/visits/{id}/void", post(void))
        .route("/settings", get(settings).put(change_settings))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

type ProblemRow = (Uuid, String, f64, String, String, String, OffsetDateTime, Option<String>);

/// Of these visits, newest first.
async fn problems(conn: &mut PgConnection, visits: &[Uuid]) -> Result<Vec<Problem>> {
    let rows: Vec<ProblemRow> = sqlx::query_as(
        "select v.id, x.kind::text, x.amount::float8, p.code, p.name, u.display_name, v.happened_at, v.bag_code
         from visit_problem x
         join visit v on v.id = x.visit_id
         join sampling_point p on p.id = v.point_id
         join membership m on m.id = v.membership_id
         join app_user u on u.id = m.user_id
         where x.visit_id = any($1)
         order by v.happened_at desc, v.id desc, x.kind",
    )
    .bind(visits)
    .fetch_all(conn)
    .await?;
    let read = |(visit_id, kind, amount, point_code, point_name, person_name, at, bag_code): ProblemRow| {
        let kind = ProblemKind::parse(&kind)?;
        Some(Problem { visit_id, kind, amount, point_code, point_name, person_name, at, bag_code })
    };
    Ok(rows.into_iter().filter_map(read).collect())
}

#[derive(Deserialize)]
struct Search {
    center_id: Uuid,
    text: Option<String>,
    from: Option<Date>,
    to: Option<Date>,
    kind: Option<ProblemKind>,
    quadrant: Option<OrNone>,
    person: Option<Uuid>,
    after: Option<Uuid>,
}

/// Visits with something wrong, newest first. Each one says everything that is wrong with it.
async fn list(
    State(app): State<App>,
    member: Member,
    Query(search): Query<Search>,
) -> Result<Json<Page<Vec<Problem>>>> {
    member.require(REVIEWERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let quadrant = search.quadrant.unwrap_or_default();
    let visits: Vec<Uuid> = sqlx::query_scalar(
        "select v.id
         from (select distinct visit_id from visit_problem
               where center_id = $1 and ($2::text is null or kind::text = $2)) x
         join visit v on v.id = x.visit_id
         join center_calendar o on o.center_id = v.center_id
         join sampling_point p on p.id = v.point_id
         left join area b on b.id = p.block_id
         join person on person.id = v.membership_id
         where is_found($3, p.code, p.name, v.bag_code, person.name)
           and ($4::date is null or v.happened_at >= $4::date::timestamp at time zone o.time_zone)
           and ($5::date is null or v.happened_at < ($5::date + 1)::timestamp at time zone o.time_zone)
           and ($6::uuid is null or b.quadrant_id = $6) and (not $7 or b.quadrant_id is null)
           and ($8::uuid is null or v.membership_id = $8)
           and ($9::uuid is null or (v.happened_at, v.id) < (select a.happened_at, a.id from visit a where a.id = $9))
         order by v.happened_at desc, v.id desc limit $10",
    )
    .bind(search.center_id)
    .bind(search.kind.map(ProblemKind::as_str))
    .bind(search.text)
    .bind(search.from)
    .bind(search.to)
    .bind(quadrant.id)
    .bind(quadrant.none)
    .bind(search.person)
    .bind(search.after)
    .bind(Page::<Uuid>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    let Page { rows, next } = Page::of(visits, |id| *id);
    let mut visits: Vec<Vec<Problem>> = Vec::new();
    for problem in problems(&mut tx, &rows).await? {
        match visits.last_mut() {
            Some(visit) if visit[0].visit_id == problem.visit_id => visit.push(problem),
            _ => visits.push(vec![problem]),
        }
    }
    Ok(Json(Page { rows: visits, next }))
}

async fn waiting(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<i64>> {
    member.require(REVIEWERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let total = sqlx::query_scalar("select count(distinct visit_id) from visit_problem where center_id = $1")
        .bind(center_id)
        .fetch_one(&mut *tx)
        .await?;
    Ok(Json(total))
}

async fn one(State(app): State<App>, member: Member, Path(visit): Path<Uuid>) -> Result<Json<Review>> {
    member.require(REVIEWERS)?;
    let mut tx = member.begin(&app).await?;
    type Place = (Uuid, f64, f64, Option<f64>, Option<f64>);
    let place: Option<Place> = sqlx::query_as(
        "select v.center_id, p.latitude, p.longitude, v.latitude, v.longitude
         from visit v join sampling_point p on p.id = v.point_id where v.id = $1",
    )
    .bind(visit)
    .fetch_optional(&mut *tx)
    .await?;
    let (center, latitude, longitude, saved_latitude, saved_longitude) = place.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center).await?;
    let problems = problems(&mut tx, &[visit]).await?;
    let visit = history::visits(&mut tx, &[visit]).await?.pop().ok_or(ApiError::NotFound)?;
    Ok(Json(Review { visit, problems, point: (latitude, longitude), saved: saved_latitude.zip(saved_longitude) }))
}

/// Holds the visit, so accepting, voiding and counting it happen one after the other.
async fn hold(member: &Member, conn: &mut PgConnection, visit: Uuid) -> Result<()> {
    let found: Option<(Uuid, bool)> =
        sqlx::query_as("select center_id, voided_at is not null from visit where id = $1 for update")
            .bind(visit)
            .fetch_optional(&mut *conn)
            .await?;
    let (center, is_void) = found.ok_or(ApiError::NotFound)?;
    member.require_center(conn, center).await?;
    if is_void { Err(ApiError::Conflict("already_resolved")) } else { Ok(()) }
}

async fn accept(State(app): State<App>, member: Member, Json(problem): Json<AcceptProblem>) -> Result<Json<()>> {
    member.require(REVIEWERS)?;
    let mut tx = member.begin(&app).await?;
    hold(&member, &mut tx, problem.visit_id).await?;
    let accepted = sqlx::query(
        "insert into accepted_problem (visit_id, kind, amount, organization_id, accepted_by)
         select visit_id, kind, amount, $3, $4 from visit_problem where visit_id = $1 and kind = any($2::text[]::problem_kind[])",
    )
    .bind(problem.visit_id)
    .bind(problem.kinds.iter().map(|kind| kind.as_str()).collect::<Vec<_>>())
    .bind(member.organization)
    .bind(member.membership)
    .execute(&mut *tx)
    .await
    .map_err(taken("already_resolved"))?;
    // Someone accepted it, or the record was corrected.
    if accepted.rows_affected() == 0 {
        return Err(ApiError::Conflict("already_resolved"));
    }
    member
        .did_with(
            &mut tx,
            Deed::ProblemAccepted,
            "select p.code from visit v join sampling_point p on p.id = v.point_id where v.id = $1",
            problem.visit_id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// The visit leaves the results and stays in the history. Its point can be visited again.
async fn void(
    State(app): State<App>,
    member: Member,
    Path(visit): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(REVIEWERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    hold(&member, &mut tx, visit).await?;
    sqlx::query("update visit set voided_at = now(), voided_by = $2, void_reason = $3 where id = $1")
        .bind(visit)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    member
        .did_with(
            &mut tx,
            Deed::VisitVoided,
            "select p.code from visit v join sampling_point p on p.id = v.point_id where v.id = $1",
            visit,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn settings(State(app): State<App>, member: Member) -> Result<Json<Settings>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let (
        max_distance_m,
        max_clock_min,
        max_bag_hours,
        route_days,
        work_days,
        loan_terms,
        release_every_days,
        before_days,
        releasing_days,
        after_days,
        established_days,
        density_gap_percent,
    ) = sqlx::query_as(
        "select max_distance_m, max_clock_min, max_bag_hours, route_days, work_days, loan_terms,
                release_every_days, read_before_days, read_releasing_days, read_after_days,
                read_established_days, density_gap_percent
         from organization where organization_id = $1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    let wolbachia = crate::wolbachia::read_rule(&mut tx).await?;
    let heat = crate::heat::read_rule(&mut tx).await?;
    Ok(Json(Settings {
        max_distance_m,
        max_clock_min,
        max_bag_hours,
        route_days,
        work_days,
        loan_terms,
        release_every_days,
        reading: Frequency { before_days, releasing_days, after_days, established_days },
        density_gap_percent,
        wolbachia,
        heat,
    }))
}

async fn change_settings(State(app): State<App>, member: Member, Json(new): Json<Settings>) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    if !new.is_valid() {
        return Err(ApiError::Invalid("invalid_settings"));
    }
    let mut tx = member.begin(&app).await?;
    sqlx::query(
        "update organization set max_distance_m = $2, max_clock_min = $3, max_bag_hours = $4, route_days = $5,
                loan_terms = $6, work_days = $7, wolbachia_threshold = $8, wolbachia_periods = $9,
                wolbachia_sample_size = $10, wolbachia_stale_weeks = $11, release_every_days = $12,
                read_before_days = $13, read_releasing_days = $14, read_after_days = $15,
                read_established_days = $16, density_gap_percent = $17, heat_above_c = $18,
                heat_weeks_after = $19
         where organization_id = $1",
    )
    .bind(member.organization)
    .bind(new.max_distance_m)
    .bind(new.max_clock_min)
    .bind(new.max_bag_hours)
    .bind(new.route_days)
    .bind(new.loan_terms.trim())
    .bind(&new.work_days)
    .bind(new.wolbachia.threshold)
    .bind(new.wolbachia.periods)
    .bind(new.wolbachia.sample_size)
    .bind(new.wolbachia.stale_weeks)
    .bind(new.release_every_days)
    .bind(new.reading.before_days)
    .bind(new.reading.releasing_days)
    .bind(new.reading.after_days)
    .bind(new.reading.established_days)
    .bind(new.density_gap_percent)
    .bind(new.heat.above_c.map(|above| above as f32))
    .bind(new.heat.weeks_after)
    .execute(&mut *tx)
    .await?;
    member.did(&mut tx, Deed::SettingsChanged).await?;
    tx.commit().await?;
    Ok(Json(()))
}

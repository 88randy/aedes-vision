//! Visits that need attention, and what the organization considers a problem.

use aedes_domain::{
    access::Role,
    results::{AcceptProblem, Problem, ProblemKind, Problems, Reason, Review, Settings},
    text,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
    history,
};

const REVIEWERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/problems", get(list))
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

/// Of a center or of a visit, newest first.
async fn problems(conn: &mut PgConnection, center: Option<Uuid>, visit: Option<Uuid>) -> Result<Vec<Problem>> {
    let rows: Vec<ProblemRow> = sqlx::query_as(
        "select v.id, x.kind::text, x.amount::float8, p.code, p.name, u.display_name, v.happened_at, v.bag_code
         from visit_problem x
         join visit v on v.id = x.visit_id
         join sampling_point p on p.id = v.point_id
         join membership m on m.id = v.membership_id
         join app_user u on u.id = m.user_id
         where ($1::uuid is null or x.center_id = $1) and ($2::uuid is null or x.visit_id = $2)
         order by v.happened_at desc, v.id, x.kind limit 200",
    )
    .bind(center)
    .bind(visit)
    .fetch_all(conn)
    .await?;
    let read = |(visit_id, kind, amount, point_code, point_name, person_name, at, bag_code): ProblemRow| {
        let kind = ProblemKind::parse(&kind)?;
        Some(Problem { visit_id, kind, amount, point_code, point_name, person_name, at, bag_code })
    };
    Ok(rows.into_iter().filter_map(read).collect())
}

async fn list(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Problems>> {
    member.require(REVIEWERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let total = sqlx::query_scalar("select count(distinct visit_id) from visit_problem where center_id = $1")
        .bind(center_id)
        .fetch_one(&mut *tx)
        .await?;
    Ok(Json(Problems { total, newest: problems(&mut tx, Some(center_id), None).await? }))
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
    let problems = problems(&mut tx, None, Some(visit)).await?;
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
    db::audit(&mut tx, Some(member.organization), member.user, "problem_accepted").await?;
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
    db::audit(&mut tx, Some(member.organization), member.user, "visit_voided").await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn settings(State(app): State<App>, member: Member) -> Result<Json<Settings>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let (max_distance_m, max_clock_min, max_bag_hours, route_days, work_days, loan_terms) = sqlx::query_as(
        "select max_distance_m, max_clock_min, max_bag_hours, route_days, work_days, loan_terms from organization
         where organization_id = $1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    Ok(Json(Settings { max_distance_m, max_clock_min, max_bag_hours, route_days, work_days, loan_terms }))
}

async fn change_settings(State(app): State<App>, member: Member, Json(new): Json<Settings>) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    if !new.is_valid() {
        return Err(ApiError::Invalid("invalid_settings"));
    }
    let mut tx = member.begin(&app).await?;
    sqlx::query(
        "update organization set max_distance_m = $2, max_clock_min = $3, max_bag_hours = $4, route_days = $5,
                loan_terms = $6, work_days = $7
         where organization_id = $1",
    )
    .bind(member.organization)
    .bind(new.max_distance_m)
    .bind(new.max_clock_min)
    .bind(new.max_bag_hours)
    .bind(new.route_days)
    .bind(new.loan_terms.trim())
    .bind(&new.work_days)
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "settings_changed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

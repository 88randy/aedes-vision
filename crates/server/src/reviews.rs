//! Visits that need attention, and what the organization considers a problem.

use aedes_domain::{
    access::Role,
    results::{AcceptProblem, Problem, ProblemKind, Problems, Reason, Settings},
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
};

const REVIEWERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/problems", get(list))
        .route("/problems/accept", post(accept))
        .route("/visits/{id}/void", post(void))
        .route("/settings", get(settings).put(change_settings))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

type ProblemRow = (Uuid, String, f64, String, String, String, OffsetDateTime, Option<String>, i64);

async fn list(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Problems>> {
    member.require(REVIEWERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let rows: Vec<ProblemRow> = sqlx::query_as(
        "select v.id, x.kind::text, x.amount::float8, p.code, p.name, u.display_name, v.happened_at, v.bag_code,
                count(*) over ()
         from visit_problem x
         join visit v on v.id = x.visit_id
         join sampling_point p on p.id = v.point_id
         join membership m on m.id = v.membership_id
         join app_user u on u.id = m.user_id
         where x.center_id = $1 order by v.happened_at desc, v.id, x.kind limit 200",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let total = rows.first().map_or(0, |row| row.8);
    let newest = rows.into_iter().filter_map(
        |(visit_id, kind, amount, point_code, point_name, person_name, at, bag_code, _)| {
            let kind = ProblemKind::parse(&kind)?;
            Some(Problem { visit_id, kind, amount, point_code, point_name, person_name, at, bag_code })
        },
    );
    Ok(Json(Problems { total, newest: newest.collect() }))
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
         select visit_id, kind, amount, $3, $4 from visit_problem where visit_id = $1 and kind = $2::problem_kind",
    )
    .bind(problem.visit_id)
    .bind(problem.kind.as_str())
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
    let (max_distance_m, max_clock_min, max_bag_hours, route_days, daily_goal, work_days, loan_terms) = sqlx::query_as(
        "select max_distance_m, max_clock_min, max_bag_hours, route_days, daily_goal, work_days, loan_terms from organization
         where organization_id = $1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    Ok(Json(Settings { max_distance_m, max_clock_min, max_bag_hours, route_days, daily_goal, work_days, loan_terms }))
}

async fn change_settings(State(app): State<App>, member: Member, Json(new): Json<Settings>) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    if !new.is_valid() {
        return Err(ApiError::Invalid("invalid_settings"));
    }
    let mut tx = member.begin(&app).await?;
    sqlx::query(
        "update organization set max_distance_m = $2, max_clock_min = $3, max_bag_hours = $4, route_days = $5,
                loan_terms = $6, daily_goal = $7, work_days = $8
         where organization_id = $1",
    )
    .bind(member.organization)
    .bind(new.max_distance_m)
    .bind(new.max_clock_min)
    .bind(new.max_bag_hours)
    .bind(new.route_days)
    .bind(new.loan_terms.trim())
    .bind(new.daily_goal)
    .bind(&new.work_days)
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "settings_changed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

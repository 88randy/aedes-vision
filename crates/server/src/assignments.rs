//! Who visits each point, and when.

use aedes_domain::{
    access::Role,
    points::{Assignment, AssignmentsSaved, FieldPerson, MAX_IMPORT_ROWS, MAX_WEEKS, NewAssignments},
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

const PLANNERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/assignments", get(list).post(create))
        .route("/assignments/{id}/cancel", post(cancel))
        .route("/centers/{id}/field-people", get(field_people))
}

#[derive(Deserialize)]
struct Period {
    center_id: Uuid,
    from: Date,
    to: Date,
}

async fn list(State(app): State<App>, member: Member, Query(period): Query<Period>) -> Result<Json<Vec<Assignment>>> {
    member.require(PLANNERS)?;
    if period.to < period.from || period.to - period.from > Duration::days(62) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, period.center_id).await?;
    let rows: Vec<(Uuid, Uuid, Uuid, String, Date)> = sqlx::query_as(
        "select a.id, a.point_id, a.membership_id, u.display_name, a.due_on
         from assignment a
         join membership m on m.id = a.membership_id
         join app_user u on u.id = m.user_id
         where a.center_id = $1 and a.due_on between $2 and $3 and a.cancelled_at is null
         order by a.due_on, a.id",
    )
    .bind(period.center_id)
    .bind(period.from)
    .bind(period.to)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, point_id, person_id, person_name, due_on)| Assignment {
                id,
                point_id,
                person_id,
                person_name,
                due_on,
            })
            .collect(),
    ))
}

async fn field_people(
    State(app): State<App>,
    member: Member,
    Path(center): Path<Uuid>,
) -> Result<Json<Vec<FieldPerson>>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center).await?;
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select m.id, u.display_name
         from membership m
         join membership_center mc on mc.membership_id = m.id and mc.center_id = $1
         join app_user u on u.id = m.user_id
         where m.organization_id = $2 and m.role = 'field' and m.is_active and u.is_active
         order by u.display_name",
    )
    .bind(center)
    .bind(member.organization)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(|(id, display_name)| FieldPerson { id, display_name }).collect()))
}

async fn create(
    State(app): State<App>,
    member: Member,
    Json(new): Json<NewAssignments>,
) -> Result<Json<AssignmentsSaved>> {
    member.require(PLANNERS)?;
    if new.weeks == 0 || new.weeks > MAX_WEEKS {
        return Err(ApiError::Invalid("invalid_weeks"));
    }
    if new.point_ids.is_empty() || new.point_ids.len() > MAX_IMPORT_ROWS {
        return Err(ApiError::Invalid("no_points"));
    }
    let mut point_ids = new.point_ids;
    point_ids.sort_unstable();
    point_ids.dedup();

    let mut tx = member.begin(&app).await?;
    can_plan(&mut tx, &member, new.center_id, new.person_id, new.due_on).await?;
    let known: Vec<Uuid> = sqlx::query_scalar(
        "select id from sampling_point where id = any($1) and center_id = $2 and is_active order by id for share",
    )
    .bind(&point_ids)
    .bind(new.center_id)
    .fetch_all(&mut *tx)
    .await?;
    if known.len() != point_ids.len() {
        return Err(ApiError::Invalid("unknown_point"));
    }

    let visits: Vec<(Uuid, Date)> = (0..i64::from(new.weeks))
        .flat_map(|week| point_ids.iter().map(move |point| (*point, new.due_on + Duration::weeks(week))))
        .collect();
    let created = sqlx::query(
        "insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, created_by)
         select id, $1, $2, point_id, $3, due_on, $4
         from unnest($5::uuid[], $6::uuid[], $7::date[]) as t (id, point_id, due_on)
         on conflict (point_id, due_on) where cancelled_at is null do nothing",
    )
    .bind(member.organization)
    .bind(new.center_id)
    .bind(new.person_id)
    .bind(member.user)
    .bind(visits.iter().map(|_| Uuid::now_v7()).collect::<Vec<_>>())
    .bind(visits.iter().map(|v| v.0).collect::<Vec<_>>())
    .bind(visits.iter().map(|v| v.1).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await?;
    let created = usize::try_from(created.rows_affected()).unwrap_or(usize::MAX);
    db::audit(&mut tx, Some(member.organization), member.user, "visits_assigned").await?;
    tx.commit().await?;
    Ok(Json(AssignmentsSaved { created, skipped: visits.len().saturating_sub(created) }))
}

/// Whether this person can be sent to this center on that day. Stays true until the end of the transaction.
pub(crate) async fn can_plan(
    conn: &mut PgConnection,
    member: &Member,
    center: Uuid,
    person: Uuid,
    due_on: Date,
) -> Result<()> {
    member.require_center(&mut *conn, center).await?;
    let today: Date = sqlx::query_scalar("select app_today()").fetch_one(&mut *conn).await?;
    if due_on < today || due_on > today + Duration::days(366) {
        return Err(ApiError::Invalid("invalid_date"));
    }
    // Locks first and questions after, so the answers cannot change until the visits are saved.
    let open: Option<bool> = sqlx::query_scalar("select is_active from center where id = $1 for share")
        .bind(center)
        .fetch_optional(&mut *conn)
        .await?;
    if open != Some(true) {
        return Err(ApiError::Invalid("unknown_center"));
    }
    sqlx::query("select id from membership where id = $1 for share").bind(person).execute(&mut *conn).await?;
    let assignable: bool = sqlx::query_scalar(
        "select exists (select 1 from membership m
                        join membership_center mc on mc.membership_id = m.id and mc.center_id = $2
                        where m.id = $1 and m.organization_id = $3 and m.role = 'field' and m.is_active)",
    )
    .bind(person)
    .bind(center)
    .bind(member.organization)
    .fetch_one(&mut *conn)
    .await?;
    if !assignable {
        return Err(ApiError::Invalid("unknown_person"));
    }
    Ok(())
}

async fn cancel(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    let center: Uuid =
        sqlx::query_scalar("select center_id from assignment where id = $1 and cancelled_at is null for update")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center).await?;
    sqlx::query("update assignment set cancelled_at = now() where id = $1").bind(id).execute(&mut *tx).await?;
    db::audit(&mut tx, Some(member.organization), member.user, "visit_cancelled").await?;
    tx.commit().await?;
    Ok(Json(()))
}

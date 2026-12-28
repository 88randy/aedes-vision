use aedes_domain::{
    access::{Center, Role},
    people::{CenterChange, NewCenter},
    text,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, put},
};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
};

pub fn routes() -> Router<App> {
    Router::new().route("/centers", get(list).post(create)).route("/centers/{id}", put(change))
}

async fn list(State(app): State<App>, member: Member) -> Result<Json<Vec<Center>>> {
    let mut tx = member.begin(&app).await?;
    // Admins also see inactive centers, to activate them again.
    let rows: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "select id, code, name, is_active from center c
         where $1 or (is_active and exists (select 1 from membership_center mc
                                            where mc.center_id = c.id and mc.membership_id = $2))
         order by is_active desc, name",
    )
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(|(id, code, name, is_active)| Center { id, code, name, is_active }).collect()))
}

async fn create(State(app): State<App>, member: Member, Json(new): Json<NewCenter>) -> Result<Json<Center>> {
    member.require(&[Role::Admin])?;
    let code = text::code(&new.code).map_err(ApiError::Invalid)?;
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    let id = Uuid::now_v7();
    let mut tx = member.begin(&app).await?;
    sqlx::query("insert into center (id, organization_id, code, name) values ($1, $2, $3, $4)")
        .bind(id)
        .bind(member.organization)
        .bind(&code)
        .bind(&name)
        .execute(&mut *tx)
        .await
        .map_err(taken("code_taken"))?;
    db::audit(&mut tx, Some(member.organization), member.user, "center_created").await?;
    tx.commit().await?;
    Ok(Json(Center { id, code, name, is_active: true }))
}

async fn change(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<CenterChange>,
) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let name = text::name(&change.name).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let updated = sqlx::query("update center set name = $2, is_active = $3 where id = $1")
        .bind(id)
        .bind(name)
        .bind(change.is_active)
        .execute(&mut *tx)
        .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    if !change.is_active {
        // Nobody could see or cancel them once the center is closed.
        sqlx::query(
            "update assignment set cancelled_at = now()
             where center_id = $1 and cancelled_at is null and due_on >= app_today()",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    db::audit(&mut tx, Some(member.organization), member.user, "center_changed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

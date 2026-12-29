use aedes_domain::{
    access::{Center, CenterPlace, Home, Role},
    people::{CenterChange, NewCenter},
    text,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, put},
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
    organizations::known_zone,
};

pub fn routes() -> Router<App> {
    Router::new().route("/centers", get(list).post(create)).route("/centers/{id}", put(change))
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    code: String,
    name: String,
    is_active: bool,
    time_zone: Option<String>,
    daily_goal: Option<i32>,
    work_days: Option<Vec<i16>>,
    home_latitude: Option<f64>,
    home_longitude: Option<f64>,
    home_zoom: Option<f64>,
}

impl From<Row> for Center {
    fn from(row: Row) -> Self {
        let home = row.home_latitude.zip(row.home_longitude).zip(row.home_zoom);
        Self {
            id: row.id,
            code: row.code,
            name: row.name,
            is_active: row.is_active,
            place: CenterPlace {
                time_zone: row.time_zone,
                daily_goal: row.daily_goal,
                work_days: row.work_days,
                home: home.map(|((latitude, longitude), zoom)| Home { latitude, longitude, zoom }),
            },
        }
    }
}

async fn list(State(app): State<App>, member: Member) -> Result<Json<Vec<Center>>> {
    let mut tx = member.begin(&app).await?;
    // Admins also see inactive centers, to activate them again.
    let rows: Vec<Row> = sqlx::query_as(
        "select id, code, name, is_active, time_zone, daily_goal, work_days, home_latitude, home_longitude, home_zoom
         from center c
         where $1 or (is_active and exists (select 1 from membership_center mc
                                            where mc.center_id = c.id and mc.membership_id = $2))
         order by is_active desc, name",
    )
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(Center::from).collect()))
}

async fn save_place(conn: &mut PgConnection, center: Uuid, mut place: CenterPlace) -> Result<CenterPlace> {
    if !place.is_valid() {
        return Err(ApiError::Invalid("invalid_center"));
    }
    if let Some(zone) = place.time_zone {
        place.time_zone = Some(known_zone(&mut *conn, &zone).await?);
    }
    sqlx::query(
        "update center set time_zone = $2, daily_goal = $3, work_days = $4, home_latitude = $5, home_longitude = $6,
                home_zoom = $7
         where id = $1",
    )
    .bind(center)
    .bind(&place.time_zone)
    .bind(place.daily_goal)
    .bind(&place.work_days)
    .bind(place.home.map(|home| home.latitude))
    .bind(place.home.map(|home| home.longitude))
    .bind(place.home.map(|home| home.zoom))
    .execute(conn)
    .await?;
    Ok(place)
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
    let place = save_place(&mut tx, id, new.place).await?;
    db::audit(&mut tx, Some(member.organization), member.user, "center_created").await?;
    tx.commit().await?;
    Ok(Json(Center { id, code, name, is_active: true, place }))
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
    save_place(&mut tx, id, change.place).await?;
    if !change.is_active {
        // Nobody could see or cancel them once the center is closed.
        for statement in [
            "update assignment set cancelled_at = now()
             where center_id = $1 and cancelled_at is null and due_on >= app_today($1)",
            "update release_plan set cancelled_at = now()
             where center_id = $1 and cancelled_at is null and due_on >= app_today($1)",
        ] {
            sqlx::query(statement).bind(id).execute(&mut *tx).await?;
        }
    }
    db::audit(&mut tx, Some(member.organization), member.user, "center_changed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

//! Sampling points: list, edit and import.

use std::collections::HashSet;

use aedes_domain::{
    access::Role,
    deeds::Deed,
    points::{
        CleanPoint, ImportReport, ImportRequest, MAX_IMPORT_ROWS, NewPoint, Point, PointChange, RawPoint, RowProblem,
    },
    territory::Kind,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    routing::{get, post, put},
};
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
    territory,
};

pub fn routes() -> Router<App> {
    Router::new().route("/points", get(list).post(create)).route("/points/{id}", put(change))
}

/// Apart because a file is larger than any other request.
pub fn import_route() -> Router<App> {
    Router::new().route("/points/import", post(import)).layer(DefaultBodyLimit::max(2 * 1024 * 1024))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    code: String,
    name: String,
    latitude: f64,
    longitude: f64,
    is_active: bool,
    quadrant_id: Option<Uuid>,
}

async fn list(State(app): State<App>, member: Member, Query(query): Query<InCenter>) -> Result<Json<Vec<Point>>> {
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, query.center_id).await?;
    let rows: Vec<Row> = sqlx::query_as(
        "select p.id, p.code, p.name, p.latitude, p.longitude, p.is_active, b.quadrant_id
         from sampling_point p left join area b on b.id = p.block_id where p.center_id = $1 order by p.code",
    )
    .bind(query.center_id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| Point {
                id: row.id,
                code: row.code,
                name: row.name,
                latitude: row.latitude,
                longitude: row.longitude,
                is_active: row.is_active,
                quadrant_id: row.quadrant_id,
            })
            .collect(),
    ))
}

/// Expects the territory lock.
async fn insert(conn: &mut PgConnection, member: &Member, center: Uuid, points: &[CleanPoint]) -> Result<Vec<Uuid>> {
    let ids: Vec<Uuid> = points.iter().map(|_| Uuid::now_v7()).collect();
    sqlx::query(
        "insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude)
         select id, $1, $2, code, name, latitude, longitude
         from unnest($3::uuid[], $4::text[], $5::text[], $6::float8[], $7::float8[])
              as t (id, code, name, latitude, longitude)",
    )
    .bind(member.organization)
    .bind(center)
    .bind(&ids)
    .bind(points.iter().map(|p| p.code.as_str()).collect::<Vec<_>>())
    .bind(points.iter().map(|p| p.name.as_str()).collect::<Vec<_>>())
    .bind(points.iter().map(|p| p.latitude).collect::<Vec<_>>())
    .bind(points.iter().map(|p| p.longitude).collect::<Vec<_>>())
    .execute(&mut *conn)
    .await
    .map_err(taken("code_taken"))?;
    territory::listed(conn, member, &ids).await?;
    Ok(ids)
}

async fn create(State(app): State<App>, member: Member, Json(new): Json<NewPoint>) -> Result<Json<Uuid>> {
    member.require(&[Role::Admin])?;
    let point = new.point.clean().map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    let ids = insert(&mut tx, &member, new.center_id, &[point]).await?;
    member
        .did_with(&mut tx, Deed::PointCreated, "select code from sampling_point where id = $1", ids.first().copied())
        .await?;
    tx.commit().await?;
    app.look_at_streets();
    ids.first().copied().map(Json).ok_or(ApiError::Internal("point not created"))
}

async fn change(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<PointChange>,
) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let point = RawPoint {
        code: "UNCHANGED".to_owned(),
        name: change.name,
        latitude: change.latitude,
        longitude: change.longitude,
    };
    let point = point.clean().map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    let before: Option<(f64, f64, bool)> =
        sqlx::query_as("select longitude, latitude, is_active from sampling_point where id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (longitude, latitude, was_active) = before.ok_or(ApiError::NotFound)?;
    if change.is_active && !was_active {
        territory::set_active(&mut tx, &member, Kind::Sampling, &[id], true, None).await?;
    }
    let (from, to) = ([longitude, latitude], [point.longitude, point.latitude]);
    if from != to {
        if !was_active && !change.is_active {
            return Err(ApiError::Conflict("point_retired"));
        }
        territory::move_point(&mut tx, &member, id, from, to).await?;
    }
    if was_active && !change.is_active {
        territory::set_active(&mut tx, &member, Kind::Sampling, &[id], false, None).await?;
    }
    sqlx::query("update sampling_point set name = $2 where id = $1")
        .bind(id)
        .bind(point.name)
        .execute(&mut *tx)
        .await?;
    member.did_with(&mut tx, Deed::PointChanged, "select code from sampling_point where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// Saves every row or none, and says what to fix in each one.
async fn import(
    State(app): State<App>,
    member: Member,
    Json(request): Json<ImportRequest>,
) -> Result<Json<ImportReport>> {
    member.require(&[Role::Admin])?;
    if request.rows.is_empty() {
        return Err(ApiError::Invalid("empty_file"));
    }
    if request.rows.len() > MAX_IMPORT_ROWS {
        return Err(ApiError::Invalid("too_many_rows"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, request.center_id).await?;
    db::lock_territory(&mut tx, member.organization).await?;

    let cleaned: Vec<_> = request.rows.iter().map(RawPoint::clean).collect();
    let codes: Vec<&str> = cleaned.iter().flatten().map(|p| p.code.as_str()).collect();
    let existing: Vec<String> = sqlx::query_scalar("select code from sampling_point where code = any($1)")
        .bind(codes)
        .fetch_all(&mut *tx)
        .await?;
    let existing: HashSet<String> = existing.into_iter().collect();
    let mut seen = HashSet::new();
    let mut points = Vec::with_capacity(cleaned.len());
    let mut problems = Vec::new();
    for (index, row) in cleaned.into_iter().enumerate() {
        let problem = match row {
            Err(code) => code,
            Ok(point) if existing.contains(&point.code) => "code_taken",
            Ok(point) if !seen.insert(point.code.clone()) => "repeated_code",
            Ok(point) => {
                points.push(point);
                continue;
            }
        };
        problems.push(RowProblem { index, code: problem.to_owned() });
    }
    let saved = request.save && problems.is_empty();
    if saved {
        insert(&mut tx, &member, request.center_id, &points).await?;
        member
            .did_with(&mut tx, Deed::PointsImported, "select name from center where id = $1", request.center_id)
            .await?;
        tx.commit().await?;
        app.look_at_streets();
    }
    Ok(Json(ImportReport { problems, saved }))
}

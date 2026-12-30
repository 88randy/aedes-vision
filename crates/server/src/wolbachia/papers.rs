//! Files of a shipment: the receipt of the courier and what the laboratory signed.

use aedes_domain::{
    deeds::Deed,
    text,
    wolbachia::{MAX_PAPERS, Paper},
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::header,
    response::IntoResponse,
    routing::post,
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{READERS, TESTERS, shipments::lock};
use crate::{
    App,
    auth::Member,
    error::{ApiError, Result},
};

/// Apart, because it takes more than other requests.
pub fn upload_route() -> Router<App> {
    Router::new().route("/pcr/shipments/{id}/papers", post(add))
}

pub async fn of(conn: &mut PgConnection, shipment: Uuid) -> Result<Vec<Paper>> {
    let rows: Vec<(Uuid, String, bool, String, OffsetDateTime)> = sqlx::query_as(
        "select f.id, f.name, f.is_pdf, who.name, f.created_at
         from pcr_file f join person who on who.id = f.created_by
         where f.shipment_id = $1 and f.voided_at is null order by f.created_at, f.id",
    )
    .bind(shipment)
    .fetch_all(conn)
    .await?;
    let paper = |(id, name, is_pdf, added_by, added_at)| Paper { id, name, is_pdf, added_by, added_at };
    Ok(rows.into_iter().map(paper).collect())
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

async fn add(
    State(app): State<App>,
    member: Member,
    Path(shipment): Path<Uuid>,
    Query(Named { name }): Query<Named>,
    upload: Body,
) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let name = text::name(&name).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    has_room(&mut tx, &member, shipment).await?;
    // Nothing stays open in the database while the file is stored.
    tx.commit().await?;
    // Apart from the request, so losing the connection halfway does not leave a file without its record.
    let saved = tokio::spawn(async move {
        let (id, is_pdf) = app.photos.save_paper(member.organization, upload).await?;
        let recorded = record(&app, &member, shipment, &name, id, is_pdf).await;
        if recorded.is_err() {
            app.photos.forget_paper(member.organization, id, is_pdf).await;
        }
        recorded
    });
    saved.await.map_err(|_| ApiError::Internal("paper"))?.map(Json)
}

async fn has_room(conn: &mut PgConnection, member: &Member, shipment: Uuid) -> Result<()> {
    lock(&mut *conn, member, shipment).await?;
    let count: i64 = sqlx::query_scalar("select count(*) from pcr_file where shipment_id = $1 and voided_at is null")
        .bind(shipment)
        .fetch_one(conn)
        .await?;
    if usize::try_from(count).is_ok_and(|count| count < MAX_PAPERS) {
        Ok(())
    } else {
        Err(ApiError::Conflict("too_many_papers"))
    }
}

async fn record(app: &App, member: &Member, shipment: Uuid, name: &str, id: Uuid, is_pdf: bool) -> Result<()> {
    let mut tx = member.begin(app).await?;
    // Someone may have voided the shipment, or added more, while this one travelled.
    has_room(&mut tx, member, shipment).await?;
    sqlx::query(
        "insert into pcr_file (id, organization_id, shipment_id, name, is_pdf, created_by)
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(shipment)
    .bind(name)
    .bind(is_pdf)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_with(&mut tx, Deed::PaperAdded, "select code from pcr_shipment where id = $1", shipment).await?;
    tx.commit().await?;
    Ok(())
}

async fn find(conn: &mut PgConnection, member: &Member, id: Uuid) -> Result<bool> {
    let found: Option<(Uuid, bool)> = sqlx::query_as(
        "select e.center_id, f.is_pdf from pcr_file f join pcr_shipment e on e.id = f.shipment_id
         where f.id = $1 and f.voided_at is null",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let (center, is_pdf) = found.ok_or(ApiError::NotFound)?;
    member.require_center(conn, center).await?;
    Ok(is_pdf)
}

pub async fn read(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    let is_pdf = find(&mut tx, &member, id).await?;
    tx.commit().await?;
    let file = app.photos.read_paper(member.organization, id, is_pdf).await?;
    // Someone else wrote the PDF, so it is saved and not opened as a page of this site.
    let (kind, place) =
        if is_pdf { ("application/pdf", "attachment; filename=\"documento.pdf\"") } else { ("image/jpeg", "inline") };
    Ok(([(header::CONTENT_TYPE, kind), (header::CONTENT_DISPOSITION, place)], file))
}

/// It stops showing. The file is kept.
pub async fn void(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let mut tx = member.begin(&app).await?;
    find(&mut tx, &member, id).await?;
    sqlx::query("update pcr_file set voided_at = now(), voided_by = $2 where id = $1 and voided_at is null")
        .bind(id)
        .bind(member.membership)
        .execute(&mut *tx)
        .await?;
    member
        .did_with(
            &mut tx,
            Deed::PaperRemoved,
            "select e.code from pcr_file f join pcr_shipment e on e.id = f.shipment_id where f.id = $1",
            id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

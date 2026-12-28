//! Receiving bags and counting eggs.

use aedes_domain::{
    access::Role,
    lab::{Bag, EggCount, MAX_MARKS, Mark, NewCount, PendingBag, Photo},
    text,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::header,
    response::IntoResponse,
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

const COUNTERS: &[Role] = &[Role::Lab, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/lab/bags", get(pending))
        .route("/lab/bags/{code}/receive", post(receive))
        .route("/lab/visits/{id}/return", post(give_back))
        .route("/lab/visits/{id}/photos", post(add_photo))
        .route("/lab/photos/{id}", get(photo))
}

/// Apart because thousands of marks are larger than any other form.
pub fn count_route() -> Router<App> {
    Router::new().route("/lab/counts", post(count)).layer(DefaultBodyLimit::max(256 * 1024))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

async fn pending(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Vec<PendingBag>>> {
    member.require(COUNTERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let rows: Vec<(String, String, OffsetDateTime, bool)> = sqlx::query_as(
        "select v.bag_code, p.name, v.happened_at, r.visit_id is not null
         from visit v
         join sampling_point p on p.id = v.point_id
         left join bag_receipt r on r.visit_id = v.id
         where v.center_id = $1 and v.result = 'collected' and v.voided_at is null
           and not exists (select 1 from egg_count c where c.visit_id = v.id and c.voided_at is null)
         order by r.received_at, v.happened_at, v.id limit 1000",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(code, point_name, collected_at, is_received)| PendingBag {
                code,
                point_name,
                collected_at,
                is_received,
            })
            .collect(),
    ))
}

/// Scanning a bag receives it. Scanning it again only opens it.
async fn receive(State(app): State<App>, member: Member, Path(code): Path<String>) -> Result<Json<Bag>> {
    member.require(COUNTERS)?;
    let code = text::code(&code).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let visit: Option<(Uuid, Uuid)> =
        sqlx::query_as("select id, center_id from visit where bag_code = $1 and voided_at is null")
            .bind(&code)
            .fetch_optional(&mut *tx)
            .await?;
    let (visit, center) = visit.ok_or(ApiError::Invalid("unknown_bag"))?;
    if let Err(error) = member.require_center(&mut tx, center).await {
        return Err(if matches!(error, ApiError::NotFound) { ApiError::Invalid("unknown_bag") } else { error });
    }
    sqlx::query(
        "insert into bag_receipt (visit_id, organization_id, received_by) values ($1, $2, $3)
         on conflict (visit_id) do nothing",
    )
    .bind(visit)
    .bind(member.organization)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    let bag = read(&mut tx, visit).await?;
    tx.commit().await?;
    Ok(Json(bag))
}

type CountRow = (Uuid, Vec<i32>, Vec<i32>, String, OffsetDateTime, Option<String>);

async fn read(conn: &mut PgConnection, visit: Uuid) -> Result<Bag> {
    let (code, point_code, point_name, collected_by, collected_at, has_eggs): (
        String,
        String,
        String,
        String,
        OffsetDateTime,
        bool,
    ) = sqlx::query_as(
        "select v.bag_code, p.code, p.name, u.display_name, v.happened_at, v.has_eggs
         from visit v
         join sampling_point p on p.id = v.point_id
         join membership m on m.id = v.membership_id
         join app_user u on u.id = m.user_id
         where v.id = $1",
    )
    .bind(visit)
    .fetch_one(&mut *conn)
    .await?;
    let photo: Option<(Uuid, i32, i32)> = sqlx::query_as(
        "select p.id, p.width, p.height
         from photo p left join egg_count c on c.photo_id = p.id and c.voided_at is null
         where p.visit_id = $1 order by c.id is null, p.id desc limit 1",
    )
    .bind(visit)
    .fetch_optional(&mut *conn)
    .await?;
    let counts: Vec<CountRow> = sqlx::query_as(
        "select c.id, c.mark_x, c.mark_y, u.display_name, c.counted_at, c.void_reason
         from egg_count c join membership m on m.id = c.counted_by join app_user u on u.id = m.user_id
         where c.visit_id = $1 order by c.voided_at desc nulls first",
    )
    .bind(visit)
    .fetch_all(conn)
    .await?;
    Ok(Bag {
        visit_id: visit,
        code,
        point_code,
        point_name,
        collected_by,
        collected_at,
        has_eggs,
        photo: photo.map(|(id, width, height)| Photo { id, width, height }),
        counts: counts
            .into_iter()
            .map(|(id, xs, ys, counted_by, counted_at, void_reason)| EggCount {
                id,
                marks: xs.into_iter().zip(ys).map(|(x, y)| Mark { x, y }).collect(),
                counted_by,
                counted_at,
                void_reason,
            })
            .collect(),
    })
}

/// The visit has to be a received bag of a center within reach.
async fn require_received(member: &Member, conn: &mut PgConnection, visit: Uuid) -> Result<()> {
    let center: Option<Uuid> = sqlx::query_scalar(
        "select v.center_id from visit v join bag_receipt r on r.visit_id = v.id
         where v.id = $1 and v.voided_at is null for share of v",
    )
    .bind(visit)
    .fetch_optional(&mut *conn)
    .await?;
    member.require_center(conn, center.ok_or(ApiError::NotFound)?).await
}

async fn add_photo(
    State(app): State<App>,
    member: Member,
    Path(visit): Path<Uuid>,
    upload: Body,
) -> Result<Json<Photo>> {
    member.require(COUNTERS)?;
    let mut tx = member.begin(&app).await?;
    require_received(&member, &mut tx, visit).await?;
    // Nothing stays open in the database while the photo is drawn and stored.
    tx.commit().await?;
    // Apart from the request, so losing the connection halfway does not leave a file without its record.
    let saved = tokio::spawn(async move {
        let photo = app.photos.save(member.organization, upload).await?;
        let recorded = record_photo(&app, &member, visit, &photo).await;
        if recorded.is_err() {
            app.photos.forget(member.organization, photo.id).await;
        }
        recorded.map(|()| photo)
    });
    saved.await.map_err(|_| ApiError::Internal("photo"))?.map(Json)
}

async fn record_photo(app: &App, member: &Member, visit: Uuid, photo: &Photo) -> Result<()> {
    let mut tx = member.begin(app).await?;
    // Someone may have undone the reception while the photo travelled.
    require_received(member, &mut tx, visit).await?;
    sqlx::query(
        "insert into photo (id, organization_id, visit_id, width, height, created_by) values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(photo.id)
    .bind(member.organization)
    .bind(visit)
    .bind(photo.width)
    .bind(photo.height)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Undoes a reception made with the wrong code, before there is any work on the bag.
async fn give_back(State(app): State<App>, member: Member, Path(visit): Path<Uuid>) -> Result<Json<()>> {
    member.require(COUNTERS)?;
    let mut tx = member.begin(&app).await?;
    // Waits for a photo that is being saved.
    sqlx::query("select 1 from visit where id = $1 for update").bind(visit).execute(&mut *tx).await?;
    require_received(&member, &mut tx, visit).await?;
    let undone = sqlx::query(
        "delete from bag_receipt r where r.visit_id = $1
         and not exists (select 1 from photo p where p.visit_id = r.visit_id)",
    )
    .bind(visit)
    .execute(&mut *tx)
    .await?;
    if undone.rows_affected() == 0 {
        return Err(ApiError::Conflict("already_started"));
    }
    db::audit(&mut tx, Some(member.organization), member.user, "bag_returned").await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn photo(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    member.require(&[Role::Lab, Role::Supervisor, Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let center: Option<Uuid> =
        sqlx::query_scalar("select v.center_id from photo p join visit v on v.id = p.visit_id where p.id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    member.require_center(&mut tx, center.ok_or(ApiError::NotFound)?).await?;
    tx.commit().await?;
    let jpeg = app.photos.read(member.organization, id).await?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], jpeg))
}

async fn count(State(app): State<App>, member: Member, Json(new): Json<NewCount>) -> Result<Json<()>> {
    member.require(COUNTERS)?;
    if new.marks.len() > MAX_MARKS {
        return Err(ApiError::Invalid("too_many_marks"));
    }
    let mut tx = member.begin(&app).await?;
    require_received(&member, &mut tx, new.visit_id).await?;
    let size: Option<(i32, i32)> = sqlx::query_as("select width, height from photo where id = $1 and visit_id = $2")
        .bind(new.photo_id)
        .bind(new.visit_id)
        .fetch_optional(&mut *tx)
        .await?;
    let (width, height) = size.ok_or(ApiError::NotFound)?;
    if new.marks.iter().any(|m| !(0..=width).contains(&m.x) || !(0..=height).contains(&m.y)) {
        return Err(ApiError::Invalid("invalid_mark"));
    }
    let xs: Vec<i32> = new.marks.iter().map(|m| m.x).collect();
    let ys: Vec<i32> = new.marks.iter().map(|m| m.y).collect();
    // The answer to the first try can get lost.
    let repeated: bool = sqlx::query_scalar(
        "select exists (select 1 from egg_count where visit_id = $1 and photo_id = $2 and mark_x = $3 and mark_y = $4
                        and counted_by = $5 and voided_at is null and id is distinct from $6)",
    )
    .bind(new.visit_id)
    .bind(new.photo_id)
    .bind(&xs)
    .bind(&ys)
    .bind(member.membership)
    .bind(new.corrects.as_ref().map(|c| c.count_id))
    .fetch_one(&mut *tx)
    .await?;
    if repeated {
        return Ok(Json(()));
    }
    if let Some(correction) = &new.corrects {
        let reason = correction.reason.trim();
        if !(3..=300).contains(&reason.chars().count()) {
            return Err(ApiError::Invalid("invalid_reason"));
        }
        let voided = sqlx::query(
            "update egg_count set voided_at = now(), voided_by = $3, void_reason = $4
             where id = $1 and visit_id = $2 and voided_at is null",
        )
        .bind(correction.count_id)
        .bind(new.visit_id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
        if voided.rows_affected() == 0 {
            return Err(ApiError::Conflict("already_corrected"));
        }
        db::audit(&mut tx, Some(member.organization), member.user, "count_corrected").await?;
    }
    sqlx::query(
        "insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by)
         values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(new.visit_id)
    .bind(new.photo_id)
    .bind(xs)
    .bind(ys)
    .bind(member.membership)
    .execute(&mut *tx)
    .await
    .map_err(taken("already_counted"))?;
    tx.commit().await?;
    Ok(Json(()))
}

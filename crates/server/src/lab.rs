//! Receiving bags and counting eggs.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    filters::Page,
    lab::{Bag, BagsLeft, EggCount, MAX_MARKS, Mark, NewCount, PendingBag, Photo},
    text,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::header,
    response::IntoResponse,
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
};

const COUNTERS: &[Role] = &[Role::Lab, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/lab/bags", get(pending))
        .route("/lab/bags/count", get(left))
        .route("/lab/bags/{code}/receive", post(receive))
        .route("/lab/visits/{id}/return", post(give_back))
        .route("/lab/photos/{id}", get(photo))
        .route("/lab/counts", post(count))
}

/// Apart because a photo is larger than any other request. Its limit is where it is read.
pub fn photo_route() -> Router<App> {
    Router::new().route("/lab/visits/{id}/photos", post(add_photo))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

async fn left(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<BagsLeft>> {
    member.require(COUNTERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let (to_count, on_the_way) = sqlx::query_as(
        "select count(r.visit_id), count(*) - count(r.visit_id)
         from visit v left join bag_receipt r on r.visit_id = v.id
         where v.center_id = $1 and v.result = 'collected' and v.voided_at is null
           and not exists (select 1 from egg_count c where c.visit_id = v.id and c.voided_at is null)",
    )
    .bind(center_id)
    .fetch_one(&mut *tx)
    .await?;
    Ok(Json(BagsLeft { to_count, on_the_way }))
}

#[derive(Deserialize)]
struct Search {
    center_id: Uuid,
    /// Already in the lab, or still on its way.
    #[serde(default)]
    on_the_way: bool,
    text: Option<String>,
    /// When it was collected.
    from: Option<Date>,
    to: Option<Date>,
    eggs: Option<bool>,
    quadrant: Option<OrNone>,
    person: Option<Uuid>,
    after: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct BagRow {
    visit_id: Uuid,
    code: String,
    point_code: String,
    point_name: String,
    collected_by: String,
    collected_at: OffsetDateTime,
    has_eggs: bool,
}

/// The ones that have waited the most go first.
async fn pending(
    State(app): State<App>,
    member: Member,
    Query(search): Query<Search>,
) -> Result<Json<Page<PendingBag>>> {
    member.require(COUNTERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let quadrant = search.quadrant.unwrap_or_default();
    let rows: Vec<BagRow> = sqlx::query_as(
        "select v.id as visit_id, v.bag_code as code, p.code as point_code, p.name as point_name,
                who.name as collected_by, v.happened_at as collected_at, coalesce(v.has_eggs, false) as has_eggs
         from visit v
         join center_calendar o on o.center_id = v.center_id
         join sampling_point p on p.id = v.point_id
         join person who on who.id = v.membership_id
         left join area b on b.id = p.block_id
         left join bag_receipt r on r.visit_id = v.id
         where v.center_id = $1 and v.result = 'collected' and v.voided_at is null
           and not exists (select 1 from egg_count c where c.visit_id = v.id and c.voided_at is null)
           and (r.visit_id is null) = $2
           and is_found($3, v.bag_code, p.code, p.name, who.name)
           and ($4::date is null or v.happened_at >= $4::date::timestamp at time zone o.time_zone)
           and ($5::date is null or v.happened_at < ($5::date + 1)::timestamp at time zone o.time_zone)
           and ($6::boolean is null or coalesce(v.has_eggs, false) = $6)
           and ($7::uuid is null or b.quadrant_id = $7) and (not $8 or b.quadrant_id is null)
           and ($9::uuid is null or v.membership_id = $9)
           and ($10::uuid is null
                or (coalesce(r.received_at, v.happened_at), v.id) >
                   (select coalesce(q.received_at, a.happened_at), a.id
                    from visit a left join bag_receipt q on q.visit_id = a.id where a.id = $10))
         order by coalesce(r.received_at, v.happened_at), v.id limit $11",
    )
    .bind(search.center_id)
    .bind(search.on_the_way)
    .bind(&search.text)
    .bind(search.from)
    .bind(search.to)
    .bind(search.eggs)
    .bind(quadrant.id)
    .bind(quadrant.none)
    .bind(search.person)
    .bind(search.after)
    .bind(Page::<PendingBag>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    let bags = rows.into_iter().map(|row| PendingBag {
        visit_id: row.visit_id,
        code: row.code,
        point_code: row.point_code,
        point_name: row.point_name,
        collected_by: row.collected_by,
        collected_at: row.collected_at,
        has_eggs: row.has_eggs,
    });
    Ok(Json(Page::of(bags.collect(), |bag| bag.visit_id)))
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

#[derive(sqlx::FromRow)]
struct CountRow {
    id: Uuid,
    mark_x: Vec<i32>,
    mark_y: Vec<i32>,
    mark_width: Option<Vec<i32>>,
    mark_height: Option<Vec<i32>>,
    display_name: String,
    counted_at: OffsetDateTime,
    active_s: Option<i32>,
    hatched: Option<i32>,
    void_reason: Option<String>,
}

fn marks(count: &CountRow) -> Vec<Mark> {
    let side = |sides: &Option<Vec<i32>>, i: usize| sides.as_ref().and_then(|sides| sides.get(i)).copied();
    let places = count.mark_x.iter().zip(&count.mark_y).enumerate();
    let mark = |(i, (&x, &y))| {
        let size = side(&count.mark_width, i).zip(side(&count.mark_height, i)).filter(|(width, _)| *width > 0);
        Mark { x, y, size }
    };
    places.map(mark).collect()
}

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
        "select c.id, c.mark_x, c.mark_y, c.mark_width, c.mark_height, u.display_name, c.counted_at, c.active_s, c.hatched, c.void_reason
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
            .map(|c| EggCount {
                id: c.id,
                marks: marks(&c),
                counted_by: c.display_name,
                counted_at: c.counted_at,
                active_s: c.active_s,
                hatched: c.hatched,
                void_reason: c.void_reason,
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
    member
        .did_with(
            &mut tx,
            Deed::BagReturned,
            "select p.code from visit v join sampling_point p on p.id = v.point_id where v.id = $1",
            visit,
        )
        .await?;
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
    // Hatched eggs are a part of the eggs counted, never more.
    if new.hatched.is_some_and(|hatched| hatched < 0 || hatched as usize > new.marks.len()) {
        return Err(ApiError::Invalid("invalid_hatched"));
    }
    if !new.marks.iter().all(|mark| mark.fits(width, height)) {
        return Err(ApiError::Invalid("invalid_mark"));
    }
    let xs: Vec<i32> = new.marks.iter().map(|m| m.x).collect();
    let ys: Vec<i32> = new.marks.iter().map(|m| m.y).collect();
    let has_boxes = new.marks.iter().any(|m| m.size.is_some());
    let sizes = |side: fn((i32, i32)) -> i32| -> Option<Vec<i32>> {
        has_boxes.then(|| new.marks.iter().map(|m| m.size.map_or(0, side)).collect())
    };
    let (widths, heights) = (sizes(|size| size.0), sizes(|size| size.1));
    // Nobody works more than a day on one photo without a pause.
    let active = new.active_s.map(|seconds| seconds.clamp(0, 86_400));
    // The answer to the first try can get lost.
    let repeated: bool = sqlx::query_scalar(
        "select exists (select 1 from egg_count where visit_id = $1 and photo_id = $2 and mark_x = $3 and mark_y = $4
                        and counted_by = $5 and voided_at is null and id is distinct from $6
                        and mark_width is not distinct from $7 and mark_height is not distinct from $8)",
    )
    .bind(new.visit_id)
    .bind(new.photo_id)
    .bind(&xs)
    .bind(&ys)
    .bind(member.membership)
    .bind(new.corrects.as_ref().map(|c| c.count_id))
    .bind(&widths)
    .bind(&heights)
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
    }
    sqlx::query(
        "insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by,
                                mark_width, mark_height, active_s, hatched)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(new.visit_id)
    .bind(new.photo_id)
    .bind(xs)
    .bind(ys)
    .bind(member.membership)
    .bind(widths)
    .bind(heights)
    .bind(active)
    .bind(new.hatched)
    .execute(&mut *tx)
    .await
    .map_err(taken("already_counted"))?;
    let deed = if new.corrects.is_some() { Deed::CountCorrected } else { Deed::CountSaved };
    member
        .did_with(
            &mut tx,
            deed,
            "select p.code from visit v join sampling_point p on p.id = v.point_id where v.id = $1",
            new.visit_id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

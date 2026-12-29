//! The organization itself: its name, its country and its logo.

use aedes_domain::{
    access::{Me, Role, SecondFactor},
    region::{self, Language, MAX_LOGO_BYTES, Organization, OrganizationChange, Progress, Region, Units},
    text,
    week::WeekStart,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::header,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use image::{ImageFormat, ImageReader, Limits};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    App,
    auth::{self, Member, Session},
    db,
    error::{ApiError, Result},
};

const LONGEST_LOGO_SIDE: u32 = 1024;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/organizations", post(create))
        .route("/organization", get(show).put(change))
        .route("/organization/progress", get(progress))
        .route(
            "/organization/logo",
            get(logo).put(change_logo).delete(remove_logo).layer(DefaultBodyLimit::max(MAX_LOGO_BYTES)),
        )
}

#[derive(sqlx::FromRow)]
pub(crate) struct RegionRow {
    country: String,
    time_zone: String,
    language: String,
    units: String,
    currency: String,
    week_start: i16,
}

impl RegionRow {
    pub(crate) fn read(self) -> Result<Region> {
        Ok(Region {
            country: self.country,
            time_zone: self.time_zone,
            language: Language::parse(&self.language).ok_or(ApiError::Internal("unknown language"))?,
            units: Units::parse(&self.units).ok_or(ApiError::Internal("unknown units"))?,
            currency: self.currency,
            week_start: WeekStart::from_number(self.week_start),
        })
    }

    pub(crate) async fn of_organization(conn: &mut PgConnection) -> Result<Region> {
        let row: Self = sqlx::query_as(
            "select country, time_zone, language, units, currency, week_start
             from organization where organization_id = app_organization_id()",
        )
        .fetch_one(conn)
        .await?;
        row.read()
    }
}

/// The name that the database knows for a time zone.
pub(crate) async fn known_zone(conn: &mut PgConnection, name: &str) -> Result<String> {
    let name = region::time_zone(name);
    let is_known: bool = sqlx::query_scalar("select exists (select 1 from pg_timezone_names where name = $1)")
        .bind(name)
        .fetch_one(conn)
        .await?;
    if is_known { Ok(name.to_owned()) } else { Err(ApiError::Invalid("invalid_time_zone")) }
}

async fn save(conn: &mut PgConnection, change: &OrganizationChange) -> Result<()> {
    let name = text::name(&change.name).map_err(ApiError::Invalid)?;
    let region = &change.region;
    if !region.is_valid() {
        return Err(ApiError::Invalid("invalid_region"));
    }
    let zone = known_zone(&mut *conn, &region.time_zone).await?;
    sqlx::query(
        "update organization set name = $1, country = $2, time_zone = $3, language = $4, units = $5, currency = $6,
                week_start = $7, loan_terms = case when loan_terms = any($8) then $9 else loan_terms end
         where organization_id = app_organization_id()",
    )
    .bind(name)
    .bind(&region.country)
    .bind(zone)
    .bind(region.language.as_str())
    .bind(region.units.as_str())
    .bind(&region.currency)
    .bind(region.week_start.number())
    .bind(Language::ALL.map(Language::loan_terms).to_vec())
    .bind(region.language.loan_terms())
    .execute(conn)
    .await?;
    Ok(())
}

/// Only for who operates the server, who becomes the first admin and invites the others.
async fn create(State(app): State<App>, mut session: Session, Json(new): Json<OrganizationChange>) -> Result<Json<Me>> {
    if session.second_factor != SecondFactor::Done {
        return Err(ApiError::SecondFactorRequired);
    }
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    let id = Uuid::now_v7();
    let mut tx = db::begin(&app.pool, session.user, Some(id)).await?;
    let is_allowed: bool = sqlx::query_scalar("select create_organization($1, $2, $3)")
        .bind(id)
        .bind(name)
        .bind(Uuid::now_v7())
        .fetch_one(&mut *tx)
        .await?;
    if !is_allowed {
        return Err(ApiError::Forbidden);
    }
    save(&mut tx, &new).await?;
    db::audit(&mut tx, Some(id), session.user, "organization_created").await?;
    db::identify(&mut tx, session.user, None).await?;
    // Someone without organizations did not need the second factor until now.
    let session_now = Session::load(&mut tx, session.user, session.token_hash.clone()).await?;
    session.second_factor = session_now.second_factor;
    auth::activate(&mut tx, &session, id).await?;
    session.organization = Some(id);
    let me = auth::describe(&mut tx, &session).await?;
    tx.commit().await?;
    Ok(Json(me))
}

async fn show(State(app): State<App>, member: Member) -> Result<Json<Organization>> {
    let mut tx = member.begin(&app).await?;
    let region = RegionRow::of_organization(&mut tx).await?;
    let (name, has_logo): (String, bool) = sqlx::query_as(
        "select name, exists (select 1 from organization_logo) from organization where organization_id = $1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    Ok(Json(Organization { name, region, has_logo }))
}

async fn change(State(app): State<App>, member: Member, Json(new): Json<OrganizationChange>) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    save(&mut tx, &new).await?;
    db::audit(&mut tx, Some(member.organization), member.user, "organization_changed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn progress(State(app): State<App>, member: Member) -> Result<Json<Progress>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let (centers, quadrants, points, field_people, phones, supplies, plans) = sqlx::query_as(
        "select (select count(*) from center where is_active),
                (select count(*) from area_now where kind = 'quadrant'),
                (select count(*) from sampling_point where is_active),
                (select count(*) from membership where is_active and role = 'field'),
                (select count(*) from device where connected_at is not null and revoked_at is null),
                (select count(*) from supply where is_active),
                (select count(*) from (select 1 from planned limit 1) first_ones)",
    )
    .fetch_one(&mut *tx)
    .await?;
    Ok(Json(Progress { centers, quadrants, points, field_people, phones, supplies, plans }))
}

async fn logo(State(app): State<App>, member: Member) -> Result<Response> {
    let mut tx = member.begin(&app).await?;
    let png: Option<Vec<u8>> = sqlx::query_scalar("select png from organization_logo").fetch_optional(&mut *tx).await?;
    let png = png.ok_or(ApiError::NotFound)?;
    let headers = [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, no-cache")];
    Ok((headers, png).into_response())
}

async fn change_logo(State(app): State<App>, member: Member, upload: Bytes) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let png = tokio::task::spawn_blocking(move || clean(&upload))
        .await
        .map_err(|_| ApiError::Internal("logo"))?
        .ok_or(ApiError::Invalid("invalid_logo"))?;
    let mut tx = member.begin(&app).await?;
    sqlx::query(
        "insert into organization_logo (organization_id, png) values ($1, $2)
         on conflict (organization_id) do update set png = excluded.png, changed_at = now()",
    )
    .bind(member.organization)
    .bind(png)
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "logo_changed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn remove_logo(State(app): State<App>, member: Member) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    sqlx::query("delete from organization_logo").execute(&mut *tx).await?;
    db::audit(&mut tx, Some(member.organization), member.user, "logo_removed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// Draws it again, so what is served is an image and nothing else.
fn clean(upload: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::with_format(std::io::Cursor::new(upload), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(LONGEST_LOGO_SIDE);
    limits.max_image_height = Some(LONGEST_LOGO_SIDE);
    reader.limits(limits);
    let mut png = std::io::Cursor::new(Vec::new());
    reader.decode().ok()?.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner()).filter(|png| png.len() <= MAX_LOGO_BYTES)
}

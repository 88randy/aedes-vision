//! Phones: connecting one to a person, choosing what it records and disconnecting it.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    field::{Connect, Connected, Device, DeviceChange, LocationMode, NewDevice, NewDeviceCode},
    points::FieldPerson,
    text,
};
use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts},
    routing::{get, post, put},
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App,
    auth::{Member, secrets},
    db,
    error::{ApiError, Result},
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/devices", get(list).post(create))
        .route("/devices/people", get(people))
        .route("/devices/{id}", put(change))
        .route("/devices/{id}/revoke", post(revoke))
        .route("/devices/connect", post(connect))
}

async fn list(State(app): State<App>, member: Member) -> Result<Json<Vec<Device>>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    // Codes nobody used in time are not phones.
    type Row = (Uuid, String, String, String, bool, Option<OffsetDateTime>, Option<String>, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "select d.id, d.name, u.display_name, d.location_mode::text, d.connected_at is not null, d.last_seen_at,
                d.app_name, d.app_problem is not null
         from device d join membership m on m.id = d.membership_id join app_user u on u.id = m.user_id
         where d.revoked_at is null and (d.connected_at is not null or d.code_expires_at > now())
         order by u.display_name, d.created_at",
    )
    .fetch_all(&mut *tx)
    .await?;
    rows.into_iter()
        .map(|(id, name, person_name, mode, is_connected, last_seen_at, app_name, has_app_problem)| {
            Ok(Device {
                id,
                name,
                person_name,
                location_mode: location_mode(&mode)?,
                is_connected,
                last_seen_at,
                app_name,
                has_app_problem,
            })
        })
        .collect::<Result<_>>()
        .map(Json)
}

fn location_mode(value: &str) -> Result<LocationMode> {
    LocationMode::parse(value).ok_or(ApiError::Internal("unknown location mode"))
}

async fn people(State(app): State<App>, member: Member) -> Result<Json<Vec<FieldPerson>>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select m.id, u.display_name from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1 and m.role = 'field' and m.is_active and u.is_active order by u.display_name",
    )
    .bind(member.organization)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(|(id, display_name)| FieldPerson { id, display_name }).collect()))
}

async fn create(State(app): State<App>, member: Member, Json(new): Json<NewDevice>) -> Result<Json<NewDeviceCode>> {
    member.require(&[Role::Admin])?;
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let known: bool = sqlx::query_scalar(
        "select exists (select 1 from membership
                        where id = $1 and organization_id = $2 and role = 'field' and is_active)",
    )
    .bind(new.person_id)
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    if !known {
        return Err(ApiError::Invalid("unknown_person"));
    }
    let id = Uuid::now_v7();
    let (code, code_hash) = secrets::new_token();
    sqlx::query(
        "insert into device (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at, created_by)
         values ($1, $2, $3, $4, $5::location_mode, $6, now() + interval '15 minutes', $7)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.person_id)
    .bind(name)
    .bind(new.location_mode.as_str())
    .bind(code_hash)
    .bind(member.user)
    .execute(&mut *tx)
    .await?;
    member.did_with(&mut tx, Deed::DeviceCodeCreated, "select name from device where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(NewDeviceCode { id, code }))
}

async fn change(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<DeviceChange>,
) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let updated =
        sqlx::query("update device set location_mode = $2::location_mode where id = $1 and revoked_at is null")
            .bind(id)
            .bind(change.location_mode.as_str())
            .execute(&mut *tx)
            .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_with(&mut tx, Deed::DeviceChanged, "select name from device where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn revoke(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let updated = sqlx::query("update device set revoked_at = now() where id = $1 and revoked_at is null")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_with(&mut tx, Deed::DeviceRevoked, "select name from device where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// The phone exchanges the code of the QR for its own token.
async fn connect(State(app): State<App>, Json(request): Json<Connect>) -> Result<Json<Connected>> {
    let code_hash = secrets::token_hash(&request.code);
    let found: Option<(Uuid, Uuid, Uuid, Uuid)> =
        sqlx::query_as("select device_id, organization_id, membership_id, user_id from auth_device_code($1)")
            .bind(&code_hash)
            .fetch_optional(&app.pool)
            .await?;
    let (device, organization, person_id, user) = found.ok_or(ApiError::InvalidLink)?;
    check_open(&app, organization).await?;
    let (token, token_hash) = secrets::new_token();
    let mut tx = db::begin(&app.pool, user, Some(organization)).await?;
    let updated = sqlx::query(
        "update device set token_hash = $2, connected_at = now(), last_seen_at = now()
         where id = $1 and connected_at is null and revoked_at is null",
    )
    .bind(device)
    .bind(token_hash)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::InvalidLink);
    }
    db::audit(&mut tx, organization, user, Deed::DeviceConnected, None).await?;
    tx.commit().await?;
    Ok(Json(Connected { token, person_id }))
}

/// A suspended organization is not a disconnected phone, which would forget its session. It keeps what it has and
/// sends it when the organization opens again.
async fn check_open(app: &App, organization: Uuid) -> Result<()> {
    let is_open: bool =
        sqlx::query_scalar("select is_organization_open($1)").bind(organization).fetch_one(&app.pool).await?;
    if is_open { Ok(()) } else { Err(ApiError::Conflict("organization_suspended")) }
}

/// A connected phone. Everything it sends belongs to its person.
pub struct FieldDevice {
    pub id: Uuid,
    pub organization: Uuid,
    pub membership: Uuid,
    pub user: Uuid,
    pub location_mode: LocationMode,
}

impl FieldDevice {
    pub async fn begin(&self, app: &App) -> Result<db::Tx> {
        Ok(db::begin(&app.pool, self.user, Some(self.organization)).await?)
    }
}

impl FromRequestParts<App> for FieldDevice {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthenticated)?;
        let row: Option<(Uuid, Uuid, Uuid, Uuid, String)> = sqlx::query_as(
            "select device_id, organization_id, membership_id, user_id, location_mode::text from auth_device($1)",
        )
        .bind(secrets::token_hash(token))
        .fetch_optional(&app.pool)
        .await?;
        let (id, organization, membership, user, mode) = row.ok_or(ApiError::Unauthenticated)?;
        check_open(app, organization).await?;
        Ok(Self { id, organization, membership, user, location_mode: location_mode(&mode)? })
    }
}

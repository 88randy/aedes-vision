//! Versions of the phone app: the development team uploads and sends them, and the phones ask for theirs.

use aedes_domain::app::{
    AppPhone, AppReport, AppUpdate, AppVersion, AppVersionChange, AppVersionDetail, Audience, FirstApp, MAX_APP_BYTES,
};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App, apk,
    auth::Member,
    db,
    developer::Developer,
    devices::FieldDevice,
    error::{ApiError, Result},
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/developer/apps/{id}", get(show).put(change))
        .route("/developer/apps/{id}/send", post(send))
        .route("/devices/app", get(first))
        .route("/field/app", post(next))
        .route("/field/app/{id}", get(download))
        // Without signing in, because the phone that installs it has nobody yet. It holds no secret.
        .route("/aedes-vision.apk", get(download_first))
}

/// Apart because an application is larger than any other request.
pub fn upload_route() -> Router<App> {
    Router::new().route("/developer/apps", get(list).post(upload)).layer(DefaultBodyLimit::disable())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(sqlx::FromRow)]
struct VersionRow {
    id: Uuid,
    name: String,
    notes: String,
    size: i64,
    created_at: OffsetDateTime,
    is_for_everyone: bool,
    is_required: bool,
    stopped_at: Option<OffsetDateTime>,
    sent_to: Vec<Uuid>,
    installed: Vec<Uuid>,
}

#[derive(sqlx::FromRow)]
struct PhoneRow {
    id: Uuid,
    client_id: Uuid,
    client_name: String,
    name: String,
    app_name: Option<String>,
    app_problem: Option<String>,
    last_seen_at: Option<OffsetDateTime>,
}

/// The versions, newest first, and every connected phone.
async fn read(tx: &mut db::Tx) -> Result<(Vec<VersionRow>, Vec<PhoneRow>)> {
    let versions = sqlx::query_as("select * from developer_app_versions()").fetch_all(&mut **tx).await?;
    let phones = sqlx::query_as("select * from developer_phones()").fetch_all(&mut **tx).await?;
    Ok((versions, phones))
}

impl VersionRow {
    /// A phone tells its problem without saying of which version, and it is always the newest that it was sent.
    fn phones(&self, versions: &[Self], phones: &[PhoneRow]) -> Vec<AppPhone> {
        let newest = |phone: &PhoneRow| {
            versions.iter().find(|v| v.stopped_at.is_none() && v.sent_to.contains(&phone.id)).map(|v| v.id)
        };
        phones
            .iter()
            .map(|p| {
                let is_updated = self.installed.contains(&p.id);
                AppPhone {
                    id: p.id,
                    client_id: p.client_id,
                    client_name: p.client_name.clone(),
                    name: p.name.clone(),
                    app_name: p.app_name.clone(),
                    last_seen_at: p.last_seen_at,
                    is_sent: self.sent_to.contains(&p.id),
                    is_updated,
                    problem: p.app_problem.clone().filter(|_| !is_updated && newest(p) == Some(self.id)),
                }
            })
            .collect()
    }

    fn version(&self, phones: &[AppPhone]) -> AppVersion {
        let sent = || phones.iter().filter(|p| p.is_sent);
        AppVersion {
            id: self.id,
            name: self.name.clone(),
            notes: self.notes.clone(),
            size: self.size,
            created_at: self.created_at,
            is_for_everyone: self.is_for_everyone,
            is_required: self.is_required,
            stopped_at: self.stopped_at,
            sent: sent().count(),
            updated: sent().filter(|p| p.is_updated).count(),
            failed: sent().filter(|p| p.problem.is_some()).count(),
        }
    }
}

async fn list(State(app): State<App>, developer: Developer) -> Result<Json<Vec<AppVersion>>> {
    let (versions, phones) = read(&mut developer.begin(&app).await?).await?;
    Ok(Json(versions.iter().map(|v| v.version(&v.phones(&versions, &phones))).collect()))
}

async fn show(State(app): State<App>, developer: Developer, Path(id): Path<Uuid>) -> Result<Json<AppVersionDetail>> {
    let (versions, phones) = read(&mut developer.begin(&app).await?).await?;
    let version = versions.iter().find(|v| v.id == id).ok_or(ApiError::NotFound)?;
    let phones = version.phones(&versions, &phones);
    Ok(Json(AppVersionDetail { version: version.version(&phones), phones }))
}

/// Nobody receives it yet.
async fn upload(State(app): State<App>, developer: Developer, body: Body) -> Result<Json<Uuid>> {
    let _room = app.photos.room()?;
    let file = tokio::time::timeout(std::time::Duration::from_secs(600), to_bytes(body, MAX_APP_BYTES))
        .await
        .map_err(|_| ApiError::Invalid("slow_upload"))?
        .map_err(|_| ApiError::Invalid("app_too_large"))?;
    let checked = file.clone();
    let checked = tokio::task::spawn_blocking(move || {
        let apk = apk::read(&checked)?;
        Ok((apk, Sha256::digest(&checked).to_vec()))
    });
    let (apk, sha256) = checked.await.map_err(|_| ApiError::Internal("app"))?.map_err(ApiError::Invalid)?;
    let id = Uuid::now_v7();
    // Stored first, so a version that is listed always has its file.
    app.photos.save_app(id, file.clone()).await?;
    let mut tx = developer.begin(&app).await?;
    let result: String = sqlx::query_scalar("select publish_app_version($1, $2, $3, $4, $5, $6)")
        .bind(id)
        .bind(&apk.name)
        .bind(apk.code)
        .bind(&apk.certificate)
        .bind(sha256)
        .bind(i64::try_from(file.len()).unwrap_or(i64::MAX))
        .fetch_one(&mut *tx)
        .await?;
    let refused = match result.as_str() {
        "published" => None,
        "old_app" => Some(ApiError::Conflict("old_app")),
        "other_signature" => Some(ApiError::Conflict("other_signature")),
        _ => Some(ApiError::Forbidden),
    };
    if let Some(error) = refused {
        app.photos.forget_app(id).await;
        return Err(error);
    }
    db::audit(&mut tx, None, developer.user, "app_uploaded").await?;
    tx.commit().await?;
    Ok(Json(id))
}

async fn change(
    State(app): State<App>,
    developer: Developer,
    Path(id): Path<Uuid>,
    Json(change): Json<AppVersionChange>,
) -> Result<Json<()>> {
    let notes = change.notes.trim();
    if notes.chars().count() > 1000 {
        return Err(ApiError::Invalid("long_notes"));
    }
    let mut tx = developer.begin(&app).await?;
    let is_done: bool = sqlx::query_scalar("select change_app_version($1, $2, $3, $4)")
        .bind(id)
        .bind(notes)
        .bind(change.is_required)
        .bind(change.is_stopped)
        .fetch_one(&mut *tx)
        .await?;
    finish(tx, &developer, is_done, if change.is_stopped { "app_stopped" } else { "app_changed" }).await
}

async fn send(
    State(app): State<App>,
    developer: Developer,
    Path(id): Path<Uuid>,
    Json(audience): Json<Audience>,
) -> Result<Json<()>> {
    let (client, phone) = match audience {
        Audience::Everyone => (None, None),
        Audience::Client(id) => (Some(id), None),
        Audience::Phone(id) => (None, Some(id)),
    };
    let mut tx = developer.begin(&app).await?;
    let is_done: bool = sqlx::query_scalar("select send_app_version($1, $2, $3)")
        .bind(id)
        .bind(client)
        .bind(phone)
        .fetch_one(&mut *tx)
        .await?;
    finish(tx, &developer, is_done, "app_sent").await
}

async fn finish(mut tx: db::Tx, developer: &Developer, is_done: bool, action: &str) -> Result<Json<()>> {
    if !is_done {
        return Err(ApiError::NotFound);
    }
    db::audit(&mut tx, None, developer.user, action).await?;
    tx.commit().await?;
    Ok(Json(()))
}

// ---- Phones

/// The phone says what it has, and hears what comes next.
async fn next(
    State(app): State<App>,
    device: FieldDevice,
    Json(report): Json<AppReport>,
) -> Result<Json<Option<AppUpdate>>> {
    let is_short = |text: &str| text.chars().count() <= 40;
    if !is_short(&report.name) || !report.problem.as_deref().is_none_or(is_short) {
        return Err(ApiError::Invalid("invalid_record"));
    }
    let mut tx = device.begin(&app).await?;
    sqlx::query(
        "update device set app_name = $2, app_code = $3, app_problem = $4
         where id = $1 and (app_name, app_code, app_problem) is distinct from ($2, $3, $4)",
    )
    .bind(device.id)
    .bind(&report.name)
    .bind(report.code)
    .bind(&report.problem)
    .execute(&mut *tx)
    .await?;
    type Row = (Uuid, String, i64, String, i64, Vec<u8>, bool);
    let row: Option<Row> = sqlx::query_as("select * from next_app_version($1, $2, $3)")
        .bind(device.organization)
        .bind(device.id)
        .bind(report.code)
        .fetch_optional(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(row.map(|(id, name, code, notes, size, sha256, is_required)| AppUpdate {
        id,
        name,
        code,
        notes,
        size,
        sha256: hex(&sha256),
        is_required,
    })))
}

async fn download(
    State(app): State<App>,
    device: FieldDevice,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Response> {
    let is_mine: bool = sqlx::query_scalar("select is_app_version_for($1, $2, $3)")
        .bind(id)
        .bind(device.organization)
        .bind(device.id)
        .fetch_one(&app.pool)
        .await?;
    if !is_mine {
        return Err(ApiError::NotFound);
    }
    file(&app, id, &headers).await
}

/// Whether there is one to install, for whoever connects a phone.
async fn first(State(app): State<App>, member: Member) -> Result<Json<Option<FirstApp>>> {
    member.require(&[aedes_domain::access::Role::Admin])?;
    Ok(Json(find_first(&app).await?.map(|(_, name)| FirstApp { name })))
}

async fn download_first(State(app): State<App>, headers: HeaderMap) -> Result<Response> {
    let (id, _) = find_first(&app).await?.ok_or(ApiError::NotFound)?;
    file(&app, id, &headers).await
}

async fn find_first(app: &App) -> Result<Option<(Uuid, String)>> {
    Ok(sqlx::query_as("select id, name from first_app_version()").fetch_optional(&app.pool).await?)
}

/// The file, or what is missing of it: `Range: bytes=1000-`.
async fn file(app: &App, id: Uuid, headers: &HeaderMap) -> Result<Response> {
    let from = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok()?.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<u64>().ok())
        .unwrap_or(0);
    let Some((size, body)) = app.photos.read_app(id, from).await? else {
        return Ok(StatusCode::RANGE_NOT_SATISFIABLE.into_response());
    };
    let mut response = (
        [
            (header::CONTENT_TYPE, "application/vnd.android.package-archive".to_owned()),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"aedes-vision.apk\"".to_owned()),
            (header::CONTENT_LENGTH, (size - from).to_string()),
            (header::ACCEPT_RANGES, "bytes".to_owned()),
        ],
        body,
    )
        .into_response();
    if from > 0 {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        let range = format!("bytes {from}-{}/{size}", size - 1);
        response.headers_mut().insert(header::CONTENT_RANGE, range.parse().map_err(|_| ApiError::Internal("range"))?);
    }
    Ok(response)
}

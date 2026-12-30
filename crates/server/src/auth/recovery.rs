//! A new password for who forgot it, through a link to their email. The second factor stays as it was.

use aedes_domain::{
    access::{Me, Recovery, RecoveryRequest},
    people::{LinkDetails, LinkKind},
    region::Language,
    text,
};
use axum::{Json, Router, extract::State, routing::get};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{ClientIp, attempts::Attempt, open_session, secrets};
use crate::{
    App, db,
    error::{ApiError, Result},
    mail::{About, Letter},
};

/// What these links have in the place of the organization.
const OWN: &str = "me";

pub fn routes() -> Router<App> {
    Router::new().route("/auth/recovery", get(options).post(ask))
}

async fn options(State(app): State<App>) -> Json<Recovery> {
    Json(Recovery { by_email: app.writes_letters() })
}

/// The answer, and how long it takes, are the same whether the person exists or not.
async fn ask(State(app): State<App>, ip: ClientIp, Json(request): Json<RecoveryRequest>) -> Result<Json<()>> {
    if !app.writes_letters() {
        return Err(ApiError::NotFound);
    }
    let email = text::email(&request.email).map_err(ApiError::Invalid)?;
    Attempt::start(&app.pool, "recovery", &email, ip).await?;
    tokio::spawn(async move {
        if let Err(error) = send(&app, email, request).await {
            tracing::error!(%error, "a link for a new password was not created");
        }
    });
    Ok(Json(()))
}

async fn send(app: &App, email: String, request: RecoveryRequest) -> Result<()> {
    let (token, token_hash) = secrets::new_token_of(OWN);
    let name: Option<String> = sqlx::query_scalar("select start_password_reset($1, $2)")
        .bind(&email)
        .bind(token_hash)
        .fetch_one(&app.pool)
        .await?;
    if let Some(name) = name {
        app.write_to(Letter { email, name, language: request.language, about: About::Password { token } }).await;
    }
    Ok(())
}

pub fn is_own(token: &str) -> bool {
    token.split_once('.').is_some_and(|(place, _)| place == OWN)
}

pub async fn inspect(app: &App, token: &str) -> Result<LinkDetails> {
    let found: Option<(String, String)> = sqlx::query_as("select email, display_name from find_password_reset($1)")
        .bind(secrets::token_hash(token))
        .fetch_optional(&app.pool)
        .await?;
    let (email, display_name) = found.ok_or(ApiError::InvalidLink)?;
    let organization = String::new();
    Ok(LinkDetails { kind: LinkKind::Password, organization, email, display_name, has_account: false })
}

/// Closes every session, lets the person know and opens a new one, which still asks for the second factor.
pub async fn accept(app: &App, token: &str, hash: String, language: Language) -> Result<(String, Me)> {
    let mut tx = db::begin(&app.pool, Uuid::nil(), None).await?;
    let user: Option<Uuid> = sqlx::query_scalar("select use_password_reset($1)")
        .bind(secrets::token_hash(token))
        .fetch_one(&mut *tx)
        .await?;
    let user = user.ok_or(ApiError::InvalidLink)?;
    db::identify(&mut tx, user, None).await?;
    replace_password(&mut tx, user, hash).await?;
    db::audit_account(&mut tx, user, "password_recovered").await?;
    let (cookie, me) = open_session(&mut tx, user).await?;
    tx.commit().await?;
    app.tell_password_changed(&me.email, &me.display_name, language);
    Ok((cookie, me))
}

async fn replace_password(conn: &mut PgConnection, user: Uuid, hash: String) -> Result<()> {
    sqlx::query("update user_credential set password_hash = $2 where user_id = $1")
        .bind(user)
        .bind(hash)
        .execute(&mut *conn)
        .await?;
    sqlx::query("update session set revoked_at = now() where user_id = $1 and revoked_at is null")
        .bind(user)
        .execute(conn)
        .await?;
    Ok(())
}

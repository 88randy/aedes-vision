//! What each person can change about their own account.

use aedes_domain::{
    access::SecondFactor,
    people::{Account, PasswordChange},
};
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use sqlx::PgConnection;

use super::{ClientIp, MAX_PASSWORD_BYTES, Session, attempts::Attempt, secrets};
use crate::{
    App, db,
    error::{ApiError, Result},
    links,
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/me/account", get(account))
        .route("/me/password", post(change_password))
        .route("/me/sessions/close", post(close_sessions))
}

/// Knowing the password is not enough for an account with a second factor.
fn verified(session: &Session) -> Result<()> {
    if session.second_factor == SecondFactor::Done { Ok(()) } else { Err(ApiError::SecondFactorRequired) }
}

async fn account(State(app): State<App>, session: Session) -> Result<Json<Account>> {
    verified(&session)?;
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    let (has_second_factor, other_sessions) = sqlx::query_as(
        "select c.totp_confirmed_at is not null,
                (select count(*) from session s
                 where s.user_id = $1 and s.token_hash <> $2 and s.revoked_at is null and s.expires_at > now())
         from user_credential c where c.user_id = $1",
    )
    .bind(session.user)
    .bind(&session.token_hash)
    .fetch_one(&mut *tx)
    .await?;
    Ok(Json(Account { has_second_factor, other_sessions }))
}

async fn change_password(
    State(app): State<App>,
    session: Session,
    ip: ClientIp,
    Json(change): Json<PasswordChange>,
) -> Result<Json<()>> {
    verified(&session)?;
    if change.current.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::Invalid("wrong_password"));
    }
    let (email, name, stored): (String, String, String) = {
        let mut tx = db::begin(&app.pool, session.user, None).await?;
        sqlx::query_as(
            "select u.email, u.display_name, c.password_hash from app_user u join user_credential c on c.user_id = u.id where u.id = $1",
        )
        .bind(session.user)
        .fetch_one(&mut *tx)
        .await?
    };
    // It counts with the attempts to sign in, so an open session is not a way to guess the password.
    let attempt = Attempt::start(&app.pool, "password", &email, ip).await?;
    if !secrets::verify_password(change.current, Some(stored.clone())).await? {
        return Err(ApiError::Invalid("wrong_password"));
    }
    let hash = links::hash(change.new).await?;
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    let updated =
        sqlx::query("update user_credential set password_hash = $2 where user_id = $1 and password_hash = $3")
            .bind(session.user)
            .bind(hash)
            .bind(stored)
            .execute(&mut *tx)
            .await?;
    // Someone changed it in the meantime, so the one that was checked is not the current one.
    if updated.rows_affected() == 0 {
        return Err(ApiError::Invalid("wrong_password"));
    }
    revoke_others(&mut tx, &session).await?;
    db::audit_account(&mut tx, session.user, "password_changed").await?;
    attempt.succeed(&mut tx).await?;
    tx.commit().await?;
    app.tell_password_changed(&email, &name, change.language);
    Ok(Json(()))
}

async fn close_sessions(State(app): State<App>, session: Session) -> Result<Json<()>> {
    verified(&session)?;
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    revoke_others(&mut tx, &session).await?;
    db::audit_account(&mut tx, session.user, "other_sessions_closed").await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn revoke_others(conn: &mut PgConnection, session: &Session) -> Result<()> {
    sqlx::query("update session set revoked_at = now() where user_id = $1 and token_hash <> $2 and revoked_at is null")
        .bind(session.user)
        .bind(&session.token_hash)
        .execute(conn)
        .await?;
    Ok(())
}

//! Commands for the person who operates the server. They connect as the database owner.

use aedes_domain::access::MIN_PASSWORD;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    auth::secrets,
    db,
    error::{ApiError, Result},
};

/// The database can be ahead when someone goes back to an earlier version of the server.
pub async fn migrate(pool: &PgPool) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut migrations = sqlx::migrate!("../../migrations");
    migrations.set_ignore_missing(true);
    migrations.run(pool).await?;
    Ok(())
}

/// For people of several organizations, whose admins may not take over the account. They set up the second factor again.
pub async fn reset_password(pool: &PgPool, email: &str, password: &str) -> Result<()> {
    let hash = new_password(password).await?;
    let mut tx = pool.begin().await?;
    let user: Option<Uuid> = sqlx::query_scalar("select id from app_user where email = lower(trim($1))")
        .bind(email)
        .fetch_optional(&mut *tx)
        .await?;
    let user = user.ok_or(ApiError::Internal("there is no account with that email"))?;
    db::identify(&mut tx, user, None).await?;
    sqlx::query(
        "update user_credential set password_hash = $2, totp_secret = null, totp_confirmed_at = null where user_id = $1",
    )
    .bind(user)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    sqlx::query("update session set revoked_at = now() where user_id = $1 and revoked_at is null")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    db::audit(&mut tx, None, user, "password_reset_by_operator").await?;
    tx.commit().await?;
    Ok(())
}

/// Lets a person create organizations from the screen, or stops it.
pub async fn set_operator(pool: &PgPool, email: &str, is_operator: bool) -> Result<()> {
    let changed = sqlx::query("update app_user set can_create_organizations = $2 where email = lower(trim($1))")
        .bind(email)
        .bind(is_operator)
        .execute(pool)
        .await?;
    if changed.rows_affected() == 1 { Ok(()) } else { Err(ApiError::Internal("there is no account with that email")) }
}

async fn new_password(password: &str) -> Result<String> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(ApiError::Internal("the password needs at least 12 characters"));
    }
    secrets::hash_password(password.to_owned()).await
}

/// Creates an organization with its first admin and returns the organization id.
pub async fn create_admin(pool: &PgPool, organization: &str, email: &str, name: &str, password: &str) -> Result<Uuid> {
    let hash = new_password(password).await?;
    let (organization_id, user_id) = (Uuid::now_v7(), Uuid::now_v7());
    let mut tx = pool.begin().await?;
    db::identify(&mut tx, user_id, Some(organization_id)).await?;
    sqlx::query("insert into organization (organization_id, name) values ($1, $2)")
        .bind(organization_id)
        .bind(organization.trim())
        .execute(&mut *tx)
        .await?;
    // The first person of the server operates it. For anyone else there is a command.
    sqlx::query(
        "insert into app_user (id, email, display_name, can_create_organizations)
         values ($1, lower(trim($2)), $3, not exists (select 1 from app_user))",
    )
    .bind(user_id)
    .bind(email)
    .bind(name.trim())
    .execute(&mut *tx)
    .await?;
    sqlx::query("insert into user_credential (user_id, password_hash) values ($1, $2)")
        .bind(user_id)
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("insert into membership (id, organization_id, user_id, role) values ($1, $2, $3, 'admin')")
        .bind(Uuid::now_v7())
        .bind(organization_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    db::audit(&mut tx, Some(organization_id), user_id, "organization_created").await?;
    tx.commit().await?;
    Ok(organization_id)
}

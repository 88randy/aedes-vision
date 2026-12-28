//! Commands for the person who operates the server. They connect as the database owner.

use aedes_domain::access::MIN_PASSWORD;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    auth::secrets,
    db,
    error::{ApiError, Result},
};

/// Creates an organization with its first admin and returns the organization id.
pub async fn create_admin(pool: &PgPool, organization: &str, email: &str, name: &str, password: &str) -> Result<Uuid> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(ApiError::Internal("the password needs at least 12 characters"));
    }
    let hash = secrets::hash_password(password.to_owned()).await?;
    let (organization_id, user_id) = (Uuid::now_v7(), Uuid::now_v7());
    let mut tx = pool.begin().await?;
    db::identify(&mut tx, user_id, Some(organization_id)).await?;
    sqlx::query("insert into organization (organization_id, name) values ($1, $2)")
        .bind(organization_id)
        .bind(organization.trim())
        .execute(&mut *tx)
        .await?;
    sqlx::query("insert into app_user (id, email, display_name) values ($1, lower(trim($2)), $3)")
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

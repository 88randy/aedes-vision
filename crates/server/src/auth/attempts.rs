//! Limits guessing. The rules live in the database function `login_attempt_start`.

use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::ClientIp;
use crate::error::{ApiError, Result};

pub struct Attempt(Uuid);

impl Attempt {
    pub async fn start(pool: &PgPool, kind: &str, subject: &str, ip: ClientIp) -> Result<Self> {
        let id = Uuid::now_v7();
        let allowed: bool = sqlx::query_scalar("select login_attempt_start($1, $2, $3, $4::inet)")
            .bind(id)
            .bind(kind)
            .bind(subject)
            .bind(ip.0.to_string())
            .fetch_one(pool)
            .await?;
        if allowed {
            Ok(Self(id))
        } else {
            tracing::warn!(kind, ip = %ip.0, "too many sign-in attempts");
            Err(ApiError::TooManyAttempts)
        }
    }

    pub async fn succeed(self, conn: &mut PgConnection) -> Result<()> {
        sqlx::query("select login_attempt_succeed($1)").bind(self.0).execute(conn).await?;
        Ok(())
    }
}

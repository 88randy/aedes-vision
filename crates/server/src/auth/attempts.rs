//! Limits guessing. Each attempt is stored as failed first, so parallel requests count too.

use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::ClientIp;
use crate::error::{ApiError, Result};

/// Failures allowed in 15 minutes.
const PER_PERSON_AND_ADDRESS: i64 = 5;
const PER_PERSON: i64 = 50;
const PER_ADDRESS: i64 = 100;

pub struct Attempt(Uuid);

impl Attempt {
    pub async fn start(pool: &PgPool, kind: &str, subject: &str, ip: ClientIp) -> Result<Self> {
        let id = Uuid::now_v7();
        let ip = ip.0.to_string();
        sqlx::query("insert into login_attempt (id, kind, subject, ip) values ($1, $2, $3, $4::inet)")
            .bind(id)
            .bind(kind)
            .bind(subject)
            .bind(&ip)
            .execute(pool)
            .await?;
        let (both, person, address): (i64, i64, i64) = sqlx::query_as(
            "select count(*) filter (where kind = $1 and subject = $2 and ip = $3::inet
                        and attempted_at > coalesce((select max(attempted_at) from login_attempt
                            where kind = $1 and subject = $2 and ip = $3::inet and outcome = 'succeeded'), '-infinity')),
                    count(*) filter (where kind = $1 and subject = $2),
                    count(*) filter (where ip = $3::inet)
             from login_attempt
             where outcome = 'failed' and attempted_at > now() - interval '15 minutes'
               and ((kind = $1 and subject = $2) or ip = $3::inet)",
        )
        .bind(kind)
        .bind(subject)
        .bind(&ip)
        .fetch_one(pool)
        .await?;
        if both > PER_PERSON_AND_ADDRESS || person > PER_PERSON || address > PER_ADDRESS {
            // Blocked attempts do not count, so retrying never extends the wait.
            sqlx::query("update login_attempt set outcome = 'blocked' where id = $1").bind(id).execute(pool).await?;
            return Err(ApiError::TooManyAttempts);
        }
        Ok(Self(id))
    }

    pub async fn succeed(self, conn: &mut PgConnection) -> Result<()> {
        sqlx::query("update login_attempt set outcome = 'succeeded' where id = $1").bind(self.0).execute(conn).await?;
        Ok(())
    }
}

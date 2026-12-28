//! Deletes what is no longer needed: old routes and expired sessions.

use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;

use crate::{App, db};

const REST: Duration = Duration::from_secs(6 * 60 * 60);

/// Cleans now and then. A failure waits for the next turn.
pub async fn keep_clean(app: App) {
    loop {
        if let Err(error) = clean(&app.pool).await {
            tracing::error!(%error, "cleaning failed");
        }
        tokio::time::sleep(REST).await;
    }
}

pub async fn clean(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query("select forget_old_sessions()").execute(pool).await?;
    let organizations: Vec<Uuid> = sqlx::query_scalar("select organization_ids()").fetch_all(pool).await?;
    if organizations.is_empty() {
        tracing::warn!("no organizations to clean");
    }
    for organization in organizations {
        let mut tx = db::begin(pool, Uuid::nil(), Some(organization)).await?;
        let deleted = sqlx::query(
            "delete from track_point t using workday w, organization o
             where w.id = t.workday_id and o.organization_id = w.organization_id
               and w.started_at < now() - make_interval(days => o.route_days)",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        if deleted > 0 {
            tracing::info!(%organization, deleted, "old routes deleted");
        }
    }
    Ok(())
}

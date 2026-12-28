use aedes_domain::access::Center;
use axum::{Json, Router, extract::State, routing::get};
use uuid::Uuid;

use crate::{App, auth::Member, error::Result};

pub fn routes() -> Router<App> {
    Router::new().route("/centers", get(list))
}

async fn list(State(app): State<App>, member: Member) -> Result<Json<Vec<Center>>> {
    let mut tx = member.begin(&app).await?;
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "select id, code, name from center c
         where is_active and ($1 or exists (select 1 from membership_center mc
                                            where mc.center_id = c.id and mc.membership_id = $2))
         order by name",
    )
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(|(id, code, name)| Center { id, code, name }).collect()))
}

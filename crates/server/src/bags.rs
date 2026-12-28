//! Bags: the codes printed on their labels.

use aedes_domain::{
    access::Role,
    field::{MAX_LABELS, NewLabels},
};
use axum::{Json, Router, extract::State, routing::post};

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result},
};

pub fn routes() -> Router<App> {
    Router::new().route("/bags/labels", post(labels))
}

async fn labels(State(app): State<App>, member: Member, Json(new): Json<NewLabels>) -> Result<Json<Vec<String>>> {
    member.require(&[Role::Supervisor, Role::Admin])?;
    if new.count == 0 || new.count > MAX_LABELS {
        return Err(ApiError::Invalid("invalid_count"));
    }
    let count = i32::from(new.count);
    let mut tx = member.begin(&app).await?;
    let next: i32 = sqlx::query_scalar(
        "update organization set next_bag = next_bag + $2 where organization_id = $1 returning next_bag",
    )
    .bind(member.organization)
    .bind(count)
    .fetch_one(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "bag_labels_created").await?;
    tx.commit().await?;
    Ok(Json((next - count..next).map(|number| format!("B-{number:06}")).collect()))
}

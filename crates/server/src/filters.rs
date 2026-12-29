//! What the lists of a center are searched by.

use aedes_domain::{
    access::Role,
    filters::{Choices, NO_QUADRANT},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::{Deserialize, Deserializer, de::Error};
use uuid::Uuid;

use crate::{App, auth::Member, error::Result};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin, Role::Lab];

pub fn routes() -> Router<App> {
    Router::new().route("/choices", get(choices))
}

/// A quadrant, or what is out of all of them. In SQL it is `($id is null or q.id = $id) and (not $none or q.id is null)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct InQuadrant {
    pub id: Option<Uuid>,
    pub none: bool,
}

impl<'de> Deserialize<'de> for InQuadrant {
    fn deserialize<D: Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        if text == NO_QUADRANT {
            return Ok(Self { id: None, none: true });
        }
        Ok(Self { id: Some(text.parse().map_err(D::Error::custom)?), none: false })
    }
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

async fn choices(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Choices>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let quadrants = sqlx::query_as(
        "select id, code from area where center_id = $1 and kind = 'quadrant' order by length(code), code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    // Whoever works in the center, or did.
    let people = sqlx::query_as(
        "select id, name from person
         where id in (select membership_id from membership_center where center_id = $1)
            or exists (select 1 from visit v where v.membership_id = person.id and v.center_id = $1)
         order by lower(name), id",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Choices { quadrants, people }))
}

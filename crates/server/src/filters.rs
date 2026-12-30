//! What the lists of a center are searched by.

use aedes_domain::{
    access::Role,
    filters::{CenterMap, Choices, Dot, NONE, Outline},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::{Deserialize, Deserializer, de::Error};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    error::{ApiError, Result},
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin, Role::Lab];

pub fn routes() -> Router<App> {
    Router::new().route("/choices", get(choices)).route("/choices/map", get(map))
}

/// A quadrant or a person, or what has none. In SQL it is `($id is null or x.id = $id) and (not $none or x.id is null)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct OrNone {
    pub id: Option<Uuid>,
    pub none: bool,
}

impl<'de> Deserialize<'de> for OrNone {
    fn deserialize<D: Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        if text == NONE {
            return Ok(Self { id: None, none: true });
        }
        Ok(Self { id: Some(text.parse().map_err(D::Error::custom)?), none: false })
    }
}

/// The part of a center that a week is read for. Nothing chosen reads all of it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Part {
    pub quadrant: OrNone,
    pub person: Option<Uuid>,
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

async fn map(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<CenterMap>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let quadrants: Vec<(Uuid, String, String)> = sqlx::query_as(
        "select id, code, shape::text from area_now
         where center_id = $1 and kind = 'quadrant' and is_active order by length(code), code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let quadrants = quadrants.into_iter().map(|(id, code, shape)| {
        let shape = serde_json::from_str(&shape).map_err(|_| ApiError::Internal("unreadable shape"))?;
        Ok(Outline { id, code, shape })
    });
    let quadrants = quadrants.collect::<Result<_>>()?;
    let points: Vec<(Uuid, bool, Option<Uuid>, f64, f64)> = sqlx::query_as(
        "select p.id, false, b.quadrant_id, p.latitude, p.longitude
         from sampling_point p left join area b on b.id = p.block_id where p.center_id = $1 and p.is_active
         union all
         select id, true, quadrant_id, latitude, longitude from release_point where center_id = $1 and is_active",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let points = points.into_iter().map(|(id, is_release, quadrant_id, latitude, longitude)| Dot {
        id,
        is_release,
        quadrant_id,
        latitude,
        longitude,
    });
    Ok(Json(CenterMap { quadrants, points: points.collect() }))
}

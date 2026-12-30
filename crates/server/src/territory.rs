//! Quadrants, blocks and the points inside. The rules live in the domain; here they are read and saved.

use std::collections::HashSet;

use aedes_domain::{
    access::Role,
    deeds::Deed,
    shapes::{Position, Shape},
    territory::{
        self, Area, AreaHistory, AreaImport, Before, Decision, Draft, Item, Kind, MAX_IMPORT, MAX_IMPORT_BYTES,
        MAX_ITEMS, Place, Plan, Row, SaveReport, Spot, SpotChange, SpotEvent, StateChange, Territory, Version,
    },
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    routing::{get, post, put},
};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    board::{Lost, free_plans},
    db,
    error::{ApiError, Result, taken},
};

const PLANNERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/territory", get(show))
        .route("/areas/{id}/history", get(history))
        .route("/areas/{id}/state", put(area_state))
        .route("/spots/{id}/state", put(spot_state))
}

/// Shapes are larger than any other request.
pub fn large_routes() -> Router<App> {
    let save = post(save).layer(DefaultBodyLimit::max(4 * 1024 * 1024));
    let import = post(import).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES * 2));
    Router::new().route("/territory/save", save).route("/territory/import", import)
}

async fn show(State(app): State<App>, member: Member) -> Result<Json<Territory>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    Ok(Json(read(&mut tx, &member).await?))
}

fn kind(value: &str) -> Kind {
    if value == "quadrant" { Kind::Quadrant } else { Kind::Block }
}

fn shape(value: &str) -> Result<Shape> {
    serde_json::from_str(value).map_err(|_| ApiError::Internal("unreadable shape"))
}

/// What the person can see.
async fn read(conn: &mut PgConnection, member: &Member) -> Result<Territory> {
    type AreaRow = (Uuid, String, Uuid, Option<Uuid>, String, i32, bool, String);
    let areas: Vec<AreaRow> = sqlx::query_as(
        "select id, kind::text, center_id, quadrant_id, code, revision, is_active, shape::text from area_now
         where $1 or center_id in (select center_id from membership_center where membership_id = $2)
         order by area_now.kind, code",
    )
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *conn)
    .await?;
    let areas = areas.into_iter().map(|(id, name, center_id, quadrant_id, code, revision, is_active, text)| {
        Ok(Area { id, kind: kind(&name), center_id, quadrant_id, code, revision, is_active, shape: shape(&text)? })
    });
    let areas = areas.collect::<Result<_>>()?;
    type SpotRow = (Uuid, bool, Uuid, Option<Uuid>, String, f64, f64, bool);
    let spots: Vec<SpotRow> = sqlx::query_as(
        "select * from (
            select id, true as is_sampling, center_id, block_id, code, longitude, latitude, is_active from sampling_point
            union all
            select id, false, center_id, quadrant_id, code, longitude, latitude, is_active from release_point
         ) as spot
         where $1 or center_id in (select center_id from membership_center where membership_id = $2)
         order by is_sampling, code",
    )
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(conn)
    .await?;
    let spots = spots.into_iter().map(|(id, is_sampling, center_id, area_id, code, x, y, is_active)| {
        let kind = if is_sampling { Kind::Sampling } else { Kind::Release };
        Spot { id, kind, center_id, area_id, code, position: [x, y], is_active }
    });
    Ok(Territory { areas, spots: spots.collect() })
}

/// Saves everything drawn, or nothing.
async fn save(State(app): State<App>, member: Member, Json(draft): Json<Draft>) -> Result<Json<SaveReport>> {
    member.require(&[Role::Admin])?;
    let ids: HashSet<Uuid> = draft.items.iter().map(|item| item.id).collect();
    if draft.items.len() > MAX_ITEMS || ids.len() < draft.items.len() {
        return Err(ApiError::Invalid("too_many_changes"));
    }
    let mut tx = member.begin(&app).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    for center in draft.items.iter().filter_map(|item| item.center_id) {
        member.require_center(&mut tx, center).await?;
    }
    let saved = read(&mut tx, &member).await?;
    let plan = territory::plan(&saved, &draft, Uuid::now_v7);
    match plan.blocked(&draft) {
        Some("has_issues") => return Ok(Json(SaveReport { saved: false, issues: plan.issues })),
        Some(code) => return Err(ApiError::Invalid(code)),
        None => {}
    }
    apply(&mut tx, &member, &plan, &draft).await?;
    member.did(&mut tx, Deed::TerritoryChanged).await?;
    tx.commit().await?;
    app.look_at_streets();
    Ok(Json(SaveReport { saved: true, issues: vec![] }))
}

async fn apply(conn: &mut PgConnection, member: &Member, plan: &Plan, draft: &Draft) -> Result<()> {
    for planned in &plan.areas {
        if planned.is_new {
            insert_area(conn, member, &planned.area).await?;
        }
        insert_version(conn, member, &planned.area, None).await?;
    }
    for planned in &plan.spots {
        let (spot, table) = (&planned.spot, planned.spot.kind);
        let statement = match (table, planned.is_new) {
            (Kind::Sampling, true) => {
                "insert into sampling_point (id, block_id, longitude, latitude, organization_id, center_id, code, name)
                 values ($1, $2, $3, $4, $5, $6, $7, $7)"
            }
            (Kind::Sampling, false) => {
                "update sampling_point set block_id = $2, longitude = $3, latitude = $4
                 where id = $1 and organization_id = $5 and center_id = $6 and code = $7"
            }
            (_, true) => {
                "insert into release_point (id, quadrant_id, longitude, latitude, organization_id, center_id, code)
                 values ($1, $2, $3, $4, $5, $6, $7)"
            }
            (_, false) => {
                "update release_point set quadrant_id = $2, longitude = $3, latitude = $4
                 where id = $1 and organization_id = $5 and center_id = $6 and code = $7"
            }
        };
        sqlx::query(statement)
            .bind(spot.id)
            .bind(spot.area_id)
            .bind(spot.position[0])
            .bind(spot.position[1])
            .bind(member.organization)
            .bind(spot.center_id)
            .bind(&spot.code)
            .execute(&mut *conn)
            .await
            .map_err(taken("code_taken"))?;
        let event = if planned.is_new { SpotEvent::Created } else { SpotEvent::Moved };
        record(conn, member, spot.kind, &[spot.id], event, None).await?;
    }
    for (point, block) in &plan.adopted {
        join_block(conn, *point, *block).await?;
    }
    let reason = Some(draft.reason.trim());
    for spot in &plan.outside {
        match draft.decisions.get(&spot.id) {
            Some(Decision::Retire) => set_active(conn, member, spot.kind, &[spot.id], false, reason).await?,
            _ => record(conn, member, spot.kind, &[spot.id], SpotEvent::Kept, reason).await?,
        }
    }
    Ok(())
}

async fn insert_area(conn: &mut PgConnection, member: &Member, area: &Area) -> Result<()> {
    sqlx::query(
        "insert into area (id, organization_id, center_id, kind, quadrant_id, code)
         values ($1, $2, $3, $4::area_kind, $5, $6)",
    )
    .bind(area.id)
    .bind(member.organization)
    .bind(area.center_id)
    .bind(if area.kind == Kind::Quadrant { "quadrant" } else { "block" })
    .bind(area.quadrant_id)
    .bind(&area.code)
    .execute(conn)
    .await
    .map_err(taken("code_taken"))?;
    Ok(())
}

async fn insert_version(conn: &mut PgConnection, member: &Member, area: &Area, reason: Option<&str>) -> Result<()> {
    let size = area.shape.size();
    sqlx::query(
        "insert into area_version
            (organization_id, area_id, revision, shape, area_m2, perimeter_m, is_active, reason, created_by)
         values ($1, $2, $3, $4::jsonb, $5, $6, $7, $8, $9)",
    )
    .bind(member.organization)
    .bind(area.id)
    .bind(area.revision)
    .bind(serde_json::to_string(&area.shape).map_err(|_| ApiError::Internal("unwritable shape"))?)
    .bind(size.area_m2)
    .bind(size.perimeter_m)
    .bind(area.is_active)
    .bind(reason)
    .bind(member.membership)
    .execute(conn)
    .await
    .map_err(taken("changed_meanwhile"))?;
    Ok(())
}

async fn join_block(conn: &mut PgConnection, point: Uuid, block: Uuid) -> Result<()> {
    sqlx::query("update sampling_point set block_id = $2 where id = $1").bind(point).bind(block).execute(conn).await?;
    Ok(())
}

/// Adds to the history of some points where they are now.
async fn record(
    conn: &mut PgConnection,
    member: &Member,
    kind: Kind,
    ids: &[Uuid],
    event: SpotEvent,
    reason: Option<&str>,
) -> Result<()> {
    let statement = if kind == Kind::Sampling {
        "insert into spot_change (id, organization_id, sampling_point_id, event, latitude, longitude, reason, created_by)
         select new.id, organization_id, spot.id, $3::spot_event, latitude, longitude, $4, $5
         from unnest($1::uuid[], $2::uuid[]) as new (id, spot_id) join sampling_point spot on spot.id = spot_id"
    } else {
        "insert into spot_change (id, organization_id, release_point_id, event, latitude, longitude, reason, created_by)
         select new.id, organization_id, spot.id, $3::spot_event, latitude, longitude, $4, $5
         from unnest($1::uuid[], $2::uuid[]) as new (id, spot_id) join release_point spot on spot.id = spot_id"
    };
    sqlx::query(statement)
        .bind(ids.iter().map(|_| Uuid::now_v7()).collect::<Vec<_>>())
        .bind(ids)
        .bind(event.as_str())
        .bind(reason)
        .bind(member.membership)
        .execute(conn)
        .await?;
    Ok(())
}

/// Points added from a list belong to the block they are in, if there is one.
pub async fn listed(conn: &mut PgConnection, member: &Member, ids: &[Uuid]) -> Result<()> {
    record(conn, member, Kind::Sampling, ids, SpotEvent::Created, None).await?;
    let territory = read(conn, member).await?;
    let blocks: Vec<&Area> = territory.areas.iter().filter(|a| a.kind == Kind::Block && a.is_active).collect();
    if blocks.is_empty() {
        return Ok(());
    }
    let ids: HashSet<&Uuid> = ids.iter().collect();
    for spot in territory.spots.iter().filter(|spot| ids.contains(&spot.id)) {
        let block = blocks.iter().find(|b| b.center_id == spot.center_id && b.shape.holds(spot.position));
        if let Some(block) = block {
            join_block(conn, spot.id, block.id).await?;
        }
    }
    Ok(())
}

/// Moves one sampling point with the rules of the map.
pub async fn move_point(
    conn: &mut PgConnection,
    member: &Member,
    id: Uuid,
    from: Position,
    to: Position,
) -> Result<()> {
    let item = Item {
        id,
        kind: Kind::Sampling,
        code: String::new(),
        center_id: None,
        place: Place::Spot(to),
        before: Some(Before::Position(from)),
    };
    let draft = Draft { items: vec![item], ..Draft::default() };
    let plan = territory::plan(&read(conn, member).await?, &draft, Uuid::now_v7);
    match plan.issue(id).map(|issue| issue.code.as_str()) {
        None => apply(conn, member, &plan, &draft).await,
        Some("other_center") => Err(ApiError::Invalid("other_center")),
        Some("changed_meanwhile") => Err(ApiError::Conflict("changed_meanwhile")),
        Some(_) => Err(ApiError::Invalid("outside_block")),
    }
}

/// Retires points of a kind or brings them back. The retired ones lose their next visits.
pub async fn set_active(
    conn: &mut PgConnection,
    member: &Member,
    kind: Kind,
    ids: &[Uuid],
    is_active: bool,
    reason: Option<&str>,
) -> Result<()> {
    let statement = if kind == Kind::Sampling {
        "update sampling_point set is_active = $2 where id = any($1)"
    } else {
        "update release_point set is_active = $2 where id = any($1)"
    };
    sqlx::query(statement).bind(ids).bind(is_active).execute(&mut *conn).await?;
    if !is_active {
        free_plans(conn, Lost::Points { is_release: kind == Kind::Release, ids }).await?;
    }
    let event = if is_active { SpotEvent::Restored } else { SpotEvent::Retired };
    record(conn, member, kind, ids, event, reason).await
}

/// Retiring an area retires what is inside, for the same reason.
async fn area_state(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<StateChange>,
) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let reason = territory::reason(&change.reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    let saved = read(&mut tx, &member).await?;
    let area = saved.area(id).ok_or(ApiError::NotFound)?;
    if area.is_active == change.is_active {
        return Err(ApiError::Conflict("changed_meanwhile"));
    }
    let next = |area: &Area| Area { revision: area.revision + 1, is_active: change.is_active, ..area.clone() };
    if change.is_active {
        let quadrant = area.quadrant_id.and_then(|id| saved.area(id));
        if quadrant.is_some_and(|quadrant| !quadrant.is_active) {
            return Err(ApiError::Conflict("area_retired"));
        }
        if quadrant.is_some_and(|quadrant| !quadrant.shape.covers(&area.shape)) {
            return Err(ApiError::Conflict("outside_its_quadrant"));
        }
        insert_version(&mut tx, &member, &next(area), Some(reason)).await?;
    } else {
        let areas = saved.areas.iter().filter(|a| a.is_active && (a.id == id || a.quadrant_id == Some(id)));
        let areas: Vec<&Area> = areas.collect();
        for area in &areas {
            insert_version(&mut tx, &member, &next(area), Some(reason)).await?;
        }
        let inside = |spot: &&Spot| spot.is_active && areas.iter().any(|area| Some(area.id) == spot.area_id);
        let spots: Vec<&Spot> = saved.spots.iter().filter(inside).collect();
        for kind in [Kind::Sampling, Kind::Release] {
            let ids: Vec<Uuid> = spots.iter().filter(|spot| spot.kind == kind).map(|spot| spot.id).collect();
            set_active(&mut tx, &member, kind, &ids, false, Some(reason)).await?;
        }
    }
    let deed = if change.is_active { Deed::AreaRestored } else { Deed::AreaRetired };
    member.did_with(&mut tx, deed, "select code from area where id = $1", id).await?;
    tx.commit().await?;
    app.look_at_streets();
    Ok(Json(()))
}

async fn spot_state(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<StateChange>,
) -> Result<Json<()>> {
    member.require(&[Role::Admin])?;
    let reason = territory::reason(&change.reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    let saved = read(&mut tx, &member).await?;
    let spot = saved.spot(id).ok_or(ApiError::NotFound)?;
    if spot.is_active == change.is_active {
        return Err(ApiError::Conflict("changed_meanwhile"));
    }
    let area = spot.area_id.and_then(|id| saved.area(id));
    if change.is_active && area.is_some_and(|area| !area.is_active) {
        return Err(ApiError::Conflict("area_retired"));
    }
    set_active(&mut tx, &member, spot.kind, &[id], change.is_active, Some(reason)).await?;
    member
        .did_with(
            &mut tx,
            Deed::SpotChanged,
            "select code from sampling_point where id = $1 union all select code from release_point where id = $1",
            id,
        )
        .await?;
    tx.commit().await?;
    app.look_at_streets();
    Ok(Json(()))
}

async fn history(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<AreaHistory>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    let center: Option<Uuid> =
        sqlx::query_scalar("select center_id from area where id = $1").bind(id).fetch_optional(&mut *tx).await?;
    member.require_center(&mut tx, center.ok_or(ApiError::NotFound)?).await?;
    type VersionRow = (i32, bool, String, Option<String>, String, OffsetDateTime);
    let versions: Vec<VersionRow> = sqlx::query_as(
        "select v.revision, v.is_active, v.shape::text, v.reason, p.name, v.created_at
         from area_version v join person p on p.id = v.created_by
         where v.area_id = $1 order by v.revision desc",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let versions = versions.into_iter().map(|(revision, is_active, text, reason, person_name, at)| {
        Ok(Version { revision, is_active, shape: shape(&text)?, reason, person_name, at })
    });
    let versions = versions.collect::<Result<_>>()?;
    type ChangeRow = (bool, String, String, Option<String>, String, OffsetDateTime);
    let changes: Vec<ChangeRow> = sqlx::query_as(
        "with inside as (select id from area where id = $1 or quadrant_id = $1)
         select s.id is not null, coalesce(s.code, r.code), c.event::text, c.reason, p.name, c.created_at
         from spot_change c
         join person p on p.id = c.created_by
         left join sampling_point s on s.id = c.sampling_point_id
         left join release_point r on r.id = c.release_point_id
         where s.block_id in (select id from inside) or r.quadrant_id = $1
         order by c.created_at desc, c.id desc limit 500",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let changes = changes.into_iter().map(|(is_sampling, code, event, reason, person_name, at)| {
        let kind = if is_sampling { Kind::Sampling } else { Kind::Release };
        let event = SpotEvent::parse(&event).ok_or(ApiError::Internal("unknown event"))?;
        Ok(SpotChange { kind, code, event, reason, person_name, at })
    });
    Ok(Json(AreaHistory { versions, changes: changes.collect::<Result<_>>()? }))
}

/// Saves the quadrants of a file, all or none. The screen already explained each problem.
async fn import(State(app): State<App>, member: Member, Json(request): Json<AreaImport>) -> Result<Json<usize>> {
    member.require(&[Role::Admin])?;
    match request.areas.len() {
        0 => return Err(ApiError::Invalid("empty_geojson")),
        n if n > MAX_IMPORT => return Err(ApiError::Invalid("too_many_areas")),
        _ => {}
    }
    let mut rows = Vec::with_capacity(request.areas.len());
    for area in request.areas {
        let code = aedes_domain::text::code(&area.code).map_err(ApiError::Invalid)?;
        let shape = area.shape.rounded();
        shape.check().map_err(ApiError::Invalid)?;
        rows.push(Row { code, shape: Some(shape), problem: None });
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, request.center_id).await?;
    db::lock_territory(&mut tx, member.organization).await?;
    territory::review(&read(&mut tx, &member).await?, &mut rows);
    if rows.iter().any(|row| row.problem.is_some()) {
        return Err(ApiError::Conflict("changed_meanwhile"));
    }
    let count = rows.len();
    for Row { code, shape, .. } in rows {
        let Some(shape) = shape else { continue };
        let area = Area {
            id: Uuid::now_v7(),
            kind: Kind::Quadrant,
            center_id: request.center_id,
            quadrant_id: None,
            code,
            revision: 1,
            is_active: true,
            shape,
        };
        insert_area(&mut tx, &member, &area).await?;
        insert_version(&mut tx, &member, &area, None).await?;
    }
    member
        .did_with(&mut tx, Deed::QuadrantsImported, "select name from center where id = $1", request.center_id)
        .await?;
    tx.commit().await?;
    Ok(Json(count))
}

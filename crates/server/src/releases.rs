//! Lots of capsules, where they will be released, and what was released.

use aedes_domain::{
    access::Role,
    board::ChangeKind,
    deeds::Deed,
    field::{FieldLot, FieldPoint, PlannedRelease},
    points::{AssignmentsSaved, MAX_IMPORT_ROWS, MAX_WEEKS},
    releases::{
        CapsuleLot, Closed, EggsPerCapsule, MAX_EGGS, MAX_LOT, MAX_RELEASE, NewCapsuleLot, NewReleasePlans,
        ReleasePlace, ReleaseRow, ReleaseState, ReleaseWeek, Skip,
    },
    results::Reason,
    text,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    assignments::can_plan,
    auth::Member,
    board::{begin_change, take_out},
    db,
    error::{ApiError, Result},
};

const PLANNERS: &[Role] = &[Role::Supervisor, Role::Admin];
const TREND_WEEKS: i64 = 12;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/releases", get(one_week))
        .route("/releases/{id}/void", post(void))
        .route("/release-plans", post(plan))
        .route("/release-plans/{id}/cancel", post(cancel))
        .route("/capsule-lots", get(lots).post(add_lot))
        .route("/capsule-lots/{id}/eggs", post(set_eggs))
        .route("/capsule-lots/{id}/close", post(close_lot))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

#[derive(Deserialize)]
struct InWeek {
    center_id: Uuid,
    /// Any day of the week.
    on: Date,
    quadrant: Option<Uuid>,
    person: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    point_id: Uuid,
    person_id: Uuid,
    person_name: String,
    day: Date,
    at: Option<OffsetDateTime>,
    planned: Option<i32>,
    is_late: bool,
    quantity: Option<i32>,
    lot_code: Option<String>,
    eggs: Option<i64>,
    skipped: Option<String>,
    meters: Option<f64>,
    void_reason: Option<String>,
}

impl Row {
    fn into_release(self) -> ReleaseRow {
        let state = match (self.quantity.zip(self.lot_code), self.skipped.as_deref().and_then(Skip::parse)) {
            (Some((quantity, lot_code)), _) => ReleaseState::Released { quantity, lot_code, eggs: self.eggs },
            (None, Some(reason)) => ReleaseState::Skipped { reason },
            (None, None) if self.is_late => ReleaseState::Missed,
            (None, None) => ReleaseState::Planned,
        };
        ReleaseRow {
            id: self.id,
            point_id: self.point_id,
            person_id: self.person_id,
            person_name: self.person_name,
            on: self.day,
            at: self.at,
            planned: self.planned,
            state,
            meters: self.meters,
            void_reason: self.void_reason,
        }
    }
}

async fn one_week(
    State(app): State<App>,
    member: Member,
    Query(InWeek { center_id, on, quadrant, person }): Query<InWeek>,
) -> Result<Json<ReleaseWeek>> {
    member.require(PLANNERS)?;
    if !(2000..2200).contains(&on.year()) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let start = db::week_start(&mut tx).await?.of(on);
    let rows = read(&mut tx, center_id, start, start + Duration::days(6), quadrant, person).await?;
    // Retired points are needed while the week still shows them.
    let mut named: Vec<Uuid> = rows.iter().map(|row| row.point_id).collect();
    named.sort_unstable();
    named.dedup();
    let places: Vec<(Uuid, String, String, f64, f64)> = sqlx::query_as(
        "select p.id, p.code, a.code, p.latitude, p.longitude
         from release_point p join area a on a.id = p.quadrant_id
         where p.center_id = $1 and (p.is_active or p.id = any($2))
           and ($3::uuid is null or p.quadrant_id = $3)
         order by a.code, p.code",
    )
    .bind(center_id)
    .bind(named)
    .bind(quadrant)
    .fetch_all(&mut *tx)
    .await?;
    let first = start - Duration::weeks(TREND_WEEKS - 1);
    let past: Vec<(Date, i64)> = sqlx::query_as(
        "select w.first, coalesce(sum(r.quantity), 0)::bigint
         from center_calendar o
         cross join lateral (select $2::date + n * 7 as first from generate_series(0, $3::int - 1) n) w
         left join release r on r.center_id = $1 and r.voided_at is null
          and r.happened_at >= w.first::timestamp at time zone o.time_zone
          and r.happened_at < (w.first + 7)::timestamp at time zone o.time_zone
          and ($4::uuid is null or exists (select 1 from release_point p where p.id = r.point_id and p.quadrant_id = $4))
          and ($5::uuid is null or r.membership_id = $5)
         where o.center_id = $1
         group by 1 order by 1",
    )
    .bind(center_id)
    .bind(first)
    .bind(TREND_WEEKS as i32)
    .bind(quadrant)
    .bind(person)
    .fetch_all(&mut *tx)
    .await?;
    let max_distance_m = sqlx::query_scalar("select max_distance_m from organization where organization_id = $1")
        .bind(member.organization)
        .fetch_one(&mut *tx)
        .await?;
    Ok(Json(ReleaseWeek {
        places: places
            .into_iter()
            .map(|(id, code, quadrant_code, latitude, longitude)| ReleasePlace {
                id,
                code,
                quadrant_code,
                latitude,
                longitude,
            })
            .collect(),
        rows,
        trend: past,
        max_distance_m,
    }))
}

async fn plan(
    State(app): State<App>,
    member: Member,
    Json(new): Json<NewReleasePlans>,
) -> Result<Json<AssignmentsSaved>> {
    member.require(PLANNERS)?;
    if new.weeks == 0 || new.weeks > MAX_WEEKS {
        return Err(ApiError::Invalid("invalid_weeks"));
    }
    if !(1..=MAX_RELEASE).contains(&new.quantity) {
        return Err(ApiError::Invalid("invalid_release_quantity"));
    }
    let mut point_ids = new.point_ids;
    point_ids.sort_unstable();
    point_ids.dedup();
    if point_ids.is_empty() || point_ids.len() > MAX_IMPORT_ROWS {
        return Err(ApiError::Invalid("no_points"));
    }
    let mut tx = member.begin(&app).await?;
    can_plan(&mut tx, &member, new.center_id, new.person_id, new.due_on, new.weeks).await?;
    let known: Vec<Uuid> = sqlx::query_scalar(
        "select id from release_point where id = any($1) and center_id = $2 and is_active order by id for share",
    )
    .bind(&point_ids)
    .bind(new.center_id)
    .fetch_all(&mut *tx)
    .await?;
    if known.len() != point_ids.len() {
        return Err(ApiError::Invalid("unknown_point"));
    }
    let plans: Vec<(Uuid, Date)> = (0..i64::from(new.weeks))
        .flat_map(|week| point_ids.iter().map(move |point| (*point, new.due_on + Duration::weeks(week))))
        .collect();
    let change = Uuid::now_v7();
    begin_change(&mut tx, &member, change, new.center_id, ChangeKind::Assigned).await?;
    let created = sqlx::query(
        "insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity, created_by,
                                   change_id)
         select id, $1, $2, point_id, $3, due_on, $4, $5, $9
         from unnest($6::uuid[], $7::uuid[], $8::date[]) as t (id, point_id, due_on)
         on conflict (point_id, due_on) where cancelled_at is null do nothing",
    )
    .bind(member.organization)
    .bind(new.center_id)
    .bind(new.person_id)
    .bind(new.quantity)
    .bind(member.membership)
    .bind(plans.iter().map(|_| Uuid::now_v7()).collect::<Vec<_>>())
    .bind(plans.iter().map(|p| p.0).collect::<Vec<_>>())
    .bind(plans.iter().map(|p| p.1).collect::<Vec<_>>())
    .bind(change)
    .execute(&mut *tx)
    .await?;
    let created = usize::try_from(created.rows_affected()).unwrap_or(usize::MAX);
    member.did_with(&mut tx, Deed::ReleasesPlanned, "select name from person where id = $1", new.person_id).await?;
    tx.commit().await?;
    Ok(Json(AssignmentsSaved { created, skipped: plans.len().saturating_sub(created) }))
}

async fn cancel(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    take_out(&mut tx, &member, true, id).await?;
    member
        .did_with(
            &mut tx,
            Deed::ReleaseCancelled,
            "select p.code from release_plan r join release_point p on p.id = r.point_id where r.id = $1",
            id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn void(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(PLANNERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let found: Option<(Uuid, bool)> =
        sqlx::query_as("select center_id, voided_at is not null from release where id = $1 for update")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (center, is_void) = found.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center).await?;
    if is_void {
        return Err(ApiError::Conflict("already_resolved"));
    }
    sqlx::query("update release set voided_at = now(), voided_by = $2, void_reason = $3 where id = $1")
        .bind(id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    member
        .did_with(
            &mut tx,
            Deed::ReleaseVoided,
            "select p.code from release r join release_point p on p.id = r.point_id where r.id = $1",
            id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

#[derive(sqlx::FromRow)]
struct LotRow {
    id: Uuid,
    code: String,
    strain: Option<String>,
    made_on: Date,
    eggs_per_capsule: Option<i32>,
    quantity: i32,
    released: i64,
    closed_at: Option<OffsetDateTime>,
    closed_by: Option<String>,
    close_reason: Option<String>,
}

impl From<LotRow> for CapsuleLot {
    fn from(row: LotRow) -> Self {
        let closed = match (row.closed_at, row.closed_by, row.close_reason) {
            (Some(at), Some(person_name), Some(reason)) => Some(Closed { at, person_name, reason }),
            _ => None,
        };
        Self {
            id: row.id,
            code: row.code,
            strain: row.strain,
            made_on: row.made_on,
            eggs_per_capsule: row.eggs_per_capsule,
            quantity: row.quantity.into(),
            released: row.released,
            closed,
        }
    }
}

async fn read_lots(conn: &mut PgConnection, center: Uuid) -> Result<Vec<CapsuleLot>> {
    let rows: Vec<LotRow> = sqlx::query_as(
        "select l.id, l.code, l.strain, l.made_on, l.eggs_per_capsule, l.quantity,
                (select coalesce(sum(r.quantity), 0)::bigint from release r
                 where r.lot_id = l.id and r.voided_at is null) as released,
                l.closed_at, closer.name as closed_by, l.close_reason
         from capsule_lot l left join person closer on closer.id = l.closed_by
         where l.center_id = $1 order by l.closed_at is not null, l.created_at desc limit 1000",
    )
    .bind(center)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(CapsuleLot::from).collect())
}

async fn lots(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Vec<CapsuleLot>>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    Ok(Json(read_lots(&mut tx, center_id).await?))
}

async fn add_lot(State(app): State<App>, member: Member, Json(new): Json<NewCapsuleLot>) -> Result<Json<String>> {
    member.require(PLANNERS)?;
    if !(1..=MAX_LOT).contains(&new.quantity) {
        return Err(ApiError::Invalid("invalid_lot_quantity"));
    }
    check_eggs(new.eggs_per_capsule)?;
    let strain = new.strain.trim();
    if strain.chars().count() > 60 || strain.chars().any(char::is_control) {
        return Err(ApiError::Invalid("invalid_strain"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    let is_recent: bool = sqlx::query_scalar("select $1 between app_today($2) - 730 and app_today($2) + 1")
        .bind(new.made_on)
        .bind(new.center_id)
        .fetch_one(&mut *tx)
        .await?;
    if !is_recent {
        return Err(ApiError::Invalid("invalid_made_on"));
    }
    let number: i32 = sqlx::query_scalar(
        "update organization set next_capsule_lot = next_capsule_lot + 1 where organization_id = $1
         returning next_capsule_lot - 1",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    let code = format!("M-{number:06}");
    sqlx::query(
        "insert into capsule_lot (id, organization_id, center_id, code, eggs_per_capsule, strain, made_on, quantity, created_by)
         values ($1, $2, $3, $4, $5, nullif($6, ''), $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(new.center_id)
    .bind(&code)
    .bind(new.eggs_per_capsule)
    .bind(strain)
    .bind(new.made_on)
    .bind(new.quantity)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_to(&mut tx, Deed::CapsuleLotAdded, &code).await?;
    tx.commit().await?;
    Ok(Json(code))
}

fn check_eggs(eggs: Option<i32>) -> Result<()> {
    match eggs {
        Some(eggs) if !(1..=MAX_EGGS).contains(&eggs) => Err(ApiError::Invalid("invalid_eggs_per_capsule")),
        _ => Ok(()),
    }
}

/// The number can arrive after the lot, and then the past releases also know their eggs.
async fn set_eggs(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(EggsPerCapsule { eggs_per_capsule }): Json<EggsPerCapsule>,
) -> Result<Json<()>> {
    member.require(PLANNERS)?;
    check_eggs(eggs_per_capsule)?;
    let mut tx = member.begin(&app).await?;
    let center: Option<Uuid> = sqlx::query_scalar("select center_id from capsule_lot where id = $1 for update")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    member.require_center(&mut tx, center.ok_or(ApiError::NotFound)?).await?;
    sqlx::query("update capsule_lot set eggs_per_capsule = $2 where id = $1")
        .bind(id)
        .bind(eggs_per_capsule)
        .execute(&mut *tx)
        .await?;
    member.did_with(&mut tx, Deed::CapsuleLotEggsSet, "select code from capsule_lot where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn close_lot(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(PLANNERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let found: Option<(Uuid, bool)> =
        sqlx::query_as("select center_id, closed_at is not null from capsule_lot where id = $1 for update")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (center, is_closed) = found.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center).await?;
    if is_closed {
        return Err(ApiError::Conflict("already_resolved"));
    }
    sqlx::query("update capsule_lot set closed_at = now(), closed_by = $2, close_reason = $3 where id = $1")
        .bind(id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    member.did_with(&mut tx, Deed::CapsuleLotClosed, "select code from capsule_lot where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// What one person has to release, from yesterday to two weeks without signal.
pub async fn planned_for(conn: &mut PgConnection, person: Uuid) -> Result<Vec<PlannedRelease>> {
    type Planned = (Uuid, Date, i32, bool, Uuid, String, String, f64, f64);
    let rows: Vec<Planned> = sqlx::query_as(
        "select r.id, r.due_on, r.quantity,
                exists (select 1 from release done where done.plan_id = r.id and done.voided_at is null),
                p.id, p.code, a.code, p.latitude, p.longitude
         from release_plan r
         join release_point p on p.id = r.point_id
         join area a on a.id = p.quadrant_id
         where r.membership_id = $1 and r.cancelled_at is null
           -- The first range is wider than any time zone, and the index can use it.
           and r.due_on between current_date - 3 and current_date + 16
           and r.due_on between app_today(r.center_id) - 1 and app_today(r.center_id) + 14
         order by r.due_on, a.code, p.code",
    )
    .bind(person)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, due_on, quantity, is_done, point, code, quadrant, latitude, longitude)| PlannedRelease {
            id,
            point: FieldPoint {
                id: point,
                code,
                name: format!("Cuadrante {quadrant}"),
                latitude,
                longitude,
                trap: None,
                paddle: None,
            },
            quadrant: Some(quadrant),
            due_on,
            quantity,
            is_done,
        })
        .collect())
}

pub async fn lots_for(conn: &mut PgConnection, person: Uuid) -> Result<Vec<FieldLot>> {
    let rows: Vec<(Uuid, String, i64)> = sqlx::query_as(
        "select l.id, l.code, l.quantity - coalesce(
                (select sum(r.quantity) from release r where r.lot_id = l.id and r.voided_at is null), 0)
         from capsule_lot l join membership_center mc on mc.center_id = l.center_id and mc.membership_id = $1
         where l.closed_at is null order by l.created_at desc limit 200",
    )
    .bind(person)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(id, code, left)| FieldLot { id, code, left }).collect())
}

/// Each release belongs to the day it was made, and the plan of one that nobody made to the day it was due.
pub(crate) async fn read(
    conn: &mut PgConnection,
    center: Uuid,
    from: Date,
    to: Date,
    quadrant: Option<Uuid>,
    person: Option<Uuid>,
) -> Result<Vec<ReleaseRow>> {
    let rows: Vec<Row> = sqlx::query_as(
        "select r.id, r.point_id, person.id as person_id, person.name as person_name, (r.happened_at at time zone o.time_zone)::date as day, r.happened_at as at,
                p.quantity as planned, false as is_late, r.quantity, l.code as lot_code,
                r.quantity::bigint * l.eggs_per_capsule as eggs, r.skipped::text as skipped,
                r.distance_m as meters, r.void_reason
         from center_calendar o
         join release r on r.center_id = o.center_id
          and r.happened_at >= $2::date::timestamp at time zone o.time_zone
          and r.happened_at < ($3::date + 1)::timestamp at time zone o.time_zone
         join person on person.id = r.membership_id
         left join release_plan p on p.id = r.plan_id
         left join capsule_lot l on l.id = r.lot_id
         where o.center_id = $1 and ($5::uuid is null or r.membership_id = $5)
           and ($4::uuid is null or exists (select 1 from release_point q where q.id = r.point_id and q.quadrant_id = $4))
         union all
         select p.id, p.point_id, person.id, person.name, p.due_on, null, p.quantity, p.due_on < app_today($1), null, null, null, null, null, null
         from release_plan p join person on person.id = p.membership_id
         where p.center_id = $1 and p.due_on between $2 and $3 and p.cancelled_at is null
           and ($5::uuid is null or p.membership_id = $5)
           and ($4::uuid is null or exists (select 1 from release_point q where q.id = p.point_id and q.quadrant_id = $4))
           and not exists (select 1 from release r where r.plan_id = p.id and r.voided_at is null)
         order by day, person_name, id",
    )
    .bind(center)
    .bind(from)
    .bind(to)
    .bind(quadrant)
    .bind(person)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(Row::into_release).collect())
}

//! What a phone downloads to work without signal, and what it sends when signal returns.

use aedes_domain::{
    field::{
        Batch, BatchReport, FieldPaddle, FieldPoint, FieldSupply, LONGEST_WORKDAY, Location, LocationMode, MAX_BATCH,
        Outcome, PlannedVisit, Rejected, ReleaseRecord, Snapshot, TrackRecord, VisitRecord, WorkdayRecord, clean_used,
    },
    inventory::Unit,
    releases::ReleaseOutcome,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::secrets::hex,
    db,
    devices::FieldDevice,
    error::{ApiError, Result, taken},
    incidents, messages, motorcycles,
    organizations::RegionRow,
    releases, signatures,
};

pub fn routes() -> Router<App> {
    Router::new().route("/field/snapshot", get(snapshot))
}

/// Apart because a day without signal is larger than any other request.
pub fn sync_route() -> Router<App> {
    Router::new().route("/field/sync", post(sync)).layer(DefaultBodyLimit::max(1024 * 1024))
}

/// The whole plan, only when it is not the one the phone already has. Phones ask every minute with mobile data.
async fn snapshot(State(app): State<App>, device: FieldDevice, headers: HeaderMap) -> Result<Response> {
    let body = serde_json::to_vec(&plan(&app, &device).await?).map_err(|_| ApiError::Internal("plan"))?;
    let tag = format!("\"{}\"", hex(&Sha256::digest(&body)));
    if headers.get(header::IF_NONE_MATCH).is_some_and(|known| known.as_bytes() == tag.as_bytes()) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    Ok(([(header::CONTENT_TYPE, "application/json".to_owned()), (header::ETAG, tag)], body).into_response())
}

async fn plan(app: &App, device: &FieldDevice) -> Result<Snapshot> {
    let mut tx = device.begin(app).await?;
    let (organization, person_name): (String, String) = sqlx::query_as(
        "select o.name, u.display_name from organization o, app_user u where o.organization_id = $1 and u.id = $2",
    )
    .bind(device.organization)
    .bind(device.user)
    .fetch_one(&mut *tx)
    .await?;
    let region = RegionRow::of_organization(&mut tx).await?;
    let points: Vec<PointRow> = sqlx::query_as(
        "select p.id, p.code, p.name, p.latitude, p.longitude, n.trap_code, n.paddle_code, n.paddle_since
         from sampling_point p join membership_center mc on mc.center_id = p.center_id and mc.membership_id = $1
              join center c on c.id = p.center_id
              join point_now n on n.point_id = p.id
         where p.is_active and c.is_active order by p.code",
    )
    .bind(device.membership)
    .fetch_all(&mut *tx)
    .await?;
    // From yesterday, in case the day changes in the field, to two weeks without signal.
    let visits: Vec<(Uuid, Uuid, Date, bool)> = sqlx::query_as(
        "select a.id, a.point_id, a.due_on,
                exists (select 1 from visit v where v.assignment_id = a.id and v.voided_at is null)
         from assignment a
         where a.membership_id = $1 and a.cancelled_at is null
           -- The first range is wider than any time zone, and the index can use it.
           and a.due_on between current_date - 3 and current_date + 16
           and a.due_on between app_today(a.center_id) - 1 and app_today(a.center_id) + 14
         order by a.due_on, a.id",
    )
    .bind(device.membership)
    .fetch_all(&mut *tx)
    .await?;
    let open_workday: Option<(Uuid, OffsetDateTime)> = sqlx::query_as(
        "select id, started_at from workday
         where membership_id = $1 and ended_at is null and started_at > now() - make_interval(secs => $2)
         order by started_at desc limit 1",
    )
    .bind(device.membership)
    .bind(LONGEST_WORKDAY.as_seconds_f64())
    .fetch_optional(&mut *tx)
    .await?;
    let planned = releases::planned_for(&mut tx, device.membership).await?;
    let lots = releases::lots_for(&mut tx, device.membership).await?;
    let lent = motorcycles::lent_to(&mut tx, device.membership).await?;
    let papers = signatures::awaited_from(&mut tx, device.membership).await?;
    let messages = messages::sent_to(&mut tx, device.membership).await?;
    let supplies: Vec<(Uuid, String, String, String, i64)> = sqlx::query_as(
        "select l.id, s.name, l.code, s.unit::text, (sum(n.quantity) - sum(coalesce(r.quantity, 0)))::bigint
         from stock_now n join supply_lot l on l.id = n.lot_id join supply s on s.id = l.supply_id
              left join reported_use r on r.lot_id = n.lot_id and r.person_id = n.person_id and r.center_id = n.center_id
         where n.person_id = $1 group by l.id, s.name, l.code, s.unit order by s.name, l.code",
    )
    .bind(device.membership)
    .fetch_all(&mut *tx)
    .await?;
    // Longer than a phone keeps them.
    let voided: Vec<Uuid> = sqlx::query_scalar(
        "select id from visit where membership_id = $1 and voided_at is not null and happened_at > now() - interval '16 days'
         union all
         select id from release where membership_id = $1 and voided_at is not null and happened_at > now() - interval '16 days'
         union all
         select id from fuel_load where membership_id = $1 and voided_at is not null and happened_at > now() - interval '16 days'
         order by 1",
    )
    .bind(device.membership)
    .fetch_all(&mut *tx)
    .await?;
    let reported = incidents::reported_by(&mut tx, device.membership).await?;
    sqlx::query("update device set last_seen_at = now() where id = $1").bind(device.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Snapshot {
        voided,
        releases: planned,
        lots,
        incidents: reported,
        motorcycles: lent,
        papers,
        messages,
        supplies: supplies
            .into_iter()
            .map(|(lot_id, name, lot_code, unit, left)| {
                let unit = Unit::parse(&unit).ok_or(ApiError::Internal("unknown unit"))?;
                Ok(FieldSupply { lot_id, name, lot_code, unit, left })
            })
            .collect::<Result<_>>()?,
        region,
        open_workday: open_workday.map(|(id, started_at)| WorkdayRecord { id, started_at, ended_at: None }),
        organization,
        person_name,
        location_mode: device.location_mode,
        points: points.into_iter().map(FieldPoint::from).collect(),
        visits: visits
            .into_iter()
            .map(|(id, point_id, due_on, is_done)| PlannedVisit { id, point_id, due_on, is_done })
            .collect(),
    })
}

#[derive(sqlx::FromRow)]
struct PointRow {
    id: Uuid,
    code: String,
    name: String,
    latitude: f64,
    longitude: f64,
    trap_code: Option<String>,
    paddle_code: Option<String>,
    paddle_since: Option<OffsetDateTime>,
}

impl From<PointRow> for FieldPoint {
    fn from(row: PointRow) -> Self {
        Self {
            id: row.id,
            code: row.code,
            name: row.name,
            latitude: row.latitude,
            longitude: row.longitude,
            trap: row.trap_code,
            paddle: row.paddle_since.map(|since| FieldPaddle { code: row.paddle_code, since }),
        }
    }
}

/// Saves each record by itself: one with a problem never holds back the others.
async fn sync(State(app): State<App>, device: FieldDevice, Json(batch): Json<Batch>) -> Result<Json<BatchReport>> {
    if batch.len() > MAX_BATCH {
        return Err(ApiError::Invalid("too_many_records"));
    }
    let offset = (batch.sent_at - OffsetDateTime::now_utc()).whole_seconds();
    let offset = i32::try_from(offset).unwrap_or(if offset > 0 { i32::MAX } else { i32::MIN });
    let mut tx = device.begin(&app).await?;
    db::lock_records(&mut tx, device.membership).await?;
    let mut rejected = Vec::new();
    for workday in &batch.workdays {
        if let Some(code) = attempt(&mut tx, async |conn| save_workday(conn, &device, workday).await).await? {
            rejected.push(Rejected { id: workday.id, code: code.to_owned() });
        }
    }
    for visit in batch.visits {
        let id = visit.id;
        if let Some(code) = attempt(&mut tx, async |conn| save_visit(conn, &device, visit, offset).await).await? {
            rejected.push(Rejected { id, code: code.to_owned() });
        }
    }
    for release in batch.releases {
        let id = release.id;
        if let Some(code) = attempt(&mut tx, async |conn| save_release(conn, &device, release, offset).await).await? {
            rejected.push(Rejected { id, code: code.to_owned() });
        }
    }
    for incident in batch.incidents {
        let id = incident.id;
        let save = async |conn: &mut PgConnection| match is_saved(conn, &device, "incident", id).await? {
            true => Ok(()),
            false => incidents::receive(conn, &device, incident, offset).await,
        };
        if let Some(code) = attempt(&mut tx, save).await? {
            rejected.push(Rejected { id, code: code.to_owned() });
        }
    }
    for load in batch.fuel {
        let id = load.id;
        let save = async |conn: &mut PgConnection| match is_saved(conn, &device, "fuel_load", id).await? {
            true => Ok(()),
            false => motorcycles::receive(conn, &device, load, offset).await,
        };
        if let Some(code) = attempt(&mut tx, save).await? {
            rejected.push(Rejected { id, code: code.to_owned() });
        }
    }
    for signature in batch.signatures {
        let id = signature.id;
        let save = async |conn: &mut PgConnection| match is_saved(conn, &device, "signature", id).await? {
            true => Ok(()),
            false => signatures::receive(conn, &device, signature, offset).await,
        };
        if let Some(code) = attempt(&mut tx, save).await? {
            rejected.push(Rejected { id, code: code.to_owned() });
        }
    }
    for seen in &batch.seen {
        if let Some(code) = attempt(&mut tx, async |conn| messages::receive(conn, &device, seen, offset).await).await? {
            rejected.push(Rejected { id: seen.id, code: code.to_owned() });
        }
    }
    if device.location_mode == LocationMode::Full {
        save_track(&mut tx, &device, &batch.track).await?;
    }
    sqlx::query("update device set last_seen_at = now() where id = $1").bind(device.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(BatchReport { rejected }))
}

/// Runs inside a savepoint. Returns the code when the record cannot be saved because of what it says.
async fn attempt(
    conn: &mut PgConnection,
    save: impl AsyncFnOnce(&mut PgConnection) -> Result<()>,
) -> Result<Option<&'static str>> {
    let mut point = conn.begin().await?;
    match save(&mut point).await {
        Ok(()) => {
            point.commit().await?;
            Ok(None)
        }
        Err(ApiError::Invalid(code) | ApiError::Conflict(code)) => {
            point.rollback().await?;
            Ok(Some(code))
        }
        // The database refused a value, for example a year it cannot store.
        Err(ApiError::Database(sqlx::Error::Database(e)))
            if e.is_check_violation()
                || e.is_foreign_key_violation()
                || e.code().is_some_and(|c| c.starts_with("22")) =>
        {
            point.rollback().await?;
            Ok(Some("invalid_record"))
        }
        Err(error) => Err(error),
    }
}

/// Records belong to the person, so a replacement phone can finish sending them.
async fn save_workday(conn: &mut PgConnection, device: &FieldDevice, workday: &WorkdayRecord) -> Result<()> {
    let saved = sqlx::query(
        "insert into workday (id, organization_id, device_id, membership_id, started_at, ended_at)
         values ($1, $2, $3, $4, $5, $6)
         on conflict (id) do update
         -- A phone that did not make every record cannot know which was the last one.
         set ended_at = coalesce(workday.ended_at, greatest(excluded.ended_at,
             case when excluded.ended_at is not null
                  then (select max(device_time) from field_work where workday_id = excluded.id) end))
         where workday.membership_id = excluded.membership_id",
    )
    .bind(workday.id)
    .bind(device.organization)
    .bind(device.id)
    .bind(device.membership)
    .bind(workday.started_at)
    .bind(workday.ended_at)
    .execute(&mut *conn)
    .await;
    match saved {
        Ok(done) if done.rows_affected() == 1 => {
            // The person was no longer working, even if the phone kept recording.
            sqlx::query(
                "delete from track_point t using workday w
                 where w.id = $1 and t.workday_id = w.id and t.recorded_at > w.ended_at",
            )
            .bind(workday.id)
            .execute(conn)
            .await?;
            Ok(())
        }
        Ok(_) => Err(ApiError::Conflict("id_taken")),
        // The identifier belongs to another organization, which the policy does not let us see.
        Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some("42501") => Err(ApiError::Conflict("id_taken")),
        Err(e) => Err(e.into()),
    }
}

/// Whether this person already sent this record.
async fn is_saved(conn: &mut PgConnection, device: &FieldDevice, table: &'static str, id: Uuid) -> Result<bool> {
    let sql = match table {
        "visit" => "select membership_id = $2 from visit where id = $1",
        "fuel_load" => "select membership_id = $2 from fuel_load where id = $1",
        "signature" => "select membership_id = $2 from signature where id = $1",
        "incident" => "select reported_by = $2 from incident where id = $1",
        _ => "select membership_id = $2 from release where id = $1",
    };
    let own: Option<bool> = sqlx::query_scalar(sql).bind(id).bind(device.membership).fetch_optional(conn).await?;
    match own {
        Some(false) => Err(ApiError::Conflict("id_taken")),
        own => Ok(own.is_some()),
    }
}

/// What every record needs: a workday of the same person and a place that exists.
async fn check_record(
    conn: &mut PgConnection,
    device: &FieldDevice,
    workday: Uuid,
    location: Option<Location>,
) -> Result<()> {
    if location.is_some_and(|place| !place.is_valid()) {
        return Err(ApiError::Invalid("invalid_record"));
    }
    let own_workday: bool =
        sqlx::query_scalar("select exists (select 1 from workday where id = $1 and membership_id = $2)")
            .bind(workday)
            .bind(device.membership)
            .fetch_one(conn)
            .await?;
    if own_workday { Ok(()) } else { Err(ApiError::Invalid("unknown_workday")) }
}

async fn save_visit(conn: &mut PgConnection, device: &FieldDevice, visit: VisitRecord, offset: i32) -> Result<()> {
    if is_saved(conn, device, "visit", visit.id).await? {
        return Ok(());
    }
    check_record(conn, device, visit.workday_id, visit.location).await?;
    // The visit happened even if the person or the point changed later, so only the organization matters here.
    let center: Option<Uuid> = sqlx::query_scalar("select center_id from sampling_point where id = $1")
        .bind(visit.point_id)
        .fetch_optional(&mut *conn)
        .await?;
    let center = center.ok_or(ApiError::Invalid("unknown_point"))?;
    // An assignment that does not match is not worth losing the visit.
    let mut assignment: Option<Uuid> =
        sqlx::query_scalar("select id from assignment where id = $1 and point_id = $2 and membership_id = $3")
            .bind(visit.assignment_id)
            .bind(visit.point_id)
            .bind(device.membership)
            .fetch_optional(&mut *conn)
            .await?;
    // It may have moved to another day or person while the phone had no signal. The point is already visited, so
    // nobody else has to go. Asked again after waiting for whoever is moving it now.
    if let Some(asked) = assignment {
        let now: Uuid = sqlx::query_scalar("select current_assignment($1)").bind(asked).fetch_one(&mut *conn).await?;
        sqlx::query("select id from assignment where id = $1 for key share").bind(now).execute(&mut *conn).await?;
        assignment = sqlx::query_scalar("select current_assignment($1)").bind(asked).fetch_one(&mut *conn).await?;
    }
    let outcome = visit.outcome.clean().map_err(ApiError::Invalid)?;
    let left = visit.left.clean(&outcome).map_err(ApiError::Invalid)?;
    let used = clean_used(visit.supplies).map_err(ApiError::Invalid)?;
    let (left_paddle, paddle_code) = left.new_paddle();
    let result = outcome.as_str();
    let (has_eggs, bag_code) = match outcome {
        Outcome::Collected { has_eggs, ref bag_code } => (Some(has_eggs), Some(bag_code)),
        _ => (None, None),
    };
    sqlx::query(
        // The block is written down with the visit: moving the point later must not move readings already made.
        "insert into visit (id, organization_id, center_id, point_id, assignment_id, workday_id, device_id,
                            membership_id, result, has_eggs, bag_code, latitude, longitude, accuracy_m, device_time,
                            clock_offset_s, trap_code, left_paddle, paddle_code, block_id)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9::visit_result, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19,
                 (select block_id from sampling_point where id = $4))",
    )
    .bind(visit.id)
    .bind(device.organization)
    .bind(center)
    .bind(visit.point_id)
    .bind(assignment)
    .bind(visit.workday_id)
    .bind(device.id)
    .bind(device.membership)
    .bind(result)
    .bind(has_eggs)
    .bind(bag_code)
    .bind(visit.location.map(|p| p.latitude))
    .bind(visit.location.map(|p| p.longitude))
    .bind(visit.location.and_then(|p| p.accuracy_m))
    .bind(visit.device_time)
    .bind(offset)
    .bind(&left.trap_code)
    .bind(left_paddle)
    .bind(paddle_code)
    .execute(&mut *conn)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(e) if e.constraint() == Some("visit_paddle") => ApiError::Conflict("paddle_used"),
        sqlx::Error::Database(e) if e.constraint() == Some("visit_bag") => ApiError::Conflict("bag_used"),
        sqlx::Error::Database(e) if e.is_unique_violation() => ApiError::Conflict("id_taken"),
        _ => error.into(),
    })?;
    // What was used is written as it was said, even when it is more than what the person had.
    sqlx::query(
        "insert into visit_supply (visit_id, lot_id, organization_id, quantity)
         select $1, l.id, $2, u.quantity from unnest($3::uuid[], $4::integer[]) as u (lot_id, quantity)
              join supply_lot l on l.id = u.lot_id",
    )
    .bind(visit.id)
    .bind(device.organization)
    .bind(used.iter().map(|u| u.lot_id).collect::<Vec<_>>())
    .bind(used.iter().map(|u| u.quantity).collect::<Vec<_>>())
    .execute(conn)
    .await?;
    Ok(())
}

async fn save_release(
    conn: &mut PgConnection,
    device: &FieldDevice,
    release: ReleaseRecord,
    offset: i32,
) -> Result<()> {
    if is_saved(conn, device, "release", release.id).await? {
        return Ok(());
    }
    check_record(conn, device, release.workday_id, release.location).await?;
    release.outcome.check().map_err(ApiError::Invalid)?;
    let center: Option<Uuid> = sqlx::query_scalar("select center_id from release_point where id = $1")
        .bind(release.point_id)
        .fetch_optional(&mut *conn)
        .await?;
    let center = center.ok_or(ApiError::Invalid("unknown_point"))?;
    // A plan that does not match is not worth losing the release.
    let mut plan: Option<Uuid> =
        sqlx::query_scalar("select id from release_plan where id = $1 and point_id = $2 and membership_id = $3")
            .bind(release.plan_id)
            .bind(release.point_id)
            .bind(device.membership)
            .fetch_optional(&mut *conn)
            .await?;
    // The same as with visits.
    if let Some(asked) = plan {
        let now: Uuid = sqlx::query_scalar("select current_release_plan($1)").bind(asked).fetch_one(&mut *conn).await?;
        sqlx::query("select id from release_plan where id = $1 for key share").bind(now).execute(&mut *conn).await?;
        plan = sqlx::query_scalar("select current_release_plan($1)").bind(asked).fetch_one(&mut *conn).await?;
    }
    let (lot, quantity, skipped) = match release.outcome {
        ReleaseOutcome::Released { lot_id, quantity } => (Some(lot_id), Some(quantity), None),
        ReleaseOutcome::Skipped { reason } => (None, None, Some(reason.as_str())),
    };
    if let Some(lot) = lot {
        // The capsules are already out, so a closed or finished lot is still the truth.
        let known: bool =
            sqlx::query_scalar("select exists (select 1 from capsule_lot where id = $1 and center_id = $2)")
                .bind(lot)
                .bind(center)
                .fetch_one(&mut *conn)
                .await?;
        if !known {
            return Err(ApiError::Invalid("unknown_lot"));
        }
    }
    sqlx::query(
        "insert into release (id, organization_id, center_id, point_id, plan_id, workday_id, device_id, membership_id,
                              lot_id, quantity, skipped, latitude, longitude, accuracy_m, device_time, clock_offset_s)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::release_skip, $12, $13, $14, $15, $16)",
    )
    .bind(release.id)
    .bind(device.organization)
    .bind(center)
    .bind(release.point_id)
    .bind(plan)
    .bind(release.workday_id)
    .bind(device.id)
    .bind(device.membership)
    .bind(lot)
    .bind(quantity)
    .bind(skipped)
    .bind(release.location.map(|p| p.latitude))
    .bind(release.location.map(|p| p.longitude))
    .bind(release.location.and_then(|p| p.accuracy_m))
    .bind(release.device_time)
    .bind(offset)
    .execute(conn)
    .await
    .map_err(taken("id_taken"))?;
    Ok(())
}

/// Keeps only positions inside an open workday of this phone, whatever the phone sends.
async fn save_track(conn: &mut PgConnection, device: &FieldDevice, track: &[TrackRecord]) -> Result<()> {
    let limit = OffsetDateTime::now_utc() + Duration::days(1);
    let track: Vec<&TrackRecord> = track
        .iter()
        .filter(|t| t.location.is_valid() && t.recorded_at.year() >= 2000 && t.recorded_at < limit)
        .collect();
    sqlx::query(
        "insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude, accuracy_m)
         select $1, w.id, t.recorded_at, t.latitude, t.longitude, t.accuracy_m
         from unnest($3::uuid[], $4::timestamptz[], $5::float8[], $6::float8[], $7::float4[])
              as t (workday_id, recorded_at, latitude, longitude, accuracy_m)
         join workday w on w.id = t.workday_id and w.membership_id = $2
              and t.recorded_at >= w.started_at and (w.ended_at is null or t.recorded_at <= w.ended_at)
         on conflict do nothing",
    )
    .bind(device.organization)
    .bind(device.membership)
    .bind(track.iter().map(|t| t.workday_id).collect::<Vec<_>>())
    .bind(track.iter().map(|t| t.recorded_at).collect::<Vec<_>>())
    .bind(track.iter().map(|t| t.location.latitude).collect::<Vec<_>>())
    .bind(track.iter().map(|t| t.location.longitude).collect::<Vec<_>>())
    .bind(track.iter().map(|t| t.location.accuracy_m).collect::<Vec<_>>())
    .execute(conn)
    .await?;
    Ok(())
}

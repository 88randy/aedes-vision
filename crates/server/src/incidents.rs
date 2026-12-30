//! Incidents: reported from a phone or the web, given to someone, and closed with what was done.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    field::Location,
    filters::Page,
    incidents::{
        Happened, Incident, IncidentEvent, IncidentKind, IncidentPage, IncidentRecord, IncidentStep, NewIncident,
        OpenIncidents, OwnIncident, OwnState, note,
    },
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    devices::FieldDevice,
    error::{ApiError, Result, taken},
    filters::OrNone,
};

const SOLVERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/incidents", get(list).post(report))
        .route("/incidents/open", get(open))
        .route("/incidents/{code}", get(page))
        .route("/incidents/{code}/steps", post(step))
}

#[derive(sqlx::FromRow)]
struct IncidentRow {
    id: Uuid,
    center_id: Uuid,
    code: String,
    kind: String,
    description: String,
    is_urgent: bool,
    latitude: Option<f64>,
    longitude: Option<f64>,
    accuracy_m: Option<f32>,
    happened_at: OffsetDateTime,
    reported_by: String,
    assignee_id: Option<Uuid>,
    assignee: Option<String>,
    closed_at: Option<OffsetDateTime>,
}

impl IncidentRow {
    fn read(self) -> Incident {
        Incident {
            id: self.id,
            code: self.code,
            kind: IncidentKind::parse(&self.kind).unwrap_or(IncidentKind::Other),
            description: self.description,
            is_urgent: self.is_urgent,
            location: self.latitude.zip(self.longitude).map(|(latitude, longitude)| Location {
                latitude,
                longitude,
                accuracy_m: self.accuracy_m,
            }),
            at: self.happened_at,
            reported_by: self.reported_by,
            assignee: self.assignee_id.zip(self.assignee),
            closed_at: self.closed_at,
        }
    }
}

#[derive(Deserialize)]
struct Search {
    center_id: Uuid,
    #[serde(default)]
    closed: bool,
    text: Option<String>,
    from: Option<Date>,
    to: Option<Date>,
    kind: Option<IncidentKind>,
    #[serde(default)]
    urgent: bool,
    assignee: Option<OrNone>,
    person: Option<Uuid>,
    after: Option<Uuid>,
}

/// Urgent ones first and then the newest, or the last ones that were solved.
async fn list(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Json<Page<Incident>>> {
    member.require(SOLVERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let assignee = search.assignee.unwrap_or_default();
    let rows: Vec<IncidentRow> = sqlx::query_as(
        "select i.id, i.center_id, i.code, i.kind::text, i.description, i.is_urgent, i.latitude, i.longitude,
                i.accuracy_m, i.happened_at, who.name as reported_by, i.assignee_id, solver.name as assignee, i.closed_at
         from incident i
         join center_calendar o on o.center_id = i.center_id
         join person who on who.id = i.reported_by
         left join person solver on solver.id = i.assignee_id
         where i.center_id = $1 and (i.closed_at is not null) = $2
           and is_found($3, i.code, i.description, who.name, solver.name)
           and ($4::date is null or i.happened_at >= $4::date::timestamp at time zone o.time_zone)
           and ($5::date is null or i.happened_at < ($5::date + 1)::timestamp at time zone o.time_zone)
           and ($6::text is null or i.kind::text = $6)
           and (not $7 or i.is_urgent)
           and ($8::uuid is null or i.assignee_id = $8) and (not $9 or i.assignee_id is null)
           and ($10::uuid is null or i.reported_by = $10)
           and ($11::uuid is null
                or (coalesce(i.closed_at, 'infinity'), i.is_urgent, i.happened_at, i.id)
                   < (select coalesce(a.closed_at, 'infinity'), a.is_urgent, a.happened_at, a.id
                      from incident a where a.id = $11))
         order by coalesce(i.closed_at, 'infinity') desc, i.is_urgent desc, i.happened_at desc, i.id desc limit $12",
    )
    .bind(search.center_id)
    .bind(search.closed)
    .bind(search.text)
    .bind(search.from)
    .bind(search.to)
    .bind(search.kind.map(IncidentKind::as_str))
    .bind(search.urgent)
    .bind(assignee.id)
    .bind(assignee.none)
    .bind(search.person)
    .bind(search.after)
    .bind(Page::<Incident>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Page::of(rows.into_iter().map(IncidentRow::read).collect(), |incident| incident.id)))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

async fn open(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<OpenIncidents>> {
    member.require(SOLVERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let total = sqlx::query_scalar("select count(*) from incident where center_id = $1 and closed_at is null")
        .bind(center_id)
        .fetch_one(&mut *tx)
        .await?;
    Ok(Json(OpenIncidents { total, people: solvers(&mut tx, &member, center_id).await? }))
}

/// Supervisors of the center and admins.
async fn solvers(conn: &mut PgConnection, member: &Member, center: Uuid) -> Result<Vec<(Uuid, String)>> {
    let people = sqlx::query_as(
        "select m.id, u.display_name from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1 and m.is_active and u.is_active
           and (m.role = 'admin' or m.role = 'supervisor' and exists (
               select 1 from membership_center mc where mc.membership_id = m.id and mc.center_id = $2))
         order by u.display_name, m.id",
    )
    .bind(member.organization)
    .bind(center)
    .fetch_all(conn)
    .await?;
    Ok(people)
}

/// Reads one incident, and locks it when it is going to change.
async fn find(conn: &mut PgConnection, member: &Member, code: &str, lock: bool) -> Result<IncidentRow> {
    if lock {
        sqlx::query("select 1 from incident where code = $1 for update").bind(code).execute(&mut *conn).await?;
    }
    let found: Option<IncidentRow> = sqlx::query_as(
        "select i.id, i.center_id, i.code, i.kind::text, i.description, i.is_urgent, i.latitude, i.longitude,
                i.accuracy_m, i.happened_at, who.name as reported_by, i.assignee_id, solver.name as assignee, i.closed_at
         from incident i join person who on who.id = i.reported_by left join person solver on solver.id = i.assignee_id
         where i.code = $1",
    )
    .bind(code)
    .fetch_optional(&mut *conn)
    .await?;
    let found = found.ok_or(ApiError::NotFound)?;
    member.require_center(conn, found.center_id).await?;
    Ok(found)
}

#[derive(sqlx::FromRow)]
struct EventRow {
    step: String,
    note: Option<String>,
    assignee: Option<String>,
    created_at: OffsetDateTime,
    person_name: String,
}

async fn page(State(app): State<App>, member: Member, Path(code): Path<String>) -> Result<Json<IncidentPage>> {
    member.require(SOLVERS)?;
    let mut tx = member.begin(&app).await?;
    let incident = find(&mut tx, &member, &code, false).await?;
    let events: Vec<EventRow> = sqlx::query_as(
        "select e.step::text, e.note, solver.name as assignee, e.created_at, who.name as person_name
         from incident_event e join person who on who.id = e.created_by left join person solver on solver.id = e.assignee_id
         where e.incident_id = $1 order by e.created_at, e.id",
    )
    .bind(incident.id)
    .fetch_all(&mut *tx)
    .await?;
    let people = solvers(&mut tx, &member, incident.center_id).await?;
    let events = events.into_iter().map(|row| {
        let note = row.note.unwrap_or_default();
        let what = match row.step.as_str() {
            "assigned" => Happened::Assigned { to: row.assignee.unwrap_or_default() },
            "raised" => Happened::Raised,
            "lowered" => Happened::Lowered,
            "closed" => Happened::Closed { note },
            "reopened" => Happened::Reopened { note },
            _ => Happened::Commented { note },
        };
        IncidentEvent { at: row.created_at, person_name: row.person_name, what }
    });
    Ok(Json(IncidentPage { incident: incident.read(), events: events.collect(), people }))
}

async fn next_code(conn: &mut PgConnection, organization: Uuid) -> Result<String> {
    let number: i32 = sqlx::query_scalar(
        "update organization set next_incident = next_incident + 1 where organization_id = $1
         returning next_incident - 1",
    )
    .bind(organization)
    .fetch_one(conn)
    .await?;
    Ok(format!("I-{number:06}"))
}

async fn report(State(app): State<App>, member: Member, Json(new): Json<NewIncident>) -> Result<Json<String>> {
    member.require(SOLVERS)?;
    let description = note(&new.description).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    let code = next_code(&mut tx, member.organization).await?;
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into incident (id, organization_id, center_id, code, kind, description, happened_at, reported_by, is_urgent)
         values ($1, $2, $3, $4, $5::incident_kind, $6, now(), $7, $8)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.center_id)
    .bind(&code)
    .bind(new.kind.as_str())
    .bind(description)
    .bind(member.membership)
    .bind(new.is_urgent)
    .execute(&mut *tx)
    .await?;
    if let Some(person) = new.assignee_id {
        assign(&mut tx, &member, id, new.center_id, person).await?;
    }
    member.did_to(&mut tx, Deed::IncidentReported, &code).await?;
    tx.commit().await?;
    Ok(Json(code))
}

async fn assign(conn: &mut PgConnection, member: &Member, incident: Uuid, center: Uuid, person: Uuid) -> Result<()> {
    if !solvers(conn, member, center).await?.iter().any(|(id, _)| *id == person) {
        return Err(ApiError::Invalid("unknown_person"));
    }
    sqlx::query("update incident set assignee_id = $2 where id = $1")
        .bind(incident)
        .bind(person)
        .execute(&mut *conn)
        .await?;
    write(conn, member, incident, "assigned", None, Some(person)).await
}

async fn write(
    conn: &mut PgConnection,
    member: &Member,
    incident: Uuid,
    step: &'static str,
    note: Option<String>,
    assignee: Option<Uuid>,
) -> Result<()> {
    sqlx::query(
        "insert into incident_event (id, organization_id, incident_id, step, note, assignee_id, created_by)
         values ($1, $2, $3, $4::incident_step, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(incident)
    .bind(step)
    .bind(note)
    .bind(assignee)
    .bind(member.membership)
    .execute(conn)
    .await?;
    Ok(())
}

/// Doing again what is already done changes nothing, so two people never fight over the same incident.
async fn step(
    State(app): State<App>,
    member: Member,
    Path(code): Path<String>,
    Json(step): Json<IncidentStep>,
) -> Result<Json<()>> {
    member.require(SOLVERS)?;
    let mut tx = member.begin(&app).await?;
    let incident = find(&mut tx, &member, &code, true).await?;
    let is_closed = incident.closed_at.is_some();
    // A closed incident only takes comments, or is opened again.
    let fits = match step {
        IncidentStep::Comment(_) => true,
        IncidentStep::Reopen(_) => is_closed,
        _ => !is_closed,
    };
    if !fits {
        return Err(ApiError::Conflict("already_resolved"));
    }
    let id = incident.id;
    let deed = match step {
        IncidentStep::Assign(_) => Deed::IncidentAssigned,
        IncidentStep::Comment(_) => Deed::IncidentCommented,
        IncidentStep::Urgent(_) => Deed::IncidentChanged,
        IncidentStep::Close(_) => Deed::IncidentClosed,
        IncidentStep::Reopen(_) => Deed::IncidentReopened,
    };
    let clean = |text: String| note(&text).map(Some).map_err(ApiError::Invalid);
    match step {
        IncidentStep::Assign(person) if incident.assignee_id == Some(person) => return Ok(Json(())),
        IncidentStep::Assign(person) => assign(&mut tx, &member, id, incident.center_id, person).await?,
        IncidentStep::Comment(text) => write(&mut tx, &member, id, "commented", clean(text)?, None).await?,
        IncidentStep::Urgent(urgent) if incident.is_urgent == urgent => return Ok(Json(())),
        IncidentStep::Urgent(urgent) => {
            sqlx::query("update incident set is_urgent = $2 where id = $1")
                .bind(id)
                .bind(urgent)
                .execute(&mut *tx)
                .await?;
            write(&mut tx, &member, id, if urgent { "raised" } else { "lowered" }, None, None).await?;
        }
        IncidentStep::Close(text) => {
            write(&mut tx, &member, id, "closed", clean(text)?, None).await?;
            sqlx::query("update incident set closed_at = now() where id = $1").bind(id).execute(&mut *tx).await?;
        }
        IncidentStep::Reopen(text) => {
            write(&mut tx, &member, id, "reopened", clean(text)?, None).await?;
            sqlx::query("update incident set closed_at = null where id = $1").bind(id).execute(&mut *tx).await?;
        }
    }
    member.did_to(&mut tx, deed, &code).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// What this person reported lately, so the phone can say what happened with it.
pub async fn reported_by(conn: &mut PgConnection, person: Uuid) -> Result<Vec<OwnIncident>> {
    type Row = (Uuid, String, String, OffsetDateTime, Option<String>, bool, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "select i.id, i.kind::text, i.description, i.happened_at, solver.name, i.closed_at is not null,
                (select note from incident_event e where e.incident_id = i.id and e.step = 'closed'
                 order by e.created_at desc, e.id desc limit 1)
         from incident i left join person solver on solver.id = i.assignee_id
         where i.reported_by = $1 and i.happened_at > now() - interval '60 days'
         order by i.happened_at desc, i.id limit 20",
    )
    .bind(person)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, description, at, assignee, is_closed, reason)| OwnIncident {
            id,
            kind: IncidentKind::parse(&kind).unwrap_or(IncidentKind::Other),
            description,
            at,
            state: if is_closed {
                OwnState::Closed { reason: reason.unwrap_or_default() }
            } else {
                OwnState::Open { assignee }
            },
        })
        .collect())
}

/// Saves what a phone reported. Its center is the one of the closest point, among the centers of the person.
pub async fn receive(
    conn: &mut PgConnection,
    device: &FieldDevice,
    incident: IncidentRecord,
    offset: i32,
) -> Result<()> {
    let description = note(&incident.description).map_err(ApiError::Invalid)?;
    if incident.location.is_some_and(|place| !place.is_valid()) {
        return Err(ApiError::Invalid("invalid_record"));
    }
    let center: Option<Uuid> = sqlx::query_scalar(
        "select mc.center_id from membership_center mc
         where mc.membership_id = $1
         order by (select min(distance_m($2, $3, p.latitude, p.longitude)) from sampling_point p
                   where p.center_id = mc.center_id) nulls last, mc.center_id limit 1",
    )
    .bind(device.membership)
    .bind(incident.location.map(|p| p.latitude))
    .bind(incident.location.map(|p| p.longitude))
    .fetch_optional(&mut *conn)
    .await?;
    let center = center.ok_or(ApiError::Invalid("no_center"))?;
    let code = next_code(&mut *conn, device.organization).await?;
    sqlx::query(
        "insert into incident (id, organization_id, center_id, code, kind, description, latitude, longitude, accuracy_m,
                               happened_at, reported_by, device_id, is_urgent)
         values ($1, $2, $3, $4, $5::incident_kind, $6, $7, $8, $9, $10::timestamptz - make_interval(secs => $11),
                 $12, $13, $14)",
    )
    .bind(incident.id)
    .bind(device.organization)
    .bind(center)
    .bind(code)
    .bind(incident.kind.as_str())
    .bind(description)
    .bind(incident.location.map(|p| p.latitude))
    .bind(incident.location.map(|p| p.longitude))
    .bind(incident.location.and_then(|p| p.accuracy_m))
    .bind(incident.device_time)
    .bind(offset)
    .bind(device.membership)
    .bind(device.id)
    .bind(incident.is_urgent)
    .execute(conn)
    .await
    .map_err(taken("id_taken"))?;
    Ok(())
}

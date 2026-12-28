//! Everything that happened to a bag or a point, and where each person went.

use std::collections::HashMap;

use aedes_domain::{
    access::Role,
    field::LONGEST_WORKDAY,
    results::{ProblemKind, Step, Stop, VisitHistory, What, WorkdayRoute, WorkdaySummary},
    text,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    error::{ApiError, Result},
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/history/{code}", get(history))
        .route("/workdays", get(workdays))
        .route("/workdays/{id}", get(route))
}

#[derive(sqlx::FromRow)]
struct VisitRow {
    id: Uuid,
    code: String,
    name: String,
    bag_code: Option<String>,
    result: String,
    has_eggs: Option<bool>,
    meters: Option<f64>,
    device_time: OffsetDateTime,
    person: String,
    due_on: Option<Date>,
    assigned_at: Option<OffsetDateTime>,
    assigned_by: Option<String>,
    assigned_to: Option<String>,
    received_at: Option<OffsetDateTime>,
    received_by: Option<String>,
    voided_at: Option<OffsetDateTime>,
    voided_by: Option<String>,
    void_reason: Option<String>,
    photo_id: Option<Uuid>,
}

/// The code of a bag or of a point. The last fifty visits are enough to see almost a year.
async fn history(State(app): State<App>, member: Member, Path(code): Path<String>) -> Result<Json<Vec<VisitHistory>>> {
    member.require(READERS)?;
    let code = text::code(&code).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let visits: Vec<VisitRow> = sqlx::query_as(
        "select v.id, p.code, p.name, v.bag_code, v.result::text, v.has_eggs, v.device_time, person.name as person,
                distance_m(v.latitude, v.longitude, p.latitude, p.longitude) as meters,
                a.due_on, a.created_at as assigned_at, planner.display_name as assigned_by,
                assignee.name as assigned_to, r.received_at, receiver.name as received_by,
                v.voided_at, voider.name as voided_by, v.void_reason,
                (select f.id from photo f left join egg_count c on c.photo_id = f.id and c.voided_at is null
                 where f.visit_id = v.id order by c.id is null, f.id desc limit 1) as photo_id
         from visit v
         join sampling_point p on p.id = v.point_id
         join person on person.id = v.membership_id
         left join assignment a on a.id = v.assignment_id
         left join app_user planner on planner.id = a.created_by
         left join person assignee on assignee.id = a.membership_id
         left join bag_receipt r on r.visit_id = v.id
         left join person receiver on receiver.id = r.received_by
         left join person voider on voider.id = v.voided_by
         where (v.bag_code = $1 or p.code = $1)
           and ($2 or v.center_id in (select center_id from membership_center where membership_id = $3))
         order by v.device_time desc, v.id limit 50",
    )
    .bind(&code)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    let ids: Vec<Uuid> = visits.iter().map(|v| v.id).collect();
    let mut later = later_steps(&mut tx, &ids).await?;
    Ok(Json(
        visits
            .into_iter()
            .map(|visit| {
                let steps = later.remove(&visit.id).unwrap_or_default();
                visit.into_history(steps)
            })
            .collect(),
    ))
}

/// Counts and accepted problems, by visit.
async fn later_steps(conn: &mut PgConnection, visits: &[Uuid]) -> Result<HashMap<Uuid, Vec<Step>>> {
    let mut steps = HashMap::<Uuid, Vec<Step>>::new();
    // A count that replaces another one says why.
    let counts: Vec<(Uuid, OffsetDateTime, String, i32, Option<String>)> = sqlx::query_as(
        "select c.visit_id, c.counted_at, person.name, c.eggs,
                lag(c.void_reason) over (partition by c.visit_id order by c.counted_at, c.id)
         from egg_count c join person on person.id = c.counted_by where c.visit_id = any($1)",
    )
    .bind(visits)
    .fetch_all(&mut *conn)
    .await?;
    for (visit, at, person_name, eggs, reason) in counts {
        let what = match reason {
            Some(reason) => What::Corrected { eggs, reason },
            None => What::Counted { eggs },
        };
        steps.entry(visit).or_default().push(Step { at, person_name, what });
    }
    let accepted: Vec<(Uuid, OffsetDateTime, String, String)> = sqlx::query_as(
        "select a.visit_id, a.accepted_at, person.name, a.kind::text
         from accepted_problem a join person on person.id = a.accepted_by where a.visit_id = any($1)",
    )
    .bind(visits)
    .fetch_all(conn)
    .await?;
    for (visit, at, person_name, kind) in accepted {
        if let Some(kind) = ProblemKind::parse(&kind) {
            steps.entry(visit).or_default().push(Step { at, person_name, what: What::Accepted { kind } });
        }
    }
    Ok(steps)
}

impl VisitRow {
    fn into_history(self, later: Vec<Step>) -> VisitHistory {
        let mut before = Vec::new();
        if let (Some(at), Some(person_name), Some(to), Some(due_on)) =
            (self.assigned_at, self.assigned_by, self.assigned_to, self.due_on)
        {
            before.push(Step { at, person_name, what: What::Assigned { to, due_on } });
        }
        let meters = self.meters;
        let what = match (self.result.as_str(), self.has_eggs) {
            ("collected", Some(has_eggs)) => What::Collected { has_eggs, meters },
            ("closed", _) => What::Closed { meters },
            _ => What::Damaged { meters },
        };
        before.push(Step { at: self.device_time, person_name: self.person, what });
        let mut after = later;
        if let (Some(at), Some(person_name)) = (self.received_at, self.received_by) {
            after.push(Step { at, person_name, what: What::Received });
        }
        if let (Some(at), Some(person_name), Some(reason)) = (self.voided_at, self.voided_by, self.void_reason) {
            after.push(Step { at, person_name, what: What::Voided { reason } });
        }
        // The clock of a phone can be wrong, so it never decides the order.
        after.sort_by_key(|step| step.at);
        before.extend(after);
        VisitHistory {
            visit_id: self.id,
            point_code: self.code,
            point_name: self.name,
            bag_code: self.bag_code,
            photo_id: self.photo_id,
            is_void: self.voided_at.is_some(),
            steps: before,
        }
    }
}

#[derive(Deserialize)]
struct InDay {
    center_id: Uuid,
    on: Date,
}

async fn workdays(
    State(app): State<App>,
    member: Member,
    Query(InDay { center_id, on }): Query<InDay>,
) -> Result<Json<Vec<WorkdaySummary>>> {
    member.require(READERS)?;
    if !(2000..2200).contains(&on.year()) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let rows: Vec<(Uuid, String, OffsetDateTime, Option<OffsetDateTime>, bool, i64)> = sqlx::query_as(
        "select w.id, person.name, w.started_at, w.ended_at,
                w.ended_at is null and w.started_at > now() - make_interval(secs => $3),
                (select count(*) from visit v where v.workday_id = w.id and v.voided_at is null)
         from workday w join person on person.id = w.membership_id
         where w.started_at > $2::date - 2 and w.started_at < $2::date + 2 and app_day(w.started_at) = $2
           and exists (select 1 from membership_center mc where mc.membership_id = w.membership_id and mc.center_id = $1)
         order by w.started_at, w.id",
    )
    .bind(center_id)
    .bind(on)
    .bind(LONGEST_WORKDAY.as_seconds_f64())
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, person_name, started_at, ended_at, is_open, visits)| WorkdaySummary {
                id,
                person_name,
                started_at,
                ended_at,
                is_open,
                visits,
            })
            .collect(),
    ))
}

type StopRow = (Uuid, String, String, OffsetDateTime, Option<f64>, Option<f64>);

async fn route(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<WorkdayRoute>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    let visible: bool = sqlx::query_scalar(
        "select exists (select 1 from workday w where w.id = $1
                        and ($2 or exists (select 1 from membership_center theirs join membership_center mine
                                           on mine.center_id = theirs.center_id and mine.membership_id = $3
                                           where theirs.membership_id = w.membership_id)))",
    )
    .bind(id)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_one(&mut *tx)
    .await?;
    if !visible {
        return Err(ApiError::NotFound);
    }
    let track: Vec<(f64, f64)> =
        sqlx::query_as("select latitude, longitude from track_point where workday_id = $1 order by recorded_at")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
    let stops: Vec<StopRow> = sqlx::query_as(
        "select v.id, p.code, p.name, v.device_time, v.latitude, v.longitude
         from visit v join sampling_point p on p.id = v.point_id
         where v.workday_id = $1 and v.voided_at is null order by v.device_time, v.id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(WorkdayRoute {
        track,
        stops: stops
            .into_iter()
            .map(|(visit_id, point_code, point_name, at, latitude, longitude)| Stop {
                visit_id,
                point_code,
                point_name,
                at,
                place: latitude.zip(longitude),
            })
            .collect(),
    }))
}

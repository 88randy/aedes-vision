//! Everything that happened to a bag, a paddle, an ovitrap or a point, and where each person went.

use std::collections::HashMap;

use aedes_domain::{
    access::Role,
    field::{LONGEST_WORKDAY, Left, LeftPaddle, Outcome},
    filters::Page,
    results::{
        Finding, PendingStop, ProblemKind, Seen, Step, Stop, VisitHistory, VisitLine, What, WorkdayRoute,
        WorkdaySummary,
    },
    text,
    traps::UsedTotal,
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
    filters::OrNone,
    traps,
    wolbachia::FoundRow,
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/history/{code}", get(history))
        .route("/visits", get(search))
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
    happened_at: OffsetDateTime,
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
    trap_code: Option<String>,
    left_paddle: Option<bool>,
    new_paddle: Option<String>,
    paddle_code: Option<String>,
    days: Option<i64>,
}

/// The code of anything that a visit touched. Newest first.
async fn history(
    State(app): State<App>,
    member: Member,
    Path(code): Path<String>,
    Query(After { after }): Query<After>,
) -> Result<Json<Page<VisitHistory>>> {
    member.require(READERS)?;
    let code = text::code(&code).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select v.id from visit v
         where v.id in (select id from visit where bag_code = $1
                        union all
                        select v.id from sampling_point p join visit v on v.point_id = p.id where p.code = $1
                        union all
                        select v.id from trap_stay s join visit v on v.point_id = s.point_id
                         and v.happened_at between s.since and coalesce(s.until, 'infinity')
                        where s.trap_code = $1
                        union all
                        select id from visit where paddle_code = $1
                        union all
                        select ended_visit_id from paddle_stay where paddle_code = $1)
           and ($2 or v.center_id in (select center_id from membership_center where membership_id = $3))
           and ($4::uuid is null or (v.happened_at, v.id) < (select a.happened_at, a.id from visit a where a.id = $4))
         order by v.happened_at desc, v.id desc limit $5",
    )
    .bind(&code)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .bind(after)
    .bind(Page::<Uuid>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    let ids = Page::of(ids, |id| *id);
    Ok(Json(Page { rows: visits(&mut tx, &ids.rows).await?, next: ids.next }))
}

#[derive(Deserialize)]
struct After {
    after: Option<Uuid>,
}

#[derive(Deserialize)]
struct Search {
    center_id: Uuid,
    from: Option<Date>,
    to: Option<Date>,
    quadrant: Option<OrNone>,
    person: Option<Uuid>,
    finding: Option<Finding>,
    /// Without it, only what was not voided.
    void: Option<Void>,
    after: Option<Uuid>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Void {
    Only,
    Also,
}

/// The visits of a center, newest first.
async fn search(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Json<Page<VisitLine>>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let quadrant = search.quadrant.unwrap_or_default();
    let rows: Vec<LineRow> = sqlx::query_as(
        "select v.id, v.happened_at, p.code, p.name, q.code as quadrant, person.name as person,
                v.result::text as result, v.has_eggs, v.bag_code, c.eggs, v.voided_at is not null as is_void
         from visit v
         join center_calendar o on o.center_id = v.center_id
         join sampling_point p on p.id = v.point_id
         left join area b on b.id = p.block_id
         left join area q on q.id = b.quadrant_id
         join person on person.id = v.membership_id
         left join egg_count c on c.visit_id = v.id and c.voided_at is null
         where v.center_id = $1
           and ($2::date is null or v.happened_at >= $2::date::timestamp at time zone o.time_zone)
           and ($3::date is null or v.happened_at < ($3::date + 1)::timestamp at time zone o.time_zone)
           and ($4::uuid is null or q.id = $4) and (not $5 or q.id is null)
           and ($6::uuid is null or v.membership_id = $6)
           and case $7::text when 'with_eggs' then v.has_eggs when 'without_eggs' then not v.has_eggs
                             else $7 is null or v.result::text = $7 end
           and ($8::boolean is null or (v.voided_at is not null) = $8)
           and ($9::uuid is null or (v.happened_at, v.id) < (select a.happened_at, a.id from visit a where a.id = $9))
         order by v.happened_at desc, v.id desc limit $10",
    )
    .bind(search.center_id)
    .bind(search.from)
    .bind(search.to)
    .bind(quadrant.id)
    .bind(quadrant.none)
    .bind(search.person)
    .bind(search.finding.map(Finding::as_str))
    .bind(match search.void {
        None => Some(false),
        Some(Void::Only) => Some(true),
        Some(Void::Also) => None,
    })
    .bind(search.after)
    .bind(Page::<VisitLine>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Page::of(rows.into_iter().map(VisitLine::from).collect(), |line| line.visit_id)))
}

#[derive(sqlx::FromRow)]
struct LineRow {
    id: Uuid,
    happened_at: OffsetDateTime,
    code: String,
    name: String,
    quadrant: Option<String>,
    person: String,
    result: String,
    has_eggs: Option<bool>,
    bag_code: Option<String>,
    eggs: Option<i32>,
    is_void: bool,
}

impl From<LineRow> for VisitLine {
    fn from(row: LineRow) -> Self {
        Self {
            visit_id: row.id,
            at: row.happened_at,
            point_code: row.code,
            point_name: row.name,
            quadrant_code: row.quadrant,
            person_name: row.person,
            outcome: Outcome::read(&row.result, row.has_eggs, row.bag_code),
            eggs: row.eggs,
            is_void: row.is_void,
        }
    }
}

/// Everything about these visits, newest first.
pub async fn visits(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<VisitHistory>> {
    let visits: Vec<VisitRow> = sqlx::query_as(
        "select v.id, p.code, p.name, v.bag_code, v.result::text, v.has_eggs, v.happened_at, person.name as person,
                v.distance_m as meters,
                a.due_on, a.created_at as assigned_at, planner.display_name as assigned_by,
                assignee.name as assigned_to, r.received_at, receiver.name as received_by,
                v.voided_at, voider.name as voided_by, v.void_reason,
                (select f.id from photo f left join egg_count c on c.photo_id = f.id and c.voided_at is null
                 where f.visit_id = v.id order by c.id is null, f.id desc limit 1) as photo_id,
                v.trap_code, v.left_paddle, v.paddle_code as new_paddle, d.paddle_code,
                floor(extract(epoch from d.until - d.since) / 86400)::bigint as days
         from visit v
         join sampling_point p on p.id = v.point_id
         join person on person.id = v.membership_id
         left join assignment a on a.id = v.assignment_id
         left join app_user planner on planner.id = a.created_by
         left join person assignee on assignee.id = a.membership_id
         left join bag_receipt r on r.visit_id = v.id
         left join person receiver on receiver.id = r.received_by
         left join person voider on voider.id = v.voided_by
         left join paddle_found d on d.visit_id = v.id and v.result = 'collected'
         where v.id = any($1) order by v.happened_at desc, v.id desc",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut later = later_steps(conn, ids).await?;
    let mut supplies = HashMap::<Uuid, Vec<UsedTotal>>::new();
    let used: Vec<(Uuid, String, String, String, i64)> = sqlx::query_as(
        "select u.visit_id, s.name, l.code, s.unit::text, u.quantity::bigint
         from visit_supply u join supply_lot l on l.id = u.lot_id join supply s on s.id = l.supply_id
         where u.visit_id = any($1) order by s.name, l.code",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    for (visit, name, lot, unit, quantity) in used {
        supplies.entry(visit).or_default().push(traps::used(name, lot, &unit, quantity)?);
    }
    Ok(visits
        .into_iter()
        .map(|visit| {
            let steps = later.remove(&visit.id).unwrap_or_default();
            let supplies = supplies.remove(&visit.id).unwrap_or_default();
            visit.into_history(steps, supplies)
        })
        .collect())
}

/// What happened after each visit.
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
    .fetch_all(&mut *conn)
    .await?;
    for (visit, at, person_name, kind) in accepted {
        if let Some(kind) = ProblemKind::parse(&kind) {
            steps.entry(visit).or_default().push(Step { at, person_name, what: What::Accepted { kind } });
        }
    }
    let sampled: Vec<(Uuid, OffsetDateTime, String, String, i32)> = sqlx::query_as(
        "select s.visit_id, s.created_at, person.name, s.code, s.quantity
         from pcr_sample s join person on person.id = s.created_by
         where s.visit_id = any($1) and s.voided_at is null",
    )
    .bind(visits)
    .fetch_all(&mut *conn)
    .await?;
    for (visit, at, person_name, code, quantity) in sampled {
        steps.entry(visit).or_default().push(Step { at, person_name, what: What::Sampled { code, quantity } });
    }
    let tested: Vec<TestRow> = sqlx::query_as(
        "select s.visit_id, t.recorded_at, person.name, s.code, t.positive, t.negative, t.invalid, t.ct, t.dengue::text,
                t.dengue_ct
         from pcr_test t join pcr_sample s on s.id = t.sample_id join person on person.id = t.recorded_by
         where s.visit_id = any($1) and s.voided_at is null and t.voided_at is null",
    )
    .bind(visits)
    .fetch_all(conn)
    .await?;
    for row in tested {
        let what = What::Tested { code: row.code, found: row.found.into() };
        steps.entry(row.visit_id).or_default().push(Step { at: row.recorded_at, person_name: row.name, what });
    }
    Ok(steps)
}

#[derive(sqlx::FromRow)]
struct TestRow {
    visit_id: Uuid,
    recorded_at: OffsetDateTime,
    name: String,
    code: String,
    #[sqlx(flatten)]
    found: FoundRow,
}

impl VisitRow {
    fn into_history(self, later: Vec<Step>, supplies: Vec<UsedTotal>) -> VisitHistory {
        let (at, person_name) = (self.happened_at, self.person.clone());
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
            ("lost", _) => What::Lost { meters },
            ("installed", _) => What::Installed { meters },
            ("removed", _) => What::Removed { meters },
            _ => What::Damaged { meters },
        };
        before.push(Step { at: self.happened_at, person_name: self.person, what });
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
            at,
            person_name,
            point_code: self.code,
            point_name: self.name,
            bag_code: self.bag_code,
            photo_id: self.photo_id,
            paddle_code: self.paddle_code,
            days: self.days,
            left: Left {
                trap_code: self.trap_code,
                paddle: self.left_paddle.map(|left| match left {
                    true => LeftPaddle::New(self.new_paddle),
                    false => LeftPaddle::None,
                }),
            },
            supplies,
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
    let rows: Vec<WorkdayRow> = sqlx::query_as(
        "select w.id, person.name as person_name, w.started_at, w.ended_at,
                w.ended_at is null and w.started_at > now() - make_interval(secs => $3) as is_open,
                (select count(*) from visit v
                 where v.workday_id = w.id and v.center_id = $1 and v.voided_at is null) as visits,
                plan.planned, plan.pending, seen.at as seen_at, seen.latitude, seen.longitude, d.last_seen_at
         from center_calendar o
         join workday w on w.organization_id = o.organization_id and o.center_id = $1
          -- Wider than any time zone, and cheap to compare before the exact one.
          and w.started_at >= $2::date - 1 and w.started_at < $2::date + 2
          and w.started_at >= $2::date::timestamp at time zone o.time_zone
          and w.started_at < ($2::date + 1)::timestamp at time zone o.time_zone
         join person on person.id = w.membership_id
         join device d on d.id = w.device_id
         cross join lateral (
             select count(*) as planned,
                    count(*) filter (where not exists (select 1 from visit v
                                                       where v.assignment_id = a.id and v.voided_at is null)) as pending
             from assignment a
             where a.membership_id = w.membership_id and a.due_on = $2 and a.center_id = $1 and a.cancelled_at is null
         ) plan
         left join lateral (
             (select t.recorded_at as at, t.latitude, t.longitude from track_point t
              where t.workday_id = w.id
                -- As in the route: the track would show where the person went in another center.
                and ($4 or not exists (select 1 from field_work v where v.workday_id = w.id and v.center_id not in
                                       (select center_id from membership_center where membership_id = $5)))
              order by t.recorded_at desc limit 1)
             union all
             (select v.happened_at, v.latitude, v.longitude from visit v
              where v.workday_id = w.id and v.center_id = $1 and v.voided_at is null and v.latitude is not null
              order by v.happened_at desc limit 1)
             order by at desc limit 1
         ) seen on true
         -- The records say where the person worked. Without them, the centers of today.
         where exists (select 1 from field_work v where v.workday_id = w.id and v.center_id = $1)
            or (not exists (select 1 from field_work v where v.workday_id = w.id)
                and (exists (select 1 from membership_center mc
                             where mc.membership_id = w.membership_id and mc.center_id = $1)
                     or ($4 and not exists (select 1 from membership_center mc
                                            where mc.membership_id = w.membership_id))))
         order by w.started_at, w.id",
    )
    .bind(center_id)
    .bind(on)
    .bind(LONGEST_WORKDAY.as_seconds_f64())
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(WorkdaySummary::from).collect()))
}

#[derive(sqlx::FromRow)]
struct WorkdayRow {
    id: Uuid,
    person_name: String,
    started_at: OffsetDateTime,
    ended_at: Option<OffsetDateTime>,
    is_open: bool,
    visits: i64,
    planned: i64,
    pending: i64,
    seen_at: Option<OffsetDateTime>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    last_seen_at: Option<OffsetDateTime>,
}

impl From<WorkdayRow> for WorkdaySummary {
    fn from(row: WorkdayRow) -> Self {
        let place = row.latitude.zip(row.longitude);
        Self {
            id: row.id,
            person_name: row.person_name,
            started_at: row.started_at,
            ended_at: row.ended_at,
            is_open: row.is_open,
            visits: row.visits,
            planned: row.planned,
            pending: row.pending,
            last: row.seen_at.zip(place).map(|(at, place)| Seen { at, place }),
            connected_at: row.last_seen_at.filter(|_| row.is_open),
        }
    }
}

#[derive(sqlx::FromRow)]
struct StopRow {
    id: Uuid,
    code: String,
    name: String,
    happened_at: OffsetDateTime,
    result: String,
    has_eggs: Option<bool>,
    bag_code: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

impl From<StopRow> for Stop {
    fn from(row: StopRow) -> Self {
        let outcome = Outcome::read(&row.result, row.has_eggs, row.bag_code);
        Self {
            visit_id: row.id,
            point_code: row.code,
            point_name: row.name,
            at: row.happened_at,
            outcome,
            place: row.latitude.zip(row.longitude),
        }
    }
}

async fn route(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<WorkdayRoute>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    let everywhere = member.role.covers_every_center();
    // Whether some visits, and whether all of them, are in the centers of the reader.
    let visits: Option<(bool, bool)> = sqlx::query_as(
        "with mine as (select center_id from membership_center where membership_id = $3)
         select coalesce(bool_or(v.center_id in (select center_id from mine)),
                         exists (select 1 from membership_center theirs join mine using (center_id)
                                 where theirs.membership_id = w.membership_id)),
                coalesce(bool_and(v.center_id in (select center_id from mine)), true)
         from workday w left join field_work v on v.workday_id = w.id
         where w.id = $1 and not $2 group by w.id
         union all
         select true, true from workday where id = $1 and $2",
    )
    .bind(id)
    .bind(everywhere)
    .bind(member.membership)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((true, is_whole)) = visits else { return Err(ApiError::NotFound) };
    // The route would also show where the person went in another center.
    let track: Vec<(OffsetDateTime, f64, f64)> = sqlx::query_as(
        "select recorded_at, latitude, longitude from track_point where workday_id = $1 and $2 order by recorded_at",
    )
    .bind(id)
    .bind(is_whole)
    .fetch_all(&mut *tx)
    .await?;
    let stops: Vec<StopRow> = sqlx::query_as(
        "select v.id, p.code, p.name, v.happened_at, v.result::text as result, v.has_eggs, v.bag_code,
                v.latitude, v.longitude
         from visit v join sampling_point p on p.id = v.point_id
         where v.workday_id = $1 and v.voided_at is null
           and ($2 or v.center_id in (select center_id from membership_center where membership_id = $3))
         order by v.happened_at, v.id",
    )
    .bind(id)
    .bind(everywhere)
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    let pending: Vec<(Uuid, String, String, f64, f64)> = sqlx::query_as(
        "select a.id, p.code, p.name, p.latitude, p.longitude
         from workday w
         join assignment a on a.membership_id = w.membership_id and a.cancelled_at is null
         join center_calendar o on o.center_id = a.center_id
          and a.due_on = (w.started_at at time zone o.time_zone)::date
         join sampling_point p on p.id = a.point_id
         where w.id = $1
           and ($2 or a.center_id in (select center_id from membership_center where membership_id = $3))
           and not exists (select 1 from visit v where v.assignment_id = a.id and v.voided_at is null)
         order by p.code",
    )
    .bind(id)
    .bind(everywhere)
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(WorkdayRoute {
        is_whole,
        track: track.into_iter().map(|(at, latitude, longitude)| Seen { at, place: (latitude, longitude) }).collect(),
        stops: stops.into_iter().map(Stop::from).collect(),
        pending: pending
            .into_iter()
            .map(|(assignment_id, point_code, point_name, latitude, longitude)| PendingStop {
                assignment_id,
                point_code,
                point_name,
                place: (latitude, longitude),
            })
            .collect(),
    }))
}

//! Which ovitrap is at each point, the paddles they held, and what they found.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    filters::Page,
    inventory::Unit,
    region::Language,
    text,
    traps::{
        Counting, EmptyPoint, End, LabelKind, PaddleRow, Stay, Trace, TracedPoint, TrapNote, TrapRow, Traps, UsedTotal,
        Yield,
    },
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    response::Response,
    routing::{get, post},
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
    sheet::{ENOUGH, hours, plain, sheet},
};

const READERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/traps", get(list))
        .route("/traps/notes", post(note))
        .route("/paddles", get(paddles))
        .route("/paddles/export", get(export))
        .route("/trace/{code}", get(trace))
}

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

#[derive(sqlx::FromRow)]
struct StayRow {
    trap_code: String,
    point_code: String,
    point_name: String,
    since: OffsetDateTime,
    until: Option<OffsetDateTime>,
    ended_by: Option<String>,
}

impl From<StayRow> for Stay {
    fn from(row: StayRow) -> Self {
        Self {
            trap_code: row.trap_code,
            point_code: row.point_code,
            point_name: row.point_name,
            since: row.since,
            until: row.until,
            ended_by: row.ended_by.as_deref().and_then(End::parse),
        }
    }
}

#[derive(sqlx::FromRow)]
struct YieldRow {
    visits: i64,
    counted: i64,
    positive: i64,
    eggs: i64,
    days: Option<f64>,
}

impl From<YieldRow> for Yield {
    fn from(row: YieldRow) -> Self {
        Self { visits: row.visits, counted: row.counted, positive: row.positive, eggs: row.eggs, days: row.days }
    }
}

#[derive(sqlx::FromRow)]
struct ListRow {
    #[sqlx(flatten)]
    stay: StayRow,
    #[sqlx(flatten)]
    found: YieldRow,
    quadrant_id: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct EmptyRow {
    id: Uuid,
    code: String,
    name: String,
    last_visit: Option<Date>,
    quadrant_id: Option<Uuid>,
}

async fn list(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Traps>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    // The visit that brought an ovitrap says nothing about it yet, and the one that ends its stay does.
    let traps: Vec<ListRow> = sqlx::query_as(
        "with stay as materialized (
                  select * from trap_stay
                  where trap_code in (select trap_code from trap_change where center_id = $1)),
              latest as (select distinct on (trap_code) * from stay order by trap_code, since desc, id desc)
         select l.trap_code, p.code as point_code, p.name as point_name, l.since, l.until, l.ended_by,
                f.visits, f.counted, f.positive, f.eggs, f.days, b.quadrant_id
         from latest l join sampling_point p on p.id = l.point_id left join area b on b.id = p.block_id
         cross join lateral (
             select count(v.id) as visits, count(c.id) as counted, count(*) filter (where c.eggs > 0) as positive,
                    coalesce(sum(c.eggs), 0)::bigint as eggs,
                    (avg(extract(epoch from d.until - d.since)) / 86400)::float8 as days
             from stay s
             join visit v on v.point_id = s.point_id and v.voided_at is null and v.happened_at > s.since
              and v.happened_at <= coalesce(s.until, 'infinity')
             left join egg_count c on c.visit_id = v.id and c.voided_at is null
             left join paddle_found d on d.visit_id = v.id and c.id is not null
             where s.trap_code = l.trap_code
         ) f
         where l.center_id = $1 order by p.code, l.trap_code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let empty: Vec<EmptyRow> = sqlx::query_as(
        "select p.id, p.code, p.name,
                (select (max(v.happened_at) at time zone o.time_zone)::date from visit v
                 where v.point_id = p.id and v.voided_at is null) as last_visit, b.quadrant_id
         from sampling_point p join center_calendar o on o.center_id = p.center_id join point_now n on n.point_id = p.id
         left join area b on b.id = p.block_id
         where p.center_id = $1 and p.is_active and n.trap_code is null
         order by p.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Traps {
        traps: traps
            .into_iter()
            .map(|row| TrapRow { stay: row.stay.into(), found: row.found.into(), quadrant_id: row.quadrant_id })
            .collect(),
        empty: empty
            .into_iter()
            .map(|row| EmptyPoint {
                id: row.id,
                code: row.code,
                name: row.name,
                last_visit: row.last_visit,
                quadrant_id: row.quadrant_id,
            })
            .collect(),
    }))
}

/// For what nobody recorded with a phone: the first ovitraps, or one that someone brought back.
async fn note(State(app): State<App>, member: Member, Json(note): Json<TrapNote>) -> Result<Json<()>> {
    member.require(READERS)?;
    let (point, trap, ended_by) = match note {
        TrapNote::Placed { point_id, trap_code } => {
            let code = text::code(&trap_code).map_err(ApiError::Invalid)?;
            if !LabelKind::Trap.accepts(&code) {
                return Err(ApiError::Invalid("not_a_trap"));
            }
            (point_id, Some(code), None)
        }
        TrapNote::Ended { point_id, by } => {
            let by = match by {
                End::Damaged => "damaged",
                End::Lost => "lost",
                End::Removed => "removed",
                End::Collected | End::Replaced | End::Moved => return Err(ApiError::Invalid("invalid_record")),
            };
            (point_id, None, Some(by))
        }
    };
    let mut tx = member.begin(&app).await?;
    // One at a time in a point, so two people cannot take away the same ovitrap.
    let center: Option<Uuid> =
        sqlx::query_scalar("select center_id from sampling_point where id = $1 for no key update")
            .bind(point)
            .fetch_optional(&mut *tx)
            .await?;
    let center = center.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center).await?;
    let there: Option<String> = sqlx::query_scalar("select trap_code from point_now where point_id = $1")
        .bind(point)
        .fetch_one(&mut *tx)
        .await?;
    match &trap {
        None if there.is_none() => return Err(ApiError::Conflict("no_trap")),
        Some(_) if trap == there => return Ok(Json(())),
        Some(code) => {
            let is_point: bool =
                sqlx::query_scalar("select exists (select 1 from sampling_point where code = $1 and id <> $2)")
                    .bind(code)
                    .bind(point)
                    .fetch_one(&mut *tx)
                    .await?;
            if is_point {
                return Err(ApiError::Invalid("not_a_trap"));
            }
        }
        None => {}
    }
    sqlx::query(
        "insert into trap_note (id, organization_id, center_id, point_id, trap_code, ended_by, created_by)
         values ($1, $2, $3, $4, $5, $6::visit_result, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(center)
    .bind(point)
    .bind(trap)
    .bind(ended_by)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_with(&mut tx, Deed::TrapNoted, "select code from sampling_point where id = $1", point).await?;
    tx.commit().await?;
    Ok(Json(()))
}

#[derive(sqlx::FromRow)]
struct PaddleLine {
    id: Uuid,
    code: Option<String>,
    point_code: String,
    point_name: String,
    trap_code: Option<String>,
    person_name: String,
    since: OffsetDateTime,
    until: Option<OffsetDateTime>,
    ended_by: Option<String>,
    bag_code: Option<String>,
    eggs: Option<i32>,
}

impl From<PaddleLine> for PaddleRow {
    fn from(row: PaddleLine) -> Self {
        Self {
            id: row.id,
            code: row.code,
            point_code: row.point_code,
            point_name: row.point_name,
            trap_code: row.trap_code,
            person_name: row.person_name,
            since: row.since,
            until: row.until,
            ended_by: row.ended_by.as_deref().and_then(End::parse),
            bag_code: row.bag_code,
            eggs: row.eggs,
        }
    }
}

macro_rules! select_paddles {
    ($rest:literal) => {
        concat!(
            "select d.id, d.paddle_code as code, p.code as point_code, p.name as point_name, s.trap_code,
                    person.name as person_name, d.since, d.until, d.ended_by::text, v.bag_code, c.eggs
             from paddle_stay d
             join sampling_point p on p.id = d.point_id
             join person on person.id = d.membership_id
             left join lateral (select trap_code from trap_stay s
                                where s.point_id = d.point_id and s.since <= d.since
                                  and d.since < coalesce(s.until, 'infinity') limit 1) s on true
             left join visit v on v.id = d.ended_visit_id
             left join egg_count c on c.visit_id = v.id and c.voided_at is null ",
            $rest
        )
    };
}

/// How the stay of a paddle ended, or that it goes on.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ended {
    There,
    Collected,
    /// Without a bag: the ovitrap was damaged, lost, taken away or changed.
    Missed,
}

impl Ended {
    fn as_str(self) -> &'static str {
        match self {
            Self::There => "there",
            Self::Collected => "collected",
            Self::Missed => "missed",
        }
    }
}

#[derive(Deserialize)]
struct Search {
    center_id: Uuid,
    /// When it was placed.
    from: Option<Date>,
    to: Option<Date>,
    text: Option<String>,
    state: Option<Ended>,
    /// At least this many days at the point.
    days: Option<i32>,
    /// Counted with at least this many, or with none when it is zero.
    eggs: Option<i32>,
    quadrant: Option<OrNone>,
    person: Option<Uuid>,
    after: Option<Uuid>,
    /// Of the words in the file.
    #[serde(default)]
    language: Language,
}

/// The last ones placed first.
async fn read(app: &App, member: &Member, search: &Search, limit: usize) -> Result<Vec<PaddleRow>> {
    member.require(READERS)?;
    let mut tx = member.begin(app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let quadrant = search.quadrant.unwrap_or_default();
    let rows: Vec<PaddleLine> = sqlx::query_as(select_paddles!(
        "join center_calendar o on o.center_id = d.center_id
         left join area b on b.id = p.block_id
         where d.center_id = $1
           and ($2::date is null or d.since >= $2::date::timestamp at time zone o.time_zone)
           and ($3::date is null or d.since < ($3::date + 1)::timestamp at time zone o.time_zone)
           and is_found($4, d.paddle_code, s.trap_code, p.code, p.name, v.bag_code)
           and case $5::text when 'there' then d.until is null when 'collected' then d.ended_by = 'collected'
                             when 'missed' then d.ended_by <> 'collected' else true end
           and ($6::integer is null or coalesce(d.until, now()) - d.since >= make_interval(days => $6))
           and ($7::integer is null or c.eggs >= $7 and ($7 > 0 or c.eggs = 0))
           and ($8::uuid is null or b.quadrant_id = $8) and (not $9 or b.quadrant_id is null)
           and ($10::uuid is null or d.membership_id = $10)
           and ($11::uuid is null
                or (d.since, d.id) < (select a.happened_at, a.id from visit a where a.id = $11))
         order by d.since desc, d.id desc limit $12"
    ))
    .bind(search.center_id)
    .bind(search.from)
    .bind(search.to)
    .bind(&search.text)
    .bind(search.state.map(Ended::as_str))
    .bind(search.days)
    .bind(search.eggs)
    .bind(quadrant.id)
    .bind(quadrant.none)
    .bind(search.person)
    .bind(search.after)
    .bind(limit as i64)
    .fetch_all(&mut *tx)
    .await?;
    Ok(rows.into_iter().map(PaddleRow::from).collect())
}

async fn paddles(
    State(app): State<App>,
    member: Member,
    Query(search): Query<Search>,
) -> Result<Json<Page<PaddleRow>>> {
    let rows = read(&app, &member, &search, Page::<PaddleRow>::SIZE + 1).await?;
    Ok(Json(Page::of(rows, |paddle| paddle.id)))
}

/// A file for people, so its words are in the language on screen.
async fn export(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Response> {
    let say = |es, en| search.language.pick(es, en);
    let rows = read(&app, &member, &search, ENOUGH).await?;
    let now = OffsetDateTime::now_utc();
    let mut tx = member.begin(&app).await?;
    let placed = hours(&mut tx, search.center_id, rows.iter().map(|r| Some(r.since)).collect()).await?;
    let ended = hours(&mut tx, search.center_id, rows.iter().map(|r| r.until).collect()).await?;
    member.did_with(&mut tx, Deed::PaddlesExported, "select name from center where id = $1", search.center_id).await?;
    tx.commit().await?;
    let header = [
        say("Papeleta", "Paddle"),
        say("Punto", "Point"),
        say("Nombre", "Name"),
        say("Ovitrampa", "Ovitrap"),
        say("Puesta", "Placed"),
        say("Puesta por", "Placed by"),
        say("Terminó", "Ended"),
        say("Cómo terminó", "How it ended"),
        say("Días", "Days"),
        say("Bolsa", "Bag"),
        say("Huevos", "Eggs"),
    ];
    let rows = rows.into_iter().zip(placed.into_iter().zip(ended)).map(|(row, (since, until))| {
        let ended = match row.ended_by {
            None => say("En el punto", "At the point"),
            Some(End::Collected) => say("Recolectada", "Collected"),
            Some(End::Damaged) => say("Ovitrampa dañada", "Ovitrap damaged"),
            Some(End::Lost) => say("Ovitrampa perdida", "Ovitrap missing"),
            Some(End::Removed) => say("Ovitrampa retirada", "Ovitrap removed"),
            Some(End::Replaced | End::Moved) => say("Ovitrampa cambiada", "Ovitrap changed"),
        };
        let days = row.days(now).to_string();
        vec![
            row.code.map(plain).unwrap_or_default(),
            plain(row.point_code),
            plain(row.point_name),
            row.trap_code.map(plain).unwrap_or_default(),
            since,
            plain(row.person_name),
            until,
            ended.to_owned(),
            days,
            row.bag_code.map(plain).unwrap_or_default(),
            row.eggs.map(|n| n.to_string()).unwrap_or_default(),
        ]
    });
    sheet(say("papeletas", "paddles"), &header, rows)
}

/// The card of a point or of an ovitrap. Nothing for any other code.
async fn trace(State(app): State<App>, member: Member, Path(code): Path<String>) -> Result<Json<Option<Trace>>> {
    member.require(READERS)?;
    let code = text::code(&code).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let point: Option<(Uuid, String, String, bool)> = sqlx::query_as(
        "select id, code, name, is_active from sampling_point p
         where code = $1 and ($2 or p.center_id in (select center_id from membership_center where membership_id = $3))",
    )
    .bind(&code)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_optional(&mut *tx)
    .await?;
    let point = point.map(|(id, code, name, is_active)| TracedPoint { id, code, name, is_active });
    let stays: Vec<StayRow> = sqlx::query_as(
        "select s.trap_code, p.code as point_code, p.name as point_name, s.since, s.until, s.ended_by
         from trap_stay s join sampling_point p on p.id = s.point_id
         where case when $1::uuid is null then s.trap_code = $2 else s.point_id = $1 end
           and ($3 or s.center_id in (select center_id from membership_center where membership_id = $4))
         order by s.since desc, s.id",
    )
    .bind(point.as_ref().map(|p| p.id))
    .bind(&code)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    if point.is_none() && stays.is_empty() {
        return Ok(Json(None));
    }
    let visits = visits_of(&mut tx, &member, point.as_ref().map(|p| p.id), &code).await?;
    let found: YieldRow = sqlx::query_as(
        "select count(*) as visits, count(c.id) as counted, count(*) filter (where c.eggs > 0) as positive,
                coalesce(sum(c.eggs), 0)::bigint as eggs,
                (avg(extract(epoch from d.until - d.since)) / 86400)::float8 as days
         from visit v
         left join egg_count c on c.visit_id = v.id and c.voided_at is null
         left join paddle_found d on d.visit_id = v.id and c.id is not null
         where v.id = any($1)",
    )
    .bind(&visits)
    .fetch_one(&mut *tx)
    .await?;
    let counts: Vec<(Date, i32)> = sqlx::query_as(
        "select * from (select (v.happened_at at time zone o.time_zone)::date, c.eggs, v.happened_at
                        from visit v join egg_count c on c.visit_id = v.id and c.voided_at is null
                             join center_calendar o on o.center_id = v.center_id
                        where v.id = any($1) order by v.happened_at desc limit 52) last order by happened_at",
    )
    .bind(&visits)
    .fetch_all(&mut *tx)
    .await
    .map(|rows: Vec<(Date, i32, OffsetDateTime)>| rows.into_iter().map(|(on, eggs, _)| (on, eggs)).collect())?;
    let supplies = used_in(&mut tx, &visits).await?;
    // The paddle of a point, or of the point where this ovitrap is now.
    let here = stays.iter().find(|s| s.until.is_none()).map(|s| s.point_code.clone());
    let paddle: Option<PaddleLine> = sqlx::query_as(select_paddles!("where d.until is null and p.code = $1"))
        .bind(point.as_ref().map(|p| p.code.clone()).or(here))
        .fetch_optional(&mut *tx)
        .await?;
    Ok(Json(Some(Trace {
        point,
        stays: stays.into_iter().map(Stay::from).collect(),
        paddle: paddle.map(PaddleRow::from),
        found: found.into(),
        counts: counts.into_iter().map(|(on, eggs)| Counting { on, eggs }).collect(),
        supplies,
    })))
}

/// The visits that speak of a point, or of an ovitrap wherever it was.
async fn visits_of(conn: &mut PgConnection, member: &Member, point: Option<Uuid>, trap: &str) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "select v.id from visit v
         where v.voided_at is null
           and v.id in (select id from visit where point_id = $1
                        union all
                        select v.id from trap_stay s join visit v on v.point_id = s.point_id
                         and v.happened_at > s.since and v.happened_at <= coalesce(s.until, 'infinity')
                        where $1::uuid is null and s.trap_code = $2)
           and ($3 or v.center_id in (select center_id from membership_center where membership_id = $4))",
    )
    .bind(point)
    .bind(trap)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(conn)
    .await?)
}

async fn used_in(conn: &mut PgConnection, visits: &[Uuid]) -> Result<Vec<UsedTotal>> {
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "select s.name, l.code, s.unit::text, sum(u.quantity)::bigint
         from visit_supply u join supply_lot l on l.id = u.lot_id join supply s on s.id = l.supply_id
         where u.visit_id = any($1) group by s.name, l.code, s.unit order by s.name, l.code",
    )
    .bind(visits)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(|(name, lot, unit, quantity)| used(name, lot, &unit, quantity)).collect()
}

pub fn used(supply_name: String, lot_code: String, unit: &str, quantity: i64) -> Result<UsedTotal> {
    let unit = Unit::parse(unit).ok_or(ApiError::Internal("unknown unit"))?;
    Ok(UsedTotal { supply_name, lot_code, unit, quantity })
}

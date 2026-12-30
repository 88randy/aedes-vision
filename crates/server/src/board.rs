//! The week as a board. Moving something cancels it and plans it again, so the phones and the history agree.

use aedes_domain::{
    access::Role,
    board::{
        Absence, AbsenceKind, Board, Change, ChangeKind, ChangeLine, CopiedWeek, CopyWeek, Free, Group, MAX_MOVES,
        Member as Person, Move, Moved, Moves, NewAbsence, Slot, Source, Work,
    },
    deeds::Deed,
    filters::Page,
    points::MAX_WEEKS,
    releases::MAX_RELEASE,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::{FromRow, PgConnection};
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
    filters::OrNone,
};

const PLANNERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/board", get(show))
        .route("/board/moves", post(moves))
        .route("/board/copy", post(copy))
        .route("/board/changes", get(changes))
        .route("/board/changes/{id}/undo", post(undo))
        .route("/absences", post(add_absence))
        .route("/absences/{id}/cancel", post(cancel_absence))
}

#[derive(Deserialize)]
struct InWeek {
    center_id: Uuid,
    on: Date,
}

fn work(is_release: bool) -> Work {
    if is_release { Work::Release } else { Work::Visit }
}

async fn first_day(conn: &mut PgConnection, on: Date) -> Result<Date> {
    if (2000..2200).contains(&on.year()) {
        Ok(db::week_start(conn).await?.of(on))
    } else {
        Err(ApiError::Invalid("invalid_period"))
    }
}

#[derive(FromRow)]
struct GroupRow {
    is_release: bool,
    quadrant_id: Option<Uuid>,
    code: Option<String>,
    membership_id: Uuid,
    due_on: Date,
    points: i32,
    done: i32,
    quantity: Option<i32>,
}

#[derive(FromRow)]
struct FreeRow {
    is_release: bool,
    quadrant_id: Option<Uuid>,
    code: Option<String>,
    points: i32,
    missed: i32,
    last_person: Option<Uuid>,
    last_day: Option<Date>,
    quantity: Option<i32>,
}

#[derive(FromRow)]
struct AbsenceRow {
    membership_id: Uuid,
    id: Uuid,
    kind: String,
    from_on: Date,
    to_on: Date,
}

async fn show(
    State(app): State<App>,
    member: Member,
    Query(InWeek { center_id, on }): Query<InWeek>,
) -> Result<Json<Board>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    let start = first_day(&mut tx, on).await?;
    let end = start + Duration::days(6);
    member.require_center(&mut tx, center_id).await?;
    let (today, work_days): (Date, Vec<i16>) =
        sqlx::query_as("select app_today($1), work_days from center_calendar where center_id = $1")
            .bind(center_id)
            .fetch_one(&mut *tx)
            .await?;
    let groups: Vec<GroupRow> = sqlx::query_as(
        "select p.is_release, p.quadrant_id, q.code, p.membership_id, p.due_on, count(*)::int as points,
                (count(*) filter (where p.is_done))::int as done,
                case when min(p.quantity) = max(p.quantity) then min(p.quantity) end as quantity
         from planned p left join area q on q.id = p.quadrant_id
         where p.center_id = $1 and p.due_on between $2 and $3
         group by 1, 2, 3, 4, 5 order by q.code nulls last, p.is_release",
    )
    .bind(center_id)
    .bind(start)
    .bind(end)
    .fetch_all(&mut *tx)
    .await?;
    let free: Vec<FreeRow> = sqlx::query_as(
        "select p.is_release, p.quadrant_id, q.code, count(*)::int as points,
                (count(*) filter (where l.due_on >= $2 - 7 and l.due_on < app_today($1) and not l.is_done))::int as missed,
                (array_agg(l.membership_id order by l.due_on desc nulls last, p.point_code))[1] as last_person,
                (array_agg(l.due_on order by l.due_on desc nulls last, p.point_code))[1] as last_day,
                case when count(l.quantity) = count(*) and min(l.quantity) = max(l.quantity)
                     then min(l.quantity) end as quantity
         from plannable p
         left join area q on q.id = p.quadrant_id
         -- Not from planned, which looks for what was done on every past day before choosing the last one.
         left join lateral (
             select a.membership_id, a.due_on, null::integer as quantity,
                    exists (select 1 from visit v where v.assignment_id = a.id and v.voided_at is null) as is_done
             from (select id, membership_id, due_on from assignment
                   where not p.is_release and point_id = p.point_id and due_on < $2 and cancelled_at is null
                   order by due_on desc limit 1) a
             union all
             select r.membership_id, r.due_on, r.quantity,
                    exists (select 1 from release d where d.plan_id = r.id and d.voided_at is null)
             from (select id, membership_id, due_on, quantity from release_plan
                   where p.is_release and point_id = p.point_id and due_on < $2 and cancelled_at is null
                   order by due_on desc limit 1) r
         ) l on true
         where p.center_id = $1
           and not exists (select 1 from planned d where d.is_release = p.is_release and d.point_id = p.point_id
                                                     and d.due_on between $2 and $3)
         group by 1, 2, 3 order by q.code nulls last, p.is_release",
    )
    .bind(center_id)
    .bind(start)
    .bind(end)
    .fetch_all(&mut *tx)
    .await?;
    let with_work: Vec<Uuid> = groups.iter().map(|g| g.membership_id).collect();
    let people: Vec<(Uuid, String, bool)> = sqlx::query_as(
        "select * from (
            select m.id, u.display_name,
                   m.role = 'field' and m.is_active and u.is_active
                   and exists (select 1 from membership_center c where c.membership_id = m.id and c.center_id = $1)
                       as is_active
            from membership m join app_user u on u.id = m.user_id where m.organization_id = $2) m
         where m.is_active or m.id = any($3) order by m.display_name, m.id",
    )
    .bind(center_id)
    .bind(member.organization)
    .bind(with_work)
    .fetch_all(&mut *tx)
    .await?;
    let absences: Vec<AbsenceRow> = sqlx::query_as(
        "select membership_id, id, kind::text, from_on, to_on from absence
         where membership_id = any($1) and cancelled_at is null and to_on >= $2 order by from_on, id",
    )
    .bind(people.iter().map(|p| p.0).collect::<Vec<_>>())
    .bind(start)
    .fetch_all(&mut *tx)
    .await?;
    let previous: Option<Date> =
        sqlx::query_scalar("select max(due_on) from planned where center_id = $1 and due_on < $2")
            .bind(center_id)
            .bind(start)
            .fetch_one(&mut *tx)
            .await?;
    let previous = match previous {
        Some(day) => Some(first_day(&mut tx, day).await?),
        None => None,
    };
    let absences_of = |id: Uuid| {
        let own = absences.iter().filter(|a| a.membership_id == id);
        own.map(|a| Absence {
            id: a.id,
            kind: AbsenceKind::parse(&a.kind).unwrap_or(AbsenceKind::Other),
            from: a.from_on,
            to: a.to_on,
        })
        .collect()
    };
    let people =
        people.into_iter().map(|(id, name, is_active)| Person { id, name, is_active, absences: absences_of(id) });
    Ok(Json(Board {
        start,
        today,
        work_days,
        people: people.collect(),
        groups: groups
            .into_iter()
            .map(|g| Group {
                source: Source {
                    work: work(g.is_release),
                    quadrant_id: g.quadrant_id,
                    slot: Some(Slot { person_id: g.membership_id, due_on: g.due_on }),
                },
                code: g.code,
                points: g.points,
                done: g.done,
                quantity: g.quantity,
            })
            .collect(),
        free: free
            .into_iter()
            .map(|f| Free {
                work: work(f.is_release),
                quadrant_id: f.quadrant_id,
                code: f.code,
                points: f.points,
                missed: f.missed,
                last: f.last_person.zip(f.last_day).map(|(person_id, due_on)| Slot { person_id, due_on }),
                quantity: f.quantity,
            })
            .collect(),
        previous,
    }))
}

/// Writes down who changes the plan of a center. False when this change was already made.
pub(crate) async fn begin_change(
    conn: &mut PgConnection,
    member: &Member,
    id: Uuid,
    center: Uuid,
    kind: ChangeKind,
) -> Result<bool> {
    let added = sqlx::query(
        "insert into plan_change (id, organization_id, center_id, kind, made_by)
         values ($1, $2, $3, $4::plan_change_kind, $5) on conflict (id) do nothing",
    )
    .bind(id)
    .bind(member.organization)
    .bind(center)
    .bind(kind.as_str())
    .bind(member.membership)
    .execute(conn)
    .await?;
    Ok(added.rows_affected() == 1)
}

/// One change at a time in each center. It also waits for whoever is assigning from the lists.
async fn lock_center(conn: &mut PgConnection, member: &Member, center: Uuid) -> Result<()> {
    db::hold_people_and_points(conn, member.organization).await?;
    member.require_center(&mut *conn, center).await?;
    let open: Option<bool> = sqlx::query_scalar("select is_active from center where id = $1 for no key update")
        .bind(center)
        .fetch_optional(&mut *conn)
        .await?;
    if open == Some(true) { Ok(()) } else { Err(ApiError::Invalid("unknown_center")) }
}

async fn moves(State(app): State<App>, member: Member, Json(new): Json<Moves>) -> Result<Json<Moved>> {
    member.require(PLANNERS)?;
    if new.moves.is_empty() || new.moves.len() > MAX_MOVES {
        return Err(ApiError::Invalid("invalid_moves"));
    }
    let kind = if new.moves.iter().all(|m| m.source.slot.is_none()) {
        ChangeKind::Assigned
    } else if new.moves.iter().all(|m| m.to.is_none()) {
        ChangeKind::Removed
    } else {
        ChangeKind::Moved
    };
    let mut tx = member.begin(&app).await?;
    let start = first_day(&mut tx, new.week).await?;
    lock_center(&mut tx, &member, new.center_id).await?;
    let mut total = Moved { moved: 0, skipped: 0 };
    if !begin_change(&mut tx, &member, new.id, new.center_id, kind).await? {
        return Ok(Json(total));
    }
    for step in &new.moves {
        let done = move_points(&mut tx, &member, new.id, new.center_id, start, step).await?;
        total.moved += done.moved;
        total.skipped += done.skipped;
    }
    if total.moved == 0 {
        // Someone else moved it first. Nothing is written down.
        return Err(ApiError::Conflict("plan_changed"));
    }
    member.did_with(&mut tx, Deed::PlanMoved, "select name from center where id = $1", new.center_id).await?;
    tx.commit().await?;
    Ok(Json(total))
}

async fn move_points(
    conn: &mut PgConnection,
    member: &Member,
    change: Uuid,
    center: Uuid,
    start: Date,
    step: &Move,
) -> Result<Moved> {
    let Move { source, to, limit, quantity } = *step;
    let is_release = source.work == Work::Release;
    if source.slot == to || limit.is_some_and(|n| n < 1) {
        return Err(ApiError::Invalid("invalid_moves"));
    }
    if quantity.is_some_and(|n| !(1..=MAX_RELEASE).contains(&n)) {
        return Err(ApiError::Invalid("invalid_release_quantity"));
    }
    if let Some(to) = to {
        crate::assignments::can_plan(&mut *conn, member, center, to.person_id, to.due_on, 1).await?;
    }
    // First the points, and only then what is known about them, so nobody visits them in between.
    let (old, points, skipped) = match source.slot {
        Some(slot) => {
            let asked: Vec<Uuid> = sqlx::query_scalar(
                "select id from planned where is_release = $1 and center_id = $2 and quadrant_id is not distinct from $3
                   and membership_id = $4 and due_on = $5",
            )
            .bind(is_release)
            .bind(center)
            .bind(source.quadrant_id)
            .bind(slot.person_id)
            .bind(slot.due_on)
            .fetch_all(&mut *conn)
            .await?;
            lock(conn, is_release, &asked).await?;
            let found: Vec<(Uuid, Uuid, bool)> = sqlx::query_as(
                "select p.id, p.point_id,
                        $3::date is null
                        or p.is_active and not exists (select 1 from planned o
                            where o.is_release = $1 and o.point_id = p.point_id and o.due_on = $3 and o.id <> p.id)
                 from planned p where p.is_release = $1 and p.id = any($2) and not p.is_done
                 order by p.block_code nulls last, p.point_code",
            )
            .bind(is_release)
            .bind(&asked)
            .bind(to.map(|to| to.due_on))
            .fetch_all(&mut *conn)
            .await?;
            let all = found.len();
            let fits: Vec<_> = found.into_iter().filter(|row| row.2).collect();
            let skipped = all - fits.len();
            let (old, points): (Vec<_>, Vec<_>) = fits.into_iter().map(|row| (row.0, row.1)).unzip();
            (Some(old), points, skipped)
        }
        None => {
            let points: Vec<Uuid> = sqlx::query_scalar(
                "select p.point_id from plannable p
                 where p.is_release = $1 and p.center_id = $2 and p.quadrant_id is not distinct from $3
                   and not exists (select 1 from planned d where d.is_release = $1 and d.point_id = p.point_id
                                                             and d.due_on between $4 and $4 + 6)
                 order by p.block_code nulls last, p.point_code",
            )
            .bind(is_release)
            .bind(center)
            .bind(source.quadrant_id)
            .bind(start)
            .fetch_all(&mut *conn)
            .await?;
            if to.is_some_and(|to| !(start..=start + Duration::days(6)).contains(&to.due_on)) {
                return Err(ApiError::Invalid("invalid_date"));
            }
            (None, points, 0)
        }
    };
    let limit = limit.and_then(|n| usize::try_from(n).ok()).unwrap_or(usize::MAX);
    let points: Vec<Uuid> = points.into_iter().take(limit).collect();
    let old: Option<Vec<Uuid>> = old.map(|old| old.into_iter().take(limit).collect());
    let quantities = if is_release && to.is_some() {
        Some(quantities(conn, &points, old.as_deref(), quantity).await?)
    } else {
        None
    };
    if let Some(old) = &old {
        cancel(conn, is_release, old, Some(change)).await?;
    }
    if let Some(to) = to {
        let rows = points.iter().enumerate().map(|(i, point)| New {
            point: *point,
            person: to.person_id,
            due_on: to.due_on,
            quantity: quantities.as_ref().map(|q| q[i]),
            replaces: old.as_ref().map(|old| old[i]),
        });
        insert(conn, member, center, Some(change), is_release, &rows.collect::<Vec<_>>()).await?;
    }
    Ok(Moved { moved: points.len() as i64, skipped: skipped as i64 })
}

/// How many capsules go to each point: what was said, what the plan had, or what it had the last time.
async fn quantities(
    conn: &mut PgConnection,
    points: &[Uuid],
    old: Option<&[Uuid]>,
    said: Option<i32>,
) -> Result<Vec<i32>> {
    let found: Vec<Option<i32>> = sqlx::query_scalar(
        "select coalesce($3, (select r.quantity from release_plan r where r.id = t.old),
                         (select r.quantity from release_plan r where r.point_id = t.point and r.cancelled_at is null
                          order by r.due_on desc limit 1))
         from unnest($1::uuid[], $2::uuid[]) with ordinality as t (point, old, place) order by place",
    )
    .bind(points)
    .bind(match old {
        Some(old) => old.iter().copied().map(Some).collect::<Vec<_>>(),
        None => vec![None; points.len()],
    })
    .bind(said)
    .fetch_all(conn)
    .await?;
    found.into_iter().collect::<Option<Vec<_>>>().ok_or(ApiError::Invalid("invalid_release_quantity"))
}

async fn lock(conn: &mut PgConnection, is_release: bool, ids: &[Uuid]) -> Result<()> {
    let statement = if is_release {
        "select id from release_plan where id = any($1) order by id for update"
    } else {
        "select id from assignment where id = any($1) order by id for update"
    };
    sqlx::query(statement).bind(ids).execute(conn).await?;
    Ok(())
}

async fn cancel(conn: &mut PgConnection, is_release: bool, ids: &[Uuid], change: Option<Uuid>) -> Result<u64> {
    let statement = if is_release {
        "update release_plan set cancelled_at = now(), cancelled_by = $2 where id = any($1) and cancelled_at is null"
    } else {
        "update assignment set cancelled_at = now(), cancelled_by = $2 where id = any($1) and cancelled_at is null"
    };
    Ok(sqlx::query(statement).bind(ids).bind(change).execute(conn).await?.rows_affected())
}

/// Who or what can no longer take part in the plan.
pub enum Lost<'a> {
    Center(Uuid),
    /// Of the same kind.
    Points {
        is_release: bool,
        ids: &'a [Uuid],
    },
    Person {
        id: Uuid,
        stays_in: &'a [Uuid],
    },
}

/// Cancels what was planned from today on and nobody did. What was done keeps its plan.
pub async fn free_plans(conn: &mut PgConnection, lost: Lost<'_>) -> Result<()> {
    let (center, points, person, stays_in, kinds) = match lost {
        Lost::Center(id) => (Some(id), None, None, &[][..], &[false, true][..]),
        Lost::Points { is_release, ids } => {
            (None, Some(ids), None, &[][..], if is_release { &[true][..] } else { &[false] })
        }
        Lost::Person { id, stays_in } => (None, None, Some(id), stays_in, &[false, true][..]),
    };
    for is_release in kinds.iter().copied() {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "select id from planned
             where is_release = $1 and due_on >= current_date - 2 and due_on >= app_today(center_id)
               and ($2::uuid is null or center_id = $2)
               and ($3::uuid[] is null or point_id = any($3)) and ($4::uuid is null or membership_id = $4)
               and not (center_id = any($5))",
        )
        .bind(is_release)
        .bind(center)
        .bind(points)
        .bind(person)
        .bind(stays_in)
        .fetch_all(&mut *conn)
        .await?;
        let left = undone(conn, is_release, &ids).await?;
        cancel(conn, is_release, &left, None).await?;
    }
    Ok(())
}

/// Those that nobody did. Nobody can do them either until this transaction ends.
async fn undone(conn: &mut PgConnection, is_release: bool, ids: &[Uuid]) -> Result<Vec<Uuid>> {
    lock(conn, is_release, ids).await?;
    let left = sqlx::query_scalar("select id from planned where is_release = $1 and id = any($2) and not is_done");
    Ok(left.bind(is_release).bind(ids).fetch_all(conn).await?)
}

/// Takes one thing out of the plan, from a list.
pub async fn take_out(conn: &mut PgConnection, member: &Member, is_release: bool, id: Uuid) -> Result<()> {
    let center: Option<Uuid> = sqlx::query_scalar("select center_id from planned where is_release = $1 and id = $2")
        .bind(is_release)
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
    let center = center.ok_or(ApiError::NotFound)?;
    member.require_center(&mut *conn, center).await?;
    let left = undone(conn, is_release, &[id]).await?;
    let change = Uuid::now_v7();
    begin_change(conn, member, change, center, ChangeKind::Removed).await?;
    if cancel(conn, is_release, &left, Some(change)).await? == 1 {
        Ok(())
    } else {
        Err(ApiError::Conflict("plan_changed"))
    }
}

struct New {
    point: Uuid,
    person: Uuid,
    due_on: Date,
    quantity: Option<i32>,
    replaces: Option<Uuid>,
}

async fn insert(
    conn: &mut PgConnection,
    member: &Member,
    center: Uuid,
    change: Option<Uuid>,
    is_release: bool,
    rows: &[New],
) -> Result<()> {
    let statement = if is_release {
        "insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity, replaces,
                                   change_id, created_by)
         select t.*, $8, $9 from (select id, $1::uuid, $2::uuid, point, person, due_on, quantity, replaces
             from unnest($3::uuid[], $4::uuid[], $5::uuid[], $6::date[], $7::int[], $10::uuid[])
                  as t (id, point, person, due_on, quantity, replaces)) t"
    } else {
        "insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, replaces,
                                 change_id, created_by)
         select t.*, $8, $9 from (select id, $1::uuid, $2::uuid, point, person, due_on, replaces
             from unnest($3::uuid[], $4::uuid[], $5::uuid[], $6::date[], $7::int[], $10::uuid[])
                  as t (id, point, person, due_on, quantity, replaces)) t"
    };
    sqlx::query(statement)
        .bind(member.organization)
        .bind(center)
        .bind(rows.iter().map(|_| Uuid::now_v7()).collect::<Vec<_>>())
        .bind(rows.iter().map(|r| r.point).collect::<Vec<_>>())
        .bind(rows.iter().map(|r| r.person).collect::<Vec<_>>())
        .bind(rows.iter().map(|r| r.due_on).collect::<Vec<_>>())
        .bind(rows.iter().map(|r| r.quantity).collect::<Vec<_>>())
        .bind(change)
        .bind(if is_release { member.membership } else { member.user })
        .bind(rows.iter().map(|r| r.replaces).collect::<Vec<_>>())
        .execute(conn)
        .await
        .map_err(taken("plan_changed"))?;
    Ok(())
}

#[derive(FromRow)]
struct CopyRow {
    is_release: bool,
    point_id: Uuid,
    membership_id: Uuid,
    name: String,
    due_on: Date,
    quantity: Option<i32>,
    fits: bool,
}

/// Plans one or more weeks like another one: the same people, days and capsules.
async fn copy(State(app): State<App>, member: Member, Json(new): Json<CopyWeek>) -> Result<Json<CopiedWeek>> {
    member.require(PLANNERS)?;
    if new.weeks == 0 || new.weeks > MAX_WEEKS {
        return Err(ApiError::Invalid("invalid_weeks"));
    }
    let mut tx = member.begin(&app).await?;
    let (from, to) = (first_day(&mut tx, new.from).await?, first_day(&mut tx, new.to).await?);
    if to <= from {
        return Err(ApiError::Invalid("invalid_period"));
    }
    lock_center(&mut tx, &member, new.center_id).await?;
    let rows: Vec<CopyRow> = sqlx::query_as(
        "select p.is_release, p.point_id, p.membership_id, u.display_name as name, t.due_on, p.quantity,
                p.is_active and m.role = 'field' and m.is_active and u.is_active
                and t.due_on between app_today($1) and app_today($1) + 366
                and exists (select 1 from membership_center c where c.membership_id = m.id and c.center_id = $1)
                and not exists (select 1 from absence a where a.membership_id = m.id and a.cancelled_at is null
                                                          and t.due_on between a.from_on and a.to_on)
                and not exists (select 1 from planned o where o.is_release = p.is_release and o.point_id = p.point_id
                                                          and o.due_on between t.first and t.first + 6) as fits
         from planned p
         join membership m on m.id = p.membership_id
         join app_user u on u.id = m.user_id
         cross join lateral (select $3::date + 7 * n as first, $3::date + 7 * n + (p.due_on - $2::date) as due_on
                             from generate_series(0, $4::int - 1) n) t
         where p.center_id = $1 and p.due_on between $2 and $2 + 6
         order by u.display_name, p.membership_id, t.due_on",
    )
    .bind(new.center_id)
    .bind(from)
    .bind(to)
    .bind(i32::from(new.weeks))
    .fetch_all(&mut *tx)
    .await?;
    let all = rows.len();
    let rows: Vec<CopyRow> = rows.into_iter().filter(|row| row.fits).collect();
    let mut people: Vec<(Uuid, String, i64)> = Vec::new();
    for row in &rows {
        match people.last_mut().filter(|last| last.0 == row.membership_id) {
            Some(last) => last.2 += 1,
            None => people.push((row.membership_id, row.name.clone(), 1)),
        }
    }
    let copied = CopiedWeek {
        people: people.into_iter().map(|(_, name, points)| (name, points)).collect(),
        skipped: (all - rows.len()) as i64,
    };
    if new.save && !rows.is_empty() && begin_change(&mut tx, &member, new.id, new.center_id, ChangeKind::Copied).await?
    {
        for is_release in [false, true] {
            let own = rows.iter().filter(|row| row.is_release == is_release).map(|row| New {
                point: row.point_id,
                person: row.membership_id,
                due_on: row.due_on,
                quantity: row.quantity,
                replaces: None,
            });
            insert(&mut tx, &member, new.center_id, Some(new.id), is_release, &own.collect::<Vec<_>>()).await?;
        }
        member.did_with(&mut tx, Deed::WeekCopied, "select name from center where id = $1", new.center_id).await?;
        tx.commit().await?;
    }
    Ok(Json(copied))
}

#[derive(FromRow)]
struct LineRow {
    change_id: Uuid,
    is_release: bool,
    code: Option<String>,
    points: i64,
    from_name: Option<String>,
    from_day: Option<Date>,
    to_name: Option<String>,
    to_day: Option<Date>,
}

#[derive(Deserialize)]
struct ChangeSearch {
    center_id: Uuid,
    /// When it was made.
    from: Option<Date>,
    to: Option<Date>,
    kind: Option<ChangeKind>,
    quadrant: Option<OrNone>,
    /// Who lost or got the work.
    person: Option<Uuid>,
    after: Option<Uuid>,
}

async fn changes(
    State(app): State<App>,
    member: Member,
    Query(search): Query<ChangeSearch>,
) -> Result<Json<Page<Change>>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let quadrant = search.quadrant.unwrap_or_default();
    let changes: Vec<(Uuid, String, String, OffsetDateTime, bool)> = sqlx::query_as(
        "select c.id, c.kind::text, u.display_name, c.made_at, c.undone_at is not null
         from plan_change c join membership m on m.id = c.made_by join app_user u on u.id = m.user_id
                            join center_calendar o on o.center_id = c.center_id
         where c.center_id = $1
           and ($2::date is null or c.made_at >= $2::date::timestamp at time zone o.time_zone)
           and ($3::date is null or c.made_at < ($3::date + 1)::timestamp at time zone o.time_zone)
           and ($4::text is null or c.kind::text = $4)
           and (($5::uuid is null and not $6 and $7::uuid is null)
                or exists (select 1 from plan_change_line l
                           where l.change_id = c.id
                             and ($5 is null or l.quadrant_id = $5) and (not $6 or l.quadrant_id is null)
                             and ($7 is null or $7 in (l.from_person, l.to_person))))
           and ($8::uuid is null or (c.made_at, c.id) < (select a.made_at, a.id from plan_change a where a.id = $8))
         order by c.made_at desc, c.id desc limit $9",
    )
    .bind(search.center_id)
    .bind(search.from)
    .bind(search.to)
    .bind(search.kind.map(ChangeKind::as_str))
    .bind(quadrant.id)
    .bind(quadrant.none)
    .bind(search.person)
    .bind(search.after)
    .bind(Page::<Change>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    let lines: Vec<LineRow> = sqlx::query_as(
        "select l.change_id, l.is_release, q.code, count(*) as points, f.display_name as from_name, l.from_day,
                t.display_name as to_name, l.to_day
         from plan_change_line l
         left join area q on q.id = l.quadrant_id
         left join membership fm on fm.id = l.from_person left join app_user f on f.id = fm.user_id
         left join membership tm on tm.id = l.to_person left join app_user t on t.id = tm.user_id
         where l.change_id = any($1)
         group by 1, 2, 3, fm.id, 5, 6, tm.id, 7, 8
         order by q.code nulls last, l.is_release, l.to_day, t.display_name",
    )
    .bind(changes.iter().map(|c| c.0).collect::<Vec<_>>())
    .fetch_all(&mut *tx)
    .await?;
    let lines_of = |id: Uuid| {
        let own = lines.iter().filter(|line| line.change_id == id);
        own.map(|line| ChangeLine {
            work: work(line.is_release),
            code: line.code.clone(),
            points: line.points,
            from: line.from_name.clone().zip(line.from_day),
            to: line.to_name.clone().zip(line.to_day),
        })
        .collect()
    };
    changes
        .into_iter()
        .map(|(id, kind, by, at, is_undone)| {
            let kind = ChangeKind::ALL.into_iter().find(|k| k.as_str() == kind);
            let kind = kind.ok_or(ApiError::Internal("unknown change"))?;
            Ok(Change { id, kind, by, at, is_undone, lines: lines_of(id) })
        })
        .collect::<Result<Vec<_>>>()
        .map(|changes| Json(Page::of(changes, |change| change.id)))
}

/// Puts everything of a change where it was, or nothing when part of it was already used.
async fn undo(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    let center: Option<Uuid> =
        sqlx::query_scalar("select center_id from plan_change where id = $1").bind(id).fetch_optional(&mut *tx).await?;
    let center = center.ok_or(ApiError::NotFound)?;
    lock_center(&mut tx, &member, center).await?;
    let marked =
        sqlx::query("update plan_change set undone_at = now(), undone_by = $2 where id = $1 and undone_at is null")
            .bind(id)
            .bind(member.membership)
            .execute(&mut *tx)
            .await?;
    if marked.rows_affected() == 0 {
        return Err(ApiError::Conflict("already_undone"));
    }
    for is_release in [false, true] {
        put_back(&mut tx, &member, center, id, is_release).await?;
    }
    member.did_with(&mut tx, Deed::PlanUndone, "select name from center where id = $1", center).await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn put_back(
    conn: &mut PgConnection,
    member: &Member,
    center: Uuid,
    change: Uuid,
    is_release: bool,
) -> Result<()> {
    let (made, before) = if is_release {
        (
            "select id from release_plan where change_id = $1",
            "select o.point_id, o.membership_id, o.due_on, o.quantity, coalesce(n.id, o.id)
             from release_plan o left join release_plan n on n.replaces = o.id and n.change_id = $1
             where o.cancelled_by = $1",
        )
    } else {
        (
            "select id from assignment where change_id = $1",
            "select o.point_id, o.membership_id, o.due_on, null::int, coalesce(n.id, o.id)
             from assignment o left join assignment n on n.replaces = o.id and n.change_id = $1
             where o.cancelled_by = $1",
        )
    };
    let made: Vec<Uuid> = sqlx::query_scalar(made).bind(change).fetch_all(&mut *conn).await?;
    lock(conn, is_release, &made).await?;
    let used: bool =
        sqlx::query_scalar("select exists (select 1 from planned where is_release = $1 and id = any($2) and is_done)")
            .bind(is_release)
            .bind(&made)
            .fetch_one(&mut *conn)
            .await?;
    if used || cancel(conn, is_release, &made, None).await? != made.len() as u64 {
        return Err(ApiError::Conflict("cannot_undo"));
    }
    let before: Vec<(Uuid, Uuid, Date, Option<i32>, Uuid)> =
        sqlx::query_as(before).bind(change).fetch_all(&mut *conn).await?;
    let mut people: Vec<Uuid> = before.iter().map(|row| row.1).collect();
    people.sort_unstable();
    people.dedup();
    let still_there: i64 = sqlx::query_scalar(
        "select count(*) from membership m join membership_center c on c.membership_id = m.id and c.center_id = $2
         where m.id = any($1) and m.role = 'field' and m.is_active",
    )
    .bind(&people)
    .bind(center)
    .fetch_one(&mut *conn)
    .await?;
    let (points, days): (Vec<_>, Vec<_>) = before.iter().map(|row| (row.0, row.2)).unzip();
    let owners: Vec<Uuid> = before.iter().map(|row| row.1).collect();
    let impossible: bool = sqlx::query_scalar(
        "select exists (
             select 1 from unnest($2::uuid[], $3::uuid[], $4::date[]) as b (point_id, person_id, due_on)
             where not exists (select 1 from plannable p where p.is_release = $1 and p.point_id = b.point_id)
                or exists (select 1 from absence a where a.membership_id = b.person_id and a.cancelled_at is null
                             and b.due_on >= app_today($5) and b.due_on between a.from_on and a.to_on))",
    )
    .bind(is_release)
    .bind(points)
    .bind(owners)
    .bind(days)
    .bind(center)
    .fetch_one(&mut *conn)
    .await?;
    if impossible || still_there != people.len() as i64 {
        return Err(ApiError::Conflict("cannot_undo"));
    }
    let rows = before.into_iter().map(|(point, person, due_on, quantity, replaces)| New {
        point,
        person,
        due_on,
        quantity,
        replaces: Some(replaces),
    });
    insert(conn, member, center, None, is_release, &rows.collect::<Vec<_>>()).await
}

/// People outside the centers of who asks look like they do not exist.
async fn require_person(conn: &mut PgConnection, member: &Member, person: Uuid) -> Result<()> {
    let found: bool = sqlx::query_scalar(
        "select exists (select 1 from membership m where m.id = $1 and m.organization_id = $2 and m.role = 'field'
            and ($3 or exists (select 1 from membership_center a join membership_center b on b.center_id = a.center_id
                               where a.membership_id = m.id and b.membership_id = $4)))",
    )
    .bind(person)
    .bind(member.organization)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_one(conn)
    .await?;
    if found { Ok(()) } else { Err(ApiError::NotFound) }
}

async fn add_absence(State(app): State<App>, member: Member, Json(new): Json<NewAbsence>) -> Result<Json<Uuid>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    require_person(&mut tx, &member, new.person_id).await?;
    let today: Date = sqlx::query_scalar("select app_today()").fetch_one(&mut *tx).await?;
    let is_near = (new.from - today).whole_days().abs() <= 366;
    if !is_near || new.to < new.from || new.to - new.from > Duration::days(366) {
        return Err(ApiError::Invalid("invalid_absence"));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into absence (id, organization_id, membership_id, kind, from_on, to_on, created_by)
         values ($1, $2, $3, $4::absence_kind, $5, $6, $7)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.person_id)
    .bind(new.kind.as_str())
    .bind(new.from)
    .bind(new.to)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_with(&mut tx, Deed::AbsenceAdded, "select name from person where id = $1", new.person_id).await?;
    tx.commit().await?;
    Ok(Json(id))
}

async fn cancel_absence(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(PLANNERS)?;
    let mut tx = member.begin(&app).await?;
    let person: Option<Uuid> =
        sqlx::query_scalar("select membership_id from absence where id = $1 and cancelled_at is null for update")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    require_person(&mut tx, &member, person.ok_or(ApiError::NotFound)?).await?;
    sqlx::query("update absence set cancelled_at = now() where id = $1").bind(id).execute(&mut *tx).await?;
    member
        .did_with(
            &mut tx,
            Deed::AbsenceCancelled,
            "select p.name from absence a join person p on p.id = a.membership_id where a.id = $1",
            id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

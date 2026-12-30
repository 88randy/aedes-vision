//! The record of a person: their work, what they answer for and what they signed.

use aedes_domain::{
    access::Role,
    inventory::CarriedLot,
    people::{HeldMotorcycle, Person, PersonPaper, PersonPhone, PersonRecord, PersonVisit, RECORD_DAYS},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    error::{ApiError, Result},
    inventory, signatures,
};

const LAST_VISITS: i64 = 10;
const LAST_PAPERS: i64 = 50;

pub fn routes() -> Router<App> {
    Router::new().route("/people/{id}/record", get(of_person)).route("/me/record", get(own))
}

/// Supervisors see the people of their centers, and only what happened in those centers.
async fn of_person(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<PersonRecord>> {
    member.require(&[Role::Supervisor, Role::Admin])?;
    let mut tx = member.begin(&app).await?;
    let limit = if member.role.covers_every_center() || id == member.membership {
        None
    } else {
        Some(
            sqlx::query_scalar("select center_id from membership_center where membership_id = $1")
                .bind(member.membership)
                .fetch_all(&mut *tx)
                .await?,
        )
    };
    Ok(Json(read(&mut tx, member.organization, id, limit).await?))
}

async fn own(State(app): State<App>, member: Member) -> Result<Json<PersonRecord>> {
    let mut tx = member.begin(&app).await?;
    Ok(Json(read(&mut tx, member.organization, member.membership, None).await?))
}

/// Without a limit, every center counts.
async fn read(conn: &mut PgConnection, organization: Uuid, id: Uuid, limit: Option<Vec<Uuid>>) -> Result<PersonRecord> {
    type Found = (String, String, String, bool, OffsetDateTime, Vec<Uuid>, Vec<String>);
    let (email, display_name, role, is_active, joined_at, center_ids, centers): Found = sqlx::query_as(
        "select u.email, u.display_name, m.role::text, m.is_active, m.created_at,
                array(select c.id from membership_center mc join center c on c.id = mc.center_id
                      where mc.membership_id = m.id order by c.name, c.id),
                array(select c.name from membership_center mc join center c on c.id = mc.center_id
                      where mc.membership_id = m.id order by c.name, c.id)
         from membership m join app_user u on u.id = m.user_id
         where m.id = $1 and m.organization_id = $2
           and ($3::uuid[] is null or exists (select 1 from membership_center mc
                                              where mc.membership_id = m.id and mc.center_id = any($3)))",
    )
    .bind(id)
    .bind(organization)
    .bind(&limit)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)?;
    let role = Role::parse(&role).ok_or(ApiError::Internal("unknown role"))?;
    let person = Person { id, email, display_name, role, is_active, center_ids };

    let (visits, releases, counts, planned, days_worked): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "with since as (select now() - make_interval(days => $3) as at),
              visits as (select happened_at, center_id from visit, since
                         where membership_id = $1 and happened_at > since.at and voided_at is null
                           and ($2::uuid[] is null or center_id = any($2))),
              releases as (select happened_at, center_id, skipped from release, since
                           where membership_id = $1 and happened_at > since.at and voided_at is null
                             and ($2::uuid[] is null or center_id = any($2)))
         select (select count(*) from visits),
                (select count(*) from releases where skipped is null),
                (select count(*) from egg_count c join visit v on v.id = c.visit_id, since
                 where c.counted_by = $1 and c.counted_at > since.at and c.voided_at is null
                   and ($2::uuid[] is null or v.center_id = any($2))),
                (select count(*) from assignment a
                 where a.membership_id = $1 and a.cancelled_at is null
                   and a.due_on >= current_date - 2 and a.due_on >= app_today(a.center_id)
                   and ($2::uuid[] is null or a.center_id = any($2))
                   and not exists (select 1 from visit v where v.assignment_id = a.id and v.voided_at is null)),
                (select count(distinct (happened_at at time zone c.time_zone)::date)
                 from (select happened_at, center_id from visits union all
                       select happened_at, center_id from releases) worked
                      join center_calendar c on c.center_id = worked.center_id)",
    )
    .bind(id)
    .bind(&limit)
    .bind(RECORD_DAYS)
    .fetch_one(&mut *conn)
    .await?;

    let last_visits: Vec<(String, String, OffsetDateTime, Option<String>)> = sqlx::query_as(
        "select p.code, p.name, v.happened_at, v.bag_code
         from visit v join sampling_point p on p.id = v.point_id
         where v.membership_id = $1 and v.voided_at is null and ($2::uuid[] is null or v.center_id = any($2))
         order by v.happened_at desc, v.id limit $3",
    )
    .bind(id)
    .bind(&limit)
    .bind(LAST_VISITS)
    .fetch_all(&mut *conn)
    .await?;

    let motorcycles: Vec<(Uuid, String, String, OffsetDateTime)> = sqlx::query_as(
        "select m.id, m.plate, m.name, l.given_at from motorcycle_loan l join motorcycle m on m.id = l.motorcycle_id
         where l.membership_id = $1 and l.returned_at is null and ($2::uuid[] is null or m.center_id = any($2))
         order by l.given_at",
    )
    .bind(id)
    .bind(&limit)
    .fetch_all(&mut *conn)
    .await?;

    let phones: Vec<(String, Option<OffsetDateTime>)> = sqlx::query_as(
        "select name, last_seen_at from device
         where membership_id = $1 and revoked_at is null and connected_at is not null order by created_at",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;

    Ok(PersonRecord {
        person,
        centers,
        joined_at,
        days_worked,
        visits,
        releases,
        counts,
        planned,
        last_visits: last_visits
            .into_iter()
            .map(|(point_code, point_name, at, bag_code)| PersonVisit { point_code, point_name, at, bag_code })
            .collect(),
        goods: goods(conn, id, &limit).await?,
        motorcycles: motorcycles
            .into_iter()
            .map(|(id, plate, name, since)| HeldMotorcycle { id, plate, name, since })
            .collect(),
        phones: phones.into_iter().map(|(name, last_seen_at)| PersonPhone { name, last_seen_at }).collect(),
        papers: papers(conn, id, &limit).await?,
    })
}

async fn goods(conn: &mut PgConnection, person: Uuid, limit: &Option<Vec<Uuid>>) -> Result<Vec<CarriedLot>> {
    type Row = (Uuid, String, Uuid, String, String, Option<String>, Option<Date>, i64, i64, OffsetDateTime);
    let rows: Vec<Row> = sqlx::query_as(
        "select l.id, l.code, s.id, s.name, s.unit::text, l.maker_code, l.expires_on, n.quantity,
                coalesce(r.quantity, 0),
                (select max(happened_at) from stock_movement m
                 where m.lot_id = n.lot_id and m.to_center_id = n.center_id and m.to_person_id = n.person_id)
         from stock_now n join supply_lot l on l.id = n.lot_id join supply s on s.id = l.supply_id
              left join reported_use r on r.lot_id = n.lot_id and r.person_id = n.person_id and r.center_id = n.center_id
         where n.person_id = $1 and ($2::uuid[] is null or n.center_id = any($2)) order by s.name, l.code",
    )
    .bind(person)
    .bind(limit)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(id, code, supply, name, unit, maker, expires, quantity, reported, since)| {
            Ok(CarriedLot {
                lot: inventory::read_lot((id, code, supply, name, unit, maker, expires))?,
                quantity,
                reported,
                since,
            })
        })
        .collect()
}

/// The ones other people made for this person.
async fn papers(conn: &mut PgConnection, person: Uuid, limit: &Option<Vec<Uuid>>) -> Result<Vec<PersonPaper>> {
    type Row = (String, i32, String, OffsetDateTime, Option<OffsetDateTime>, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "select p.kind::text, p.folio, p.awaited_side::text, p.at, s.signed_at, p.is_open and s.id is null
         from paper p left join signature s on s.paper = p.kind and s.folio = p.folio and s.side = p.awaited_side
         where p.awaited_id = $1 and ($2::uuid[] is null or p.center_id = any($2))
         order by p.at desc, p.folio desc limit $3",
    )
    .bind(person)
    .bind(limit)
    .bind(LAST_PAPERS)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(kind, folio, of, at, signed_at, is_awaited)| {
            let (paper, side) = (signatures::known(&kind)?, signatures::side(&of)?);
            Ok(PersonPaper { paper, folio, side, at, signed_at, is_awaited })
        })
        .collect()
}

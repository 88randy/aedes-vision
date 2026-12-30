//! Motorcycles: the papers signed for them, their services and their fuel.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    incidents::note,
    motorcycles::{
        Due, FieldMotorcycle, Fuel, FuelLoad, FuelMonth, FuelRecord, GiveBack, Lend, Loan, MAX_SERVICE_CENTS,
        Motorcycle, MotorcycleChange, MotorcyclePage, NewMotorcycle, NewService, Returned, Service, ServiceKind,
        average, check_odometer, find_trips,
    },
    results::Reason,
    signatures::Paper,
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
    auth::Member,
    devices::FieldDevice,
    error::{ApiError, Result, taken},
};

const KEEPERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/motorcycles", get(list).post(add))
        .route("/motorcycles/{id}", get(page).post(change))
        .route("/motorcycles/{id}/retire", post(retire))
        .route("/motorcycles/{id}/loan", post(lend))
        .route("/motorcycles/{id}/return", post(give_back))
        .route("/motorcycles/{id}/services", post(add_service))
        .route("/motorcycles/{id}/fuel", post(add_fuel))
        .route("/motorcycle-services/{id}/void", post(void_service))
        .route("/motorcycle-loans/{folio}", get(loan))
        .route("/fuel", get(month))
        .route("/fuel/{id}/void", post(void_fuel))
}

#[derive(sqlx::FromRow)]
struct MotorcycleRow {
    id: Uuid,
    center_id: Uuid,
    plate: String,
    name: String,
    odometer: i32,
    service_km: Option<i32>,
    service_days: Option<i32>,
    last_odometer: i32,
    last_on: Date,
    today: Date,
    holder: Option<String>,
    loan_folio: Option<i32>,
    retire_reason: Option<String>,
}

impl MotorcycleRow {
    /// `loads` can bring the ones of other motorcycles.
    fn read(self, loads: &[FuelLoad]) -> Motorcycle {
        let recent = OffsetDateTime::now_utc() - Duration::days(90);
        Motorcycle {
            due: Due::of(
                (self.last_odometer, self.last_on),
                self.service_km,
                self.service_days,
                self.odometer,
                self.today,
            )
            .filter(|_| self.retire_reason.is_none()),
            rate: average(loads.iter().filter(|l| l.motorcycle_id == self.id && l.at >= recent)),
            id: self.id,
            plate: self.plate,
            name: self.name,
            odometer: self.odometer,
            service_km: self.service_km,
            service_days: self.service_days,
            holder: self.holder,
            loan_folio: self.loan_folio,
            retired: self.retire_reason,
        }
    }
}

/// Of a center, or only one.
async fn read(conn: &mut PgConnection, center: Option<Uuid>, id: Option<Uuid>) -> Result<Vec<MotorcycleRow>> {
    let rows = sqlx::query_as(
        "select m.id, m.center_id, m.plate, m.name, n.odometer, m.service_km, m.service_days,
                coalesce(s.odometer, m.first_odometer) as last_odometer, coalesce(s.done_on, m.registered_on) as last_on,
                app_today(m.center_id) as today, who.name as holder, l.folio as loan_folio, m.retire_reason
         from motorcycle m
         join motorcycle_now n on n.id = m.id
         left join lateral (
             select s.odometer, s.done_on from motorcycle_service s
             where s.motorcycle_id = m.id and s.kind = 'maintenance' and s.voided_at is null
             order by s.done_on desc, s.odometer desc limit 1
         ) s on true
         left join motorcycle_loan l on l.motorcycle_id = m.id and l.returned_at is null
         left join person who on who.id = l.membership_id
         where ($1::uuid is null or m.center_id = $1) and ($2::uuid is null or m.id = $2)
         order by m.retired_at is not null, m.plate",
    )
    .bind(center)
    .bind(id)
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

#[derive(sqlx::FromRow)]
struct FuelRow {
    id: Uuid,
    motorcycle_id: Uuid,
    plate: String,
    person_name: String,
    happened_at: OffsetDateTime,
    milliliters: i32,
    cost_cents: i32,
    odometer: i32,
    is_full: bool,
    void_reason: Option<String>,
}

/// Newest first, with their trips.
async fn read_fuel(
    conn: &mut PgConnection,
    center: Option<Uuid>,
    motorcycle: Option<Uuid>,
    since: Date,
    before: Option<Date>,
) -> Result<Vec<FuelLoad>> {
    let rows: Vec<FuelRow> = sqlx::query_as(
        "select f.id, f.motorcycle_id, m.plate, who.name as person_name, f.happened_at, f.milliliters, f.cost_cents,
                f.odometer, f.is_full, f.void_reason
         from fuel_load f join motorcycle m on m.id = f.motorcycle_id join person who on who.id = f.membership_id
         where ($1::uuid is null or m.center_id = $1) and ($2::uuid is null or m.id = $2) and f.happened_at >= $3
           and ($4::date is null or f.happened_at < $4)
         order by f.motorcycle_id, f.happened_at, f.id",
    )
    .bind(center)
    .bind(motorcycle)
    .bind(since)
    .bind(before)
    .fetch_all(conn)
    .await?;
    let mut loads: Vec<FuelLoad> = rows
        .into_iter()
        .map(|row| FuelLoad {
            id: row.id,
            motorcycle_id: row.motorcycle_id,
            plate: row.plate,
            person_name: row.person_name,
            at: row.happened_at,
            fuel: Fuel {
                milliliters: row.milliliters,
                cost_cents: row.cost_cents,
                odometer: row.odometer,
                is_full: row.is_full,
            },
            void_reason: row.void_reason,
            trip: None,
            doubt: None,
        })
        .collect();
    for group in loads.chunk_by_mut(|a, b| a.motorcycle_id == b.motorcycle_id) {
        find_trips(group);
    }
    loads.sort_by_key(|load| std::cmp::Reverse((load.at, load.id)));
    Ok(loads)
}

async fn today(conn: &mut PgConnection) -> Result<Date> {
    Ok(sqlx::query_scalar("select app_today()").fetch_one(conn).await?)
}

#[derive(Deserialize)]
struct Which {
    center_id: Uuid,
}

async fn list(
    State(app): State<App>,
    member: Member,
    Query(Which { center_id }): Query<Which>,
) -> Result<Json<Vec<Motorcycle>>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    // Older than what is averaged, so the first trip knows where it started.
    let since = today(&mut tx).await? - Duration::days(180);
    let loads = read_fuel(&mut tx, Some(center_id), None, since, None).await?;
    let rows = read(&mut tx, Some(center_id), None).await?;
    Ok(Json(rows.into_iter().map(|row| row.read(&loads)).collect()))
}

/// Finds one that this person can see, and locks it until the end.
async fn find(conn: &mut PgConnection, member: &Member, id: Uuid) -> Result<MotorcycleRow> {
    sqlx::query("select 1 from motorcycle where id = $1 for update").bind(id).execute(&mut *conn).await?;
    let found = read(conn, None, Some(id)).await?.pop().ok_or(ApiError::NotFound)?;
    member.require_center(conn, found.center_id).await?;
    Ok(found)
}

/// One that is still used.
async fn find_used(conn: &mut PgConnection, member: &Member, id: Uuid) -> Result<MotorcycleRow> {
    let found = find(conn, member, id).await?;
    if found.retire_reason.is_some() { Err(ApiError::Conflict("motorcycle_retired")) } else { Ok(found) }
}

#[derive(sqlx::FromRow)]
struct LoanRow {
    folio: i32,
    center_id: Uuid,
    plate: String,
    motorcycle_name: String,
    person_name: String,
    given_at: OffsetDateTime,
    given_by: String,
    given_odometer: i32,
    given_note: Option<String>,
    terms: String,
    returned_at: Option<OffsetDateTime>,
    returned_by: Option<String>,
    returned_odometer: Option<i32>,
    returned_note: Option<String>,
}

impl LoanRow {
    fn read(self) -> Loan {
        let returned = match (self.returned_at, self.returned_by, self.returned_odometer) {
            (Some(at), Some(by), Some(odometer)) => Some(Returned { at, by, odometer, note: self.returned_note }),
            _ => None,
        };
        Loan {
            folio: self.folio,
            plate: self.plate,
            motorcycle_name: self.motorcycle_name,
            person_name: self.person_name,
            given_at: self.given_at,
            given_by: self.given_by,
            given_odometer: self.given_odometer,
            given_note: self.given_note,
            terms: self.terms,
            returned,
        }
    }
}

async fn read_loans(conn: &mut PgConnection, motorcycle: Option<Uuid>, folio: Option<i32>) -> Result<Vec<LoanRow>> {
    let rows = sqlx::query_as(
        "select l.folio, m.center_id, m.plate, m.name as motorcycle_name, who.name as person_name, l.given_at,
                giver.name as given_by, l.given_odometer, l.given_note, l.terms, l.returned_at, taker.name as returned_by,
                l.returned_odometer, l.returned_note
         from motorcycle_loan l join motorcycle m on m.id = l.motorcycle_id join person who on who.id = l.membership_id
              join person giver on giver.id = l.given_by left join person taker on taker.id = l.returned_by
         where ($1::uuid is null or l.motorcycle_id = $1) and ($2::integer is null or l.folio = $2)
         order by l.folio desc",
    )
    .bind(motorcycle)
    .bind(folio)
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

async fn loan(State(app): State<App>, member: Member, Path(folio): Path<i32>) -> Result<Json<Loan>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    let found = read_loans(&mut tx, None, Some(folio)).await?.pop().ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, found.center_id).await?;
    Ok(Json(found.read()))
}

#[derive(sqlx::FromRow)]
struct ServiceRow {
    id: Uuid,
    is_maintenance: bool,
    done_on: Date,
    odometer: i32,
    cost_cents: Option<i32>,
    note: String,
    person_name: String,
    void_reason: Option<String>,
}

async fn page(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<MotorcyclePage>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    let found = read(&mut tx, None, Some(id)).await?.pop().ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, found.center_id).await?;
    let since = today(&mut tx).await? - Duration::days(400);
    let fuel = read_fuel(&mut tx, None, Some(id), since, None).await?;
    let loans = read_loans(&mut tx, Some(id), None).await?;
    let services: Vec<ServiceRow> = sqlx::query_as(
        "select s.id, s.kind = 'maintenance' as is_maintenance, s.done_on, s.odometer, s.cost_cents, s.note,
                who.name as person_name, s.void_reason
         from motorcycle_service s join person who on who.id = s.created_by
         where s.motorcycle_id = $1 order by s.done_on desc, s.id desc",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let people = riders(&mut tx, &member, found.center_id).await?;
    Ok(Json(MotorcyclePage {
        motorcycle: found.read(&fuel),
        loans: loans.into_iter().map(LoanRow::read).collect(),
        services: services
            .into_iter()
            .map(|s| Service {
                id: s.id,
                kind: if s.is_maintenance { ServiceKind::Maintenance } else { ServiceKind::Repair },
                done_on: s.done_on,
                odometer: s.odometer,
                cost_cents: s.cost_cents,
                note: s.note,
                person_name: s.person_name,
                void_reason: s.void_reason,
            })
            .collect(),
        fuel,
        people,
    }))
}

/// Everyone who works in the center, whatever they do.
async fn riders(conn: &mut PgConnection, member: &Member, center: Uuid) -> Result<Vec<(Uuid, String)>> {
    let people = sqlx::query_as(
        "select m.id, u.display_name from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1 and m.is_active and u.is_active
           and (m.role = 'admin' or exists (
               select 1 from membership_center mc where mc.membership_id = m.id and mc.center_id = $2))
         order by u.display_name, m.id",
    )
    .bind(member.organization)
    .bind(center)
    .fetch_all(conn)
    .await?;
    Ok(people)
}

fn check_plan(km: Option<i32>, days: Option<i32>) -> Result<()> {
    let fits = km.is_none_or(|km| (100..=100_000).contains(&km)) && days.is_none_or(|d| (7..=1000).contains(&d));
    if fits { Ok(()) } else { Err(ApiError::Invalid("invalid_service_plan")) }
}

async fn add(State(app): State<App>, member: Member, Json(new): Json<NewMotorcycle>) -> Result<Json<Uuid>> {
    member.require(KEEPERS)?;
    let plate = text::code(&new.plate).map_err(|_| ApiError::Invalid("invalid_plate"))?;
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    check_odometer(new.odometer).map_err(ApiError::Invalid)?;
    check_plan(new.service_km, new.service_days)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into motorcycle (id, organization_id, center_id, plate, name, first_odometer, registered_on, service_km,
                                 service_days, created_by)
         values ($1, $2, $3, $4, $5, $6, app_today($3), $7, $8, $9)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(new.center_id)
    .bind(plate)
    .bind(name)
    .bind(new.odometer)
    .bind(new.service_km)
    .bind(new.service_days)
    .bind(member.membership)
    .execute(&mut *tx)
    .await
    .map_err(taken("plate_taken"))?;
    member.did_with(&mut tx, Deed::MotorcycleAdded, "select plate from motorcycle where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(id))
}

async fn change(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(new): Json<MotorcycleChange>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    let plate = text::code(&new.plate).map_err(|_| ApiError::Invalid("invalid_plate"))?;
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    check_plan(new.service_km, new.service_days)?;
    let mut tx = member.begin(&app).await?;
    find_used(&mut tx, &member, id).await?;
    sqlx::query("update motorcycle set plate = $2, name = $3, service_km = $4, service_days = $5 where id = $1")
        .bind(id)
        .bind(plate)
        .bind(name)
        .bind(new.service_km)
        .bind(new.service_days)
        .execute(&mut *tx)
        .await
        .map_err(taken("plate_taken"))?;
    member.did_with(&mut tx, Deed::MotorcycleChanged, "select plate from motorcycle where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn retire(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    if find_used(&mut tx, &member, id).await?.loan_folio.is_some() {
        return Err(ApiError::Conflict("motorcycle_lent"));
    }
    sqlx::query("update motorcycle set retired_at = now(), retired_by = $2, retire_reason = $3 where id = $1")
        .bind(id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    member.did_with(&mut tx, Deed::MotorcycleRetired, "select plate from motorcycle where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

fn clean_note(value: &str) -> Result<Option<String>> {
    if value.trim().is_empty() { Ok(None) } else { note(value).map(Some).map_err(ApiError::Invalid) }
}

/// Returns the folio of the paper to sign.
async fn lend(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(new): Json<Lend>,
) -> Result<Json<i32>> {
    member.require(KEEPERS)?;
    check_odometer(new.odometer).map_err(ApiError::Invalid)?;
    let note = clean_note(&new.note)?;
    let mut tx = member.begin(&app).await?;
    let found = find_used(&mut tx, &member, id).await?;
    if found.loan_folio.is_some() {
        return Err(ApiError::Conflict("motorcycle_lent"));
    }
    if !riders(&mut tx, &member, found.center_id).await?.iter().any(|(person, _)| *person == new.person_id) {
        return Err(ApiError::Invalid("unknown_person"));
    }
    let (folio, terms): (i32, String) = sqlx::query_as(
        "update organization set next_loan = next_loan + 1 where organization_id = $1 returning next_loan - 1, loan_terms",
    )
    .bind(member.organization)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "insert into motorcycle_loan (id, organization_id, motorcycle_id, folio, membership_id, given_by, given_odometer,
                                      given_note, terms)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(id)
    .bind(folio)
    .bind(new.person_id)
    .bind(member.membership)
    .bind(new.odometer)
    .bind(note)
    .bind(terms)
    .execute(&mut *tx)
    .await?;
    member.did_with(&mut tx, Deed::MotorcycleLent, "select plate from motorcycle where id = $1", id).await?;
    tx.commit().await?;
    app.tell_signer(member.organization, Paper::Loan, folio);
    Ok(Json(folio))
}

async fn give_back(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(new): Json<GiveBack>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    check_odometer(new.odometer).map_err(ApiError::Invalid)?;
    let note = clean_note(&new.note)?;
    let mut tx = member.begin(&app).await?;
    let folio = find(&mut tx, &member, id).await?.loan_folio.ok_or(ApiError::Conflict("already_resolved"))?;
    let done = sqlx::query(
        "update motorcycle_loan set returned_at = now(), returned_by = $2, returned_odometer = $3, returned_note = $4
         where folio = $1 and given_odometer <= $3",
    )
    .bind(folio)
    .bind(member.membership)
    .bind(new.odometer)
    .bind(note)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::Invalid("odometer_went_back"));
    }
    member.did_with(&mut tx, Deed::MotorcycleReturned, "select plate from motorcycle where id = $1", id).await?;
    tx.commit().await?;
    app.tell_signer(member.organization, Paper::Return, folio);
    Ok(Json(()))
}

async fn add_service(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(new): Json<NewService>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    check_odometer(new.odometer).map_err(ApiError::Invalid)?;
    if new.cost_cents.is_some_and(|cost| !(0..=MAX_SERVICE_CENTS).contains(&cost)) {
        return Err(ApiError::Invalid("invalid_amount"));
    }
    let note = note(&new.note).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let today = find_used(&mut tx, &member, id).await?.today;
    if new.done_on > today || new.done_on < today - Duration::days(3650) {
        return Err(ApiError::Invalid("invalid_past_date"));
    }
    sqlx::query(
        "insert into motorcycle_service (id, organization_id, motorcycle_id, kind, done_on, odometer, cost_cents, note,
                                         created_by)
         values ($1, $2, $3, $4::motorcycle_service_kind, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(id)
    .bind(new.kind.as_str())
    .bind(new.done_on)
    .bind(new.odometer)
    .bind(new.cost_cents)
    .bind(note)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_with(&mut tx, Deed::ServiceAdded, "select plate from motorcycle where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// For who has no phone and brings the ticket.
async fn add_fuel(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(fuel): Json<Fuel>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    fuel.check().map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    find_used(&mut tx, &member, id).await?;
    sqlx::query(
        "insert into fuel_load (id, organization_id, motorcycle_id, membership_id, milliliters, cost_cents, odometer,
                                is_full, happened_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8, now())",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(id)
    .bind(member.membership)
    .bind(fuel.milliliters)
    .bind(fuel.cost_cents)
    .bind(fuel.odometer)
    .bind(fuel.is_full)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn void_service(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let found: Option<(Uuid, bool)> = sqlx::query_as(
        "select m.center_id, s.voided_at is not null
         from motorcycle_service s join motorcycle m on m.id = s.motorcycle_id where s.id = $1 for update of s",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    check_void(&mut tx, &member, found).await?;
    sqlx::query("update motorcycle_service set voided_at = now(), voided_by = $2, void_reason = $3 where id = $1")
        .bind(id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    member
        .did_with(
            &mut tx,
            Deed::ServiceVoided,
            "select m.plate from motorcycle_service s join motorcycle m on m.id = s.motorcycle_id where s.id = $1",
            id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn void_fuel(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let found: Option<(Uuid, bool)> = sqlx::query_as(
        "select m.center_id, f.voided_at is not null
         from fuel_load f join motorcycle m on m.id = f.motorcycle_id where f.id = $1 for update of f",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    check_void(&mut tx, &member, found).await?;
    sqlx::query("update fuel_load set voided_at = now(), voided_by = $2, void_reason = $3 where id = $1")
        .bind(id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    member
        .did_with(
            &mut tx,
            Deed::FuelLoadVoided,
            "select m.plate from fuel_load f join motorcycle m on m.id = f.motorcycle_id where f.id = $1",
            id,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

async fn check_void(conn: &mut PgConnection, member: &Member, found: Option<(Uuid, bool)>) -> Result<()> {
    let (center, is_voided) = found.ok_or(ApiError::NotFound)?;
    member.require_center(conn, center).await?;
    if is_voided { Err(ApiError::Conflict("already_resolved")) } else { Ok(()) }
}

#[derive(Deserialize)]
struct WhichMonth {
    center_id: Uuid,
    /// Any day of the month.
    on: Date,
    motorcycle: Option<Uuid>,
    person: Option<Uuid>,
}

async fn month(
    State(app): State<App>,
    member: Member,
    Query(WhichMonth { center_id, on, motorcycle, person }): Query<WhichMonth>,
) -> Result<Json<FuelMonth>> {
    member.require(KEEPERS)?;
    if !(2000..=2200).contains(&on.year()) {
        return Err(ApiError::Invalid("invalid_date"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let first = on.replace_day(1).unwrap_or(on);
    // Earlier loads say where the first trip of the month started.
    // A few days more, because the month of the center is not the one of UTC.
    let (since, before) = (first - Duration::days(90), first + Duration::days(33));
    let loads = read_fuel(&mut tx, Some(center_id), None, since, Some(before)).await?;
    let inside: Vec<Uuid> = sqlx::query_scalar(
        "select f.id from fuel_load f join motorcycle m on m.id = f.motorcycle_id
                             join center_calendar o on o.center_id = m.center_id
         where m.center_id = $2 and f.happened_at between $1::date - 1 and $1::date + 33 and date_trunc('month', f.happened_at at time zone o.time_zone)::date = $1
           and ($3::uuid is null or f.motorcycle_id = $3) and ($4::uuid is null or f.membership_id = $4)",
    )
    .bind(first)
    .bind(center_id)
    .bind(motorcycle)
    .bind(person)
    .fetch_all(&mut *tx)
    .await?;
    let trend: Vec<(Date, i64)> = sqlx::query_as(
        "select first::date, coalesce((
             select sum(f.milliliters) from fuel_load f join motorcycle m on m.id = f.motorcycle_id
             join center_calendar o on o.center_id = m.center_id
             where m.center_id = $1 and f.voided_at is null
               and ($3::uuid is null or f.motorcycle_id = $3) and ($4::uuid is null or f.membership_id = $4)
               and date_trunc('month', f.happened_at at time zone o.time_zone) = first), 0)::bigint
         from generate_series($2::date - interval '11 months', $2::date, interval '1 month') first order by first",
    )
    .bind(center_id)
    .bind(first)
    .bind(motorcycle)
    .bind(person)
    .fetch_all(&mut *tx)
    .await?;
    let inside: std::collections::HashSet<Uuid> = inside.into_iter().collect();
    Ok(Json(FuelMonth { loads: loads.into_iter().filter(|l| inside.contains(&l.id)).collect(), trend }))
}

/// What this person signed for and still has.
pub async fn lent_to(conn: &mut PgConnection, person: Uuid) -> Result<Vec<FieldMotorcycle>> {
    let rows: Vec<(Uuid, String, String, i32)> = sqlx::query_as(
        "select m.id, m.plate, m.name, n.odometer
         from motorcycle_loan l join motorcycle m on m.id = l.motorcycle_id join motorcycle_now n on n.id = m.id
         where l.membership_id = $1 and l.returned_at is null order by m.plate",
    )
    .bind(person)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(id, plate, name, odometer)| FieldMotorcycle { id, plate, name, odometer }).collect())
}

/// Saves what a phone sent, even when the motorcycle was already returned.
pub async fn receive(conn: &mut PgConnection, device: &FieldDevice, load: FuelRecord, offset: i32) -> Result<()> {
    load.fuel.check().map_err(ApiError::Invalid)?;
    let had_it: bool = sqlx::query_scalar(
        "select exists (select 1 from motorcycle_loan where motorcycle_id = $1 and membership_id = $2)",
    )
    .bind(load.motorcycle_id)
    .bind(device.membership)
    .fetch_one(&mut *conn)
    .await?;
    if !had_it {
        return Err(ApiError::Invalid("unknown_motorcycle"));
    }
    sqlx::query(
        "insert into fuel_load (id, organization_id, motorcycle_id, membership_id, device_id, milliliters, cost_cents,
                                odometer, is_full, happened_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10::timestamptz - make_interval(secs => $11))",
    )
    .bind(load.id)
    .bind(device.organization)
    .bind(load.motorcycle_id)
    .bind(device.membership)
    .bind(device.id)
    .bind(load.fuel.milliliters)
    .bind(load.fuel.cost_cents)
    .bind(load.fuel.odometer)
    .bind(load.fuel.is_full)
    .bind(load.device_time)
    .bind(offset)
    .execute(conn)
    .await
    .map_err(taken("id_taken"))?;
    Ok(())
}

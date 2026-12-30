//! Supplies. Quantities are the sum of movements, and movements are only added.

use aedes_domain::{
    access::Role,
    deeds::Deed,
    inventory::{
        Action, CarriedLot, Carrier, Closing, Destination, Lot, MAX_ITEMS, MAX_QUANTITY, MovementKind, NewEntry,
        NewSupply, NewWarehouse, Operation, Saved, Stock, StockLot, Supply, SupplyChange, Unit, Warehouse,
        WarehouseChange,
    },
    results::Reason,
    signatures::Paper,
    text,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post, put},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
};

mod ledger;

const KEEPERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/inventory/supplies", get(supplies).post(create_supply))
        .route("/inventory/supplies/{id}", put(change_supply))
        .route("/inventory/warehouses", post(create_warehouse))
        .route("/inventory/warehouses/{id}", put(change_warehouse))
        .route("/inventory/stock", get(stock))
        .route("/inventory/carried", get(carried))
        .route("/inventory/lots/{code}", get(ledger::lot))
        .route("/inventory/movements", get(ledger::movements))
        .route("/inventory/movements.csv", get(ledger::download))
        .route("/inventory/vouchers/{folio}", get(ledger::voucher))
        .route("/inventory/movements/{id}/reverse", post(reverse))
        .route("/inventory/entries", post(enter))
        .route("/inventory/operations", post(operate))
        .route("/inventory/closings", post(close))
}

// Supplies

fn unit(value: &str) -> Result<Unit> {
    Unit::parse(value).ok_or(ApiError::Internal("unknown unit"))
}

async fn all_supplies(conn: &mut PgConnection) -> Result<Vec<Supply>> {
    let rows: Vec<(Uuid, String, String, Option<i32>, bool, bool)> = sqlx::query_as(
        "select id, name, unit::text, min_stock, expires, is_active from supply order by is_active desc, lower(name)",
    )
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(id, name, u, min_stock, expires, is_active)| {
            Ok(Supply { id, name, unit: unit(&u)?, min_stock, expires, is_active })
        })
        .collect()
}

async fn supplies(State(app): State<App>, member: Member) -> Result<Json<Vec<Supply>>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    Ok(Json(all_supplies(&mut tx).await?))
}

fn check_minimum(min: Option<i32>) -> Result<()> {
    if min.is_none_or(|min| (1..=MAX_QUANTITY).contains(&min)) {
        Ok(())
    } else {
        Err(ApiError::Invalid("invalid_quantity"))
    }
}

async fn create_supply(State(app): State<App>, member: Member, Json(new): Json<NewSupply>) -> Result<Json<Supply>> {
    member.require(KEEPERS)?;
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    check_minimum(new.min_stock)?;
    let id = Uuid::now_v7();
    let mut tx = member.begin(&app).await?;
    sqlx::query(
        "insert into supply (id, organization_id, name, unit, min_stock, expires)
         values ($1, $2, $3, $4::supply_unit, $5, $6)",
    )
    .bind(id)
    .bind(member.organization)
    .bind(&name)
    .bind(new.unit.as_str())
    .bind(new.min_stock)
    .bind(new.expires)
    .execute(&mut *tx)
    .await
    .map_err(taken("name_taken"))?;
    member.did_to(&mut tx, Deed::SupplyCreated, &name).await?;
    tx.commit().await?;
    Ok(Json(Supply { id, name, unit: new.unit, min_stock: new.min_stock, expires: new.expires, is_active: true }))
}

async fn change_supply(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<SupplyChange>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    let name = text::name(&change.name).map_err(ApiError::Invalid)?;
    check_minimum(change.min_stock)?;
    let mut tx = member.begin(&app).await?;
    let updated = sqlx::query("update supply set name = $2, min_stock = $3, is_active = $4 where id = $1")
        .bind(id)
        .bind(name)
        .bind(change.min_stock)
        .bind(change.is_active)
        .execute(&mut *tx)
        .await
        .map_err(taken("name_taken"))?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    member.did_with(&mut tx, Deed::SupplyChanged, "select name from supply where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

// Warehouses

async fn create_warehouse(
    State(app): State<App>,
    member: Member,
    Json(new): Json<NewWarehouse>,
) -> Result<Json<Warehouse>> {
    member.require(KEEPERS)?;
    let name = text::name(&new.name).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    let id = Uuid::now_v7();
    sqlx::query("insert into warehouse (id, organization_id, center_id, name) values ($1, $2, $3, $4)")
        .bind(id)
        .bind(member.organization)
        .bind(new.center_id)
        .bind(&name)
        .execute(&mut *tx)
        .await
        .map_err(taken("warehouse_taken"))?;
    member.did_to(&mut tx, Deed::WarehouseCreated, &name).await?;
    tx.commit().await?;
    Ok(Json(Warehouse { id, name, is_active: true }))
}

/// One that still has something, or the only one of its center, cannot be closed.
async fn change_warehouse(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(change): Json<WarehouseChange>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    let name = text::name(&change.name).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    // Goods must not arrive while it closes.
    db::lock_inventory(&mut tx, member.organization).await?;
    let center: Option<Uuid> =
        sqlx::query_scalar("select center_id from warehouse where id = $1").bind(id).fetch_optional(&mut *tx).await?;
    let center = center.ok_or(ApiError::NotFound)?;
    member.require_center(&mut tx, center).await?;
    if !change.is_active {
        let (is_full, is_last): (bool, bool) = sqlx::query_as(
            "select exists (select 1 from stock_now where warehouse_id = $1),
                    not exists (select 1 from warehouse where center_id = $2 and id <> $1 and is_active)",
        )
        .bind(id)
        .bind(center)
        .fetch_one(&mut *tx)
        .await?;
        if is_full {
            return Err(ApiError::Conflict("warehouse_not_empty"));
        }
        if is_last {
            return Err(ApiError::Conflict("last_warehouse"));
        }
    }
    sqlx::query("update warehouse set name = $2, is_active = $3 where id = $1")
        .bind(id)
        .bind(name)
        .bind(change.is_active)
        .execute(&mut *tx)
        .await
        .map_err(taken("warehouse_taken"))?;
    member.did_with(&mut tx, Deed::WarehouseChanged, "select name from warehouse where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

// What there is

#[derive(Deserialize)]
struct InCenter {
    center_id: Uuid,
}

pub type LotRow = (Uuid, String, Uuid, String, String, Option<String>, Option<Date>);

pub fn read_lot((id, code, supply_id, supply_name, u, maker_code, expires_on): LotRow) -> Result<Lot> {
    Ok(Lot { id, code, supply_id, supply_name, unit: unit(&u)?, maker_code, expires_on })
}

/// Of a center, or of the organization when several have it.
async fn today(conn: &mut PgConnection, center: Option<Uuid>) -> Result<Date> {
    let query = "select case when $1::uuid is null then app_today() else app_today($1) end";
    Ok(sqlx::query_scalar(query).bind(center).fetch_one(conn).await?)
}

async fn stock(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Stock>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    type Row = (Uuid, String, Uuid, String, String, Option<String>, Option<Date>, i64, Vec<Uuid>, Vec<i64>);
    let rows: Vec<Row> = sqlx::query_as(
        "select l.id, l.code, s.id, s.name, s.unit::text, l.maker_code, l.expires_on,
                coalesce(sum(n.quantity) filter (where n.person_id is not null), 0)::bigint,
                coalesce(array_agg(n.warehouse_id) filter (where n.warehouse_id is not null), '{}'),
                coalesce(array_agg(n.quantity) filter (where n.warehouse_id is not null), '{}')
         from stock_now n join supply_lot l on l.id = n.lot_id join supply s on s.id = l.supply_id
         where n.center_id = $1
         group by l.id, s.id order by l.expires_on nulls last, l.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let lots = rows
        .into_iter()
        .map(|(id, code, supply, name, u, maker, expires, carried, places, amounts)| {
            let here = amounts.iter().sum();
            let shelves = places.into_iter().zip(amounts).collect();
            Ok(StockLot { lot: read_lot((id, code, supply, name, u, maker, expires))?, here, carried, shelves })
        })
        .collect::<Result<_>>()?;
    let places: Vec<(Uuid, String, Uuid, String, bool)> = sqlx::query_as(
        "select c.id, c.name, w.id, w.name, w.is_active from center c join warehouse w on w.center_id = c.id
         where c.id = $1 or (c.is_active and w.is_active) order by c.name, c.id, w.created_at, w.name",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut warehouses = Vec::new();
    let mut destinations: Vec<Destination> = Vec::new();
    for (center, center_name, id, name, is_active) in places {
        let warehouse = Warehouse { id, name, is_active };
        if center == center_id {
            warehouses.push(warehouse);
        } else if let Some(known) = destinations.last_mut().filter(|d| d.id == center) {
            known.warehouses.push(warehouse);
        } else {
            destinations.push(Destination { id: center, name: center_name, warehouses: vec![warehouse] });
        }
    }
    Ok(Json(Stock {
        today: today(&mut tx, Some(center_id)).await?,
        supplies: all_supplies(&mut tx).await?,
        lots,
        warehouses,
        destinations,
    }))
}

async fn carried(
    State(app): State<App>,
    member: Member,
    Query(InCenter { center_id }): Query<InCenter>,
) -> Result<Json<Vec<Carrier>>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    type Row =
        (Uuid, String, Uuid, String, Uuid, String, String, Option<String>, Option<Date>, i64, i64, OffsetDateTime);
    let rows: Vec<Row> = sqlx::query_as(
        "select n.person_id, u.display_name, l.id, l.code, s.id, s.name, s.unit::text, l.maker_code, l.expires_on,
                n.quantity, coalesce(r.quantity, 0),
                (select max(happened_at) from stock_movement m
                 where m.lot_id = n.lot_id and m.to_center_id = n.center_id and m.to_person_id = n.person_id)
         from stock_now n join supply_lot l on l.id = n.lot_id join supply s on s.id = l.supply_id
              join membership p on p.id = n.person_id join app_user u on u.id = p.user_id
              left join reported_use r on r.lot_id = n.lot_id and r.person_id = n.person_id and r.center_id = n.center_id
         where n.center_id = $1 and n.person_id is not null
         order by u.display_name, n.person_id, s.name, l.code",
    )
    .bind(center_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut carriers: Vec<Carrier> = Vec::new();
    for (person_id, person_name, id, code, supply, name, u, maker, expires, quantity, reported, since) in rows {
        let lot = CarriedLot { lot: read_lot((id, code, supply, name, u, maker, expires))?, quantity, reported, since };
        match carriers.last_mut().filter(|c| c.person_id == person_id) {
            Some(carrier) => carrier.lots.push(lot),
            None => carriers.push(Carrier { person_id, person_name, lots: vec![lot] }),
        }
    }
    Ok(Json(carriers))
}

// Moving goods

/// A warehouse, or a person who carries goods of a center.
#[derive(Clone, Copy)]
struct Place {
    center: Uuid,
    holder: Keeper,
}

#[derive(Clone, Copy)]
enum Keeper {
    Warehouse(Uuid),
    Person(Uuid),
}

impl Place {
    fn person(self) -> Option<Uuid> {
        if let Keeper::Person(id) = self.holder { Some(id) } else { None }
    }

    fn warehouse(self) -> Option<Uuid> {
        if let Keeper::Warehouse(id) = self.holder { Some(id) } else { None }
    }
}

/// The warehouse that was chosen. Nobody has to choose when there is only one.
async fn shelf(conn: &mut PgConnection, center: Uuid, chosen: Option<Uuid>) -> Result<Place> {
    let active: Vec<Uuid> =
        sqlx::query_scalar("select id from warehouse where center_id = $1 and is_active and ($2 is null or id = $2)")
            .bind(center)
            .bind(chosen)
            .fetch_all(conn)
            .await?;
    match active[..] {
        [id] => Ok(Place { center, holder: Keeper::Warehouse(id) }),
        [] => Err(ApiError::Invalid("unknown_warehouse")),
        _ => Err(ApiError::Invalid("choose_warehouse")),
    }
}

struct Move {
    kind: MovementKind,
    lot: Uuid,
    quantity: i32,
    from: Option<Place>,
    to: Option<Place>,
    reverses: Option<Uuid>,
}

struct Mover<'a> {
    member: &'a Member,
    operation: Uuid,
    reason: Option<&'a str>,
}

impl Mover<'_> {
    /// Waits for its turn. Gives the folio when this operation was already saved.
    async fn start(&self, conn: &mut PgConnection) -> Result<Option<i32>> {
        db::lock_inventory(conn, self.member.organization).await?;
        self.folio(conn).await
    }

    async fn folio(&self, conn: &mut PgConnection) -> Result<Option<i32>> {
        Ok(sqlx::query_scalar("select folio from stock_movement where operation_id = $1 limit 1")
            .bind(self.operation)
            .fetch_optional(conn)
            .await?)
    }

    /// The first movement of an operation takes the next number, so numbers have no gaps.
    async fn number(&self, conn: &mut PgConnection) -> Result<i32> {
        if let Some(folio) = self.folio(conn).await? {
            return Ok(folio);
        }
        let next: i32 = sqlx::query_scalar(
            "update organization set next_folio = next_folio + 1 where organization_id = $1 returning next_folio",
        )
        .bind(self.member.organization)
        .fetch_one(&mut *conn)
        .await?;
        self.member.did_to(conn, Deed::GoodsMoved, &format!("F-{:06}", next - 1)).await?;
        Ok(next - 1)
    }

    async fn make(&self, conn: &mut PgConnection, step: Move) -> Result<()> {
        if !(1..=MAX_QUANTITY).contains(&step.quantity) {
            return Err(ApiError::Invalid("invalid_quantity"));
        }
        if let Some(from) = step.from
            && has(conn, step.lot, from).await? < i64::from(step.quantity)
        {
            return Err(ApiError::Conflict("not_enough"));
        }
        let folio = self.number(conn).await?;
        sqlx::query(
            "insert into stock_movement (id, organization_id, operation_id, kind, lot_id, quantity, from_center_id,
                                         from_person_id, to_center_id, to_person_id, reason, reverses_id, created_by, folio,
                                         from_warehouse_id, to_warehouse_id)
             values ($1, $2, $3, $4::movement_kind, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        )
        .bind(Uuid::now_v7())
        .bind(self.member.organization)
        .bind(self.operation)
        .bind(step.kind.as_str())
        .bind(step.lot)
        .bind(step.quantity)
        .bind(step.from.map(|p| p.center))
        .bind(step.from.and_then(Place::person))
        .bind(step.to.map(|p| p.center))
        .bind(step.to.and_then(Place::person))
        .bind(self.reason)
        .bind(step.reverses)
        .bind(self.member.membership)
        .bind(folio)
        .bind(step.from.and_then(Place::warehouse))
        .bind(step.to.and_then(Place::warehouse))
        .execute(conn)
        .await?;
        Ok(())
    }
}

async fn has(conn: &mut PgConnection, lot: Uuid, place: Place) -> Result<i64> {
    let quantity: Option<i64> = sqlx::query_scalar(
        "select quantity from stock_now where lot_id = $1 and center_id = $2 and person_id is not distinct from $3
           and warehouse_id is not distinct from $4",
    )
    .bind(lot)
    .bind(place.center)
    .bind(place.person())
    .bind(place.warehouse())
    .fetch_optional(conn)
    .await?;
    Ok(quantity.unwrap_or(0))
}

async fn enter(State(app): State<App>, member: Member, Json(new): Json<NewEntry>) -> Result<Json<Lot>> {
    member.require(KEEPERS)?;
    let maker_code = new.maker_code.as_deref().map(str::trim).filter(|code| !code.is_empty());
    if maker_code.is_some_and(|code| code.chars().count() > 40 || code.chars().any(char::is_control)) {
        return Err(ApiError::Invalid("invalid_maker_code"));
    }
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, new.center_id).await?;
    let mover = Mover { member: &member, operation: new.id, reason: None };
    if mover.start(&mut tx).await?.is_none() {
        let expires: Option<bool> = sqlx::query_scalar("select expires from supply where id = $1 and is_active")
            .bind(new.supply_id)
            .fetch_optional(&mut *tx)
            .await?;
        let expires = expires.ok_or(ApiError::Invalid("unknown_supply"))?;
        let expires_on = if expires {
            let date = new.expires_on.ok_or(ApiError::Invalid("missing_expiry"))?;
            if date < today(&mut tx, Some(new.center_id)).await? {
                return Err(ApiError::Invalid("already_expired"));
            }
            Some(date)
        } else {
            None
        };
        let next: i32 = sqlx::query_scalar(
            "update organization set next_lot = next_lot + 1 where organization_id = $1 returning next_lot",
        )
        .bind(member.organization)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "insert into supply_lot (id, organization_id, supply_id, code, maker_code, expires_on)
             values ($1, $2, $3, $4, $5, $6)",
        )
        .bind(new.id)
        .bind(member.organization)
        .bind(new.supply_id)
        .bind(format!("L-{:06}", next - 1))
        .bind(maker_code)
        .bind(expires_on)
        .execute(&mut *tx)
        .await
        .map_err(taken("id_taken"))?;
        let to = Some(shelf(&mut tx, new.center_id, new.warehouse_id).await?);
        let kind = MovementKind::Entry;
        mover.make(&mut tx, Move { kind, lot: new.id, quantity: new.quantity, from: None, to, reverses: None }).await?;
    }
    let row: Option<LotRow> = sqlx::query_as(
        "select l.id, l.code, s.id, s.name, s.unit::text, l.maker_code, l.expires_on
         from supply_lot l join supply s on s.id = l.supply_id where l.id = $1",
    )
    .bind(new.id)
    .fetch_optional(&mut *tx)
    .await?;
    let lot = read_lot(row.ok_or(ApiError::Conflict("id_taken"))?)?;
    tx.commit().await?;
    Ok(Json(lot))
}

async fn check_person(conn: &mut PgConnection, center: Uuid, person: Uuid) -> Result<()> {
    let works_here: bool = sqlx::query_scalar(
        "select exists (select 1 from membership m join membership_center mc on mc.membership_id = m.id
                        where m.id = $1 and mc.center_id = $2 and m.is_active and m.role = 'field')",
    )
    .bind(person)
    .bind(center)
    .fetch_one(conn)
    .await?;
    if works_here { Ok(()) } else { Err(ApiError::Invalid("unknown_person")) }
}

async fn operate(State(app): State<App>, member: Member, Json(operation): Json<Operation>) -> Result<Json<Saved>> {
    member.require(KEEPERS)?;
    let Operation { id, center_id, warehouse_id, action, items } = operation;
    if items.is_empty() || items.len() > MAX_ITEMS {
        return Err(ApiError::Invalid("invalid_quantity"));
    }
    let reason = match &action {
        Action::Lose { reason } | Action::Count { reason } => Some(text::reason(reason).map_err(ApiError::Invalid)?),
        _ => None,
    };
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, center_id).await?;
    let mover = Mover { member: &member, operation: id, reason: reason.as_deref() };
    if let Some(folio) = mover.start(&mut tx).await? {
        return Ok(Json(Saved { folio: Some(folio) }));
    }
    let here = shelf(&mut tx, center_id, warehouse_id).await?;
    let (kind, from, to) = match action {
        Action::Add => (MovementKind::Entry, None, Some(here)),
        Action::Transfer { to_center_id, to_warehouse_id } => {
            let exists: bool = sqlx::query_scalar("select exists (select 1 from center where id = $1 and is_active)")
                .bind(to_center_id)
                .fetch_one(&mut *tx)
                .await?;
            if !exists {
                return Err(ApiError::Invalid("unknown_center"));
            }
            let there = shelf(&mut tx, to_center_id, to_warehouse_id).await?;
            if there.warehouse() == here.warehouse() {
                return Err(ApiError::Invalid("same_warehouse"));
            }
            (MovementKind::Transfer, Some(here), Some(there))
        }
        Action::HandOut { person_id } => {
            check_person(&mut tx, center_id, person_id).await?;
            (MovementKind::HandOut, Some(here), Some(Place { center: center_id, holder: Keeper::Person(person_id) }))
        }
        Action::Use => (MovementKind::Use, Some(here), None),
        Action::Lose { .. } => (MovementKind::Loss, Some(here), None),
        Action::Count { .. } => (MovementKind::Count, None, None),
    };
    for item in items {
        let expired: Option<bool> =
            sqlx::query_scalar("select coalesce(expires_on < app_today($2), false) from supply_lot where id = $1")
                .bind(item.lot_id)
                .bind(center_id)
                .fetch_optional(&mut *tx)
                .await?;
        let expired = expired.ok_or(ApiError::NotFound)?;
        if expired && !matches!(kind, MovementKind::Loss | MovementKind::Count) {
            return Err(ApiError::Conflict("lot_expired"));
        }
        let mut step = Move { kind, lot: item.lot_id, quantity: item.quantity, from, to, reverses: None };
        if kind == MovementKind::Count {
            if !(0..=MAX_QUANTITY).contains(&item.quantity) {
                return Err(ApiError::Invalid("invalid_quantity"));
            }
            let difference = i64::from(item.quantity) - has(&mut tx, item.lot_id, here).await?;
            step.quantity = i32::try_from(difference.abs()).map_err(|_| ApiError::Invalid("invalid_quantity"))?;
            match difference {
                0 => continue,
                1.. => step.to = Some(here),
                _ => step.from = Some(here),
            }
        }
        mover.make(&mut tx, step).await?;
    }
    let folio = mover.folio(&mut tx).await?;
    tx.commit().await?;
    if let Some(folio) = folio {
        app.tell_signer(member.organization, Paper::Voucher, folio);
    }
    Ok(Json(Saved { folio }))
}

async fn close(State(app): State<App>, member: Member, Json(closing): Json<Closing>) -> Result<Json<Saved>> {
    member.require(KEEPERS)?;
    let steps: Vec<_> = closing
        .lines
        .iter()
        .flat_map(|line| {
            [
                (MovementKind::GiveBack, line.lot_id, line.returned),
                (MovementKind::Use, line.lot_id, line.used),
                (MovementKind::Loss, line.lot_id, line.lost),
            ]
        })
        .filter(|(_, _, quantity)| *quantity != 0)
        .collect();
    if steps.is_empty() || closing.lines.len() > MAX_ITEMS {
        return Err(ApiError::Invalid("invalid_quantity"));
    }
    let reason = if closing.lines.iter().any(|line| line.lost != 0) {
        Some(text::reason(closing.reason.as_deref().unwrap_or_default()).map_err(ApiError::Invalid)?)
    } else {
        None
    };
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, closing.center_id).await?;
    let from = Some(Place { center: closing.center_id, holder: Keeper::Person(closing.person_id) });
    let explained = Mover { member: &member, operation: closing.id, reason: reason.as_deref() };
    if let Some(folio) = explained.start(&mut tx).await? {
        return Ok(Json(Saved { folio: Some(folio) }));
    }
    // Only what comes back needs a place.
    let back = if steps.iter().any(|(kind, ..)| *kind == MovementKind::GiveBack) {
        Some(shelf(&mut tx, closing.center_id, closing.warehouse_id).await?)
    } else {
        None
    };
    let plain = Mover { reason: None, ..explained };
    let explained_lots: Vec<Uuid> = steps.iter().map(|(_, lot, _)| *lot).collect();
    for (kind, lot, quantity) in steps {
        let to = back.filter(|_| kind == MovementKind::GiveBack);
        let mover = if kind == MovementKind::Loss { &explained } else { &plain };
        mover.make(&mut tx, Move { kind, lot, quantity, from, to, reverses: None }).await?;
    }
    // What the visits said they used is now explained.
    let said: Vec<(Uuid, i32)> = sqlx::query_as(
        "update visit_supply x set operation_id = $1 from visit v
         where v.id = x.visit_id and x.operation_id is null and v.voided_at is null
           and v.membership_id = $2 and v.center_id = $3 and x.lot_id = any($4)
         returning x.lot_id, x.quantity",
    )
    .bind(closing.id)
    .bind(closing.person_id)
    .bind(closing.center_id)
    .bind(&explained_lots)
    .fetch_all(&mut *tx)
    .await?;
    // A visit that arrived after the page was open is not explained by it.
    let changed = closing.lines.iter().filter(|line| explained_lots.contains(&line.lot_id)).any(|line| {
        let now: i64 =
            said.iter().filter(|(lot, _)| *lot == line.lot_id).map(|(_, quantity)| i64::from(*quantity)).sum();
        line.reported.is_some_and(|shown| shown != now)
    });
    if changed {
        return Err(ApiError::Conflict("changed_meanwhile"));
    }
    let folio = explained.folio(&mut tx).await?;
    tx.commit().await?;
    if let Some(folio) = folio {
        app.tell_signer(member.organization, Paper::Voucher, folio);
    }
    Ok(Json(Saved { folio }))
}

/// Sends the goods back the way they came. The mistake and its correction both stay.
async fn reverse(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let mover = Mover { member: &member, operation: Uuid::now_v7(), reason: Some(&reason) };
    mover.start(&mut tx).await?;
    type Row = (Uuid, i32, Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>, bool);
    let row: Option<Row> = sqlx::query_as(
        "select lot_id, quantity, from_center_id, from_person_id, from_warehouse_id, to_center_id, to_person_id,
                to_warehouse_id,
                kind = 'reversal' or exists (select 1 from stock_movement r where r.reverses_id = m.id)
         from stock_movement m where id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (lot, quantity, from_center, from_person, from_shelf, to_center, to_person, to_shelf, is_done) =
        row.ok_or(ApiError::NotFound)?;
    for center in [from_center, to_center].into_iter().flatten() {
        member.require_center(&mut tx, center).await?;
    }
    if is_done {
        return Err(ApiError::Conflict("already_reversed"));
    }
    if let Some(id) = from_shelf {
        let is_open: bool =
            sqlx::query_scalar("select is_active from warehouse where id = $1").bind(id).fetch_one(&mut *tx).await?;
        if !is_open {
            return Err(ApiError::Conflict("warehouse_closed"));
        }
    }
    let place = |center: Option<Uuid>, person: Option<Uuid>, shelf: Option<Uuid>| {
        let holder = person.map(Keeper::Person).or(shelf.map(Keeper::Warehouse))?;
        Some(Place { center: center?, holder })
    };
    let step = Move {
        kind: MovementKind::Reversal,
        lot,
        quantity,
        from: place(to_center, to_person, to_shelf),
        to: place(from_center, from_person, from_shelf),
        reverses: Some(id),
    };
    mover.make(&mut tx, step).await?;
    // The visits still used it, so the next closing has to explain it.
    sqlx::query(
        "update visit_supply x set operation_id = null from stock_movement m
         where m.id = $1 and x.operation_id = m.operation_id and x.lot_id = m.lot_id
           and (m.kind = 'use' or not exists (
                select 1 from stock_movement o
                where o.organization_id = m.organization_id and o.operation_id = m.operation_id and o.lot_id = m.lot_id
                  and not exists (select 1 from stock_movement r where r.reverses_id = o.id)))",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(()))
}

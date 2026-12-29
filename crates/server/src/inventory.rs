//! Supplies. Quantities are the sum of movements, and movements are only added.

use aedes_domain::{
    access::Role,
    inventory::{
        Action, CarriedLot, Carrier, Closing, Destination, Held, Holder, Lot, LotDetail, MAX_ITEMS, MAX_MOVEMENTS,
        MAX_QUANTITY, Movement, MovementKind, Movements, NewEntry, NewSupply, NewWarehouse, Operation, Saved,
        ShelfChange, Stock, StockLot, Supply, SupplyChange, Unit, Warehouse, WarehouseChange,
    },
    region::Language,
    results::Reason,
    text,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::header,
    response::IntoResponse,
    routing::{get, post, put},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    error::{ApiError, Result, taken},
    results::plain,
};

/// Rows in one file.
const MAX_EXPORT: usize = 50_000;

const KEEPERS: &[Role] = &[Role::Supervisor, Role::Admin];

pub fn routes() -> Router<App> {
    Router::new()
        .route("/inventory/supplies", get(supplies).post(create_supply))
        .route("/inventory/supplies/{id}", put(change_supply))
        .route("/inventory/warehouses", post(create_warehouse))
        .route("/inventory/warehouses/{id}", put(change_warehouse))
        .route("/inventory/stock", get(stock))
        .route("/inventory/carried", get(carried))
        .route("/inventory/lots/{code}", get(lot))
        .route("/inventory/movements", get(movements))
        .route("/inventory/movements.csv", get(download))
        .route("/inventory/vouchers/{folio}", get(voucher))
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
    db::audit(&mut tx, Some(member.organization), member.user, "supply_created").await?;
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
    db::audit(&mut tx, Some(member.organization), member.user, "supply_changed").await?;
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
    db::audit(&mut tx, Some(member.organization), member.user, "warehouse_created").await?;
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
    db::audit(&mut tx, Some(member.organization), member.user, "warehouse_changed").await?;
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

// What happened

#[derive(sqlx::FromRow)]
struct MovementRow {
    id: Uuid,
    folio: i32,
    happened_at: OffsetDateTime,
    kind: String,
    lot_code: String,
    supply_name: String,
    unit: String,
    quantity: i32,
    from_center: Option<String>,
    from_person: Option<String>,
    from_warehouse: Option<String>,
    to_center: Option<String>,
    to_person: Option<String>,
    to_warehouse: Option<String>,
    made_by: String,
    reason: Option<String>,
    is_reversed: bool,
    change: Option<i64>,
    balance: Option<i64>,
}

/// Only movements of centers within reach: `$1` covers every center, `$2` is the membership.
macro_rules! select_movements {
    ($rest:literal) => {
        select_movements!("(select null::uuid as id, null::bigint as change, null::bigint as balance)", $rest)
    };
    ($shelf:literal, $rest:literal) => {
        concat!(
            "select m.id, m.folio, m.happened_at, m.kind::text, l.code as lot_code, s.name as supply_name,
                    s.unit::text, m.quantity, cf.name as from_center, uf.display_name as from_person,
                    ct.name as to_center, ut.display_name as to_person,
                    several_warehouse(m.from_warehouse_id) as from_warehouse,
                    several_warehouse(m.to_warehouse_id) as to_warehouse, u.display_name as made_by, m.reason,
                    exists (select 1 from stock_movement r where r.reverses_id = m.id) as is_reversed,
                    shelf.change, shelf.balance
             from stock_movement m left join ",
            $shelf,
            " shelf on shelf.id = m.id
             join supply_lot l on l.id = m.lot_id join supply s on s.id = l.supply_id
             left join center cf on cf.id = m.from_center_id left join center ct on ct.id = m.to_center_id
             left join membership pf on pf.id = m.from_person_id left join app_user uf on uf.id = pf.user_id
             left join membership pt on pt.id = m.to_person_id left join app_user ut on ut.id = pt.user_id
             join membership p on p.id = m.created_by join app_user u on u.id = p.user_id
             where ($1 or exists (select 1 from membership_center mc where mc.membership_id = $2
                                  and mc.center_id in (m.from_center_id, m.to_center_id))) ",
            $rest
        )
    };
}

fn read_movement(row: MovementRow) -> Result<Movement> {
    let holder = |center: Option<String>, person_name, warehouse_name| {
        center.map(|center_name| Holder { center_name, person_name, warehouse_name })
    };
    Ok(Movement {
        id: row.id,
        folio: row.folio,
        at: row.happened_at,
        kind: MovementKind::parse(&row.kind).ok_or(ApiError::Internal("unknown movement"))?,
        lot_code: row.lot_code,
        supply_name: row.supply_name,
        unit: unit(&row.unit)?,
        quantity: row.quantity,
        from: holder(row.from_center, row.from_person, row.from_warehouse),
        to: holder(row.to_center, row.to_person, row.to_warehouse),
        made_by: row.made_by,
        reason: row.reason,
        is_reversed: row.is_reversed,
        shelf: row.change.zip(row.balance).map(|(change, balance)| ShelfChange { change, balance }),
    })
}

#[derive(Deserialize)]
struct Period {
    center_id: Uuid,
    from: Date,
    to: Date,
    kind: Option<MovementKind>,
    supply_id: Option<Uuid>,
    warehouse_id: Option<Uuid>,
    /// Of the words in the file.
    #[serde(default)]
    language: Language,
}

async fn movements(State(app): State<App>, member: Member, Query(period): Query<Period>) -> Result<Json<Movements>> {
    let mut movements = in_period(&app, &member, &period, MAX_MOVEMENTS + 1).await?;
    let has_more = movements.len() > MAX_MOVEMENTS;
    movements.truncate(MAX_MOVEMENTS);
    Ok(Json(Movements { movements, has_more }))
}

async fn in_period(app: &App, member: &Member, period: &Period, limit: usize) -> Result<Vec<Movement>> {
    member.require(KEEPERS)?;
    if period.to < period.from || period.to - period.from > Duration::days(366) {
        return Err(ApiError::Invalid("invalid_period"));
    }
    let mut tx = member.begin(app).await?;
    member.require_center(&mut tx, period.center_id).await?;
    let rows: Vec<MovementRow> = sqlx::query_as(select_movements!(
        // The balance needs everything that ever moved here, not only the period.
        "(select id, change,
                 (sum(change) over (partition by supply_id order by happened_at, id))::bigint as balance
          from (select a.id, b.supply_id, a.happened_at,
                       (case when a.to_center_id = $3 and a.to_person_id is null
                                  and ($9::uuid is null or a.to_warehouse_id = $9) then a.quantity else 0 end
                        - case when a.from_center_id = $3 and a.from_person_id is null
                                    and ($9::uuid is null or a.from_warehouse_id = $9) then a.quantity else 0 end
                       )::bigint as change
                from stock_movement a join supply_lot b on b.id = a.lot_id
                where $3 in (a.from_center_id, a.to_center_id) and ($8::uuid is null or b.supply_id = $8)) moved)",
        "and $3 in (m.from_center_id, m.to_center_id) and ($6::text is null or m.kind::text = $6)
         and ($8::uuid is null or l.supply_id = $8)
         and ($9::uuid is null or $9 in (m.from_warehouse_id, m.to_warehouse_id))
         and m.happened_at >= $4::date::timestamp at time zone
             (select time_zone from center_calendar where center_id = $3)
         and m.happened_at < ($5::date + 1)::timestamp at time zone
             (select time_zone from center_calendar where center_id = $3)
         order by m.happened_at desc, m.id desc limit $7"
    ))
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .bind(period.center_id)
    .bind(period.from)
    .bind(period.to)
    .bind(period.kind.map(MovementKind::as_str))
    .bind(limit as i64)
    .bind(period.supply_id)
    .bind(period.warehouse_id)
    .fetch_all(&mut *tx)
    .await?;
    rows.into_iter().map(read_movement).collect()
}

fn kind_name(kind: MovementKind, language: Language) -> &'static str {
    let say = |es, en| language.pick(es, en);
    match kind {
        MovementKind::Entry => say("Entrada", "Entry"),
        MovementKind::Transfer => say("Traslado", "Transfer"),
        MovementKind::HandOut => say("Entrega", "Handover"),
        MovementKind::GiveBack => say("Devolución", "Return"),
        MovementKind::Use => say("Uso", "Use"),
        MovementKind::Loss => say("Pérdida", "Loss"),
        MovementKind::Count => say("Ajuste por conteo", "Count adjustment"),
        MovementKind::Reversal => say("Corrección", "Correction"),
    }
}

async fn download(State(app): State<App>, member: Member, Query(period): Query<Period>) -> Result<impl IntoResponse> {
    let say = |es, en| period.language.pick(es, en);
    let movements = in_period(&app, &member, &period, MAX_EXPORT).await?;
    let mut tx = member.begin(&app).await?;
    let zone: Vec<String> = sqlx::query_scalar(
        "select to_char(at at time zone (select time_zone from center_calendar where center_id = $2), 'YYYY-MM-DD HH24:MI')
         from unnest($1::timestamptz[]) with ordinality as t (at, place) order by place",
    )
    .bind(movements.iter().map(|m| m.at).collect::<Vec<_>>())
    .bind(period.center_id)
    .fetch_all(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "movements_downloaded").await?;
    tx.commit().await?;
    // The mark at the start tells Excel that accents are UTF-8.
    let mut file = csv::Writer::from_writer("\u{feff}".as_bytes().to_vec());
    let titles = [
        say("Folio", "Number"),
        say("Fecha", "Date"),
        say("Movimiento", "Movement"),
        say("Insumo", "Supply"),
        say("Lote", "Lot"),
        say("Cantidad", "Quantity"),
        say("De", "From"),
        say("Para", "To"),
        say("Cambio en el centro", "Change at the center"),
        say("Queda en el centro", "Left at the center"),
        say("Registró", "Recorded by"),
        say("Motivo", "Reason"),
        say("Deshecho", "Undone"),
    ];
    file.write_record(titles).map_err(|_| ApiError::Internal("csv"))?;
    let place = |holder: Option<Holder>| plain(holder.map(|h| h.name()).unwrap_or_default());
    for (m, at) in movements.into_iter().zip(zone) {
        file.write_record([
            m.folio.to_string(),
            at,
            kind_name(m.kind, period.language).to_owned(),
            plain(m.supply_name),
            m.lot_code,
            m.quantity.to_string(),
            place(m.from),
            place(m.to),
            m.shelf.map(|s| s.change.to_string()).unwrap_or_default(),
            m.shelf.map(|s| s.balance.to_string()).unwrap_or_default(),
            plain(m.made_by),
            plain(m.reason.unwrap_or_default()),
            if m.is_reversed { say("Sí", "Yes").to_owned() } else { String::new() },
        ])
        .map_err(|_| ApiError::Internal("csv"))?;
    }
    let file = file.into_inner().map_err(|_| ApiError::Internal("csv"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                say("attachment; filename=\"movimientos.csv\"", "attachment; filename=\"movements.csv\""),
            ),
        ],
        file,
    ))
}

/// Everything done in one operation, to read or print.
async fn voucher(State(app): State<App>, member: Member, Path(folio): Path<i32>) -> Result<Json<Vec<Movement>>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    let rows: Vec<MovementRow> = sqlx::query_as(select_movements!("and m.folio = $3 order by m.happened_at, m.id"))
        .bind(member.role.covers_every_center())
        .bind(member.membership)
        .bind(folio)
        .fetch_all(&mut *tx)
        .await?;
    if rows.is_empty() {
        return Err(ApiError::NotFound);
    }
    Ok(Json(rows.into_iter().map(read_movement).collect::<Result<_>>()?))
}

async fn lot(State(app): State<App>, member: Member, Path(code): Path<String>) -> Result<Json<LotDetail>> {
    member.require(KEEPERS)?;
    let code = text::code(&code).map_err(|_| ApiError::NotFound)?;
    let mut tx = member.begin(&app).await?;
    let row: Option<LotRow> = sqlx::query_as(
        "select l.id, l.code, s.id, s.name, s.unit::text, l.maker_code, l.expires_on
         from supply_lot l join supply s on s.id = l.supply_id where l.code = $1",
    )
    .bind(code)
    .fetch_optional(&mut *tx)
    .await?;
    let lot = read_lot(row.ok_or(ApiError::NotFound)?)?;
    let rows: Vec<MovementRow> =
        sqlx::query_as(select_movements!("and m.lot_id = $3 order by m.happened_at desc, m.id desc limit $4"))
            .bind(member.role.covers_every_center())
            .bind(member.membership)
            .bind(lot.id)
            .bind(MAX_MOVEMENTS as i64)
            .fetch_all(&mut *tx)
            .await?;
    // It never was in a center of this person.
    if rows.is_empty() {
        return Err(ApiError::NotFound);
    }
    type HeldRow = (Uuid, String, Option<String>, Option<String>, i64);
    let held: Vec<HeldRow> = sqlx::query_as(
        "select c.id, c.name, u.display_name, several_warehouse(n.warehouse_id), n.quantity
         from stock_now n join center c on c.id = n.center_id
              left join membership p on p.id = n.person_id left join app_user u on u.id = p.user_id
         where n.lot_id = $1
           and ($2 or exists (select 1 from membership_center mc where mc.center_id = c.id and mc.membership_id = $3))
         order by c.name, u.display_name nulls first, 4",
    )
    .bind(lot.id)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(&mut *tx)
    .await?;
    let held = held.into_iter().map(|(center_id, center_name, person_name, warehouse_name, quantity)| Held {
        center_id,
        holder: Holder { center_name, person_name, warehouse_name },
        quantity,
    });
    Ok(Json(LotDetail {
        today: today(&mut tx, None).await?,
        lot,
        held: held.collect(),
        movements: rows.into_iter().map(read_movement).collect::<Result<_>>()?,
    }))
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
        .fetch_one(conn)
        .await?;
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
    let used: Vec<Uuid> = steps.iter().map(|(_, lot, _)| *lot).collect();
    for (kind, lot, quantity) in steps {
        let to = back.filter(|_| kind == MovementKind::GiveBack);
        let mover = if kind == MovementKind::Loss { &explained } else { &plain };
        mover.make(&mut tx, Move { kind, lot, quantity, from, to, reverses: None }).await?;
    }
    // What the visits said they used is now explained.
    sqlx::query(
        "update visit_supply x set operation_id = $1 from visit v
         where v.id = x.visit_id and x.operation_id is null and v.voided_at is null
           and v.membership_id = $2 and v.center_id = $3 and x.lot_id = any($4)",
    )
    .bind(closing.id)
    .bind(closing.person_id)
    .bind(closing.center_id)
    .bind(used)
    .execute(&mut *tx)
    .await?;
    let folio = explained.folio(&mut tx).await?;
    tx.commit().await?;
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
         where m.id = $1 and m.kind = 'use' and x.operation_id = m.operation_id and x.lot_id = m.lot_id",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(()))
}

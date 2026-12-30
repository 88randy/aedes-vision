//! What happened to the goods: on screen, as a file, and by paper or lot.

use aedes_domain::{
    deeds::Deed,
    filters::Page,
    inventory::{Held, Holder, LotDetail, MAX_MOVEMENTS, Movement, MovementKind, ShelfChange},
    region::Language,
    text,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    response::Response,
};
use serde::Deserialize;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use super::{KEEPERS, LotRow, read_lot, today, unit};
use crate::{
    App,
    auth::Member,
    error::{ApiError, Result},
    sheet::{ENOUGH, hours, plain, sheet},
};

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
pub struct Search {
    center_id: Uuid,
    from: Option<Date>,
    to: Option<Date>,
    text: Option<String>,
    /// Who made it, took it or gave it back.
    person: Option<Uuid>,
    after: Option<Uuid>,
    kind: Option<MovementKind>,
    supply_id: Option<Uuid>,
    warehouse_id: Option<Uuid>,
    /// Of the words in the file.
    #[serde(default)]
    language: Language,
}

pub async fn movements(
    State(app): State<App>,
    member: Member,
    Query(search): Query<Search>,
) -> Result<Json<Page<Movement>>> {
    let movements = found(&app, &member, &search, Page::<Movement>::SIZE + 1).await?;
    Ok(Json(Page::of(movements, |movement| movement.id)))
}

async fn found(app: &App, member: &Member, search: &Search, limit: usize) -> Result<Vec<Movement>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let rows: Vec<MovementRow> = sqlx::query_as(select_movements!(
        // The balance needs everything that ever moved here, not only the search.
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
         and ($4::date is null or m.happened_at >= $4::date::timestamp at time zone
             (select time_zone from center_calendar where center_id = $3))
         and ($5::date is null or m.happened_at < ($5::date + 1)::timestamp at time zone
             (select time_zone from center_calendar where center_id = $3))
         and is_found($10, 'F-' || lpad(m.folio::text, 6, '0'), l.code, s.name, uf.display_name, ut.display_name, u.display_name, m.reason)
         and ($11::uuid is null or $11 in (m.from_person_id, m.to_person_id, m.created_by))
         and ($12::uuid is null
              or (m.happened_at, m.id) < (select a.happened_at, a.id from stock_movement a where a.id = $12))
         order by m.happened_at desc, m.id desc limit $7"
    ))
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .bind(search.center_id)
    .bind(search.from)
    .bind(search.to)
    .bind(search.kind.map(MovementKind::as_str))
    .bind(limit as i64)
    .bind(search.supply_id)
    .bind(search.warehouse_id)
    .bind(&search.text)
    .bind(search.person)
    .bind(search.after)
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

pub async fn download(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Response> {
    let say = |es, en| search.language.pick(es, en);
    let movements = found(&app, &member, &search, ENOUGH).await?;
    let mut tx = member.begin(&app).await?;
    let times = hours(&mut tx, search.center_id, movements.iter().map(|m| Some(m.at)).collect()).await?;
    member
        .did_with(&mut tx, Deed::MovementsDownloaded, "select name from center where id = $1", search.center_id)
        .await?;
    tx.commit().await?;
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
    let place = |holder: Option<Holder>| plain(holder.map(|h| h.name()).unwrap_or_default());
    let rows = movements.into_iter().zip(times).map(|(m, at)| {
        vec![
            m.folio.to_string(),
            at,
            kind_name(m.kind, search.language).to_owned(),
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
        ]
    });
    sheet(say("movimientos", "movements"), &titles, rows)
}

/// Everything done in one operation, to read or print.
pub async fn voucher(State(app): State<App>, member: Member, Path(folio): Path<i32>) -> Result<Json<Vec<Movement>>> {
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

pub async fn lot(State(app): State<App>, member: Member, Path(code): Path<String>) -> Result<Json<LotDetail>> {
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

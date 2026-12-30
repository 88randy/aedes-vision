//! Signatures on vouchers and papers of motorcycles, made on a screen or on the phone of the person.

use aedes_domain::{
    access::Role,
    inventory::{MovementKind, Unit},
    signatures::{
        Drawing, FieldPaper, NewSignature, Paper, PaperContent, PaperLine, Side, Signature, SignatureRecord, Signer,
        Unsigned, UnsignedList,
    },
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    devices::FieldDevice,
    error::{ApiError, Result, taken},
};

const KEEPERS: &[Role] = &[Role::Supervisor, Role::Admin];
/// More than what someone leaves without signing in a month.
const MAX_FIELD_PAPERS: i64 = 30;
const MAX_UNSIGNED: i64 = 200;

pub fn routes() -> Router<App> {
    Router::new().route("/signatures/{paper}/{folio}", get(signers).post(sign)).route("/unsigned", get(unsigned))
}

#[derive(sqlx::FromRow)]
struct Found {
    made_by: Uuid,
    maker: String,
    awaited_side: Option<String>,
    awaited_id: Option<Uuid>,
    awaited: Option<String>,
    center_id: Uuid,
    origin_id: Uuid,
}

impl Found {
    fn awaited_side(&self) -> Result<Option<Side>> {
        self.awaited_side.as_deref().map(side).transpose()
    }

    /// The side of who made it.
    fn maker_side(&self) -> Result<Side> {
        Ok(match self.awaited_side()? {
            Some(Side::Receives) => Side::Gives,
            Some(_) => Side::Receives,
            None => Side::Records,
        })
    }
}

pub fn side(value: &str) -> Result<Side> {
    Side::parse(value).ok_or(ApiError::Internal("unknown side"))
}

fn written(drawing: &Drawing) -> Result<String> {
    serde_json::to_string(drawing).map_err(|_| ApiError::Internal("unwritable signature"))
}

async fn find(conn: &mut PgConnection, paper: Paper, folio: i32) -> Result<Found> {
    sqlx::query_as(
        "select p.made_by, maker.name as maker, p.awaited_side::text, p.awaited_id, other.name as awaited, p.center_id,
                p.origin_id
         from paper p join person maker on maker.id = p.made_by left join person other on other.id = p.awaited_id
         where p.kind = $1::signed_paper and p.folio = $2 limit 1",
    )
    .bind(paper.as_str())
    .bind(folio)
    .fetch_optional(conn)
    .await?
    .ok_or(ApiError::NotFound)
}

/// Like `require_center`, for something that can be missing.
async fn reaches(conn: &mut PgConnection, member: &Member, center: Uuid) -> Result<bool> {
    match member.require_center(conn, center).await {
        Ok(()) => Ok(true),
        Err(ApiError::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}

async fn read(conn: &mut PgConnection, member: &Member, paper: Paper, folio: i32) -> Result<(Found, Vec<Signer>)> {
    let found = find(conn, paper, folio).await?;
    let at_center = reaches(conn, member, found.center_id).await?;
    if !at_center && !reaches(conn, member, found.origin_id).await? {
        return Err(ApiError::NotFound);
    }
    type Row = (String, String, OffsetDateTime, Option<String>, String);
    let rows: Vec<Row> = sqlx::query_as(
        "select s.side::text, who.name, s.signed_at,
                case when s.captured_by <> s.membership_id then keeper.name end, s.drawing::text
         from signature s join person who on who.id = s.membership_id left join person keeper on keeper.id = s.captured_by
         where s.paper = $1::signed_paper and s.folio = $2",
    )
    .bind(paper.as_str())
    .bind(folio)
    .fetch_all(conn)
    .await?;
    let mut signatures = Vec::new();
    for (of, by, at, in_front_of, drawing) in rows {
        let drawing = serde_json::from_str(&drawing).map_err(|_| ApiError::Internal("unreadable signature"))?;
        signatures.push((side(&of)?, Signature { by, at, in_front_of, drawing }));
    }
    let mut signer = |side: Side, name: Option<String>, is_awaited, may| {
        let signature = signatures.iter().position(|(of, _)| *of == side).map(|i| signatures.swap_remove(i).1);
        Signer { side, name, is_awaited, can_sign: may && signature.is_none(), signature }
    };
    let maker = signer(found.maker_side()?, Some(found.maker.clone()), false, found.made_by == member.membership);
    let mut signers = vec![maker];
    if let Some(side) = found.awaited_side()? {
        signers.push(signer(side, found.awaited.clone(), true, at_center));
    }
    // On paper, who gives goes first.
    signers.sort_by_key(|s| s.side != Side::Gives);
    Ok((found, signers))
}

fn paper(name: &str) -> Result<Paper> {
    Paper::parse(name).ok_or(ApiError::NotFound)
}

async fn signers(
    State(app): State<App>,
    member: Member,
    Path((name, folio)): Path<(String, i32)>,
) -> Result<Json<Vec<Signer>>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    Ok(Json(read(&mut tx, &member, paper(&name)?, folio).await?.1))
}

/// Who made the paper signs with their own session. The other person signs on the same screen, in front of them.
async fn sign(
    State(app): State<App>,
    member: Member,
    Path((name, folio)): Path<(String, i32)>,
    Json(new): Json<NewSignature>,
) -> Result<Json<()>> {
    member.require(KEEPERS)?;
    new.drawing.check().map_err(ApiError::Invalid)?;
    let paper = paper(&name)?;
    let mut tx = member.begin(&app).await?;
    let (found, signers) = read(&mut tx, &member, paper, folio).await?;
    let signer = signers.into_iter().find(|s| s.side == new.side).ok_or(ApiError::NotFound)?;
    if signer.signature.is_some() {
        return Err(ApiError::Conflict("already_signed"));
    }
    if !signer.can_sign {
        return Err(ApiError::Forbidden);
    }
    let person = if signer.is_awaited { found.awaited_id.unwrap_or(member.membership) } else { found.made_by };
    sqlx::query(
        "insert into signature (id, organization_id, paper, folio, side, membership_id, drawing, signed_at, captured_by)
         values ($1, $2, $3::signed_paper, $4, $5::signature_side, $6, $7::jsonb, now(), $8)",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(paper.as_str())
    .bind(folio)
    .bind(new.side.as_str())
    .bind(person)
    .bind(written(&new.drawing)?)
    .bind(member.membership)
    .execute(&mut *tx)
    .await
    .map_err(taken("already_signed"))?;
    tx.commit().await?;
    Ok(Json(()))
}

#[derive(sqlx::FromRow)]
struct UnsignedRow {
    kind: String,
    folio: i32,
    at: OffsetDateTime,
    side: String,
    person_name: Option<String>,
    total: i64,
}

#[derive(Deserialize)]
struct Awaiting {
    center_id: Uuid,
    /// Papers of motorcycles or vouchers of supplies.
    motorcycles: bool,
    /// A folio or a name.
    text: Option<String>,
}

async fn unsigned(
    State(app): State<App>,
    member: Member,
    Query(search): Query<Awaiting>,
) -> Result<Json<UnsignedList>> {
    member.require(KEEPERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let rows: Vec<UnsignedRow> = sqlx::query_as(
        "select p.kind::text, p.folio, p.at, p.awaited_side::text as side, who.name as person_name, count(*) over () as total
         from unsigned_paper p left join person who on who.id = p.awaited_id
         where p.center_id = $1 and (p.kind <> 'voucher') = $2 and is_found($3, p.folio::text, who.name)
         order by p.at desc, p.folio desc limit $4",
    )
    .bind(search.center_id)
    .bind(search.motorcycles)
    .bind(&search.text)
    .bind(MAX_UNSIGNED)
    .fetch_all(&mut *tx)
    .await?;
    let total = rows.first().map_or(0, |row| row.total);
    let read = |row: UnsignedRow| {
        Ok(Unsigned {
            paper: known(&row.kind)?,
            folio: row.folio,
            at: row.at,
            side: side(&row.side)?,
            person_name: row.person_name,
        })
    };
    Ok(Json(UnsignedList { total, rows: rows.into_iter().map(read).collect::<Result<_>>()? }))
}

pub fn known(name: &str) -> Result<Paper> {
    Paper::parse(name).ok_or(ApiError::Internal("unknown paper"))
}

/// What a phone needs to show before its person signs.
pub async fn awaited_from(conn: &mut PgConnection, person: Uuid) -> Result<Vec<FieldPaper>> {
    let rows: Vec<(String, i32, OffsetDateTime, String, String)> = sqlx::query_as(
        "select p.kind::text, p.folio, p.at, p.awaited_side::text, maker.name
         from unsigned_paper p join person maker on maker.id = p.made_by
         where p.awaited_id = $1
           and (p.kind <> 'voucher' or p.folio = any(array(
                select folio from stock_movement
                where $1 in (to_person_id, from_person_id) and happened_at > now() - interval '31 days')))
         order by p.at desc, p.folio desc limit $2",
    )
    .bind(person)
    .bind(MAX_FIELD_PAPERS)
    .fetch_all(&mut *conn)
    .await?;
    let mut papers = Vec::new();
    for (kind, folio, at, of, other_name) in rows {
        let content = match known(&kind)? {
            Paper::Voucher => PaperContent::Voucher { lines: lines(conn, folio).await? },
            Paper::Loan => loan(conn, folio, false).await?,
            Paper::Return => loan(conn, folio, true).await?,
        };
        papers.push(FieldPaper { folio, at, side: side(&of)?, other_name, content });
    }
    Ok(papers)
}

async fn lines(conn: &mut PgConnection, folio: i32) -> Result<Vec<PaperLine>> {
    let rows: Vec<(String, String, String, i32, String)> = sqlx::query_as(
        "select m.kind::text, s.name, l.code, m.quantity, s.unit::text
         from stock_movement m join supply_lot l on l.id = m.lot_id join supply s on s.id = l.supply_id
         where m.folio = $1 and not exists (select 1 from stock_movement r where r.reverses_id = m.id) order by m.id",
    )
    .bind(folio)
    .fetch_all(conn)
    .await?;
    let read = |(kind, supply_name, lot_code, quantity, unit): (String, String, String, i32, String)| {
        Ok(PaperLine {
            kind: MovementKind::parse(&kind).ok_or(ApiError::Internal("unknown movement"))?,
            supply_name,
            lot_code,
            quantity,
            unit: Unit::parse(&unit).ok_or(ApiError::Internal("unknown unit"))?,
        })
    };
    rows.into_iter().map(read).collect()
}

async fn loan(conn: &mut PgConnection, folio: i32, is_back: bool) -> Result<PaperContent> {
    let (motorcycle, odometer, note, terms): (String, i32, Option<String>, String) = sqlx::query_as(
        "select m.name || ', ' || m.plate, case when $2 then l.returned_odometer else l.given_odometer end,
                case when $2 then l.returned_note else l.given_note end, l.terms
         from motorcycle_loan l join motorcycle m on m.id = l.motorcycle_id where l.folio = $1",
    )
    .bind(folio)
    .bind(is_back)
    .fetch_one(conn)
    .await?;
    Ok(match is_back {
        true => PaperContent::Return { motorcycle, odometer, note },
        false => PaperContent::Loan { motorcycle, odometer, note, terms },
    })
}

/// Saves what was signed on a phone. If the person also signed on a screen meanwhile, that one stays.
pub async fn receive(conn: &mut PgConnection, device: &FieldDevice, new: SignatureRecord, offset: i32) -> Result<()> {
    new.drawing.check().map_err(ApiError::Invalid)?;
    let found = match find(conn, new.paper, new.folio).await {
        Err(ApiError::NotFound) => return Err(ApiError::Invalid("unknown_paper")),
        found => found?,
    };
    let Some(side) = found.awaited_side()?.filter(|_| found.awaited_id == Some(device.membership)) else {
        return Err(ApiError::Invalid("unknown_paper"));
    };
    sqlx::query(
        "insert into signature (id, organization_id, paper, folio, side, membership_id, drawing, signed_at, device_id)
         values ($1, $2, $3::signed_paper, $4, $5::signature_side, $6, $7::jsonb,
                 $8::timestamptz - make_interval(secs => $9), $10)
         on conflict (organization_id, paper, folio, side) do nothing",
    )
    .bind(new.id)
    .bind(device.organization)
    .bind(new.paper.as_str())
    .bind(new.folio)
    .bind(side.as_str())
    .bind(device.membership)
    .bind(written(&new.drawing)?)
    .bind(new.device_time)
    .bind(offset)
    .bind(device.id)
    .execute(conn)
    .await
    .map_err(taken("id_taken"))?;
    Ok(())
}

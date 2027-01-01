//! What was sent to a laboratory: where it is, and what was answered.

use std::collections::HashMap;

use aedes_domain::{
    deeds::Deed,
    filters::Page,
    region::Language,
    results::Reason,
    text,
    wolbachia::{Answer, Arrival, By, Sent, Shipment, ShipmentDetail, ShipmentState},
};
use axum::{
    Json,
    extract::{Path, Query, State},
    response::Response,
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use super::{FoundRow, READERS, SampleRow, TESTERS, check_day, papers};
use crate::{
    App,
    auth::Member,
    error::{ApiError, Result},
    sheet::{plain, sheet},
};

#[derive(sqlx::FromRow)]
struct ShipmentRow {
    id: Uuid,
    code: String,
    laboratory: String,
    tracking: Option<String>,
    sent_on: Date,
    received_on: Option<Date>,
    samples: i64,
    answered: i64,
    asks_dengue: bool,
    is_void: bool,
}

impl From<ShipmentRow> for Shipment {
    fn from(row: ShipmentRow) -> Self {
        Self {
            id: row.id,
            code: row.code,
            laboratory: row.laboratory,
            tracking: row.tracking,
            sent_on: row.sent_on,
            received_on: row.received_on,
            samples: row.samples,
            answered: row.answered,
            asks_dengue: row.asks_dengue,
            is_void: row.is_void,
        }
    }
}

#[derive(Deserialize)]
pub struct Search {
    center_id: Uuid,
    /// The shipment, its guide, the laboratory or one of its samples.
    text: Option<String>,
    state: Option<ShipmentState>,
    laboratory: Option<String>,
    from: Option<Date>,
    to: Option<Date>,
    after: Option<Uuid>,
}

/// Newest first.
pub async fn list(
    State(app): State<App>,
    member: Member,
    Query(search): Query<Search>,
) -> Result<Json<Page<Shipment>>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    member.require_center(&mut tx, search.center_id).await?;
    let state = search.state.map(|state| match state {
        ShipmentState::OnTheWay => "on_the_way",
        ShipmentState::Received => "received",
        ShipmentState::Done => "done",
        ShipmentState::Voided => "voided",
    });
    // The same rules as `Shipment::state`.
    let rows: Vec<ShipmentRow> = sqlx::query_as(
        "select e.id, e.code, e.laboratory, e.tracking, e.sent_on, e.received_on, n.samples,
                n.samples - n.away as answered, e.asks_dengue, e.voided_at is not null as is_void
         from pcr_shipment e
         cross join lateral (
             select count(*) as samples,
                    count(*) filter (where not exists (
                        select 1 from pcr_test t
                        where t.sample_id = es.sample_id and t.shipment_id = e.id and t.voided_at is null)) as away,
                    string_agg(s.code, ' ') as codes
             from pcr_shipment_sample es join pcr_sample s on s.id = es.sample_id and s.voided_at is null
             where es.shipment_id = e.id) n
         where e.center_id = $1 and is_found($2, e.code, e.tracking, e.laboratory, n.codes)
           and ($3::text is null or $3 = case when e.voided_at is not null then 'voided' when n.away = 0 then 'done'
                                              when e.received_on is not null or n.away < n.samples then 'received'
                                              else 'on_the_way' end)
           and ($4::text is null or e.laboratory = $4)
           and ($5::date is null or e.sent_on >= $5) and ($6::date is null or e.sent_on <= $6)
           and ($7::uuid is null or (e.created_at, e.id) < (select created_at, id from pcr_shipment where id = $7))
         order by e.created_at desc, e.id desc limit $8",
    )
    .bind(search.center_id)
    .bind(search.text)
    .bind(state)
    .bind(search.laboratory)
    .bind(search.from)
    .bind(search.to)
    .bind(search.after)
    .bind(i64::try_from(Page::<Shipment>::SIZE + 1).unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Page::of(rows.into_iter().map(Shipment::from).collect(), |shipment| shipment.id)))
}

#[derive(sqlx::FromRow)]
struct DetailRow {
    code: String,
    laboratory: String,
    tracking: Option<String>,
    sent_on: Date,
    received_on: Option<Date>,
    asks_dengue: bool,
    center_id: Uuid,
    center_name: String,
    created_at: OffsetDateTime,
    created_by: String,
    received_at: Option<OffsetDateTime>,
    received_by: Option<String>,
    voided_at: Option<OffsetDateTime>,
    voided_by: Option<String>,
    void_reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct AnswerRow {
    sample_id: Uuid,
    #[sqlx(flatten)]
    found: FoundRow,
    tested_on: Date,
}

pub async fn detail(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<ShipmentDetail>> {
    member.require(READERS)?;
    let mut tx = member.begin(&app).await?;
    read(&mut tx, &member, id).await.map(Json)
}

async fn read(conn: &mut PgConnection, member: &Member, id: Uuid) -> Result<ShipmentDetail> {
    let found: Option<DetailRow> = sqlx::query_as(
        "select e.code, e.laboratory, e.tracking, e.sent_on, e.received_on, e.asks_dengue, e.center_id, c.name as center_name,
                e.created_at, made.name as created_by, e.received_at, got.name as received_by,
                e.voided_at, undo.name as voided_by, e.void_reason
         from pcr_shipment e
         join center c on c.id = e.center_id
         join person made on made.id = e.created_by
         left join person got on got.id = e.received_by
         left join person undo on undo.id = e.voided_by
         where e.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let row = found.ok_or(ApiError::NotFound)?;
    member.require_center(&mut *conn, row.center_id).await?;
    let samples: Vec<SampleRow> = sqlx::query_as(
        "select s.id, s.code, a.code as quadrant_code, v.bag_code, s.stage = 'adult' as is_adult, s.method::text,
                s.collected_on, s.quantity, r.positive, r.negative, r.attempts, r.dengue::text, w.shipment_id, w.code as shipment
         from pcr_shipment_sample es
         join pcr_sample s on s.id = es.sample_id
         join pcr_result r on r.sample_id = s.id
         join area a on a.id = s.quadrant_id
         left join visit v on v.id = s.visit_id
         left join pcr_away w on w.sample_id = s.id
         where es.shipment_id = $1 order by s.code",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let answers: Vec<AnswerRow> = sqlx::query_as(
        "select sample_id, positive, negative, invalid, ct, dengue::text, dengue_ct, tested_on
         from pcr_test where shipment_id = $1 and voided_at is null",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let mut answers: HashMap<Uuid, Answer> = answers
        .into_iter()
        .map(|row| (row.sample_id, Answer { found: row.found.into(), tested_on: row.tested_on }))
        .collect();
    let samples: Vec<Sent> =
        samples.into_iter().map(|row| Sent { answer: answers.remove(&row.id), sample: row.into() }).collect();
    let by = |at: Option<OffsetDateTime>, name: Option<String>| at.zip(name).map(|(at, name)| By { name, at });
    let shipment = Shipment {
        id,
        code: row.code,
        laboratory: row.laboratory,
        tracking: row.tracking,
        sent_on: row.sent_on,
        received_on: row.received_on,
        samples: i64::try_from(samples.len()).unwrap_or(i64::MAX),
        answered: i64::try_from(samples.iter().filter(|s| s.answer.is_some()).count()).unwrap_or(i64::MAX),
        asks_dengue: row.asks_dengue,
        is_void: row.voided_at.is_some(),
    };
    Ok(ShipmentDetail {
        shipment,
        center_name: row.center_name,
        made: By { name: row.created_by, at: row.created_at },
        received: by(row.received_at, row.received_by),
        voided: by(row.voided_at, row.voided_by).zip(row.void_reason),
        samples,
        papers: papers::of(conn, id).await?,
    })
}

/// Locks a shipment that nobody voided. Says its center and the day it left.
pub async fn lock(conn: &mut PgConnection, member: &Member, id: Uuid) -> Result<(Uuid, Date)> {
    let found: Option<(Uuid, Date, bool)> =
        sqlx::query_as("select center_id, sent_on, voided_at is not null from pcr_shipment where id = $1 for update")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let (center, sent_on, is_void) = found.ok_or(ApiError::NotFound)?;
    member.require_center(conn, center).await?;
    if is_void { Err(ApiError::Conflict("already_resolved")) } else { Ok((center, sent_on)) }
}

pub async fn arrive(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Arrival { received_on }): Json<Arrival>,
) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let mut tx = member.begin(&app).await?;
    let (center, sent_on) = lock(&mut tx, &member, id).await?;
    if let Some(day) = received_on {
        check_day(&mut tx, Some(center), day).await?;
        if day < sent_on {
            return Err(ApiError::Invalid("received_before_sent"));
        }
    }
    sqlx::query(
        "update pcr_shipment set received_on = $2, received_by = case when $2::date is not null then $3::uuid end,
                                 received_at = case when $2::date is not null then now() end
         where id = $1",
    )
    .bind(id)
    .bind(received_on)
    .bind(member.membership)
    .execute(&mut *tx)
    .await?;
    member.did_with(&mut tx, Deed::ShipmentReceived, "select code from pcr_shipment where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// Its samples can travel again. One with results stays, because they came from somewhere.
pub async fn void(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Json(Reason { reason }): Json<Reason>,
) -> Result<Json<()>> {
    member.require(TESTERS)?;
    let reason = text::reason(&reason).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    // Samples go first, in the order that results lock them, so none arrives meanwhile.
    sqlx::query(
        "select 1 from pcr_sample where id in (select sample_id from pcr_shipment_sample where shipment_id = $1)
         order by id for update",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    lock(&mut tx, &member, id).await?;
    let has_results: bool =
        sqlx::query_scalar("select exists (select 1 from pcr_test where shipment_id = $1 and voided_at is null)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if has_results {
        return Err(ApiError::Conflict("shipment_has_results"));
    }
    sqlx::query("update pcr_shipment set voided_at = now(), voided_by = $2, void_reason = $3 where id = $1")
        .bind(id)
        .bind(member.membership)
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    member.did_with(&mut tx, Deed::ShipmentVoided, "select code from pcr_shipment where id = $1", id).await?;
    tx.commit().await?;
    Ok(Json(()))
}

#[derive(Deserialize)]
pub struct Words {
    language: Language,
}

/// A file for the laboratory to fill in, with the samples that wait for an answer.
pub async fn template(
    State(app): State<App>,
    member: Member,
    Path(id): Path<Uuid>,
    Query(Words { language }): Query<Words>,
) -> Result<Response> {
    member.require(TESTERS)?;
    let say = |es, en| language.pick(es, en);
    let mut tx = member.begin(&app).await?;
    let found = read(&mut tx, &member, id).await?;
    let titles = [
        say("Muestra", "Sample"),
        say("Cuadrante", "Quadrant"),
        say("Mosquitos", "Mosquitoes"),
        say("Con Wolbachia", "With Wolbachia"),
        say("Sin Wolbachia", "Without Wolbachia"),
        say("Inválidos", "Invalid"),
        say("Ct Wolbachia", "Wolbachia Ct"),
        "Dengue",
        say("Ct dengue", "Dengue Ct"),
    ];
    let rows: Vec<Vec<String>> = found
        .samples
        .into_iter()
        .filter(|sent| sent.answer.is_none())
        .map(|sent| {
            let mosquitoes = sent.mosquitoes().to_string();
            let mut row = vec![sent.sample.code, plain(sent.sample.quadrant_code), mosquitoes];
            row.resize(titles.len(), String::new());
            row
        })
        .collect();
    sheet(&format!("{}-{}", say("resultados", "results"), found.shipment.code), &titles, rows.into_iter())
}

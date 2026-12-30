//! Messages to the phones of the field staff, and who has read them.

use aedes_domain::{
    access::Role,
    filters::Page,
    messages::{
        Audience, FieldMessage, MESSAGE_DAYS, Message, MessagePage, NewMessage, Reachable, Recipient, SeenRecord, body,
    },
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    db,
    devices::FieldDevice,
    error::{ApiError, Result, taken},
};

const SENDERS: &[Role] = &[Role::Supervisor, Role::Admin];
/// More than what fits in a phone.
const MOST_ON_PHONE: i64 = 100;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/messages", get(list).post(send))
        .route("/messages/people", get(people))
        .route("/messages/{id}", get(page))
        .route("/messages/{id}/void", post(void))
}

/// The field staff that this member is in charge of.
async fn reachable(conn: &mut PgConnection, member: &Member) -> Result<Vec<Reachable>> {
    let rows: Vec<(Uuid, String, Vec<Uuid>, bool)> = sqlx::query_as(
        "select m.id, u.display_name,
                array(select mc.center_id from membership_center mc where mc.membership_id = m.id),
                exists (select 1 from device d
                        where d.membership_id = m.id and d.connected_at is not null and d.revoked_at is null)
         from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1 and m.role = 'field' and m.is_active and u.is_active
           and ($2 or exists (select 1 from membership_center theirs
                              join membership_center own on own.center_id = theirs.center_id and own.membership_id = $3
                              where theirs.membership_id = m.id))
         order by u.display_name, m.id",
    )
    .bind(member.organization)
    .bind(member.role.covers_every_center())
    .bind(member.membership)
    .fetch_all(conn)
    .await?;
    let read = |(id, name, center_ids, has_phone)| Reachable { id, name, center_ids, has_phone };
    Ok(rows.into_iter().map(read).collect())
}

async fn people(State(app): State<App>, member: Member) -> Result<Json<Vec<Reachable>>> {
    member.require(SENDERS)?;
    let mut tx = member.begin(&app).await?;
    Ok(Json(reachable(&mut tx, &member).await?))
}

async fn send(State(app): State<App>, member: Member, Json(new): Json<NewMessage>) -> Result<Json<Uuid>> {
    member.require(SENDERS)?;
    let body = body(&new.body).map_err(ApiError::Invalid)?;
    let mut tx = member.begin(&app).await?;
    let sent: bool = sqlx::query_scalar("select exists (select 1 from message where id = $1 and created_by = $2)")
        .bind(new.id)
        .bind(member.membership)
        .fetch_one(&mut *tx)
        .await?;
    if sent {
        return Ok(Json(new.id));
    }
    let mut people = reachable(&mut tx, &member).await?;
    let (person, center) = match new.audience {
        Audience::Person { who } => {
            people.retain(|p| p.id == who);
            if people.is_empty() {
                return Err(ApiError::Invalid("unknown_person"));
            }
            (Some(who), None)
        }
        Audience::Center { which } => {
            member.require_center(&mut tx, which).await?;
            people.retain(|p| p.center_ids.contains(&which));
            (None, Some(which))
        }
        Audience::Everyone => (None, None),
    };
    if people.is_empty() {
        return Err(ApiError::Conflict("no_recipients"));
    }
    sqlx::query(
        "insert into message (id, organization_id, person_id, center_id, body, created_by) values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(new.id)
    .bind(member.organization)
    .bind(person)
    .bind(center)
    .bind(body)
    .bind(member.membership)
    .execute(&mut *tx)
    .await
    .map_err(taken("id_taken"))?;
    sqlx::query(
        "insert into message_recipient (message_id, organization_id, membership_id)
         select $1, $2, id from unnest($3::uuid[]) as id",
    )
    .bind(new.id)
    .bind(member.organization)
    .bind(people.iter().map(|p| p.id).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await?;
    db::audit(&mut tx, Some(member.organization), member.user, "message_sent").await?;
    tx.commit().await?;
    app.tell_people(member.organization, people.into_iter().map(|p| p.id).collect());
    Ok(Json(new.id))
}

#[derive(sqlx::FromRow)]
struct MessageRow {
    id: Uuid,
    person: Option<String>,
    center: Option<String>,
    body: String,
    sent_by: String,
    created_at: OffsetDateTime,
    voided_at: Option<OffsetDateTime>,
    recipients: i64,
    seen: i64,
}

impl MessageRow {
    fn read(self) -> Message {
        Message {
            id: self.id,
            audience: match (self.person, self.center) {
                (Some(who), _) => Audience::Person { who },
                (None, Some(which)) => Audience::Center { which },
                (None, None) => Audience::Everyone,
            },
            body: self.body,
            sent_by: self.sent_by,
            at: self.created_at,
            recipients: self.recipients,
            seen: self.seen,
            voided_at: self.voided_at,
        }
    }
}

#[derive(Deserialize)]
struct Search {
    text: Option<String>,
    from: Option<Date>,
    to: Option<Date>,
    /// Who received it.
    person: Option<Uuid>,
    /// Only the ones that someone has not read.
    #[serde(default)]
    pending: bool,
    #[serde(default)]
    voided: bool,
    after: Option<Uuid>,
}

/// The newest first. An admin sees them all, and a supervisor the ones they sent.
async fn list(State(app): State<App>, member: Member, Query(search): Query<Search>) -> Result<Json<Page<Message>>> {
    member.require(SENDERS)?;
    let mut tx = member.begin(&app).await?;
    let rows: Vec<MessageRow> = sqlx::query_as(
        "select m.id, who.name as person, c.name as center, m.body, author.name as sent_by, m.created_at, m.voided_at,
                n.recipients, n.seen
         from message m
         join organization o on o.organization_id = m.organization_id
         join person author on author.id = m.created_by
         left join person who on who.id = m.person_id
         left join center c on c.id = m.center_id
         cross join lateral (select count(*) as recipients, count(seen_at) as seen
                             from message_recipient r where r.message_id = m.id) n
         where ($1 or m.created_by = $2)
           and is_found($3, m.body, author.name, who.name, c.name)
           and ($4::date is null or m.created_at >= $4::date::timestamp at time zone o.time_zone)
           and ($5::date is null or m.created_at < ($5::date + 1)::timestamp at time zone o.time_zone)
           and ($6::uuid is null or exists (select 1 from message_recipient r
                                            where r.message_id = m.id and r.membership_id = $6))
           and (not $7 or n.seen < n.recipients)
           and (m.voided_at is not null) = $8
           and ($9::uuid is null or (m.created_at, m.id) < (select a.created_at, a.id from message a where a.id = $9))
         order by m.created_at desc, m.id desc limit $10",
    )
    .bind(member.role == Role::Admin)
    .bind(member.membership)
    .bind(search.text)
    .bind(search.from)
    .bind(search.to)
    .bind(search.person)
    .bind(search.pending)
    .bind(search.voided)
    .bind(search.after)
    .bind(Page::<Message>::SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(Page::of(rows.into_iter().map(MessageRow::read).collect(), |message| message.id)))
}

#[derive(sqlx::FromRow)]
struct RecipientRow {
    person_id: Uuid,
    name: String,
    received_at: Option<OffsetDateTime>,
    seen_at: Option<OffsetDateTime>,
    has_phone: bool,
}

async fn page(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<MessagePage>> {
    member.require(SENDERS)?;
    let mut tx = member.begin(&app).await?;
    let message: Option<MessageRow> = sqlx::query_as(
        "select m.id, who.name as person, c.name as center, m.body, author.name as sent_by, m.created_at, m.voided_at,
                n.recipients, n.seen
         from message m
         join person author on author.id = m.created_by
         left join person who on who.id = m.person_id
         left join center c on c.id = m.center_id
         cross join lateral (select count(*) as recipients, count(seen_at) as seen
                             from message_recipient r where r.message_id = m.id) n
         where m.id = $1 and ($2 or m.created_by = $3)",
    )
    .bind(id)
    .bind(member.role == Role::Admin)
    .bind(member.membership)
    .fetch_optional(&mut *tx)
    .await?;
    let message = message.ok_or(ApiError::NotFound)?.read();
    let people: Vec<RecipientRow> = sqlx::query_as(
        "select r.membership_id as person_id, p.name, r.received_at, r.seen_at,
                exists (select 1 from device d
                        where d.membership_id = p.id and d.connected_at is not null and d.revoked_at is null) as has_phone
         from message_recipient r join person p on p.id = r.membership_id
         where r.message_id = $1 order by r.seen_at is not null, r.received_at is not null, p.name, p.id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let people = people.into_iter().map(|row| Recipient {
        person_id: row.person_id,
        name: row.name,
        received_at: row.received_at,
        seen_at: row.seen_at,
        has_phone: row.has_phone,
    });
    Ok(Json(MessagePage { message, people: people.collect() }))
}

/// It leaves the phones. Who had already read it stays written.
async fn void(State(app): State<App>, member: Member, Path(id): Path<Uuid>) -> Result<Json<()>> {
    member.require(SENDERS)?;
    let mut tx = member.begin(&app).await?;
    let voided = sqlx::query(
        "update message set voided_at = coalesce(voided_at, now()), voided_by = coalesce(voided_by, $2)
         where id = $1 and ($3 or created_by = $2)",
    )
    .bind(id)
    .bind(member.membership)
    .bind(member.role == Role::Admin)
    .execute(&mut *tx)
    .await?;
    if voided.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    db::audit(&mut tx, Some(member.organization), member.user, "message_voided").await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// What a phone shows, newest first. From now on they count as received.
pub async fn sent_to(conn: &mut PgConnection, person: Uuid) -> Result<Vec<FieldMessage>> {
    sqlx::query("update message_recipient set received_at = now() where membership_id = $1 and received_at is null")
        .bind(person)
        .execute(&mut *conn)
        .await?;
    let rows: Vec<(Uuid, String, Option<String>, OffsetDateTime, bool)> = sqlx::query_as(
        "select m.id, m.body, author.name, m.created_at, r.seen_at is not null
         from message_recipient r join message m on m.id = r.message_id join person author on author.id = m.created_by
         where r.membership_id = $1 and m.voided_at is null and m.created_at > now() - make_interval(days => $2)
         union all
         select a.id, a.body, null, a.created_at,
                exists (select 1 from announcement_seen s where s.announcement_id = a.id and s.membership_id = who.id)
         from announcement a join membership who on who.id = $1 and who.created_at <= a.created_at
         where a.created_at > now() - make_interval(days => $2)
         order by 4 desc, 1 desc limit $3",
    )
    .bind(person)
    .bind(MESSAGE_DAYS)
    .bind(MOST_ON_PHONE)
    .fetch_all(conn)
    .await?;
    let read = |(id, body, sent_by, at, is_seen)| FieldMessage { id, body, sent_by, at, is_seen };
    Ok(rows.into_iter().map(read).collect())
}

/// The first time counts. One that was never theirs changes nothing, because the person cannot correct it.
pub async fn receive(conn: &mut PgConnection, device: &FieldDevice, seen: &SeenRecord, offset: i32) -> Result<()> {
    sqlx::query(
        "update message_recipient r
         set seen_at = least(now(), greatest(m.created_at, $3::timestamptz - make_interval(secs => $4)))
         from message m
         where m.id = r.message_id and r.message_id = $1 and r.membership_id = $2 and r.seen_at is null",
    )
    .bind(seen.message_id)
    .bind(device.membership)
    .bind(seen.device_time)
    .bind(offset)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "insert into announcement_seen (announcement_id, organization_id, membership_id, seen_at)
         select id, $2, $3, least(now(), greatest(created_at, $4::timestamptz - make_interval(secs => $5)))
         from announcement where id = $1
         on conflict do nothing",
    )
    .bind(seen.message_id)
    .bind(device.organization)
    .bind(device.membership)
    .bind(seen.device_time)
    .bind(offset)
    .execute(conn)
    .await?;
    Ok(())
}

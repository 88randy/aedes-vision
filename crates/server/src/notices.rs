//! The notices of the web, read from what already happened, and the announcements of the development team.

use aedes_domain::{
    messages::{MESSAGE_DAYS, body},
    notices::{Announcement, IncidentNews, Looked, NewAnnouncement, News, Notice},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App,
    auth::Member,
    developer::Developer,
    error::{ApiError, Result},
};

/// More than what anyone reads at once.
const MOST: i64 = 30;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/notices", get(list))
        .route("/notices/seen", post(look))
        .route("/developer/announcements", get(announcements).post(announce))
        .route("/developer/announcements/{id}/void", post(withdraw))
}

#[derive(sqlx::FromRow)]
struct NoticeRow {
    id: Uuid,
    at: OffsetDateTime,
    is_new: bool,
    step: String,
    code: Option<String>,
    person: Option<String>,
    text: String,
}

impl NoticeRow {
    fn read(self) -> Notice {
        let Self { id, at, is_new, step, code, person, text } = self;
        let step = match step.as_str() {
            "assigned" => IncidentNews::Assigned,
            "commented" => IncidentNews::Commented,
            "closed" => IncidentNews::Closed,
            "reopened" => IncidentNews::Reopened,
            _ => IncidentNews::Reported,
        };
        let what = match code {
            Some(code) => News::Incident { code, person: person.unwrap_or_default(), text, step },
            None => News::Announced { body: text },
        };
        Notice { id, at, is_new, what }
    }
}

/// Newest first. Nobody is told what they did themselves.
async fn list(State(app): State<App>, member: Member) -> Result<Json<Vec<Notice>>> {
    let mut tx = member.begin(&app).await?;
    let rows: Vec<NoticeRow> = sqlx::query_as(
        "with me as (select id, notices_seen_at, role in ('admin', 'supervisor') as solves
                     from membership where id = $1),
              since as (select now() - make_interval(days => $3) as day),
              near as (select i.* from incident i, me
                       where me.solves and ($2 or exists (select 1 from membership_center mc
                                                          where mc.membership_id = me.id and mc.center_id = i.center_id)))
         select n.id, n.at, n.at > me.notices_seen_at as is_new, n.step, n.code, n.person, n.text
         from me, (
             select a.id, a.created_at as at, 'announced' as step, null as code, null as person, a.body as text
             from announcement a, since where a.created_at > since.day
             union all
             select i.id, i.received_at, 'reported', i.code, p.name, i.description
             from near i join person p on p.id = i.reported_by, me, since
             where i.received_at > since.day and i.reported_by <> me.id and i.assignee_id is distinct from me.id
             union all
             select e.id, e.created_at, e.step::text, i.code, p.name, coalesce(e.note, i.description)
             from incident_event e join near i on i.id = e.incident_id join person p on p.id = e.created_by, me, since
             where e.created_at > since.day and e.created_by <> me.id
               and (e.assignee_id = me.id
                    or (e.step in ('commented', 'closed', 'reopened') and me.id in (i.reported_by, i.assignee_id)))
         ) n
         order by n.at desc, n.id desc limit $4",
    )
    .bind(member.membership)
    .bind(member.role.covers_every_center())
    .bind(MESSAGE_DAYS)
    .bind(MOST)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(NoticeRow::read).collect()))
}

async fn look(State(app): State<App>, member: Member, Json(looked): Json<Looked>) -> Result<Json<()>> {
    let mut tx = member.begin(&app).await?;
    sqlx::query("update membership set notices_seen_at = greatest(notices_seen_at, least($2, now())) where id = $1")
        .bind(member.membership)
        .bind(looked.until)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(()))
}

#[derive(sqlx::FromRow)]
struct AnnouncementRow {
    id: Uuid,
    client_name: Option<String>,
    body: String,
    sent_by: String,
    created_at: OffsetDateTime,
    voided_at: Option<OffsetDateTime>,
    people: i64,
    seen: i64,
}

async fn announcements(State(app): State<App>, developer: Developer) -> Result<Json<Vec<Announcement>>> {
    let mut tx = developer.begin(&app).await?;
    let rows: Vec<AnnouncementRow> =
        sqlx::query_as("select * from developer_announcements()").fetch_all(&mut *tx).await?;
    let read = |row: AnnouncementRow| Announcement {
        id: row.id,
        client_name: row.client_name,
        body: row.body,
        sent_by: row.sent_by,
        at: row.created_at,
        voided_at: row.voided_at,
        people: row.people,
        seen: row.seen,
    };
    Ok(Json(rows.into_iter().map(read).collect()))
}

async fn announce(State(app): State<App>, developer: Developer, Json(new): Json<NewAnnouncement>) -> Result<Json<()>> {
    let body = body(&new.body).map_err(ApiError::Invalid)?;
    let mut tx = developer.begin(&app).await?;
    let is_allowed: bool = sqlx::query_scalar("select announce($1, $2, $3)")
        .bind(new.id)
        .bind(new.client_id)
        .bind(body)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| match error.as_database_error() {
            Some(problem) if problem.is_foreign_key_violation() => ApiError::NotFound,
            _ => error.into(),
        })?;
    if !is_allowed {
        return Err(ApiError::Forbidden);
    }
    tx.commit().await?;
    app.tell_everyone(new.client_id);
    Ok(Json(()))
}

async fn withdraw(State(app): State<App>, developer: Developer, Path(id): Path<Uuid>) -> Result<Json<()>> {
    let mut tx = developer.begin(&app).await?;
    let exists: bool = sqlx::query_scalar("select withdraw_announcement($1)").bind(id).fetch_one(&mut *tx).await?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    tx.commit().await?;
    Ok(Json(()))
}

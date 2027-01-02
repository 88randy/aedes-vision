//! The notices of the web, read from what already happened, and the announcements of the development team.

use aedes_domain::{
    access::Role,
    messages::{MESSAGE_DAYS, body},
    notices::{Announcement, IncidentNews, Looked, NewAnnouncement, News, Notice},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use sqlx::PgConnection;
use time::{Date, OffsetDateTime, macros::format_description};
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
        .route("/notices/email", get(by_email).put(choose_email))
        .route("/developer/announcements", get(announcements).post(announce))
        .route("/developer/announcements/{id}/void", post(withdraw))
}

#[derive(sqlx::FromRow)]
pub(crate) struct NoticeRow {
    id: Uuid,
    pub at: OffsetDateTime,
    step: String,
    code: Option<String>,
    person: Option<String>,
    body: String,
}

/// A day as the notice function writes it.
fn parse_day(text: &str) -> Option<Date> {
    Date::parse(text, format_description!("[year]-[month]-[day]")).ok()
}

impl NoticeRow {
    pub fn read(self) -> (Uuid, OffsetDateTime, News) {
        let Self { id, at, step: step_text, code, person, body } = self;
        let step = match step_text.as_str() {
            "assigned" => IncidentNews::Assigned,
            "commented" => IncidentNews::Commented,
            "closed" => IncidentNews::Closed,
            "reopened" => IncidentNews::Reopened,
            _ => IncidentNews::Reported,
        };
        // A heat notice carries the center in `code`, its hottest reading in `person` and its two days in `body`.
        let what = match (step_text.as_str(), code) {
            ("heat", Some(center)) => {
                let days = body.split_once('/').and_then(|(from, to)| Some((parse_day(from)?, parse_day(to)?)));
                match days {
                    Some((started_on, ended_on)) => News::Heat {
                        center,
                        highest: person.unwrap_or_default().parse().unwrap_or_default(),
                        started_on,
                        ended_on,
                    },
                    None => News::Announced { body },
                }
            }
            (_, Some(code)) => News::Incident { code, person: person.unwrap_or_default(), text: body, step },
            (_, None) => News::Announced { body },
        };
        (id, at, what)
    }
}

/// Newest first.
pub(crate) async fn of(conn: &mut PgConnection, person: Uuid, since: OffsetDateTime) -> sqlx::Result<Vec<NoticeRow>> {
    sqlx::query_as("select id, at, step, code, person, body from notices_of($1, $2) order by at desc, id desc limit $3")
        .bind(person)
        .bind(since)
        .bind(MOST)
        .fetch_all(conn)
        .await
}

async fn list(State(app): State<App>, member: Member) -> Result<Json<Vec<Notice>>> {
    let mut tx = member.begin(&app).await?;
    let (since, seen): (OffsetDateTime, OffsetDateTime) =
        sqlx::query_as("select now() - make_interval(days => $2), notices_seen_at from membership where id = $1")
            .bind(member.membership)
            .bind(MESSAGE_DAYS)
            .fetch_one(&mut *tx)
            .await?;
    let notice = |row: NoticeRow| {
        let (id, at, what) = row.read();
        Notice { id, at, is_new: at > seen, what }
    };
    Ok(Json(of(&mut tx, member.membership, since).await?.into_iter().map(notice).collect()))
}

/// Missing when there is nothing to choose: no mail service, or a person whose notices arrive on the phone.
async fn by_email(State(app): State<App>, member: Member) -> Result<Json<Option<bool>>> {
    if !app.writes_letters() || member.role == Role::Field {
        return Ok(Json(None));
    }
    let mut tx = member.begin(&app).await?;
    let wants = sqlx::query_scalar("select wants_email from membership where id = $1")
        .bind(member.membership)
        .fetch_one(&mut *tx)
        .await?;
    Ok(Json(Some(wants)))
}

async fn choose_email(State(app): State<App>, member: Member, Json(wants): Json<bool>) -> Result<Json<()>> {
    let mut tx = member.begin(&app).await?;
    // Turning it on does not bring what happened before.
    sqlx::query("update membership set wants_email = $2, notices_emailed_at = now() where id = $1")
        .bind(member.membership)
        .bind(wants)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(()))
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

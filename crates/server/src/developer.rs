//! The panel of the development team: organizations with their first admin, and the team itself.
//!
//! It sees names and counts through functions of the database, and opens a transaction in an organization only for
//! its admins, its invitations and whether it is suspended.

use aedes_domain::{
    access::{Role, SecondFactor},
    deeds::Deed,
    developer::{Client, ClientDetail, Contact, CreatedClient, Developer as Colleague, Joining, NewClient, Team},
    people::{Invitation, NewLink, Person},
    region::Language,
    text,
};
use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, State},
    http::request::Parts,
    routing::{get, post},
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    App,
    auth::Session,
    db,
    error::{ApiError, Result},
    links::{self, Made},
    mail::{About, Letter},
    organizations, people,
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/developer/organizations", get(list).post(create))
        .route("/developer/organizations/{id}", get(show))
        .route("/developer/organizations/{id}/suspend", post(suspend))
        .route("/developer/organizations/{id}/resume", post(resume))
        .route("/developer/organizations/{id}/admins", post(invite_admin))
        .route("/developer/organizations/{id}/admins/{person}/recovery", post(recover_admin))
        .route("/developer/organizations/{id}/invitations/{invitation}/cancel", post(cancel_admin))
        .route("/developer/team", get(team).post(invite))
        .route("/developer/team/{person}/remove", post(remove))
        .route("/developer/team/invitations/{id}/cancel", post(cancel))
}

/// Someone of the development team, with the second factor done.
pub struct Developer {
    pub user: Uuid,
}

impl FromRequestParts<App> for Developer {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let session = Session::from_request_parts(parts, app).await?;
        if !session.is_developer {
            return Err(ApiError::Forbidden);
        }
        if session.second_factor != SecondFactor::Done {
            return Err(ApiError::SecondFactorRequired);
        }
        Ok(Self { user: session.user })
    }
}

impl Developer {
    pub async fn begin(&self, app: &App) -> Result<db::Tx> {
        Ok(db::begin(&app.pool, self.user, None).await?)
    }

    /// Inside an organization, where everything done is written in its own audit.
    async fn enter(&self, app: &App, organization: Uuid) -> Result<db::Tx> {
        let mut tx = db::begin(&app.pool, self.user, Some(organization)).await?;
        let exists: bool = sqlx::query_scalar("select exists (select 1 from organization where organization_id = $1)")
            .bind(organization)
            .fetch_one(&mut *tx)
            .await?;
        if exists { Ok(tx) } else { Err(ApiError::NotFound) }
    }
}

#[derive(sqlx::FromRow)]
struct ClientRow {
    id: Uuid,
    name: String,
    created_at: OffsetDateTime,
    suspended_at: Option<OffsetDateTime>,
    admins: i64,
    people: i64,
    phones: i64,
    last_seen_at: Option<OffsetDateTime>,
}

impl From<ClientRow> for Client {
    fn from(row: ClientRow) -> Self {
        let ClientRow { id, name, created_at, suspended_at, admins, people, phones, last_seen_at } = row;
        Self { id, name, created_at, suspended_at, admins, people, phones, last_seen_at }
    }
}

async fn list(State(app): State<App>, developer: Developer) -> Result<Json<Vec<Client>>> {
    let mut tx = developer.begin(&app).await?;
    let rows: Vec<ClientRow> = sqlx::query_as("select * from developer_organizations()").fetch_all(&mut *tx).await?;
    Ok(Json(rows.into_iter().map(Client::from).collect()))
}

/// The first admin arrives by invitation, so nobody else ever knows the password.
async fn create(
    State(app): State<App>,
    developer: Developer,
    Json(new): Json<NewClient>,
) -> Result<Json<CreatedClient>> {
    let name = text::name(&new.organization.name).map_err(ApiError::Invalid)?;
    let id = Uuid::now_v7();
    let mut tx = db::begin(&app.pool, developer.user, Some(id)).await?;
    let is_allowed: bool =
        sqlx::query_scalar("select create_organization($1, $2)").bind(id).bind(name).fetch_one(&mut *tx).await?;
    if !is_allowed {
        return Err(ApiError::Forbidden);
    }
    organizations::save(&mut tx, &new.organization).await?;
    db::audit(&mut tx, id, developer.user, Deed::OrganizationCreated, None).await?;
    let made = invite_as_admin(&mut tx, id, &developer, new.admin).await?;
    tx.commit().await?;
    Ok(Json(CreatedClient { id, link: app.hand_over(made).await }))
}

async fn invite_as_admin(tx: &mut db::Tx, organization: Uuid, by: &Developer, admin: Contact) -> Result<Made> {
    let Contact { email, display_name } = admin;
    let new = aedes_domain::people::NewInvitation { email, display_name, role: Role::Admin, center_ids: Vec::new() };
    people::invite_to(tx, organization, by.user, new).await
}

async fn show(State(app): State<App>, developer: Developer, Path(id): Path<Uuid>) -> Result<Json<ClientDetail>> {
    let mut tx = developer.begin(&app).await?;
    let client: Option<ClientRow> = sqlx::query_as("select * from developer_organizations() where id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let client = client.ok_or(ApiError::NotFound)?.into();
    db::identify(&mut tx, developer.user, Some(id)).await?;
    let admins: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "select m.id, u.email, u.display_name, m.is_active from membership m join app_user u on u.id = m.user_id
         where m.organization_id = $1 and m.role = 'admin' order by m.is_active desc, u.display_name",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let invitations: Vec<(Uuid, String, String)> = sqlx::query_as(
        "select id, email, display_name from access_link
         where kind = 'invitation' and role = 'admin' and used_at is null and cancelled_at is null
           and expires_at > now()
         order by created_at desc",
    )
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(ClientDetail {
        client,
        admin_list: admins
            .into_iter()
            .map(|(id, email, display_name, is_active)| Person {
                id,
                email,
                display_name,
                role: Role::Admin,
                is_active,
                center_ids: Vec::new(),
            })
            .collect(),
        invitations: invitations
            .into_iter()
            .map(|(id, email, display_name)| Invitation { id, email, display_name, role: Role::Admin })
            .collect(),
    }))
}

async fn suspend(State(app): State<App>, developer: Developer, Path(id): Path<Uuid>) -> Result<Json<()>> {
    set_open(&app, &developer, id, false).await
}

async fn resume(State(app): State<App>, developer: Developer, Path(id): Path<Uuid>) -> Result<Json<()>> {
    set_open(&app, &developer, id, true).await
}

async fn set_open(app: &App, developer: &Developer, id: Uuid, is_open: bool) -> Result<Json<()>> {
    let mut tx = developer.enter(app, id).await?;
    let changed = sqlx::query(
        "update organization set suspended_at = case when $2 then null else now() end
         where organization_id = $1 and (suspended_at is null) <> $2",
    )
    .bind(id)
    .bind(is_open)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() > 0 {
        let deed = if is_open { Deed::OrganizationResumed } else { Deed::OrganizationSuspended };
        db::audit(&mut tx, id, developer.user, deed, None).await?;
    }
    tx.commit().await?;
    Ok(Json(()))
}

async fn invite_admin(
    State(app): State<App>,
    developer: Developer,
    Path(id): Path<Uuid>,
    Json(admin): Json<Contact>,
) -> Result<Json<NewLink>> {
    let mut tx = developer.enter(&app, id).await?;
    let made = invite_as_admin(&mut tx, id, &developer, admin).await?;
    tx.commit().await?;
    Ok(Json(app.hand_over(made).await))
}

async fn cancel_admin(
    State(app): State<App>,
    developer: Developer,
    Path((id, invitation)): Path<(Uuid, Uuid)>,
) -> Result<Json<()>> {
    let mut tx = developer.enter(&app, id).await?;
    people::cancel_invitation(&mut tx, id, developer.user, invitation).await?;
    tx.commit().await?;
    Ok(Json(()))
}

/// For an admin who lost the password or the phone, when no other admin can help. Everyone else asks their admin.
async fn recover_admin(
    State(app): State<App>,
    developer: Developer,
    Path((id, person)): Path<(Uuid, Uuid)>,
) -> Result<Json<NewLink>> {
    let mut tx = developer.enter(&app, id).await?;
    let is_admin: bool =
        sqlx::query_scalar("select exists (select 1 from membership where id = $1 and role = 'admin')")
            .bind(person)
            .fetch_one(&mut *tx)
            .await?;
    if !is_admin {
        return Err(ApiError::NotFound);
    }
    let made = people::recover_in(&mut tx, id, developer.user, person).await?;
    tx.commit().await?;
    Ok(Json(app.hand_over(made).await))
}

async fn team(State(app): State<App>, developer: Developer) -> Result<Json<Team>> {
    let mut tx = developer.begin(&app).await?;
    let mut read = Vec::new();
    for query in ["select * from developers()", "select * from developer_invitations()"] {
        let rows: Vec<(Uuid, String, String)> = sqlx::query_as(query).fetch_all(&mut *tx).await?;
        read.push(rows.into_iter().map(|(id, email, display_name)| Colleague { id, email, display_name }).collect());
    }
    let (invitations, people) = (read.pop().unwrap_or_default(), read.pop().unwrap_or_default());
    Ok(Json(Team { people, invitations }))
}

async fn invite(State(app): State<App>, developer: Developer, Json(new): Json<Contact>) -> Result<Json<Joining>> {
    let email = text::email(&new.email).map_err(ApiError::Invalid)?;
    let display_name = text::name(&new.display_name).map_err(ApiError::Invalid)?;
    let (token, token_hash) = links::new_developer_token();
    let mut tx = developer.begin(&app).await?;
    let result: String = sqlx::query_scalar("select invite_developer($1, $2, $3, $4)")
        .bind(Uuid::now_v7())
        .bind(token_hash)
        .bind(&email)
        .bind(&display_name)
        .fetch_one(&mut *tx)
        .await?;
    let token = match result.as_str() {
        "invited" => Some(token),
        "joined" => None,
        "already" => return Err(ApiError::Conflict("already_developer")),
        _ => return Err(ApiError::Forbidden),
    };
    db::audit_account(&mut tx, developer.user, "developer_added").await?;
    tx.commit().await?;
    let link = match token {
        Some(token) => {
            let about = About::Team { token: token.clone() };
            let letter = Letter { email, name: display_name, language: Language::default(), about };
            Some(app.hand_over(Made { token, letter }).await)
        }
        None => None,
    };
    Ok(Json(Joining { link }))
}

async fn remove(State(app): State<App>, developer: Developer, Path(person): Path<Uuid>) -> Result<Json<()>> {
    if person == developer.user {
        return Err(ApiError::Conflict("last_developer"));
    }
    change_team(&app, &developer, "select remove_developer($1)", person, "developer_removed").await
}

async fn cancel(State(app): State<App>, developer: Developer, Path(id): Path<Uuid>) -> Result<Json<()>> {
    change_team(&app, &developer, "select cancel_developer_invitation($1)", id, "invitation_cancelled").await
}

async fn change_team(
    app: &App,
    developer: &Developer,
    query: &'static str,
    id: Uuid,
    action: &str,
) -> Result<Json<()>> {
    let mut tx = developer.begin(app).await?;
    let is_done: bool = sqlx::query_scalar(query).bind(id).fetch_one(&mut *tx).await?;
    if !is_done {
        return Err(ApiError::NotFound);
    }
    db::audit_account(&mut tx, developer.user, action).await?;
    tx.commit().await?;
    Ok(Json(()))
}

//! One-time links: joining an organization and recovering an account.
//!
//! A token starts with its organization, so finding it stays inside that organization's policies.

use aedes_domain::{
    access::{MIN_PASSWORD, Me, Role, SecondFactor},
    deeds::Deed,
    people::{LinkDetails, LinkKind, LinkRequest, NewLink},
};
use axum::{
    Json, Router,
    extract::State,
    response::{IntoResponse, Response},
    routing::post,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    App,
    auth::{self, MAX_PASSWORD_BYTES, Session, recovery, secrets},
    db,
    error::{ApiError, Result, taken},
    mail::{self, About, Letter},
    people,
};

pub fn routes() -> Router<App> {
    Router::new().route("/links/inspect", post(inspect)).route("/links/accept", post(accept))
}

pub struct Person {
    pub email: String,
    pub display_name: String,
    pub role: Role,
    pub center_ids: Vec<Uuid>,
    pub user: Option<Uuid>,
}

/// What the links of the development team have in the place of the organization.
const DEVELOPER: &str = "dev";

pub fn new_developer_token() -> (String, Vec<u8>) {
    secrets::new_token_of(DEVELOPER)
}

/// A link that is saved, and the letter that takes it to the person.
pub struct Made {
    pub token: String,
    pub letter: Letter,
}

impl App {
    /// After saving, so nobody receives a link that does not work.
    pub(crate) async fn hand_over(&self, made: Made) -> NewLink {
        NewLink { token: made.token, is_emailed: self.write_to(made.letter).await }
    }
}

/// Recovers an account when the person has one, and invites otherwise.
pub async fn create(conn: &mut PgConnection, organization: Uuid, by: Uuid, person: Person) -> Result<Made> {
    let (token, token_hash) = secrets::new_token_of(&organization.simple().to_string());
    let (kind, days) = if person.user.is_some() { ("recovery", 1) } else { ("invitation", 7) };
    sqlx::query(
        "insert into access_link (id, organization_id, kind, token_hash, email, display_name, role, center_ids,
                                  user_id, created_by, expires_at)
         values ($1, $2, $3, $4, $5, $6, $7::member_role, $8, $9, $10, now() + make_interval(days => $11))",
    )
    .bind(Uuid::now_v7())
    .bind(organization)
    .bind(kind)
    .bind(token_hash)
    .bind(&person.email)
    .bind(&person.display_name)
    .bind(person.role.as_str())
    .bind(person.center_ids)
    .bind(person.user)
    .bind(by)
    .bind(days)
    .execute(&mut *conn)
    .await?;
    let (organization, language) = mail::heading(conn).await?;
    let about = match person.user {
        Some(_) => About::Recovery { token: token.clone() },
        None => About::Invitation { organization, token: token.clone() },
    };
    let letter = Letter { email: person.email, name: person.display_name, language, about };
    Ok(Made { token, letter })
}

struct Link {
    id: Uuid,
    organization: Uuid,
    organization_name: String,
    person: Person,
}

impl Link {
    /// Opens a transaction in the link's organization. A link is worth what its creator is worth now.
    async fn open(app: &App, token: &str) -> Result<(db::Tx, Self)> {
        let (organization, _) = token.split_once('.').ok_or(ApiError::InvalidLink)?;
        let organization = Uuid::try_parse(organization).map_err(|_| ApiError::InvalidLink)?;
        let mut tx = db::begin(&app.pool, Uuid::nil(), Some(organization)).await?;
        let link = Self::read(&mut tx, organization, token).await?;
        Ok((tx, link))
    }

    async fn read_again(self, conn: &mut PgConnection, token: &str) -> Result<Self> {
        Self::read(conn, self.organization, token).await
    }

    async fn read(conn: &mut PgConnection, organization: Uuid, token: &str) -> Result<Self> {
        type Row = (Uuid, String, String, String, String, Vec<Uuid>, Option<Uuid>);
        let row: Option<Row> = sqlx::query_as(
            "select l.id, o.name, l.email, l.display_name, l.role::text, l.center_ids, l.user_id
             from access_link l join organization o using (organization_id)
             where l.token_hash = $1 and l.used_at is null and l.cancelled_at is null and l.expires_at > now()
               and o.suspended_at is null
               and (is_developer(l.created_by)
                    or exists (select 1 from membership m where m.organization_id = $2 and m.user_id = l.created_by
                                                            and m.role = 'admin' and m.is_active))
             for update of l",
        )
        .bind(secrets::token_hash(token))
        .bind(organization)
        .fetch_optional(conn)
        .await?;
        let (id, organization_name, email, display_name, role, center_ids, user) = row.ok_or(ApiError::InvalidLink)?;
        let role = Role::parse(&role).ok_or(ApiError::Internal("unknown role"))?;
        let person = Person { email, display_name, role, center_ids, user };
        Ok(Self { id, organization, organization_name, person })
    }
}

/// An organization only recovers accounts that open nothing else. Acts as the person to see all of their
/// organizations, suspended ones too: access there may return. The caller restores the identity.
pub async fn check_recoverable(conn: &mut PgConnection, user: Uuid, organization: Uuid) -> Result<()> {
    db::identify(conn, user, None).await?;
    let (is_elsewhere, is_developer): (bool, bool) = sqlx::query_as(
        "select exists (select 1 from membership where user_id = $1 and organization_id <> $2), is_developer($1)",
    )
    .bind(user)
    .bind(organization)
    .fetch_one(conn)
    .await?;
    match (is_developer, is_elsewhere) {
        (true, _) => Err(ApiError::Conflict("developer_account")),
        (_, true) => Err(ApiError::Conflict("belongs_elsewhere")),
        _ => Ok(()),
    }
}

async fn account(conn: &mut PgConnection, email: &str) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("select auth_account_id($1)").bind(email).fetch_one(conn).await?)
}

fn is_for_developers(token: &str) -> bool {
    token.split_once('.').is_some_and(|(place, _)| place == DEVELOPER)
}

/// The email and the name of who was invited to the development team.
async fn developer_invited(conn: &mut PgConnection, token: &str) -> Result<(String, String)> {
    sqlx::query_as("select email, display_name from find_developer_invitation($1)")
        .bind(secrets::token_hash(token))
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::InvalidLink)
}

async fn accept_developer(app: &App, session: Result<Session>, request: LinkRequest) -> Result<Response> {
    let mut tx = db::begin(&app.pool, Uuid::nil(), None).await?;
    let (email, display_name) = developer_invited(&mut tx, &request.token).await?;
    let existing = account(&mut tx, &email).await?;
    tx.rollback().await?;
    let hash = if existing.is_some() { None } else { Some(hash(request.password.unwrap_or_default()).await?) };

    let mut tx = db::begin(&app.pool, Uuid::nil(), None).await?;
    let (user, session) = match (existing, hash) {
        (None, Some(hash)) => (new_account(&mut tx, None, &email, &display_name, hash).await?, None),
        (Some(user), _) => {
            let session = session?;
            if session.user != user {
                return Err(ApiError::OtherAccount);
            }
            if session.second_factor != SecondFactor::Done {
                return Err(ApiError::SecondFactorRequired);
            }
            (user, Some(session))
        }
        _ => return Err(ApiError::InvalidLink),
    };
    db::identify(&mut tx, user, None).await?;
    let is_accepted: bool = sqlx::query_scalar("select accept_developer_invitation($1)")
        .bind(secrets::token_hash(&request.token))
        .fetch_one(&mut *tx)
        .await?;
    if !is_accepted {
        return Err(ApiError::InvalidLink);
    }
    db::audit_account(&mut tx, user, "developer_joined").await?;
    let answer = match session {
        // The team needs the second factor, so what is left to do can change.
        Some(session) => {
            let session = Session::load(&mut tx, user, session.token_hash).await?;
            Json(auth::describe(&mut tx, &session).await?).into_response()
        }
        None => {
            let (token, me) = auth::open_session(&mut tx, user).await?;
            (app.cookies.set(&token), Json(me)).into_response()
        }
    };
    tx.commit().await?;
    Ok(answer)
}

async fn inspect(State(app): State<App>, Json(request): Json<LinkRequest>) -> Result<Json<LinkDetails>> {
    if recovery::is_own(&request.token) {
        return Ok(Json(recovery::inspect(&app, &request.token).await?));
    }
    if is_for_developers(&request.token) {
        let mut tx = db::begin(&app.pool, Uuid::nil(), None).await?;
        let (email, display_name) = developer_invited(&mut tx, &request.token).await?;
        let has_account = account(&mut tx, &email).await?.is_some();
        let (kind, organization) = (LinkKind::Developer, String::new());
        return Ok(Json(LinkDetails { kind, organization, email, display_name, has_account }));
    }
    let (mut tx, link) = Link::open(&app, &request.token).await?;
    let recovery = link.person.user.is_some();
    let has_account = !recovery && account(&mut tx, &link.person.email).await?.is_some();
    Ok(Json(LinkDetails {
        kind: if recovery { LinkKind::Recovery } else { LinkKind::Invitation },
        organization: link.organization_name,
        email: link.person.email,
        display_name: link.person.display_name,
        has_account,
    }))
}

async fn accept(
    State(app): State<App>,
    session: Result<Session>,
    Json(request): Json<LinkRequest>,
) -> Result<Response> {
    if recovery::is_own(&request.token) {
        // Before the slow part, so a wrong link costs nothing.
        recovery::inspect(&app, &request.token).await?;
        let hash = hash(request.password.unwrap_or_default()).await?;
        let (token, me) = recovery::accept(&app, &request.token, hash, request.language).await?;
        return Ok((app.cookies.set(&token), Json(me)).into_response());
    }
    if is_for_developers(&request.token) {
        return accept_developer(&app, session, request).await;
    }
    let (mut tx, link) = Link::open(&app, &request.token).await?;
    let joins = link.person.user.is_none() && account(&mut tx, &link.person.email).await?.is_some();
    tx.rollback().await?;
    // Slow by design, so it happens before making anyone wait.
    let hash = if joins { None } else { Some(hash(request.password.unwrap_or_default()).await?) };

    let mut tx = db::begin(&app.pool, Uuid::nil(), Some(link.organization)).await?;
    db::lock_people(&mut tx, link.organization).await?;
    // Everything is read again, now that nothing about these people can change.
    let link = link.read_again(&mut tx, &request.token).await?;
    let (cookie, me) = match (link.person.user, account(&mut tx, &link.person.email).await?, hash) {
        (Some(user), _, Some(hash)) => recover(&mut tx, &link, user, hash).await?,
        (None, None, Some(hash)) => create_account(&mut tx, &link, hash).await?,
        (None, Some(user), _) => (None, join_existing(&mut tx, &link, user, session?).await?),
        _ => return Err(ApiError::InvalidLink),
    };
    db::identify(&mut tx, me.id, Some(link.organization)).await?;
    sqlx::query("update access_link set used_at = now() where id = $1").bind(link.id).execute(&mut *tx).await?;
    let (_, language) = mail::heading(&mut tx).await?;
    tx.commit().await?;
    if link.person.user.is_some() {
        app.tell_password_changed(&me.email, &me.display_name, language);
    }
    Ok(match cookie {
        Some(token) => (app.cookies.set(&token), Json(me)).into_response(),
        None => Json(me).into_response(),
    })
}

pub(crate) async fn hash(password: String) -> Result<String> {
    if password.chars().count() < MIN_PASSWORD || password.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::Invalid("weak_password"));
    }
    secrets::hash_password(password).await
}

async fn create_account(conn: &mut PgConnection, link: &Link, hash: String) -> Result<(Option<String>, Me)> {
    let Person { email, display_name, .. } = &link.person;
    let user = new_account(conn, Some(link.organization), email, display_name, hash).await?;
    join(conn, link, user).await?;
    let (token, me) = auth::open_session(conn, user).await?;
    Ok((Some(token), me))
}

/// From here on the transaction acts as the new person.
async fn new_account(
    conn: &mut PgConnection,
    organization: Option<Uuid>,
    email: &str,
    display_name: &str,
    hash: String,
) -> Result<Uuid> {
    let user = Uuid::now_v7();
    db::identify(conn, user, organization).await?;
    sqlx::query("insert into app_user (id, email, display_name) values ($1, $2, $3)")
        .bind(user)
        .bind(email)
        .bind(display_name)
        .execute(&mut *conn)
        .await
        .map_err(taken("email_taken"))?;
    sqlx::query("insert into user_credential (user_id, password_hash) values ($1, $2)")
        .bind(user)
        .bind(hash)
        .execute(&mut *conn)
        .await?;
    Ok(user)
}

/// The account may have been created by another organization, so only its owner can accept.
async fn join_existing(conn: &mut PgConnection, link: &Link, user: Uuid, mut session: Session) -> Result<Me> {
    if session.user != user {
        return Err(ApiError::OtherAccount);
    }
    if session.second_factor != SecondFactor::Done {
        return Err(ApiError::SecondFactorRequired);
    }
    db::identify(conn, user, Some(link.organization)).await?;
    join(conn, link, user).await?;
    // Outside the organization, to see all the ones the person belongs to.
    db::identify(conn, user, None).await?;
    // Becoming an admin can require the second factor from now on.
    session = Session::load(conn, user, session.token_hash).await?;
    auth::activate(conn, &session, link.organization).await?;
    session.organization = Some(link.organization);
    auth::describe(conn, &session).await
}

async fn join(conn: &mut PgConnection, link: &Link, user: Uuid) -> Result<()> {
    // Someone already inside keeps the role decided there, not the one of an old invitation.
    let membership: Option<Uuid> = sqlx::query_scalar(
        "insert into membership (id, organization_id, user_id, role) values ($1, $2, $3, $4::member_role)
         on conflict (organization_id, user_id) do update set role = excluded.role, is_active = true
         where not membership.is_active
         returning id",
    )
    .bind(Uuid::now_v7())
    .bind(link.organization)
    .bind(user)
    .bind(link.person.role.as_str())
    .fetch_optional(&mut *conn)
    .await?;
    let membership = membership.ok_or(ApiError::Conflict("already_member"))?;
    people::replace_centers(conn, link.organization, membership, &link.person.center_ids).await?;
    db::audit(conn, link.organization, user, Deed::PersonJoined, None).await?;
    Ok(())
}

async fn recover(conn: &mut PgConnection, link: &Link, user: Uuid, hash: String) -> Result<(Option<String>, Me)> {
    // Checked again: the person may have joined another organization after the link was created.
    check_recoverable(conn, user, link.organization).await?;
    db::identify(conn, user, Some(link.organization)).await?;
    sqlx::query(
        "update user_credential set password_hash = $2, totp_secret = null, totp_confirmed_at = null,
                                    totp_last_step = 0
         where user_id = $1",
    )
    .bind(user)
    .bind(hash)
    .execute(&mut *conn)
    .await?;
    sqlx::query("update session set revoked_at = now() where user_id = $1 and revoked_at is null")
        .bind(user)
        .execute(&mut *conn)
        .await?;
    db::audit(conn, link.organization, user, Deed::AccountRecovered, None).await?;
    let (token, me) = auth::open_session(conn, user).await?;
    Ok((Some(token), me))
}

//! One-time links: joining an organization and recovering an account.
//!
//! A token starts with its organization, so finding it stays inside that organization's policies.

use aedes_domain::{
    access::{MIN_PASSWORD, Me, Role, SecondFactor},
    people::{LinkDetails, LinkKind, LinkRequest},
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
    auth::{self, MAX_PASSWORD_BYTES, Member, Session, secrets},
    db,
    error::{ApiError, Result, taken},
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

pub async fn create(conn: &mut PgConnection, member: &Member, kind: LinkKind, person: Person) -> Result<String> {
    let (secret, _) = secrets::new_token();
    let token = format!("{}.{secret}", member.organization.simple());
    let (kind, days) = match kind {
        LinkKind::Invitation => ("invitation", 7),
        LinkKind::Recovery => ("recovery", 1),
    };
    sqlx::query(
        "insert into access_link (id, organization_id, kind, token_hash, email, display_name, role, center_ids,
                                  user_id, created_by, expires_at)
         values ($1, $2, $3, $4, $5, $6, $7::member_role, $8, $9, $10, now() + make_interval(days => $11))",
    )
    .bind(Uuid::now_v7())
    .bind(member.organization)
    .bind(kind)
    .bind(secrets::token_hash(&token))
    .bind(person.email)
    .bind(person.display_name)
    .bind(person.role.as_str())
    .bind(person.center_ids)
    .bind(person.user)
    .bind(member.user)
    .bind(days)
    .execute(conn)
    .await?;
    Ok(token)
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
               and exists (select 1 from membership m where m.organization_id = $2 and m.user_id = l.created_by
                                                        and m.role = 'admin' and m.is_active)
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

/// Acts as the person to see all of their organizations, suspended ones too: access there may return.
/// The caller restores the identity.
pub async fn belongs_elsewhere(conn: &mut PgConnection, user: Uuid, organization: Uuid) -> Result<bool> {
    db::identify(conn, user, None).await?;
    Ok(sqlx::query_scalar("select exists (select 1 from membership where user_id = $1 and organization_id <> $2)")
        .bind(user)
        .bind(organization)
        .fetch_one(conn)
        .await?)
}

async fn account(conn: &mut PgConnection, email: &str) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("select auth_account_id($1)").bind(email).fetch_one(conn).await?)
}

async fn inspect(State(app): State<App>, Json(request): Json<LinkRequest>) -> Result<Json<LinkDetails>> {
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
    let (mut tx, link) = Link::open(&app, &request.token).await?;
    let joins = link.person.user.is_none() && account(&mut tx, &link.person.email).await?.is_some();
    tx.rollback().await?;
    // Slow by design, so it happens before making anyone wait.
    let hash = if joins { None } else { Some(hash(request.password).await?) };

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
    tx.commit().await?;
    Ok(match cookie {
        Some(token) => (app.cookies.set(&token), Json(me)).into_response(),
        None => Json(me).into_response(),
    })
}

async fn hash(password: Option<String>) -> Result<String> {
    let password = password.unwrap_or_default();
    if password.chars().count() < MIN_PASSWORD || password.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::Invalid("weak_password"));
    }
    secrets::hash_password(password).await
}

async fn create_account(conn: &mut PgConnection, link: &Link, hash: String) -> Result<(Option<String>, Me)> {
    let user = Uuid::now_v7();
    db::identify(conn, user, Some(link.organization)).await?;
    sqlx::query("insert into app_user (id, email, display_name) values ($1, $2, $3)")
        .bind(user)
        .bind(&link.person.email)
        .bind(&link.person.display_name)
        .execute(&mut *conn)
        .await
        .map_err(taken("email_taken"))?;
    sqlx::query("insert into user_credential (user_id, password_hash) values ($1, $2)")
        .bind(user)
        .bind(hash)
        .execute(&mut *conn)
        .await?;
    join(conn, link, user).await?;
    let (token, me) = auth::open_session(conn, user).await?;
    Ok((Some(token), me))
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
    db::audit(conn, Some(link.organization), user, "person_joined").await?;
    Ok(())
}

async fn recover(conn: &mut PgConnection, link: &Link, user: Uuid, hash: String) -> Result<(Option<String>, Me)> {
    // Checked again: the person may have joined another organization after the link was created.
    if belongs_elsewhere(conn, user, link.organization).await? {
        return Err(ApiError::Conflict("belongs_elsewhere"));
    }
    db::identify(conn, user, Some(link.organization)).await?;
    sqlx::query(
        "update user_credential set password_hash = $2, totp_secret = null, totp_confirmed_at = null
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
    db::audit(conn, Some(link.organization), user, "account_recovered").await?;
    let (token, me) = auth::open_session(conn, user).await?;
    Ok((Some(token), me))
}

//! Signing in, sessions and the second factor.

mod account;
mod attempts;
pub mod recovery;
pub mod secrets;
mod session;

use aedes_domain::access::{
    CodeRequest, Enrollment, LoginRequest, Me, OrganizationAccess, Role, SecondFactor, SelectOrganization,
};
use aedes_domain::deeds::Deed;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
};
use sqlx::PgConnection;
use totp_rs::Secret;
use uuid::Uuid;

use crate::{
    App, db,
    error::{ApiError, Result},
    organizations::RegionRow,
};
use attempts::Attempt;
pub use session::{ClientIp, Cookies, Member, Session};

/// Long enough for any passphrase, short enough to hash cheaply.
pub(crate) const MAX_PASSWORD_BYTES: usize = 256;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/totp/enroll", post(enroll))
        .route("/auth/totp", post(verify))
        .route("/me", get(me))
        .merge(account::routes())
        .merge(recovery::routes())
        .route("/me/organization", post(select_organization))
}

async fn login(State(app): State<App>, ip: ClientIp, Json(request): Json<LoginRequest>) -> Result<impl IntoResponse> {
    let email = request.email.trim().to_lowercase();
    if email.len() > 254 || request.password.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::InvalidCredentials);
    }
    let attempt = Attempt::start(&app.pool, "password", &email, ip).await?;

    let user: Option<Uuid> = sqlx::query_scalar("select auth_user_id($1)").bind(&email).fetch_one(&app.pool).await?;
    let stored: Option<String> = match user {
        Some(user) => {
            let mut tx = db::begin(&app.pool, user, None).await?;
            sqlx::query_scalar("select password_hash from user_credential where user_id = $1")
                .bind(user)
                .fetch_optional(&mut *tx)
                .await?
        }
        None => None,
    };
    let matches = secrets::verify_password(request.password, stored).await?;
    let Some(user) = user.filter(|_| matches) else {
        return Err(ApiError::InvalidCredentials);
    };

    let mut tx = db::begin(&app.pool, user, None).await?;
    let (token, me) = open_session(&mut tx, user).await?;
    db::audit_account(&mut tx, user, "signed_in").await?;
    attempt.succeed(&mut tx).await?;
    tx.commit().await?;
    Ok((app.cookies.set(&token), Json(me)))
}

/// Starts a session for a person whose identity was already proven.
pub(crate) async fn open_session(conn: &mut PgConnection, user: Uuid) -> Result<(String, Me)> {
    let (token, token_hash) = secrets::new_token();
    sqlx::query("insert into session (token_hash, user_id, expires_at) values ($1, $2, now() + interval '12 hours')")
        .bind(&token_hash)
        .bind(user)
        .execute(&mut *conn)
        .await?;
    let session = Session::load(conn, user, token_hash).await?;
    let me = describe(conn, &session).await?;
    Ok((token, me))
}

async fn logout(State(app): State<App>, session: Session) -> Result<impl IntoResponse> {
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    sqlx::query("update session set revoked_at = now() where token_hash = $1")
        .bind(&session.token_hash)
        .execute(&mut *tx)
        .await?;
    db::audit_account(&mut tx, session.user, "signed_out").await?;
    tx.commit().await?;
    Ok((StatusCode::NO_CONTENT, app.cookies.clear()))
}

async fn enroll(State(app): State<App>, session: Session) -> Result<Json<Enrollment>> {
    let secret = Secret::generate();
    let sealed = app.vault.seal(session.user, secret.as_bytes())?;
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    let updated =
        sqlx::query("update user_credential set totp_secret = $2 where user_id = $1 and totp_confirmed_at is null")
            .bind(session.user)
            .bind(sealed)
            .execute(&mut *tx)
            .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::AlreadyEnrolled);
    }
    let email: String =
        sqlx::query_scalar("select email from app_user where id = $1").bind(session.user).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    let url = secrets::totp(secret.clone(), &email)?.to_url().map_err(|_| ApiError::Internal("second factor url"))?;
    Ok(Json(Enrollment { secret: secret.to_base32(), url }))
}

async fn verify(
    State(app): State<App>,
    session: Session,
    ip: ClientIp,
    Json(request): Json<CodeRequest>,
) -> Result<impl IntoResponse> {
    let attempt = Attempt::start(&app.pool, "totp", &session.user.to_string(), ip).await?;
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    let sealed: Option<Vec<u8>> = sqlx::query_scalar("select totp_secret from user_credential where user_id = $1")
        .bind(session.user)
        .fetch_one(&mut *tx)
        .await?;
    let sealed = sealed.ok_or(ApiError::InvalidCode)?;
    let secret = app.vault.open(session.user, &sealed)?;
    let step = secrets::totp(secret, "account")?.check_current(request.code.trim()).ok_or(ApiError::InvalidCode)?;
    let step = i64::try_from(step).map_err(|_| ApiError::InvalidCode)?;

    // One statement, so two requests with the same code cannot both pass.
    let accepted = sqlx::query(
        "update user_credential
         set totp_last_step = $2, totp_confirmed_at = coalesce(totp_confirmed_at, now())
         where user_id = $1 and totp_last_step < $2 and totp_secret = $3",
    )
    .bind(session.user)
    .bind(step)
    .bind(sealed)
    .execute(&mut *tx)
    .await?;
    if accepted.rows_affected() == 0 {
        return Err(ApiError::InvalidCode);
    }

    let (token, token_hash) = secrets::new_token();
    sqlx::query("update session set token_hash = $2, mfa_verified_at = now() where token_hash = $1")
        .bind(&session.token_hash)
        .bind(&token_hash)
        .execute(&mut *tx)
        .await?;
    let session = Session::load(&mut tx, session.user, token_hash).await?;
    let me = describe(&mut tx, &session).await?;
    db::audit_account(&mut tx, session.user, "second_factor_verified").await?;
    attempt.succeed(&mut tx).await?;
    tx.commit().await?;
    Ok((app.cookies.set(&token), Json(me)))
}

async fn me(State(app): State<App>, session: Session) -> Result<Json<Me>> {
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    let me = describe(&mut tx, &session).await?;
    tx.commit().await?;
    Ok(Json(me))
}

async fn select_organization(
    State(app): State<App>,
    mut session: Session,
    Json(request): Json<SelectOrganization>,
) -> Result<Json<Me>> {
    if session.second_factor != SecondFactor::Done {
        return Err(ApiError::SecondFactorRequired);
    }
    let organization = request.organization_id;
    let mut tx = db::begin(&app.pool, session.user, None).await?;
    if !organizations(&mut tx, session.user).await?.iter().any(|o| o.id == organization) {
        return Err(ApiError::Forbidden);
    }
    activate(&mut tx, &session, organization).await?;
    session.organization = Some(organization);
    let me = describe(&mut tx, &session).await?;
    db::identify(&mut tx, session.user, Some(organization)).await?;
    db::audit(&mut tx, organization, session.user, Deed::Entered, None).await?;
    tx.commit().await?;
    Ok(Json(me))
}

pub(crate) async fn activate(conn: &mut PgConnection, session: &Session, organization: Uuid) -> Result<()> {
    sqlx::query("update session set active_organization = $2 where token_hash = $1")
        .bind(&session.token_hash)
        .bind(organization)
        .execute(conn)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Access {
    id: Uuid,
    name: String,
    role: String,
    #[sqlx(flatten)]
    region: RegionRow,
}

async fn organizations(conn: &mut PgConnection, user: Uuid) -> Result<Vec<OrganizationAccess>> {
    let rows: Vec<Access> = sqlx::query_as(
        "select o.organization_id as id, o.name, m.role::text, o.country, o.time_zone, o.language, o.units, o.area_unit,
                o.currency, o.week_start
         from membership m join organization o using (organization_id)
         where m.user_id = $1 and m.is_active and o.suspended_at is null order by o.name",
    )
    .bind(user)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|Access { id, name, role, region }| {
            let role = Role::parse(&role).ok_or(ApiError::Internal("unknown role"))?;
            Ok(OrganizationAccess { id, name, role, region: region.read()? })
        })
        .collect()
}

/// Describes the person, entering the organization when there is only one.
pub(crate) async fn describe(conn: &mut PgConnection, session: &Session) -> Result<Me> {
    let (email, display_name): (String, String) =
        sqlx::query_as("select email, display_name from app_user where id = $1")
            .bind(session.user)
            .fetch_one(&mut *conn)
            .await?;
    let mut me = Me {
        id: session.user,
        email,
        display_name,
        second_factor: session.second_factor,
        organizations: Vec::new(),
        active_organization: None,
        suspended_organizations: Vec::new(),
        is_developer: false,
    };
    if session.second_factor == SecondFactor::Done {
        me.is_developer = session.is_developer;
        me.organizations = organizations(&mut *conn, session.user).await?;
        me.suspended_organizations = sqlx::query_scalar(
            "select o.name from membership m join organization o using (organization_id)
             where m.user_id = $1 and m.is_active and o.suspended_at is not null order by o.name",
        )
        .bind(session.user)
        .fetch_all(&mut *conn)
        .await?;
        me.active_organization = session.organization.filter(|id| me.organizations.iter().any(|o| o.id == *id));
        if let (None, [only]) = (me.active_organization, me.organizations.as_slice()) {
            activate(conn, session, only.id).await?;
            me.active_organization = Some(only.id);
        }
    }
    Ok(me)
}

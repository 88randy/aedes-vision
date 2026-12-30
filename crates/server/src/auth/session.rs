//! Who is asking, and in which organization.

use std::net::{IpAddr, SocketAddr};

use aedes_domain::access::{Role, SecondFactor};
use aedes_domain::deeds::Deed;
use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{HeaderMap, header, request::Parts},
    response::AppendHeaders,
};
use sqlx::PgConnection;
use uuid::Uuid;

use super::secrets;
use crate::{
    App, db,
    error::{ApiError, Result},
};

#[derive(Clone, Copy)]
pub struct Cookies {
    pub secure: bool,
}

type SetCookie = AppendHeaders<[(header::HeaderName, String); 1]>;

impl Cookies {
    /// Browsers only accept the __Host- prefix over HTTPS, which development does not use.
    fn name(self) -> &'static str {
        if self.secure { "__Host-aedes" } else { "aedes" }
    }

    pub fn set(self, token: &str) -> SetCookie {
        self.header(token, 12 * 60 * 60)
    }

    pub fn clear(self) -> SetCookie {
        self.header("", 0)
    }

    fn header(self, value: &str, max_age: u32) -> SetCookie {
        let secure = if self.secure { "; Secure" } else { "" };
        let cookie = format!("{}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}", self.name());
        AppendHeaders([(header::SET_COOKIE, cookie)])
    }

    fn read(self, headers: &HeaderMap) -> Option<&str> {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .find_map(|(name, value)| (name == self.name()).then_some(value))
    }
}

pub struct Session {
    pub user: Uuid,
    pub token_hash: Vec<u8>,
    pub second_factor: SecondFactor,
    pub organization: Option<Uuid>,
    pub is_developer: bool,
}

impl Session {
    pub(crate) async fn load(conn: &mut PgConnection, user: Uuid, token_hash: Vec<u8>) -> Result<Self> {
        let (organization, verified, enrolled, is_admin, is_developer): (Option<Uuid>, bool, bool, bool, bool) =
            sqlx::query_as(
                "select s.active_organization, s.mfa_verified_at is not null, c.totp_confirmed_at is not null,
                    exists (select 1 from membership m where m.user_id = $2 and m.is_active and m.role = 'admin'),
                    is_developer($2)
             from session s join user_credential c on c.user_id = s.user_id
             where s.token_hash = $1",
            )
            .bind(&token_hash)
            .bind(user)
            .fetch_optional(conn)
            .await?
            .ok_or(ApiError::Unauthenticated)?;
        let second_factor = SecondFactor::pending(is_admin || is_developer, enrolled, verified);
        Ok(Self { user, token_hash, second_factor, organization, is_developer })
    }
}

impl FromRequestParts<App> for Session {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let token = app.cookies.read(&parts.headers).ok_or(ApiError::Unauthenticated)?;
        let token_hash = secrets::token_hash(token);
        let user: Option<Uuid> =
            sqlx::query_scalar("select auth_session_user($1)").bind(&token_hash).fetch_one(&app.pool).await?;
        let user = user.ok_or(ApiError::Unauthenticated)?;
        let mut tx = db::begin(&app.pool, user, None).await?;
        Self::load(&mut tx, user, token_hash).await
    }
}

/// A person working in an organization. Required by every handler that touches its data.
pub struct Member {
    pub user: Uuid,
    pub organization: Uuid,
    pub membership: Uuid,
    pub role: Role,
}

impl Member {
    pub fn require(&self, roles: &[Role]) -> Result<()> {
        if roles.contains(&self.role) { Ok(()) } else { Err(ApiError::Forbidden) }
    }

    /// Centers outside the person's reach look like they do not exist.
    pub async fn require_center(&self, conn: &mut PgConnection, center: Uuid) -> Result<()> {
        let allowed: bool = sqlx::query_scalar(
            "select exists (select 1 from center where id = $1)
                and ($2 or exists (select 1 from membership_center where center_id = $1 and membership_id = $3))",
        )
        .bind(center)
        .bind(self.role.covers_every_center())
        .bind(self.membership)
        .fetch_one(conn)
        .await?;
        if allowed { Ok(()) } else { Err(ApiError::NotFound) }
    }

    pub async fn begin(&self, app: &App) -> Result<db::Tx> {
        Ok(db::begin(&app.pool, self.user, Some(self.organization)).await?)
    }

    /// Writes down what this person did.
    pub async fn did(&self, conn: &mut PgConnection, deed: Deed) -> sqlx::Result<()> {
        db::audit(conn, self.organization, self.user, deed, None).await
    }

    pub async fn did_to(&self, conn: &mut PgConnection, deed: Deed, name: &str) -> sqlx::Result<()> {
        db::audit(conn, self.organization, self.user, deed, Some(name)).await
    }

    /// Like `did_to`, when only the id is at hand. `name` finds the code or the name with it.
    pub async fn did_with(
        &self,
        conn: &mut PgConnection,
        deed: Deed,
        name: &'static str,
        id: impl Into<Option<Uuid>>,
    ) -> sqlx::Result<()> {
        let name: Option<String> = sqlx::query_scalar(name).bind(id.into()).fetch_optional(&mut *conn).await?;
        db::audit(conn, self.organization, self.user, deed, name.as_deref()).await
    }
}

impl FromRequestParts<App> for Member {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let session = Session::from_request_parts(parts, app).await?;
        if session.second_factor != SecondFactor::Done {
            return Err(ApiError::SecondFactorRequired);
        }
        let organization = session.organization.ok_or(ApiError::NoOrganization)?;
        let mut tx = db::begin(&app.pool, session.user, Some(organization)).await?;
        let (membership, role): (Uuid, String) = sqlx::query_as(
            "select id, role::text from membership
             where organization_id = $1 and user_id = $2 and is_active and is_organization_open($1)",
        )
        .bind(organization)
        .bind(session.user)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NoOrganization)?;
        let role = Role::parse(&role).ok_or(ApiError::Internal("unknown role"))?;
        Ok(Self { user: session.user, organization, membership, role })
    }
}

#[derive(Clone, Copy)]
pub struct ClientIp(pub IpAddr);

impl ClientIp {
    /// One IPv6 customer controls at least a /64, so the whole network counts as one place.
    fn new(ip: IpAddr) -> Self {
        Self(match ip.to_canonical() {
            IpAddr::V6(v6) => IpAddr::V6((v6.to_bits() & !u128::from(u64::MAX)).into()),
            v4 => v4,
        })
    }
}

impl FromRequestParts<App> for ClientIp {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        if app.behind_proxy {
            // The last address is the one our own proxy added; earlier ones can be forged.
            let forwarded = parts.headers.get_all("x-forwarded-for").iter().next_back();
            if let Some(ip) = forwarded
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit(',').next())
                .and_then(|value| value.trim().parse().ok())
            {
                return Ok(Self::new(ip));
            }
        }
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().ok_or(ApiError::Internal("client address"))?;
        Ok(Self::new(peer.0.ip()))
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::ClientIp;

    #[test]
    fn addresses_of_one_customer_count_as_one() {
        for (given, expected) in [
            ("203.0.113.7", "203.0.113.7"),
            ("::ffff:203.0.113.7", "203.0.113.7"),
            ("2001:db8:1:2:3:4:5:6", "2001:db8:1:2::"),
        ] {
            let given: Result<IpAddr, _> = given.parse();
            assert_eq!(given.map(|ip| ClientIp::new(ip).0.to_string()), Ok(expected.to_owned()));
        }
    }
}

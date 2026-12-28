//! A client that talks to the API as a browser would.
#![allow(dead_code, clippy::unwrap_used)]

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

use aedes_domain::access::{Enrollment, ErrorBody};
use aedes_server::{App, admin, auth::secrets, photos::Photos, router};
use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use object_store::{memory::InMemory, path::Path};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower::ServiceExt;
use uuid::Uuid;

pub const PASSWORD: &str = "una frase larga de prueba";

static PHOTOS: LazyLock<Photos> = LazyLock::new(|| Photos::new(Arc::new(InMemory::new()), Path::default()));

pub struct Client {
    app: Router,
    pub cookie: Option<String>,
    pub forwarded: Option<String>,
    /// The token of a phone.
    pub bearer: Option<String>,
    pub ip: IpAddr,
}

pub struct Reply {
    pub status: StatusCode,
    pub body: Value,
}

impl Reply {
    pub fn read<T: DeserializeOwned>(self) -> T {
        assert_eq!(self.status, StatusCode::OK, "{}", self.body);
        serde_json::from_value(self.body).unwrap()
    }

    pub fn fails(self, status: StatusCode, code: &str) {
        assert_eq!(self.status, status, "{}", self.body);
        assert_eq!(serde_json::from_value::<ErrorBody>(self.body).unwrap().code, code);
    }
}

impl Client {
    pub async fn new(pool: &PgPool) -> Self {
        Self::connect(pool, false).await
    }

    pub async fn connect(pool: &PgPool, behind_proxy: bool) -> Self {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .after_connect(|conn, _| {
                Box::pin(async move { sqlx::query("set role aedes_app").execute(conn).await.map(|_| ()) })
            })
            .connect_with((*pool.connect_options()).clone())
            .await
            .unwrap();
        let app = router(App::new(pool, [7; 32], true, behind_proxy, PHOTOS.clone()), None);
        Self { app, cookie: None, forwarded: None, bearer: None, ip: [10, 0, 0, 1].into() }
    }

    pub async fn send(&mut self, request: axum::http::request::Builder, body: Body) -> Reply {
        let mut request = request.header(header::CONTENT_TYPE, "application/json");
        if let Some(cookie) = &self.cookie {
            request = request.header(header::COOKIE, cookie);
        }
        if let Some(token) = &self.bearer {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(forwarded) = &self.forwarded {
            request = request.header("x-forwarded-for", forwarded);
        }
        let mut request = request.body(body).unwrap();
        request.extensions_mut().insert(ConnectInfo(SocketAddr::new(self.ip, 1)));
        let response = self.app.clone().oneshot(request).await.unwrap();
        if let Some(cookie) = response.headers().get(header::SET_COOKIE) {
            let cookie = cookie.to_str().unwrap();
            for attribute in ["__Host-", "HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
                assert!(cookie.contains(attribute), "{cookie}");
            }
            self.cookie = Some(cookie.split(';').next().unwrap().to_owned());
        }
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Reply { status, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
    }

    pub async fn put(&mut self, path: &str, body: Value) -> Reply {
        self.send(Request::put(path).header("x-aedes", "1"), Body::from(body.to_string())).await
    }

    pub async fn get(&mut self, path: &str) -> Reply {
        self.send(Request::get(path), Body::empty()).await
    }

    pub async fn post(&mut self, path: &str, body: Value) -> Reply {
        self.send(Request::post(path).header("x-aedes", "1"), Body::from(body.to_string())).await
    }

    pub async fn login(&mut self, email: &str, password: &str) -> Reply {
        self.post("/api/auth/login", json!({ "email": email, "password": password })).await
    }
}

/// Waits until this many requests are stopped by a lock, so a race happens in a known order.
pub async fn blocked(pool: &PgPool, requests: i64) {
    for _ in 0..500 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting >= requests {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the requests never waited");
}

pub async fn person(pool: &PgPool, organization: &str, email: &str, role: &str) -> Uuid {
    let organization =
        admin::create_admin(pool, organization, &format!("root-{email}"), "Root", PASSWORD).await.unwrap();
    join(pool, organization, email, role).await;
    organization
}

/// Adds a person, or an existing one, to an organization that has centers C1 and C2; C1 is assigned.
pub async fn join(pool: &PgPool, organization: Uuid, email: &str, role: &str) {
    let mut tx = pool.begin().await.unwrap();
    let user: Uuid = sqlx::query_scalar(
        "insert into app_user (id, email, display_name) values ($1, $2, 'Persona')
         on conflict (email) do update set email = excluded.email returning id",
    )
    .bind(Uuid::now_v7())
    .bind(email)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let hash = secrets::hash_password(PASSWORD.into()).await.unwrap();
    sqlx::query("insert into user_credential (user_id, password_hash) values ($1, $2) on conflict do nothing")
        .bind(user)
        .bind(hash)
        .execute(&mut *tx)
        .await
        .unwrap();
    let membership = Uuid::now_v7();
    sqlx::query("insert into membership (id, organization_id, user_id, role) values ($1, $2, $3, $4::member_role)")
        .bind(membership)
        .bind(organization)
        .bind(user)
        .bind(role)
        .execute(&mut *tx)
        .await
        .unwrap();
    for code in ["C1", "C2"] {
        sqlx::query(
            "insert into center (id, organization_id, code, name) values ($1, $2, $3, $3) on conflict do nothing",
        )
        .bind(Uuid::now_v7())
        .bind(organization)
        .bind(code)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    sqlx::query(
        "insert into membership_center (organization_id, membership_id, center_id)
         select $1, $2, id from center where organization_id = $1 and code = 'C1'",
    )
    .bind(organization)
    .bind(membership)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

pub fn code(enrollment: &Enrollment, steps_ahead: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let secret = totp_rs::Secret::try_from_base32(&enrollment.secret).unwrap();
    secrets::totp(secret, "x@example.test").unwrap().generate(now + 30 * steps_ahead).to_string()
}

/// An organization with an admin who already passed the second factor.
pub async fn admin(pool: &PgPool, organization: &str, email: &str) -> (Client, Uuid) {
    let id = admin::create_admin(pool, organization, email, "Admin", PASSWORD).await.unwrap();
    let mut client = Client::new(pool).await;
    client.login(email, PASSWORD).await;
    let enrollment: Enrollment = client.post("/api/auth/totp/enroll", json!({})).await.read();
    client.post("/api/auth/totp", json!({ "code": code(&enrollment, 0) })).await.read::<Value>();
    (client, id)
}

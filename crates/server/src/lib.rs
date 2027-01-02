//! HTTP API for the web interface and the field app.

pub mod admin;
mod apk;
mod apps;
mod assignments;
pub mod auth;
mod blocks;
mod board;
mod centers;
mod cities;
pub mod cleaning;
mod coverage;
pub mod db;
mod deeds;
pub mod demo;
mod dengue;
pub mod developer;
mod devices;
pub mod error;
mod field;
mod filters;
pub mod heat;
mod history;
mod incidents;
mod inventory;
mod lab;
mod labels;
pub mod letters;
mod links;
pub mod mail;
mod messages;
mod monitoring;
mod motorcycles;
mod notices;
mod organizations;
mod people;
pub mod photos;
mod points;
mod programme;
pub mod push;
mod records;
mod releases;
mod report;
mod results;
mod reviews;
mod sheet;
mod signatures;
pub mod streets;
mod suppression;
mod territory;
mod traps;
pub mod weather;
pub mod web;
mod wolbachia;

use std::{path::Path, sync::Arc};

use axum::{
    Router,
    extract::Request,
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use sqlx::PgPool;
use tower_http::{limit::RequestBodyLimitLayer, set_header::SetResponseHeaderLayer, trace::TraceLayer};

use auth::{Cookies, secrets::Vault};
use error::{ApiError, Result};
use mail::Mail;
use photos::Photos;
use push::Push;
use streets::Streets;
use weather::Service;
use web::Web;

#[derive(Clone)]
pub struct App {
    pool: PgPool,
    vault: Vault,
    cookies: Cookies,
    behind_proxy: bool,
    photos: Photos,
    weather: Option<Service>,
    streets: Option<Arc<Streets>>,
    push: Option<Arc<Push>>,
    mail: Option<Mail>,
}

impl App {
    pub fn new(pool: PgPool, secret_key: [u8; 32], secure_cookies: bool, behind_proxy: bool, photos: Photos) -> Self {
        Self {
            pool,
            vault: Vault::new(secret_key),
            cookies: Cookies { secure: secure_cookies },
            behind_proxy,
            photos,
            weather: None,
            streets: None,
            push: None,
            mail: None,
        }
    }

    pub fn with_weather(self, weather: Option<Service>) -> Self {
        Self { weather, ..self }
    }

    pub fn with_streets(self, streets: Option<Streets>) -> Self {
        Self { streets: streets.map(Arc::new), ..self }
    }

    pub fn with_push(self, push: Option<Push>) -> Self {
        Self { push: push.map(Arc::new), ..self }
    }

    pub fn with_mail(self, mail: Option<Mail>) -> Self {
        Self { mail, ..self }
    }

    pub fn tells_phones(&self) -> bool {
        self.push.is_some()
    }

    /// After saving a place, because it can be where there are no streets yet.
    fn look_at_streets(&self) {
        if let Some(streets) = &self.streets {
            streets.look();
        }
    }
}

pub fn router(app: App, web: Option<Web>, files: Option<&Path>) -> Router {
    let api = Router::new()
        .merge(auth::routes())
        .merge(centers::routes())
        .merge(organizations::routes())
        .merge(developer::routes())
        .merge(apps::routes())
        .merge(people::routes())
        .merge(records::routes())
        .merge(links::routes())
        .merge(points::routes())
        .merge(assignments::routes())
        .merge(blocks::routes())
        .merge(board::routes())
        .merge(labels::routes())
        .merge(traps::routes())
        .merge(devices::routes())
        .merge(lab::routes())
        .merge(releases::routes())
        .merge(results::routes())
        .merge(report::routes())
        .merge(incidents::routes())
        .merge(messages::routes())
        .merge(notices::routes())
        .merge(deeds::routes())
        .merge(push::routes())
        .merge(motorcycles::routes())
        .merge(signatures::routes())
        .merge(wolbachia::routes())
        .merge(coverage::routes())
        .merge(programme::routes())
        .merge(monitoring::routes())
        .merge(dengue::routes())
        .merge(weather::routes())
        .merge(streets::routes())
        .merge(cities::routes())
        .merge(reviews::routes())
        .merge(filters::routes())
        .merge(history::routes())
        .merge(suppression::routes())
        .merge(territory::routes())
        .merge(inventory::routes())
        .merge(field::routes())
        // Room for the marks of the fullest paddle, or for assigning every point of a large center.
        .layer(RequestBodyLimitLayer::new(256 * 1024))
        .merge(points::import_route())
        .merge(dengue::import_route())
        .merge(territory::large_routes())
        .merge(field::sync_route())
        .merge(lab::photo_route())
        .merge(wolbachia::upload_route())
        .merge(apps::upload_route())
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn(require_app_header))
        .layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-store")));
    let mut router = Router::new().nest("/api", api).route("/health", get(health)).with_state(app);
    if let Some(files) = files {
        router = router.nest_service("/files", web::files(files));
    }
    let mut script_hashes = String::new();
    if let Some(web) = web {
        router = router.merge(web.router);
        script_hashes = web.script_hashes;
    }
    let policy = format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'{script_hashes}; img-src 'self' data: blob:; \
         worker-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
    );
    let policy = HeaderValue::from_str(&policy).unwrap_or(HeaderValue::from_static("default-src 'none'"));
    router = router.layer(SetResponseHeaderLayer::overriding(header::CONTENT_SECURITY_POLICY, policy));
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::STRICT_TRANSPORT_SECURITY, "max-age=31536000"),
        (HeaderName::from_static("permissions-policy"), "camera=(self), geolocation=(self), microphone=()"),
    ] {
        router = router.layer(SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value)));
    }
    router.layer(TraceLayer::new_for_http())
}

/// Other sites cannot send this header without permission, which stops forged requests.
async fn require_app_header(request: Request, next: Next) -> Result<Response> {
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    if !reads && !request.headers().contains_key("x-aedes") {
        return Err(ApiError::Forbidden);
    }
    Ok(next.run(request).await)
}

async fn health(axum::extract::State(app): axum::extract::State<App>) -> Result<StatusCode> {
    sqlx::query("select 1").execute(&app.pool).await?;
    Ok(StatusCode::OK)
}

//! The field app in a browser, with the real storage and sending. For development and tests.
//!
//! `DATA=/tmp/phone LISTEN=127.0.0.1:8090 cargo run -p aedes-field --example browser`

use std::{env, path::Path, sync::Arc, thread, time::Duration};

use aedes_field::{Field, Http};
use axum::{
    Router,
    extract::{Path as Param, State},
    http::StatusCode,
    routing::{get, post},
};
use tower_http::services::ServeDir;

type Phone = Arc<Field<Http>>;

async fn call(State(phone): State<Phone>, Param(name): Param<String>, body: String) -> (StatusCode, String) {
    let answer = tokio::task::spawn_blocking(move || {
        let answer = phone.call_text(&name, &body);
        // Here nothing can stop the recording.
        phone.set_recording(true);
        answer
    })
    .await;
    match answer {
        Ok(Ok(text)) => (StatusCode::OK, text),
        Ok(Err(code)) => (StatusCode::BAD_REQUEST, code),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "storage".to_owned()),
    }
}

async fn map(State(phone): State<Phone>, Param((offset, length)): Param<(u64, u64)>) -> (StatusCode, Vec<u8>) {
    phone.map_bytes(offset, length).map_or((StatusCode::NO_CONTENT, Vec::new()), |bytes| (StatusCode::OK, bytes))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data = env::var("DATA")?;
    let phone: Phone = Arc::new(Field::open(&Path::new(&data).join("field.db"), &[7; 32], Http::default())?);
    let sender = phone.clone();
    thread::spawn(move || {
        loop {
            let _ = sender.sync();
            sender.wait(Duration::from_secs(2));
        }
    });
    let web = env::var("WEB_DIR").unwrap_or_else(|_| "dist-field".to_owned());
    let app = Router::new()
        .route("/call/{name}", post(call))
        .route("/map/{offset}/{length}", get(map))
        .with_state(phone)
        .fallback_service(ServeDir::new(web));
    let listener = tokio::net::TcpListener::bind(env::var("LISTEN")?).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

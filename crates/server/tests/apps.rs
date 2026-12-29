//! Versions of the phone app: who sends them, which phones receive them and what each one gets.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    app::{AppUpdate, AppVersion, AppVersionDetail, FirstApp},
    field::Device,
};
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::{Client, admin, connect, developer, field_person};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const APPS: &str = "/api/developer/apps";
const V1: &[u8] = include_bytes!("apk/v1.apk");
const V2: &[u8] = include_bytes!("apk/v2.apk");
const V3: &[u8] = include_bytes!("apk/v3.apk");

fn has(name: &str, code: i64) -> Value {
    json!({ "name": name, "code": code, "problem": null })
}

/// An organization with a connected phone.
async fn phone(pool: &PgPool, name: &str) -> (Client, Client, Uuid, Uuid) {
    let (mut boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "N" })).await.read::<Center>().id;
    let person = field_person(pool, &mut boss, name, center).await;
    let (phone, id) = connect(pool, &mut boss, person, "visits").await;
    (boss, phone, organization, id)
}

async fn next(phone: &mut Client, name: &str, code: i64) -> Option<AppUpdate> {
    phone.post("/api/field/app", has(name, code)).await.read()
}

async fn file(client: &Client, path: &str, from: Option<usize>) -> (StatusCode, Vec<u8>) {
    let mut request = Request::get(path);
    if let Some(token) = &client.bearer {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(from) = from {
        request = request.header(header::RANGE, format!("bytes={from}-"));
    }
    let response = client.app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    (response.status(), response.into_body().collect().await.unwrap().to_bytes().to_vec())
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_version_goes_to_one_phone_then_to_a_company_then_to_all(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let (mut boss, mut north, organization, moto) = phone(&pool, "norte").await;
    let (_, mut south, ..) = phone(&pool, "sur").await;
    let v1: Uuid = dev.upload(APPS, V1).await.read();
    let path = format!("{APPS}/{v1}");
    dev.put(&path, json!({ "notes": " Más rápida ", "is_required": false, "is_stopped": false })).await.read::<()>();
    assert_eq!(next(&mut north, "0.1.0", 1_000).await, None, "uploading sends it to nobody");
    assert_eq!(file(&north, &format!("/api/field/app/{v1}"), None).await.0, StatusCode::NOT_FOUND);

    let send = format!("{path}/send");
    dev.post(&send, json!({ "to": "phone", "id": moto })).await.read::<()>();
    let update = next(&mut north, "0.1.0", 1_000).await.unwrap();
    assert_eq!((update.id, &*update.name, &*update.notes), (v1, "1.0.0", "Más rápida"));
    assert_eq!(update.size, i64::try_from(V1.len()).unwrap());
    assert_eq!(next(&mut south, "0.1.0", 1_000).await, None);

    // The whole file, what was missing of it, and nothing past its end.
    let download = format!("/api/field/app/{v1}");
    assert_eq!(file(&north, &download, None).await, (StatusCode::OK, V1.to_vec()));
    assert_eq!(file(&north, &download, Some(100)).await, (StatusCode::PARTIAL_CONTENT, V1[100..].to_vec()));
    assert_eq!(file(&north, &download, Some(V1.len())).await.0, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(file(&south, &download, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(file(&boss, &download, None).await.0, StatusCode::UNAUTHORIZED);

    let detail: AppVersionDetail = dev.get(&path).await.read();
    assert_eq!((detail.version.sent, detail.version.updated, detail.phones.len()), (1, 0, 2));
    let report = json!({ "name": "0.1.0", "code": 1_000, "problem": "storage" });
    north.post("/api/field/app", report).await.read::<Option<AppUpdate>>();
    assert_eq!(dev.get(APPS).await.read::<Vec<AppVersion>>()[0].failed, 1);
    let seen = boss.get("/api/devices").await.read::<Vec<Device>>().remove(0);
    assert_eq!((seen.app_name.as_deref(), seen.has_app_problem), (Some("0.1.0"), true));
    assert_eq!(next(&mut north, "1.0.0", 1_000_000).await, None);
    let version = dev.get(APPS).await.read::<Vec<AppVersion>>().remove(0);
    assert_eq!((version.sent, version.updated, version.failed), (1, 1, 0));

    // A company, and then everyone. New phones can install it only then.
    let v2: Uuid = dev.upload(APPS, V2).await.read();
    let send = format!("{APPS}/{v2}/send");
    dev.post(&send, json!({ "to": "client", "id": organization })).await.read::<()>();
    assert_eq!(next(&mut north, "1.0.0", 1_000_000).await.unwrap().id, v2);
    assert_eq!(next(&mut south, "0.1.0", 1_000).await, None);
    assert_eq!(boss.get("/api/devices/app").await.read::<Option<FirstApp>>(), None);
    let stranger = Client::new(&pool).await;
    assert_eq!(file(&stranger, "/api/aedes-vision.apk", None).await.0, StatusCode::NOT_FOUND);
    dev.post(&send, json!({ "to": "everyone" })).await.read::<()>();
    assert_eq!(next(&mut south, "0.1.0", 1_000).await.unwrap().id, v2);
    assert_eq!(boss.get("/api/devices/app").await.read::<Option<FirstApp>>().unwrap().name, "1.1.0");
    assert_eq!(file(&stranger, "/api/aedes-vision.apk", None).await, (StatusCode::OK, V2.to_vec()));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_bad_version_is_stopped_and_a_required_one_is_never_skipped(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let (_, mut phone, ..) = phone(&pool, "norte").await;
    let mut ids = Vec::new();
    for apk in [V1, V2, V3] {
        let id: Uuid = dev.upload(APPS, apk).await.read();
        dev.post(&format!("{APPS}/{id}/send"), json!({ "to": "everyone" })).await.read::<()>();
        ids.push(id);
    }
    let set = |required: bool, stopped: bool| json!({ "notes": "", "is_required": required, "is_stopped": stopped });
    let [_, second, third] = ids[..] else { panic!("three versions") };
    assert!(!next(&mut phone, "0.1.0", 1_000).await.unwrap().is_required);
    dev.put(&format!("{APPS}/{second}"), set(true, false)).await.read::<()>();
    let update = next(&mut phone, "0.1.0", 1_000).await.unwrap();
    assert_eq!((update.id, update.is_required), (third, true));
    assert!(!next(&mut phone, "1.1.0", 1_001_000).await.unwrap().is_required);

    dev.put(&format!("{APPS}/{third}"), set(false, true)).await.read::<()>();
    assert_eq!(next(&mut phone, "0.1.0", 1_000).await.unwrap().id, second);
    assert_eq!(next(&mut phone, "1.1.0", 1_001_000).await, None);
    assert_eq!(file(&phone, &format!("/api/field/app/{third}"), None).await.0, StatusCode::NOT_FOUND);
    dev.post(&format!("{APPS}/{third}/send"), json!({ "to": "everyone" }))
        .await
        .fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_a_genuine_newer_application_is_accepted(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    dev.upload(APPS, b"nada").await.fails(StatusCode::UNPROCESSABLE_ENTITY, "unsigned_app");
    dev.upload(APPS, include_bytes!("apk/other.apk")).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "other_app");
    let v2: Uuid = dev.upload(APPS, V2).await.read();
    for old in [V1, V2] {
        dev.upload(APPS, old).await.fails(StatusCode::CONFLICT, "old_app");
    }
    let stranger: &[u8] = include_bytes!("apk/stranger.apk");
    dev.upload(APPS, stranger).await.fails(StatusCode::CONFLICT, "other_signature");
    assert_eq!(dev.get(APPS).await.read::<Vec<AppVersion>>().len(), 1);
    // When the first one had the wrong signature.
    let stopped = json!({ "notes": "", "is_required": false, "is_stopped": true });
    dev.put(&format!("{APPS}/{v2}"), stopped).await.read::<()>();
    dev.upload(APPS, stranger).await.read::<Uuid>();
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_the_development_team_sends_versions(pool: PgPool) {
    let mut dev = developer(&pool, "dev@taller.test").await;
    let (mut boss, mut phone, _, moto) = phone(&pool, "norte").await;
    let id: Uuid = dev.upload(APPS, V1).await.read();
    let path = format!("{APPS}/{id}");
    let change = json!({ "notes": "", "is_required": true, "is_stopped": false });
    for client in [&mut boss, &mut phone] {
        for reply in [
            client.get(APPS).await,
            client.get(&path).await,
            client.upload(APPS, V2).await,
            client.put(&path, change.clone()).await,
            client.post(&format!("{path}/send"), json!({ "to": "phone", "id": moto })).await,
        ] {
            assert!([StatusCode::FORBIDDEN, StatusCode::UNAUTHORIZED].contains(&reply.status));
        }
    }
    boss.post("/api/field/app", has("0.1.0", 1_000)).await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    let long = "x".repeat(41);
    phone.post("/api/field/app", has(&long, 1)).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_record");
}

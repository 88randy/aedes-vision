//! Signing in, the second factor and choosing an organization, through the HTTP API.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::access::{Center, Enrollment, Me, SecondFactor};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Client, PASSWORD, code, join, person};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrations = "../../migrations")]
async fn signing_in_and_out(pool: PgPool) {
    let organization = person(&pool, "Norte", "ana@example.test", "supervisor").await;
    let mut client = Client::new(&pool).await;
    client.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");

    // Capital letters and spaces around the email are forgiven.
    let me: Me = client.login(" Ana@Example.test ", PASSWORD).await.read();
    assert_eq!(me.second_factor, SecondFactor::Done);
    assert_eq!(me.active_organization, Some(organization), "a single organization is chosen automatically");
    assert_eq!(client.get("/api/me").await.read::<Me>(), me);

    let cookie = client.cookie.clone();
    assert_eq!(client.post("/api/auth/logout", json!({})).await.status, StatusCode::NO_CONTENT);
    client.cookie = cookie;
    client.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
}

#[sqlx::test(migrations = "../../migrations")]
async fn unknown_people_and_wrong_passwords_look_the_same(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", "incorrecta").await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
    client.login("nadie@example.test", "incorrecta").await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
}

#[sqlx::test(migrations = "../../migrations")]
async fn deactivated_people_lose_access_immediately(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    sqlx::query("update app_user set is_active = false where email = 'ana@example.test'").execute(&pool).await.unwrap();
    client.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    client.login("ana@example.test", PASSWORD).await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
}

#[sqlx::test(migrations = "../../migrations")]
async fn removed_members_lose_the_organization_immediately(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    client.get("/api/centers").await.read::<Vec<Center>>();
    sqlx::query("update membership set is_active = false where role = 'field'").execute(&pool).await.unwrap();
    client.get("/api/centers").await.fails(StatusCode::FORBIDDEN, "no_organization");
}

#[sqlx::test(migrations = "../../migrations")]
async fn expired_sessions_stop_working(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    sqlx::query("update session set expires_at = now()").execute(&pool).await.unwrap();
    client.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
}

#[sqlx::test(migrations = "../../migrations")]
async fn guessing_is_limited_per_device_and_retries_do_not_extend_it(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    let mut client = Client::new(&pool).await;
    for _ in 0..5 {
        client.login("ana@example.test", "incorrecta").await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
    }
    for _ in 0..3 {
        client.login("ana@example.test", PASSWORD).await.fails(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts");
    }
    // The real person is not locked out from another place.
    client.ip = [10, 0, 0, 2].into();
    client.login("ana@example.test", PASSWORD).await.read::<Me>();

    client.ip = [10, 0, 0, 1].into();
    sqlx::query(
        "update login_attempt set attempted_at = attempted_at - interval '16 minutes' where outcome = 'failed'",
    )
    .execute(&pool)
    .await
    .unwrap();
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
}

#[sqlx::test(migrations = "../../migrations")]
async fn admins_get_nothing_before_the_second_factor(pool: PgPool) {
    let organization = person(&pool, "Norte", "ana@example.test", "admin").await;
    let mut client = Client::new(&pool).await;
    let me: Me = client.login("ana@example.test", PASSWORD).await.read();
    assert_eq!(me.second_factor, SecondFactor::Enroll);
    assert!(me.organizations.is_empty() && me.active_organization.is_none());
    client.get("/api/centers").await.fails(StatusCode::FORBIDDEN, "second_factor_required");
    client
        .post("/api/me/organization", json!({ "organization_id": organization }))
        .await
        .fails(StatusCode::FORBIDDEN, "second_factor_required");

    let enrollment: Enrollment = client.post("/api/auth/totp/enroll", json!({})).await.read();
    client.post("/api/auth/totp", json!({ "code": "000000x" })).await.fails(StatusCode::UNAUTHORIZED, "invalid_code");
    let before = client.cookie.clone();
    let first = code(&enrollment, 0);
    let me: Me = client.post("/api/auth/totp", json!({ "code": first })).await.read();
    assert_eq!(me.second_factor, SecondFactor::Done);
    assert_eq!(me.active_organization, Some(organization));
    assert_ne!(client.cookie, before, "gaining access changes the session token");
    assert_eq!(client.get("/api/centers").await.read::<Vec<Center>>().len(), 2);

    // Once enrolled, the secret cannot be replaced and a used code is worthless.
    client.post("/api/auth/totp/enroll", json!({})).await.fails(StatusCode::CONFLICT, "already_enrolled");
    let mut other = Client::new(&pool).await;
    let me: Me = other.login("ana@example.test", PASSWORD).await.read();
    assert_eq!(me.second_factor, SecondFactor::Verify);
    other.post("/api/auth/totp/enroll", json!({})).await.fails(StatusCode::CONFLICT, "already_enrolled");
    other.post("/api/auth/totp", json!({ "code": first })).await.fails(StatusCode::UNAUTHORIZED, "invalid_code");
    other.post("/api/auth/totp", json!({ "code": code(&enrollment, 1) })).await.read::<Me>();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_person_only_enters_own_organizations(pool: PgPool) {
    let north = person(&pool, "Norte", "ana@example.test", "lab").await;
    let south = person(&pool, "Sur", "luz@example.test", "lab").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    client
        .post("/api/me/organization", json!({ "organization_id": south }))
        .await
        .fails(StatusCode::FORBIDDEN, "forbidden");

    join(&pool, south, "ana@example.test", "supervisor").await;
    let me: Me = client.post("/api/me/organization", json!({ "organization_id": south })).await.read();
    assert_eq!(me.active_organization, Some(south));
    assert_eq!(me.organizations.len(), 2);

    // With several organizations, a new session asks which one.
    let me: Me = Client::new(&pool).await.login("ana@example.test", PASSWORD).await.read();
    assert_eq!(me.active_organization, None);
    assert!(me.organizations.iter().any(|o| o.id == north));
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_see_assigned_centers_only(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "supervisor").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    let centers: Vec<Center> = client.get("/api/centers").await.read();
    assert_eq!(centers.iter().map(|c| c.code.as_str()).collect::<Vec<_>>(), ["C1"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn changes_need_the_application_header(pool: PgPool) {
    let mut client = Client::new(&pool).await;
    client.send(Request::post("/api/auth/logout"), Body::from("{}")).await.fails(StatusCode::FORBIDDEN, "forbidden");
}

/// Failures stored directly, because hashing thousands of passwords would take minutes.
async fn failures(pool: &PgPool, count: i32, subject: &str, address: &str) {
    sqlx::query(
        "insert into login_attempt (id, kind, subject, ip)
         select gen_random_uuid(), 'password', replace($2, '#', n::text), replace($3, '#', n::text)::inet
         from generate_series(1, $1) n",
    )
    .bind(count)
    .bind(subject)
    .bind(address)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_address_cannot_try_many_people(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    let mut client = Client::new(&pool).await;
    failures(&pool, 99, "p#@example.test", "10.0.0.1").await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    failures(&pool, 1, "q#@example.test", "10.0.0.1").await;
    client.login("ana@example.test", PASSWORD).await.fails(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts");
}

#[sqlx::test(migrations = "../../migrations")]
async fn many_addresses_cannot_try_one_person_or_lock_them_out(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    let mut ana = Client::new(&pool).await;
    ana.login("ana@example.test", PASSWORD).await.read::<Me>();
    failures(&pool, 50, "ana@example.test", "10.1.0.#").await;

    let mut stranger = Client::new(&pool).await;
    stranger.ip = [10, 2, 0, 1].into();
    stranger.login("ana@example.test", PASSWORD).await.fails(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts");
    ana.login("ana@example.test", PASSWORD).await.read::<Me>();
}

#[sqlx::test(migrations = "../../migrations")]
async fn guessing_codes_is_limited(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "admin").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    let enrollment: Enrollment = client.post("/api/auth/totp/enroll", json!({})).await.read();
    for _ in 0..5 {
        client.post("/api/auth/totp", json!({ "code": "nada" })).await.fails(StatusCode::UNAUTHORIZED, "invalid_code");
    }
    client
        .post("/api/auth/totp", json!({ "code": code(&enrollment, 0) }))
        .await
        .fails(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_forged_address_does_not_escape_the_limit(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "field").await;
    failures(&pool, 5, "ana@example.test", "198.51.100.9").await;
    let mut client = Client::connect(&pool, true).await;
    client.forwarded = Some("192.0.2.1, 198.51.100.9".to_owned());
    client.login("ana@example.test", PASSWORD).await.fails(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts");
    client.forwarded = Some("198.51.100.9, 192.0.2.1".to_owned());
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_operator_can_reset_a_password(pool: PgPool) {
    person(&pool, "Norte", "ana@example.test", "supervisor").await;
    let mut client = Client::new(&pool).await;
    client.login("ana@example.test", PASSWORD).await.read::<Me>();
    aedes_server::admin::reset_password(&pool, "ANA@example.test", "otra frase larga de prueba").await.unwrap();
    client.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    client.login("ana@example.test", PASSWORD).await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
    client.login("ana@example.test", "otra frase larga de prueba").await.read::<Me>();
    assert!(aedes_server::admin::reset_password(&pool, "nadie@example.test", PASSWORD).await.is_err());
}

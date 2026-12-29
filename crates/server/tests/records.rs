//! The record of each person and what they change about their own account.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::{Center, Me, SecondFactor},
    inventory::{Lot, Saved, Supply},
    people::{Account, People, PersonRecord},
    signatures::{Paper, Side},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, Seed, admin, connect, counted, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const OTHER_PASSWORD: &str = "otra frase larga de prueba";
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

async fn centers(boss: &mut Client) -> (Uuid, Uuid) {
    let list: Vec<Center> = boss.get("/api/centers").await.read();
    let find = |code: &str| list.iter().find(|c| c.code == code).unwrap().id;
    (find("C1"), find("C2"))
}

async fn hand_out(boss: &mut Client, center: Uuid, person: Uuid, supply: &str) -> i32 {
    let new = json!({ "name": supply, "unit": "piece", "expires": false, "min_stock": null });
    let supply = boss.post("/api/inventory/supplies", new).await.read::<Supply>().id;
    let entry = json!({ "id": Uuid::now_v7(), "center_id": center, "supply_id": supply, "quantity": 100,
                        "maker_code": null, "expires_on": null });
    let lot = boss.post("/api/inventory/entries", entry).await.read::<Lot>().id;
    let body = json!({ "id": Uuid::now_v7(), "center_id": center, "action": { "kind": "hand_out", "person_id": person },
                       "items": [{ "lot_id": lot, "quantity": 5 }] });
    boss.post("/api/inventory/operations", body).await.read::<Saved>().folio.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_record_shows_the_work_and_what_someone_answers_for(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    join(&pool, organization, "sara@norte.test", "supervisor").await;
    let (north, south) = centers(&mut boss).await;
    let leo = field_person(&pool, &mut boss, "norte", north).await;
    let both = json!({ "role": "field", "center_ids": [north, south], "is_active": true });
    boss.put(&format!("/api/people/{leo}"), both).await.read::<()>();
    connect(&pool, &mut boss, leo, "visits").await;

    // Visits of the last days, one too old and one annulled.
    for (point, center, at) in [
        ("P-1", "C1", "now()"),
        ("P-2", "C1", "now()"),
        ("P-3", "C2", "now() - interval '2 days'"),
        ("P-4", "C1", "now() - interval '31 days'"),
        ("P-5", "C1", "now()"),
    ] {
        let visit = Seed { point, center, bag: Some(point), at, ..Default::default() }.save(&pool, organization).await;
        counted(&pool, visit, 3).await;
        sqlx::query("update visit set membership_id = $2 where id = $1")
            .bind(visit)
            .bind(leo)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "update visit set voided_at = now(), voided_by = membership_id, void_reason = 'Repetida' where bag_code = 'P-5'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let first = hand_out(&mut boss, north, leo, "Bolsas").await;
    let second = hand_out(&mut boss, south, leo, "Papeletas").await;
    let drawing = json!([[[10, 100], [80, 40], [150, 120]]]);
    boss.post(&format!("/api/signatures/voucher/{first}"), json!({ "side": "receives", "drawing": drawing }))
        .await
        .read::<()>();

    let record: PersonRecord = boss.get(&format!("/api/people/{leo}/record")).await.read();
    assert_eq!((record.visits, record.days_worked, record.releases, record.counts), (3, 2, 0, 0));
    assert_eq!(record.centers, ["C1", "C2"]);
    assert_eq!(record.last_visits.len(), 4);
    assert_eq!(record.last_visits[3].point_code, "P-4");
    let goods: Vec<_> = record.goods.iter().map(|g| (g.lot.supply_name.as_str(), g.quantity)).collect();
    assert_eq!(goods, [("Bolsas", 5), ("Papeletas", 5)]);
    assert_eq!(record.phones.len(), 1);
    let papers: Vec<_> = record.papers.iter().map(|p| (p.paper, p.folio, p.side, p.is_awaited)).collect();
    let waiting = |folio, is_awaited| (Paper::Voucher, folio, Side::Receives, is_awaited);
    assert_eq!(papers, [waiting(second, true), waiting(first, false)]);
    assert!(record.papers[1].signed_at.is_some());

    // A supervisor sees what happened in their own centers.
    let mut sara = Client::new(&pool).await;
    sara.login("sara@norte.test", PASSWORD).await.read::<Me>();
    let record: PersonRecord = sara.get(&format!("/api/people/{leo}/record")).await.read();
    assert_eq!((record.visits, record.goods.len(), record.papers.len()), (2, 1, 1));
    let list: People = sara.get("/api/people").await.read();
    let mut names: Vec<_> = list.members.iter().map(|p| p.email.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["leo@norte.test", "sara@norte.test"]);
    let only_south = json!({ "role": "field", "center_ids": [south], "is_active": true });
    boss.put(&format!("/api/people/{leo}"), only_south).await.read::<()>();
    sara.get(&format!("/api/people/{leo}/record")).await.fails(StatusCode::NOT_FOUND, "not_found");

    // Everyone sees their own, and nobody else does.
    let mut own = Client::new(&pool).await;
    own.login("leo@norte.test", PASSWORD).await.read::<Me>();
    assert_eq!(own.get("/api/me/record").await.read::<PersonRecord>().goods.len(), 2);
    own.get(&format!("/api/people/{leo}/record")).await.fails(StatusCode::FORBIDDEN, "forbidden");
    own.get("/api/people").await.fails(StatusCode::FORBIDDEN, "forbidden");
    let (mut stranger, _) = admin(&pool, "sur", "jefe@sur.test").await;
    stranger.get(&format!("/api/people/{leo}/record")).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_password_needs_the_current_one_and_closes_the_other_sessions(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    join(&pool, organization, "ana@norte.test", "lab").await;
    let mut here = Client::new(&pool).await;
    here.login("ana@norte.test", PASSWORD).await.read::<Me>();
    let mut there = Client::new(&pool).await;
    there.login("ana@norte.test", PASSWORD).await.read::<Me>();
    assert_eq!(
        here.get("/api/me/account").await.read::<Account>(),
        Account { has_second_factor: false, other_sessions: 1 }
    );
    assert!(boss.get("/api/me/account").await.read::<Account>().has_second_factor);

    let change = |current: &str, new: &str| json!({ "current": current, "new": new });
    here.post("/api/me/password", change("no es esta", OTHER_PASSWORD)).await.fails(WRONG, "wrong_password");
    here.post("/api/me/password", change(PASSWORD, "corta")).await.fails(WRONG, "weak_password");
    there.get("/api/me").await.read::<Me>();
    here.post("/api/me/password", change(PASSWORD, OTHER_PASSWORD)).await.read::<()>();
    here.get("/api/me").await.read::<Me>();
    there.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    there.login("ana@norte.test", PASSWORD).await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
    there.login("ana@norte.test", OTHER_PASSWORD).await.read::<Me>();

    here.post("/api/me/sessions/close", json!({})).await.read::<()>();
    there.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    assert_eq!(here.get("/api/me/account").await.read::<Account>().other_sessions, 0);
    // The accounts of others stay as they were.
    boss.get("/api/me").await.read::<Me>();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_open_session_is_not_a_way_to_guess_the_password(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let guess = json!({ "current": "no es esta", "new": OTHER_PASSWORD });
    let mut tries = 0;
    while boss.post("/api/me/password", guess.clone()).await.status == WRONG {
        tries += 1;
        assert!(tries < 50, "the attempts are not limited");
    }
    boss.post("/api/me/password", guess).await.fails(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts");

    // With the password and without the second factor nothing can be changed.
    let mut thief = Client::new(&pool).await;
    thief.ip = [10, 0, 0, 9].into();
    sqlx::query("delete from login_attempt").execute(&pool).await.unwrap();
    let me: Me = thief.login("jefa@norte.test", PASSWORD).await.read();
    assert_eq!(me.second_factor, SecondFactor::Verify);
    for path in ["/api/me/password", "/api/me/sessions/close"] {
        let body: Value = json!({ "current": PASSWORD, "new": OTHER_PASSWORD });
        thief.post(path, body).await.fails(StatusCode::FORBIDDEN, "second_factor_required");
    }
}

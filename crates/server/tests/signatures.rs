//! Who signs each paper, on a screen or on a phone.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    field::{BatchReport, Snapshot},
    inventory::{Lot, Saved, Supply},
    signatures::{PaperContent, Side, Signer, UnsignedList},
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, connect, field_person, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

fn drawing() -> Value {
    json!([[[10, 100], [80, 40], [150, 120]], [[200, 90]]])
}

fn at(minutes: i64) -> String {
    (OffsetDateTime::now_utc() + Duration::minutes(minutes)).format(&Rfc3339).unwrap()
}

async fn center(boss: &mut Client, code: &str) -> Uuid {
    boss.post("/api/centers", json!({ "code": code, "name": code })).await.read::<Center>().id
}

/// A lot with 100 pieces.
async fn goods(boss: &mut Client, center: Uuid) -> Uuid {
    let new = json!({ "name": "Bolsas", "unit": "piece", "expires": false, "min_stock": null });
    let supply = boss.post("/api/inventory/supplies", new).await.read::<Supply>().id;
    let entry = json!({ "id": Uuid::now_v7(), "center_id": center, "supply_id": supply, "quantity": 100,
                        "maker_code": null, "expires_on": null });
    boss.post("/api/inventory/entries", entry).await.read::<Lot>().id
}

async fn operate(boss: &mut Client, center: Uuid, action: Value, lot: Uuid) -> i32 {
    let body = json!({ "id": Uuid::now_v7(), "center_id": center, "action": action,
                       "items": [{ "lot_id": lot, "quantity": 5 }] });
    boss.post("/api/inventory/operations", body).await.read::<Saved>().folio.unwrap()
}

async fn signers(client: &mut Client, paper: &str, folio: i32) -> Vec<Signer> {
    client.get(&format!("/api/signatures/{paper}/{folio}")).await.read()
}

async fn unsigned(client: &mut Client, center: Uuid) -> Vec<(i32, Side, Option<String>)> {
    let mut papers = Vec::new();
    for motorcycles in [false, true] {
        let path = format!("/api/unsigned?center_id={center}&motorcycles={motorcycles}");
        let list: UnsignedList = client.get(&path).await.read();
        assert_eq!(list.total, list.rows.len() as i64);
        papers.extend(list.rows.into_iter().map(|p| (p.folio, p.side, p.person_name)));
    }
    papers
}

async fn send(phone: &mut Client, signatures: Value) -> Vec<String> {
    let body = json!({ "sent_at": at(0), "workdays": [], "visits": [], "track": [], "signatures": signatures });
    let report: BatchReport = phone.post("/api/field/sync", body).await.read();
    report.rejected.into_iter().map(|r| r.code).collect()
}

fn record(paper: &str, folio: i32) -> Value {
    json!({ "id": Uuid::now_v7(), "paper": paper, "folio": folio, "drawing": drawing(), "device_time": at(-5) })
}

#[sqlx::test(migrations = "../../migrations")]
async fn goods_are_signed_on_the_screen_or_on_the_phone(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let north = center(&mut boss, "N1").await;
    let person = field_person(&pool, &mut boss, "norte", north).await;
    let (mut phone, _) = connect(&pool, &mut boss, person, "visits").await;
    let lot = goods(&mut boss, north).await;
    // An entry waits for nobody.
    assert!(unsigned(&mut boss, north).await.is_empty());
    let own = signers(&mut boss, "voucher", 1).await;
    assert_eq!((own.len(), own[0].side, own[0].can_sign), (1, Side::Records, true));

    let first = operate(&mut boss, north, json!({ "kind": "hand_out", "person_id": person }), lot).await;
    let second = operate(&mut boss, north, json!({ "kind": "hand_out", "person_id": person }), lot).await;
    let name = signers(&mut boss, "voucher", first).await[1].name.clone();
    let waiting = |folio| (folio, Side::Receives, name.clone());
    assert_eq!(unsigned(&mut boss, north).await, [waiting(second), waiting(first)]);
    let path = format!("/api/unsigned?center_id={north}&motorcycles=false&text={first}");
    assert_eq!(boss.get(&path).await.read::<UnsignedList>().rows[0].folio, first);

    let path = format!("/api/signatures/voucher/{first}");
    let sign = |side: &str, drawing: Value| json!({ "side": side, "drawing": drawing });
    boss.post(&path, sign("receives", json!([[[1, 1]]]))).await.fails(WRONG, "invalid_signature");
    boss.post(&path, sign("records", drawing())).await.fails(StatusCode::NOT_FOUND, "not_found");
    boss.post(&path, sign("receives", drawing())).await.read::<()>();
    boss.post(&path, sign("receives", drawing())).await.fails(StatusCode::CONFLICT, "already_signed");
    boss.post(&path, sign("gives", drawing())).await.read::<()>();
    let both = signers(&mut boss, "voucher", first).await;
    let on_screen = |i: usize| both[i].signature.as_ref().unwrap().in_front_of.is_some();
    assert_eq!((both[0].side, on_screen(0), both[1].side, on_screen(1)), (Side::Gives, false, Side::Receives, true));
    assert_eq!(both[1].signature.as_ref().map(|s| s.by.clone()), name);

    // The other one arrives at the phone, with what it says.
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    let [paper] = snapshot.papers.as_slice() else { panic!("one paper") };
    let PaperContent::Voucher { lines } = &paper.content else { panic!("a voucher") };
    assert_eq!((paper.folio, lines[0].supply_name.as_str(), lines[0].quantity), (second, "Bolsas", 5));
    let signed = record("voucher", second);
    assert!(send(&mut phone, json!([signed])).await.is_empty());
    assert!(send(&mut phone, json!([signed])).await.is_empty());
    // Signed on the screen while the phone had no signal: the first one stays.
    assert!(send(&mut phone, json!([record("voucher", first)])).await.is_empty());
    let wrong = json!([record("voucher", 1), record("voucher", 99), record("loan", 1)]);
    assert_eq!(send(&mut phone, wrong).await, ["unknown_paper"; 3]);
    let both = signers(&mut boss, "voucher", second).await;
    assert!(both[1].signature.as_ref().is_some_and(|s| s.in_front_of.is_none()));
    assert!(unsigned(&mut boss, north).await.is_empty());
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    assert!(snapshot.papers.is_empty());

    // When the day is closed, who gives back signs.
    let closing = json!({ "id": Uuid::now_v7(), "center_id": north, "person_id": person, "reason": null,
                          "lines": [{ "lot_id": lot, "returned": 4, "used": 6, "lost": 0 }] });
    let folio = boss.post("/api/inventory/closings", closing).await.read::<Saved>().folio.unwrap();
    assert_eq!(unsigned(&mut boss, north).await, [(folio, Side::Gives, name)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_undone_waits_for_nobody(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let north = center(&mut boss, "N1").await;
    let person = field_person(&pool, &mut boss, "norte", north).await;
    let lot = goods(&mut boss, north).await;
    let folio = operate(&mut boss, north, json!({ "kind": "hand_out", "person_id": person }), lot).await;
    let movement: Uuid = sqlx::query_scalar("select id from stock_movement where folio = $1")
        .bind(folio)
        .fetch_one(&pool)
        .await
        .unwrap();
    boss.post(&format!("/api/inventory/movements/{movement}/reverse"), json!({ "reason": "Era otra persona" }))
        .await
        .read::<()>();
    assert!(unsigned(&mut boss, north).await.is_empty());
    assert_eq!(signers(&mut boss, "voucher", folio + 1).await.len(), 1);

    let old = operate(&mut boss, north, json!({ "kind": "hand_out", "person_id": person }), lot).await;
    assert_eq!(unsigned(&mut boss, north).await.len(), 1);
    sqlx::query("update stock_movement set happened_at = now() - interval '31 days' where folio = $1")
        .bind(old)
        .execute(&pool)
        .await
        .unwrap();
    assert!(unsigned(&mut boss, north).await.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_center_signs_for_what_it_receives(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "norte", "jefa@norte.test").await;
    let (north, south) = (center(&mut boss, "N1").await, center(&mut boss, "S1").await);
    let lot = goods(&mut boss, north).await;
    let folio = operate(&mut boss, north, json!({ "kind": "transfer", "to_center_id": south }), lot).await;
    let path = format!("/api/signatures/voucher/{folio}");
    let sign = |side: &str| json!({ "side": side, "drawing": drawing() });

    let mut keepers = Vec::new();
    for (email, center) in [("n@norte.test", Some(north)), ("s@norte.test", Some(south)), ("x@norte.test", None)] {
        join(&pool, organization, email, "supervisor").await;
        if let Some(center) = center {
            sqlx::query(
                "insert into membership_center (organization_id, membership_id, center_id)
                 select m.organization_id, m.id, $2 from membership m join app_user u on u.id = m.user_id where u.email = $1",
            )
            .bind(email)
            .bind(center)
            .execute(&pool)
            .await
            .unwrap();
        }
        let mut client = Client::new(&pool).await;
        client.login(email, PASSWORD).await;
        keepers.push(client);
    }
    let [from, to, stranger] = keepers.as_mut_slice() else { panic!("three people") };
    stranger.get(&path).await.fails(StatusCode::NOT_FOUND, "not_found");
    assert!(signers(from, "voucher", folio).await.iter().all(|s| !s.can_sign));
    from.post(&path, sign("receives")).await.fails(StatusCode::FORBIDDEN, "forbidden");
    // Nobody signs in the name of who handed it over.
    to.post(&path, sign("gives")).await.fails(StatusCode::FORBIDDEN, "forbidden");
    assert_eq!(unsigned(to, south).await, [(folio, Side::Receives, None)]);
    to.post(&path, sign("receives")).await.read::<()>();
    let both = signers(to, "voucher", folio).await;
    assert!(both[1].name.is_none() && both[1].signature.as_ref().is_some_and(|s| s.in_front_of.is_none()));

    let (mut other, _) = admin(&pool, "sur", "jefa@sur.test").await;
    other.get(&path).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.post(&path, sign("receives")).await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_motorcycle_is_signed_for_twice(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let north = center(&mut boss, "N1").await;
    let person = field_person(&pool, &mut boss, "norte", north).await;
    let (mut phone, _) = connect(&pool, &mut boss, person, "visits").await;
    let new = json!({ "center_id": north, "plate": "AB-12", "name": "Cargo 150", "odometer": 1000,
                      "service_km": null, "service_days": null });
    let id: Uuid = boss.post("/api/motorcycles", new).await.read();
    let lend = json!({ "person_id": person, "odometer": 1005, "note": "" });
    let folio: i32 = boss.post(&format!("/api/motorcycles/{id}/loan"), lend).await.read();
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    assert!(matches!(&snapshot.papers[0].content, PaperContent::Loan { odometer: 1005, .. }));
    assert!(send(&mut phone, json!([record("loan", folio)])).await.is_empty());
    boss.get(&format!("/api/signatures/return/{folio}")).await.fails(StatusCode::NOT_FOUND, "not_found");

    boss.post(&format!("/api/motorcycles/{id}/return"), json!({ "odometer": 1100, "note": "" })).await.read::<()>();
    let snapshot: Snapshot = phone.get("/api/field/snapshot").await.read();
    let [paper] = snapshot.papers.as_slice() else { panic!("one paper") };
    assert_eq!(
        (paper.side, &paper.content),
        (Side::Gives, &PaperContent::Return { motorcycle: "Cargo 150, AB-12".into(), odometer: 1100, note: None })
    );
    let body = json!({ "side": "gives", "drawing": drawing() });
    boss.post(&format!("/api/signatures/return/{folio}"), body).await.read::<()>();
    assert!(unsigned(&mut boss, north).await.is_empty());
}

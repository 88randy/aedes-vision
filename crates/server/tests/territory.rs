//! Quadrants, blocks and points drawn on the map.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    points::Point,
    territory::{AreaHistory, Kind, SaveReport, SpotEvent, Territory},
};
use axum::http::StatusCode;
use common::{Client, admin, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn center(boss: &mut Client, code: &str) -> Uuid {
    boss.post("/api/centers", json!({ "code": code, "name": code })).await.read::<Center>().id
}

/// Units of about a hundred meters.
fn at(x: f64, y: f64) -> Value {
    json!([-99.1 + x / 1000.0, 19.4 + y / 1000.0])
}

fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Value {
    json!([[at(x, y), at(x + width, y), at(x + width, y + height), at(x, y + height), at(x, y)]])
}

fn item(kind: &str, code: &str, place: Value) -> Value {
    json!({ "id": Uuid::now_v7(), "kind": kind, "code": code, "center_id": null, "place": place, "before": null })
}

fn quadrant(center: Uuid, code: &str, shape: Value) -> Value {
    let mut item = item("quadrant", code, json!({ "area": shape }));
    item["center_id"] = json!(center);
    item
}

fn draft(items: &[&Value]) -> Value {
    json!({ "items": items, "decisions": {}, "reason": "" })
}

async fn save(client: &mut Client, draft: Value) -> SaveReport {
    client.post("/api/territory/save", draft).await.read()
}

async fn territory(client: &mut Client) -> Territory {
    client.get("/api/territory").await.read()
}

/// A quadrant with a block and a point of each kind.
async fn drawn(boss: &mut Client, center: Uuid) -> Territory {
    let report = save(
        boss,
        draft(&[
            &item("release", "R-1", json!({ "spot": at(9.0, 9.0) })),
            &item("sampling", "P-1", json!({ "spot": at(1.0, 1.0) })),
            &item("block", "C-1-M1", json!({ "area": rectangle(0.0, 0.0, 5.0, 10.0) })),
            &quadrant(center, "c-1", rectangle(0.0, 0.0, 10.0, 10.0)),
        ]),
    )
    .await;
    assert_eq!(report, SaveReport { saved: true, issues: vec![] });
    territory(boss).await
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_whole_drawing_is_saved_at_once_or_not_at_all(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let center = center(&mut boss, "N1").await;
    let saved = drawn(&mut boss, center).await;
    let codes: Vec<_> = saved.areas.iter().map(|a| (a.kind, a.code.as_str(), a.revision)).collect();
    assert_eq!(codes, [(Kind::Quadrant, "C-1", 1), (Kind::Block, "C-1-M1", 1)]);
    assert_eq!(saved.areas[1].quadrant_id, Some(saved.areas[0].id));
    let spots: Vec<_> = saved.spots.iter().map(|s| (s.kind, s.code.as_str(), s.area_id)).collect();
    assert_eq!(
        spots,
        [(Kind::Release, "R-1", Some(saved.areas[0].id)), (Kind::Sampling, "P-1", Some(saved.areas[1].id))]
    );
    // The point is also in the list, ready to be assigned.
    let points: Vec<Point> = boss.get(&format!("/api/points?center_id={center}")).await.read();
    assert_eq!(points.len(), 1);

    let good = item("sampling", "P-2", json!({ "spot": at(2.0, 2.0) }));
    let bad = item("sampling", "P-3", json!({ "spot": at(8.0, 2.0) }));
    let report = save(&mut boss, draft(&[&good, &bad])).await;
    assert!(!report.saved);
    assert_eq!(report.issues.iter().map(|i| i.code.as_str()).collect::<Vec<_>>(), ["outside_block"]);
    assert_eq!(territory(&mut boss).await, saved);
    // An answer that did not arrive does not save things twice.
    assert!(save(&mut boss, draft(&[&good])).await.saved && save(&mut boss, draft(&[&good])).await.saved);
    assert_eq!(territory(&mut boss).await.spots.len(), 3);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_shape_keeps_the_old_one_and_decides_about_its_points(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let center = center(&mut boss, "N1").await;
    let saved = drawn(&mut boss, center).await;
    let (area, spot) = (saved.areas[0].id, saved.spots[0].id);
    let change = json!({ "id": area, "kind": "quadrant", "code": "", "center_id": null,
        "place": { "area": rectangle(0.0, 0.0, 8.0, 10.0) }, "before": { "revision": 1 } });
    boss.post("/api/territory/save", draft(&[&change]))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "undecided_points");
    let mut body = draft(&[&change]);
    body["decisions"][spot.to_string()] = json!("retire");
    boss.post("/api/territory/save", body.clone()).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_reason");
    body["reason"] = json!("La calle cambió");
    assert!(save(&mut boss, body.clone()).await.saved);
    // The second person sees that it changed.
    assert_eq!(save(&mut boss, body).await.issues[0].code, "changed_meanwhile");

    let now = territory(&mut boss).await;
    assert_eq!((now.areas[0].revision, now.spots[0].is_active), (2, false));
    let history: AreaHistory = boss.get(&format!("/api/areas/{area}/history")).await.read();
    assert_eq!(history.versions.iter().map(|v| v.revision).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(history.versions[1].shape, saved.areas[0].shape);
    let last = &history.changes[0];
    assert_eq!((last.event, last.reason.as_deref()), (SpotEvent::Retired, Some("La calle cambió")));
}

#[sqlx::test(migrations = "../../migrations")]
async fn retiring_a_quadrant_retires_what_is_inside(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let center = center(&mut boss, "N1").await;
    let saved = drawn(&mut boss, center).await;
    let state = |id: Uuid| format!("/api/areas/{id}/state");
    let (quadrant, block) = (state(saved.areas[0].id), state(saved.areas[1].id));
    boss.put(&quadrant, json!({ "is_active": false, "reason": " " }))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_reason");
    boss.put(&quadrant, json!({ "is_active": false, "reason": "Terminó" })).await.read::<()>();
    let now = territory(&mut boss).await;
    assert!(now.areas.iter().all(|a| !a.is_active) && now.spots.iter().all(|s| !s.is_active));
    let back = json!({ "is_active": true, "reason": "Regresa" });
    boss.put(&block, back.clone()).await.fails(StatusCode::CONFLICT, "quadrant_retired");
    let release = format!("/api/release-points/{}/state", saved.spots[0].id);
    boss.put(&release, back.clone()).await.fails(StatusCode::CONFLICT, "quadrant_retired");
    for path in [&quadrant, &block, &release] {
        boss.put(path, back.clone()).await.read::<()>();
    }
    let now = territory(&mut boss).await;
    assert!(now.areas.iter().all(|a| a.is_active && a.revision == 3) && now.spots[0].is_active);
    // Its code stays taken, active or not.
    let twin = super_quadrant(center);
    assert_eq!(save(&mut boss, draft(&[&twin])).await.issues[0].code, "code_taken");
}

fn super_quadrant(center: Uuid) -> Value {
    quadrant(center, "C-1", rectangle(30.0, 0.0, 5.0, 5.0))
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_list_and_the_map_agree(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let center = center(&mut boss, "N1").await;
    let listed = |code: &str, latitude: &str| json!({ "center_id": center, "code": code, "name": "Casa", "latitude": latitude, "longitude": "-99.098" });
    let before: Uuid = boss.post("/api/points", listed("L-1", "19.402")).await.read();
    assert_eq!(territory(&mut boss).await.spots[0].area_id, None);
    let saved = drawn(&mut boss, center).await;
    let after: Uuid = boss.post("/api/points", listed("L-2", "19.403")).await.read();
    let block = Some(saved.areas[1].id);
    let now = territory(&mut boss).await;
    assert_eq!((now.spot(before).unwrap().area_id, now.spot(after).unwrap().area_id), (block, block));
    let change = |latitude: &str, is_active: bool| json!({ "name": "Casa", "latitude": latitude, "longitude": "-99.098", "is_active": is_active });
    let path = format!("/api/points/{after}");
    boss.put(&path, change("19.5", true)).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "outside_block");
    boss.put(&path, change("19.404", true)).await.read::<()>();
    boss.put(&path, change("19.404", false)).await.read::<()>();
    let history: AreaHistory = boss.get(&format!("/api/areas/{}/history", saved.areas[1].id)).await.read();
    let events: Vec<_> = history.changes.iter().filter(|c| c.code == "L-2").map(|c| c.event).collect();
    assert_eq!(events, [SpotEvent::Retired, SpotEvent::Moved, SpotEvent::Created]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_is_saved_complete_or_rejected(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "Norte", "jefa@example.test").await;
    let center = center(&mut boss, "N1").await;
    let file = |second: f64| {
        json!({ "center_id": center, "areas": [
            { "code": "A-1", "shape": rectangle(0.0, 0.0, 5.0, 5.0) },
            { "code": "A-2", "shape": rectangle(second, 0.0, 5.0, 5.0) },
        ] })
    };
    boss.post("/api/territory/import", file(4.0)).await.fails(StatusCode::CONFLICT, "changed_meanwhile");
    assert!(territory(&mut boss).await.areas.is_empty());
    assert_eq!(boss.post("/api/territory/import", file(5.0)).await.read::<usize>(), 2);
    boss.post("/api/territory/import", file(5.0)).await.fails(StatusCode::CONFLICT, "changed_meanwhile");
    // Larger than what other requests accept.
    let ring: Vec<Value> = (0..=1_500)
        .map(|n| f64::from(n % 1_500) * std::f64::consts::TAU / 1_500.0)
        .map(|angle| at(50.0 + 5.0 * angle.cos(), 50.0 + 5.0 * angle.sin()))
        .collect();
    let areas: Vec<Value> = (0..10)
        .map(|n| {
            let ring: Vec<Value> =
                ring.iter().map(|p| json!([p[0].as_f64().unwrap() + f64::from(n) * 0.02, p[1]])).collect();
            json!({ "code": format!("G-{n}"), "shape": [ring] })
        })
        .collect();
    let body = json!({ "center_id": center, "areas": areas });
    assert_eq!(boss.post("/api/territory/import", body).await.read::<usize>(), 10);
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_role_and_organization_sees_its_own_map(pool: PgPool) {
    let (mut boss, organization) = admin(&pool, "Norte", "jefa@example.test").await;
    let (first, second) = (center(&mut boss, "N1").await, center(&mut boss, "N2").await);
    let saved = drawn(&mut boss, first).await;
    save(&mut boss, draft(&[&quadrant(second, "C-2", rectangle(20.0, 0.0, 5.0, 5.0))])).await;

    join(&pool, organization, "ana@example.test", "supervisor").await;
    sqlx::query(
        "insert into membership_center (organization_id, membership_id, center_id)
         select organization_id, m.id, $1 from membership m join app_user u on u.id = m.user_id
         where u.email = 'ana@example.test'",
    )
    .bind(second)
    .execute(&pool)
    .await
    .unwrap();
    let mut planner = Client::new(&pool).await;
    planner.login("ana@example.test", common::PASSWORD).await;
    let seen = territory(&mut planner).await;
    assert_eq!(seen.areas.iter().map(|a| a.code.as_str()).collect::<Vec<_>>(), ["C-2"]);
    let history = format!("/api/areas/{}/history", saved.areas[0].id);
    planner.get(&history).await.fails(StatusCode::NOT_FOUND, "not_found");
    let state = format!("/api/areas/{}/state", seen.areas[0].id);
    let retire = json!({ "is_active": false, "reason": "x" });
    planner.put(&state, retire.clone()).await.fails(StatusCode::FORBIDDEN, "forbidden");
    planner.post("/api/territory/save", draft(&[])).await.fails(StatusCode::FORBIDDEN, "forbidden");

    let (mut other, _) = admin(&pool, "Sur", "otra@example.test").await;
    assert_eq!(territory(&mut other).await, Territory::default());
    other.get(&history).await.fails(StatusCode::NOT_FOUND, "not_found");
    other.put(&state, retire).await.fails(StatusCode::NOT_FOUND, "not_found");
    let theirs = quadrant(first, "C-1", rectangle(0.0, 0.0, 5.0, 5.0));
    other.post("/api/territory/save", draft(&[&theirs])).await.fails(StatusCode::NOT_FOUND, "not_found");
}

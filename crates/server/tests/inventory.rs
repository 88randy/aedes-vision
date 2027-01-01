//! Supplies: what there is is always the sum of what happened.
#![allow(clippy::unwrap_used)]

mod common;

use aedes_domain::{
    access::Center,
    filters::Page,
    inventory::{Carrier, Lot, LotDetail, Movement, MovementKind, Saved, Stock, Supply, Warehouse},
    signatures::UnsignedList,
};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, blocked, join};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct Setup {
    /// Works in C1 only.
    chief: Client,
    boss: Client,
    organization: Uuid,
    c1: Uuid,
    c2: Uuid,
    /// Field staff of C1.
    rider: Uuid,
}

async fn setup(pool: &PgPool, name: &str) -> Setup {
    let (mut boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    let email = format!("sup@{name}.test");
    join(pool, organization, &email, "supervisor").await;
    join(pool, organization, &format!("campo@{name}.test"), "field").await;
    let mut chief = Client::new(pool).await;
    chief.login(&email, PASSWORD).await;
    let centers: Vec<Center> = boss.get("/api/centers").await.read();
    let find = |code: &str| centers.iter().find(|c| c.code == code).unwrap().id;
    let rider = sqlx::query_scalar("select id from membership where organization_id = $1 and role = 'field'")
        .bind(organization)
        .fetch_one(pool)
        .await
        .unwrap();
    Setup { chief, boss, organization, c1: find("C1"), c2: find("C2"), rider }
}

async fn supply(client: &mut Client, name: &str, expires: bool) -> Uuid {
    let body = json!({ "name": name, "unit": "piece", "min_stock": 10, "expires": expires });
    client.post("/api/inventory/supplies", body).await.read::<Supply>().id
}

async fn entry(client: &mut Client, center: Uuid, supply: Uuid, quantity: i32, expires_on: Option<&str>) -> Lot {
    let body = json!({ "id": Uuid::now_v7(), "center_id": center, "supply_id": supply, "quantity": quantity,
        "maker_code": null, "expires_on": expires_on });
    client.post("/api/inventory/entries", body).await.read()
}

fn operation(center: Uuid, action: Value, lot: Uuid, quantity: i32) -> Value {
    json!({ "id": Uuid::now_v7(), "center_id": center, "action": action,
        "items": [{ "lot_id": lot, "quantity": quantity }] })
}

const OPERATIONS: &str = "/api/inventory/operations";

async fn quantities(client: &mut Client, center: Uuid) -> Vec<(i64, i64)> {
    let stock: Stock = client.get(&format!("/api/inventory/stock?center_id={center}")).await.read();
    stock.lots.iter().map(|l| (l.here, l.carried)).collect()
}

async fn history(client: &mut Client, code: &str) -> LotDetail {
    client.get(&format!("/api/inventory/lots/{code}")).await.read()
}

#[sqlx::test(migrations = "../../migrations")]
async fn goods_are_handed_out_and_the_day_is_closed(pool: PgPool) {
    let Setup { mut chief, c1, rider, .. } = setup(&pool, "norte").await;
    let bags = supply(&mut chief, "Bolsas", false).await;
    let lot = entry(&mut chief, c1, bags, 100, None).await;
    assert_eq!(lot.code, "L-000001");
    let hand = operation(c1, json!({ "kind": "hand_out", "person_id": rider }), lot.id, 20);
    let first: Saved = chief.post(OPERATIONS, hand.clone()).await.read();
    // The answer was lost and the browser tried again.
    let again: Saved = chief.post(OPERATIONS, hand).await.read();
    assert_eq!((first.folio, again.folio), (Some(2), Some(2)));
    assert_eq!(quantities(&mut chief, c1).await, [(80, 20)]);

    let carried = format!("/api/inventory/carried?center_id={c1}");
    let carriers: Vec<Carrier> = chief.get(&carried).await.read();
    assert_eq!((carriers.len(), carriers[0].person_id, carriers[0].lots[0].quantity), (1, rider, 20));

    let close = |returned: i32, used: i32, lost: i32, reason: Value| {
        json!({ "id": Uuid::now_v7(), "center_id": c1, "person_id": rider, "reason": reason,
            "lines": [{ "lot_id": lot.id, "returned": returned, "used": used, "lost": lost }] })
    };
    const CLOSINGS: &str = "/api/inventory/closings";
    let bad = StatusCode::UNPROCESSABLE_ENTITY;
    chief.post(CLOSINGS, close(5, 5, 1, json!(null))).await.fails(bad, "invalid_reason");
    chief.post(CLOSINGS, close(-1, 5, 0, json!(null))).await.fails(bad, "invalid_quantity");
    chief.post(CLOSINGS, close(0, 0, 0, json!(null))).await.fails(bad, "invalid_quantity");
    // More than the person had. Nothing of it is saved.
    chief.post(CLOSINGS, close(15, 6, 0, json!(null))).await.fails(StatusCode::CONFLICT, "not_enough");
    assert_eq!(quantities(&mut chief, c1).await, [(80, 20)]);
    chief.post(CLOSINGS, close(5, 12, 1, json!("Se rompió"))).await.read::<Saved>();
    let voucher: Vec<Movement> = chief.get("/api/inventory/vouchers/3").await.read();
    assert_eq!(
        voucher.iter().map(|m| (m.kind, m.quantity)).collect::<Vec<_>>(),
        [(MovementKind::GiveBack, 5), (MovementKind::Use, 12), (MovementKind::Loss, 1)]
    );
    // Two were not explained and stay with the person.
    assert_eq!(quantities(&mut chief, c1).await, [(85, 2)]);

    let detail = history(&mut chief, "l-000001").await;
    let kinds: Vec<_> = detail.movements.iter().rev().map(|m| (m.kind, m.quantity)).collect();
    assert_eq!(kinds[..2], [(MovementKind::Entry, 100), (MovementKind::HandOut, 20)]);
    assert_eq!(kinds.len(), 5);
    assert_eq!(detail.held.iter().map(|h| h.quantity).sum::<i64>(), 87);
}

#[sqlx::test(migrations = "../../migrations")]
async fn lots_that_expired_only_leave_as_a_loss(pool: PgPool) {
    let Setup { mut chief, c1, c2, rider, .. } = setup(&pool, "norte").await;
    let larvicide = supply(&mut chief, "Larvicida", true).await;
    let new = |expires_on: Value| {
        json!({ "id": Uuid::now_v7(), "center_id": c1, "supply_id": larvicide, "quantity": 5,
            "maker_code": " A-77 ", "expires_on": expires_on })
    };
    const ENTRIES: &str = "/api/inventory/entries";
    let bad = StatusCode::UNPROCESSABLE_ENTITY;
    chief.post(ENTRIES, new(json!(null))).await.fails(bad, "missing_expiry");
    chief.post(ENTRIES, new(json!("2020-01-01"))).await.fails(bad, "already_expired");
    let lot: Lot = chief.post(ENTRIES, new(json!("2090-01-01"))).await.read();
    assert_eq!(lot.maker_code.as_deref(), Some("A-77"));
    sqlx::query("update supply_lot set expires_on = '2020-01-01'").execute(&pool).await.unwrap();
    for action in [
        json!({ "kind": "hand_out", "person_id": rider }),
        json!({ "kind": "transfer", "to_center_id": c2 }),
        json!({ "kind": "use" }),
        json!({ "kind": "add" }),
    ] {
        chief.post(OPERATIONS, operation(c1, action, lot.id, 1)).await.fails(StatusCode::CONFLICT, "lot_expired");
    }
    chief
        .post(OPERATIONS, operation(c1, json!({ "kind": "lose", "reason": "Caducó" }), lot.id, 5))
        .await
        .read::<Saved>();
    assert!(quantities(&mut chief, c1).await.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn mistakes_are_undone_without_erasing_them(pool: PgPool) {
    let Setup { mut chief, mut boss, c1, c2, rider, .. } = setup(&pool, "norte").await;
    let bags = supply(&mut chief, "Bolsas", false).await;
    let lot = entry(&mut chief, c1, bags, 10, None).await;
    let first = history(&mut chief, &lot.code).await.movements[0].id;
    chief
        .post(OPERATIONS, operation(c1, json!({ "kind": "hand_out", "person_id": rider }), lot.id, 4))
        .await
        .read::<Saved>();
    let undo = |id: Uuid| format!("/api/inventory/movements/{id}/reverse");
    let why = json!({ "reason": "Me equivoqué" });
    // Four are no longer there to take out.
    chief.post(&undo(first), why.clone()).await.fails(StatusCode::CONFLICT, "not_enough");
    let handed = history(&mut chief, &lot.code).await.movements[0].id;
    chief.post(&undo(handed), json!({ "reason": " " })).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_reason");
    chief.post(&undo(handed), why.clone()).await.read::<()>();
    assert_eq!(quantities(&mut chief, c1).await, [(10, 0)]);
    chief.post(&undo(handed), why.clone()).await.fails(StatusCode::CONFLICT, "already_reversed");
    let detail = history(&mut chief, &lot.code).await;
    assert_eq!(detail.movements[0].kind, MovementKind::Reversal);
    assert!(detail.movements[1].is_reversed);
    chief.post(&undo(detail.movements[0].id), why.clone()).await.fails(StatusCode::CONFLICT, "already_reversed");

    // Counting the shelf writes down the difference.
    let count = json!({ "kind": "count", "reason": "Conteo físico" });
    chief.post(OPERATIONS, operation(c1, count.clone(), lot.id, 7)).await.read::<Saved>();
    chief.post(OPERATIONS, operation(c1, count.clone(), lot.id, 7)).await.read::<Saved>();
    assert_eq!(quantities(&mut chief, c1).await, [(7, 0)]);
    assert_eq!(history(&mut chief, &lot.code).await.movements.len(), 4);
    chief.post(OPERATIONS, operation(c1, count, lot.id, 9)).await.read::<Saved>();
    assert_eq!(quantities(&mut chief, c1).await, [(9, 0)]);

    // Only who works in both centers can take back what was sent.
    chief
        .post(OPERATIONS, operation(c1, json!({ "kind": "transfer", "to_center_id": c2 }), lot.id, 9))
        .await
        .read::<Saved>();
    assert_eq!(quantities(&mut boss, c2).await, [(9, 0)]);
    let sent = history(&mut chief, &lot.code).await.movements[0].id;
    chief.post(&undo(sent), why.clone()).await.fails(StatusCode::NOT_FOUND, "not_found");
    boss.post(&undo(sent), why).await.read::<()>();
    assert_eq!(quantities(&mut chief, c1).await, [(9, 0)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn movements_are_found_by_date(pool: PgPool) {
    let Setup { mut chief, organization, c1, .. } = setup(&pool, "norte").await;
    let bags = supply(&mut chief, "Bolsas", false).await;
    entry(&mut chief, c1, bags, 10, None).await;
    entry(&mut chief, c1, bags, 20, None).await;
    // Eleven at night in Mexico City is already the next day in UTC.
    sqlx::query("update stock_movement set happened_at = '2027-01-05 05:00Z' where quantity = 10")
        .execute(&pool)
        .await
        .unwrap();
    let path =
        |from: &str, to: &str, kind: &str| format!("/api/inventory/movements?center_id={c1}&from={from}&to={to}{kind}");
    let found: Page<Movement> = chief.get(&path("2027-01-04", "2027-01-04", "")).await.read();
    assert_eq!((found.rows.len(), found.next), (1, None));
    let to = found.rows[0].to.clone().unwrap();
    assert_eq!((to.center_name.as_str(), to.person_name), ("C1", None));
    let found: Page<Movement> = chief.get(&path("2027-01-05", "2027-01-05", "")).await.read();
    assert!(found.rows.is_empty());
    let found: Page<Movement> = chief.get(&path("2027-01-04", "2027-01-04", "&kind=use")).await.read();
    assert!(found.rows.is_empty());
    let file = path("2027-01-04", "2027-01-04", "").replace("movements?", "movements.csv?");
    assert_eq!(chief.get(&file).await.status, StatusCode::OK);
    let all = format!("/api/inventory/movements?center_id={c1}");
    for (filter, expected) in
        [("", 2), ("&text=bolsas", 2), ("&text=f-000001", 1), ("&text=guantes", 0), ("&kind=use", 0)]
    {
        let found: Page<Movement> = chief.get(&format!("{all}{filter}")).await.read();
        assert_eq!(found.rows.len(), expected, "{filter}");
    }
    let found: Page<Movement> = chief.get(&format!("{all}&person={}", Uuid::nil())).await.read();
    assert!(found.rows.is_empty());

    sqlx::query(
        "insert into stock_movement (id, organization_id, operation_id, folio, kind, lot_id, quantity, to_center_id,
                                     to_warehouse_id, created_by, happened_at)
         select gen_random_uuid(), organization_id, gen_random_uuid(), 99, kind, lot_id, 1, to_center_id, to_warehouse_id, created_by,
                '2027-02-01 18:00Z'
         from (select * from stock_movement where organization_id = $1 limit 1) m, generate_series(1, 250)",
    )
    .bind(organization)
    .execute(&pool)
    .await
    .unwrap();
    let found: Page<Movement> = chief.get(&path("2027-02-01", "2027-02-01", "")).await.read();
    // Nothing is missing or repeated between one part and the next.
    let (mut seen, mut next) = (found.rows, found.next);
    while let Some(after) = next {
        let part: Page<Movement> =
            chief.get(&path("2027-02-01", "2027-02-01", &format!("&after={after}"))).await.read();
        seen.extend(part.rows);
        next = part.next;
    }
    let ids: std::collections::HashSet<_> = seen.iter().map(|m| m.id).collect();
    assert_eq!((seen.len(), ids.len()), (250, 250));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_ledger_shows_what_was_left_each_time(pool: PgPool) {
    let Setup { mut chief, mut boss, c1, c2, rider, .. } = setup(&pool, "norte").await;
    let bags = supply(&mut chief, "Bolsas", false).await;
    let other = supply(&mut chief, "Guantes", false).await;
    let lot = entry(&mut chief, c1, bags, 100, None).await;
    entry(&mut chief, c1, bags, 50, None).await;
    entry(&mut chief, c1, other, 7, None).await;
    for (action, quantity) in [
        (json!({ "kind": "hand_out", "person_id": rider }), 20),
        (json!({ "kind": "transfer", "to_center_id": c2 }), 30),
    ] {
        chief.post(OPERATIONS, operation(c1, action, lot.id, quantity)).await.read::<Saved>();
    }
    let used = json!({ "id": Uuid::now_v7(), "center_id": c1, "person_id": rider, "reason": null,
        "lines": [{ "lot_id": lot.id, "returned": 4, "used": 16, "lost": 0 }] });
    chief.post("/api/inventory/closings", used).await.read::<Saved>();
    let ledger = async |client: &mut Client, center: Uuid, kind: &str| {
        // The organization's day can still be the last one of the year before.
        let year = time::OffsetDateTime::now_utc().year();
        let path = format!(
            "/api/inventory/movements?center_id={center}&supply_id={bags}&from={}-01-01&to={year}-12-31{kind}",
            year - 1
        );
        let found: Page<Movement> = client.get(&path).await.read();
        found.rows.iter().rev().map(|m| m.shelf.map(|s| (s.change, s.balance)).unwrap()).collect::<Vec<_>>()
    };
    let expected = [(100, 100), (50, 150), (-20, 130), (-30, 100), (4, 104), (0, 104)];
    assert_eq!(ledger(&mut chief, c1, "").await, expected);
    // Hiding some movements does not change what was left.
    assert_eq!(ledger(&mut chief, c1, "&kind=transfer").await, [(-30, 100)]);
    assert_eq!(ledger(&mut boss, c2, "").await, [(30, 30)]);
    // The voucher of another center is not theirs to read.
    entry(&mut boss, c2, bags, 1, None).await;
    chief.get("/api/inventory/vouchers/7").await.fails(StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_people_cannot_take_the_same_goods(pool: PgPool) {
    let Setup { mut chief, mut boss, organization, c1, .. } = setup(&pool, "norte").await;
    let bags = supply(&mut chief, "Bolsas", false).await;
    let lot = entry(&mut chief, c1, bags, 10, None).await;
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 2))")
        .bind(organization.to_string())
        .execute(&mut *gate)
        .await
        .unwrap();
    let release = async {
        blocked(&pool, 2).await;
        gate.commit().await.unwrap();
    };
    let (one, two, ()) = tokio::join!(
        chief.post(OPERATIONS, operation(c1, json!({ "kind": "use" }), lot.id, 6)),
        boss.post(OPERATIONS, operation(c1, json!({ "kind": "use" }), lot.id, 6)),
        release
    );
    let mut answers = [one.status, two.status];
    answers.sort();
    assert_eq!(answers, [StatusCode::OK, StatusCode::CONFLICT]);
    assert_eq!(quantities(&mut chief, c1).await, [(4, 0)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_one_only_reaches_their_own_goods(pool: PgPool) {
    let Setup { mut chief, mut boss, c1, c2, rider, .. } = setup(&pool, "norte").await;
    let mut south = setup(&pool, "sur").await;
    let bags = supply(&mut chief, "Bolsas", false).await;
    chief
        .post(
            "/api/inventory/supplies",
            json!({ "name": "BOLSAS", "unit": "box", "min_stock": null, "expires": false }),
        )
        .await
        .fails(StatusCode::CONFLICT, "name_taken");
    let near = entry(&mut chief, c1, bags, 10, None).await;
    let far = entry(&mut boss, c2, bags, 10, None).await;

    // Another center.
    let missing = StatusCode::NOT_FOUND;
    chief.get(&format!("/api/inventory/stock?center_id={c2}")).await.fails(missing, "not_found");
    chief.get(&format!("/api/inventory/lots/{}", far.code)).await.fails(missing, "not_found");
    chief.post(OPERATIONS, operation(c2, json!({ "kind": "use" }), far.id, 1)).await.fails(missing, "not_found");
    chief
        .post(OPERATIONS, operation(c1, json!({ "kind": "use" }), far.id, 1))
        .await
        .fails(StatusCode::CONFLICT, "not_enough");
    let hand = json!({ "kind": "hand_out", "person_id": rider });
    boss.post(OPERATIONS, operation(c2, hand, far.id, 1))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_person");

    // Another organization. Codes repeat between organizations, but goods do not mix.
    south.chief.get(&format!("/api/inventory/lots/{}", near.code)).await.fails(missing, "not_found");
    south.chief.post(OPERATIONS, operation(c1, json!({ "kind": "use" }), near.id, 1)).await.fails(missing, "not_found");
    south
        .chief
        .post(OPERATIONS, operation(south.c1, json!({ "kind": "add" }), near.id, 1))
        .await
        .fails(missing, "not_found");
    let away = json!({ "kind": "transfer", "to_center_id": south.c1 });
    chief
        .post(OPERATIONS, operation(c1, away, near.id, 1))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_center");

    // Another role.
    let mut lab = Client::new(&pool).await;
    lab.login("campo@norte.test", PASSWORD).await;
    lab.get(&format!("/api/inventory/stock?center_id={c1}")).await.fails(StatusCode::FORBIDDEN, "forbidden");
    lab.post(OPERATIONS, operation(c1, json!({ "kind": "use" }), near.id, 1))
        .await
        .fails(StatusCode::FORBIDDEN, "forbidden");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_center_keeps_goods_in_several_warehouses(pool: PgPool) {
    let Setup { mut chief, mut boss, c1, c2, rider, .. } = setup(&pool, "norte").await;
    let mut south = setup(&pool, "sur").await;
    const WAREHOUSES: &str = "/api/inventory/warehouses";
    let stock_path = format!("/api/inventory/stock?center_id={c1}");
    let bad = StatusCode::UNPROCESSABLE_ENTITY;
    let bags = supply(&mut chief, "Bolsas", false).await;
    // With one warehouse nobody has to say which, and nobody reads its name.
    let lot = entry(&mut chief, c1, bags, 100, None).await;
    let first = history(&mut chief, &lot.code).await;
    assert_eq!(first.held[0].holder.warehouse_name, None);
    let main = chief.get(&stock_path).await.read::<Stock>().warehouses[0].id;

    let new = |center: Uuid, name: &str| json!({ "center_id": center, "name": name });
    let cold: Warehouse = chief.post(WAREHOUSES, new(c1, " Cuarto frío ")).await.read();
    assert_eq!(cold.name, "Cuarto frío");
    chief.post(WAREHOUSES, new(c1, "CUARTO FRÍO")).await.fails(StatusCode::CONFLICT, "warehouse_taken");
    chief.post(WAREHOUSES, new(c2, "Otro")).await.fails(StatusCode::NOT_FOUND, "not_found");
    south.boss.post(WAREHOUSES, new(c1, "Otro")).await.fails(StatusCode::NOT_FOUND, "not_found");

    let from = |warehouse: Option<Uuid>, action: Value, quantity: i32| {
        let mut body = operation(c1, action, lot.id, quantity);
        body["warehouse_id"] = json!(warehouse);
        body
    };
    let to_cold = json!({ "kind": "transfer", "to_center_id": c1, "to_warehouse_id": cold.id });
    chief.post(OPERATIONS, from(None, json!({ "kind": "use" }), 1)).await.fails(bad, "choose_warehouse");
    chief.post(OPERATIONS, from(Some(cold.id), to_cold.clone(), 1)).await.fails(bad, "same_warehouse");
    let theirs = south.chief.get(&format!("/api/inventory/stock?center_id={}", south.c1)).await.read::<Stock>();
    let away = json!({ "kind": "transfer", "to_center_id": c1, "to_warehouse_id": theirs.warehouses[0].id });
    chief.post(OPERATIONS, from(Some(main), away, 1)).await.fails(bad, "unknown_warehouse");
    chief.post(OPERATIONS, from(Some(main), to_cold, 30)).await.read::<Saved>();
    let hand = json!({ "kind": "hand_out", "person_id": rider });
    // The center has enough, but this shelf does not.
    chief.post(OPERATIONS, from(Some(cold.id), hand.clone(), 31)).await.fails(StatusCode::CONFLICT, "not_enough");
    chief.post(OPERATIONS, from(Some(cold.id), hand, 10)).await.read::<Saved>();

    let stock: Stock = chief.get(&stock_path).await.read();
    let at = |id| stock.lots[0].at(Some(id));
    assert_eq!((at(main), at(cold.id), stock.lots[0].here, stock.lots[0].carried), (70, 20, 90, 10));

    let closing = |warehouse: Option<Uuid>| {
        json!({ "id": Uuid::now_v7(), "center_id": c1, "person_id": rider, "warehouse_id": warehouse, "reason": null,
            "lines": [{ "lot_id": lot.id, "returned": 4, "used": 6, "lost": 0 }] })
    };
    chief.post("/api/inventory/closings", closing(None)).await.fails(bad, "choose_warehouse");
    chief.post("/api/inventory/closings", closing(Some(main))).await.read::<Saved>();

    // Moving inside the center changes each shelf, not the center.
    let year = time::OffsetDateTime::now_utc().year();
    let mut ledger = async |warehouse: &str| {
        // The organization's day can still be the last one of the year before.
        let path = format!(
            "/api/inventory/movements?center_id={c1}&from={}-01-01&to={year}-12-31&kind=transfer{warehouse}",
            year - 1
        );
        let found: Page<Movement> = chief.get(&path).await.read();
        let moved = found.rows[0].clone();
        assert_eq!(moved.to.unwrap().name(), "C1, Cuarto frío");
        moved.shelf.map(|s| (s.change, s.balance)).unwrap()
    };
    assert_eq!(ledger("").await, (0, 100));
    assert_eq!(ledger(&format!("&warehouse_id={main}")).await, (-30, 70));
    assert_eq!(ledger(&format!("&warehouse_id={}", cold.id)).await, (30, 30));

    // Nobody else has to sign for it: only what Luis took and brought back waits.
    let papers =
        chief.get(&format!("/api/unsigned?center_id={c1}&motorcycles=false")).await.read::<UnsignedList>().rows;
    assert!(papers.iter().all(|p| p.person_name.is_some()));
    assert_eq!(papers.len(), 2);

    // One with goods stays open, and so does the last one.
    let change = |id: Uuid| format!("{WAREHOUSES}/{id}");
    let closed = json!({ "name": "Frío", "is_active": false });
    chief.put(&change(cold.id), closed.clone()).await.fails(StatusCode::CONFLICT, "warehouse_not_empty");
    south.boss.put(&change(cold.id), closed.clone()).await.fails(StatusCode::NOT_FOUND, "not_found");
    let back = json!({ "kind": "transfer", "to_center_id": c1, "to_warehouse_id": main });
    chief.post(OPERATIONS, from(Some(cold.id), back, 20)).await.read::<Saved>();
    chief.put(&change(cold.id), closed.clone()).await.read::<()>();
    let moved = history(&mut chief, &lot.code).await.movements[0].id;
    chief
        .post(&format!("/api/inventory/movements/{moved}/reverse"), json!({ "reason": "Me equivoqué" }))
        .await
        .fails(StatusCode::CONFLICT, "warehouse_closed");
    let empty = boss.get(&format!("/api/inventory/stock?center_id={c2}")).await.read::<Stock>().warehouses[0].id;
    boss.put(&change(empty), closed).await.fails(StatusCode::CONFLICT, "last_warehouse");
    // Again only one is open, so nobody has to choose.
    chief.post(OPERATIONS, from(None, json!({ "kind": "use" }), 94)).await.read::<Saved>();
    assert!(quantities(&mut chief, c1).await.is_empty());
}

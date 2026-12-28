//! Bags and counts.
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Cursor;

use aedes_domain::{
    access::Center,
    lab::{Bag, PendingBag, Photo},
};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Client, PASSWORD, admin, join};
use image::{DynamicImage, ImageFormat};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// A collected bag, as if a phone had sent it.
async fn bag(pool: &PgPool, organization: Uuid, center: &str, code: &str) {
    sqlx::query(
        "with place as (select id from center where organization_id = $1 and code = $2),
         person as (select id, user_id from membership where organization_id = $1 limit 1),
         point as (insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude)
                   select gen_random_uuid(), $1, id, 'P-' || $3, 'Casa', 19, -99 from place returning id),
         phone as (insert into device (id, organization_id, membership_id, name, location_mode, code_hash,
                                       code_expires_at, created_by)
                   select gen_random_uuid(), $1, id, 'Moto', 'visits', sha256(random()::text::bytea), now(), user_id
                   from person returning id),
         day as (insert into workday (id, organization_id, device_id, membership_id, started_at)
                 select gen_random_uuid(), $1, phone.id, person.id, now() from phone, person returning id)
         insert into visit (id, organization_id, center_id, point_id, workday_id, device_id, membership_id, result,
                            has_eggs, bag_code, device_time, clock_offset_s)
         select gen_random_uuid(), $1, place.id, point.id, day.id, phone.id, person.id, 'collected', true, $3, now(), 0
         from place, point, day, phone, person",
    )
    .bind(organization)
    .bind(center)
    .bind(code)
    .execute(pool)
    .await
    .unwrap();
}

fn png() -> Vec<u8> {
    let mut png = Vec::new();
    DynamicImage::new_rgb8(40, 20).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
    png
}

async fn upload(client: &mut Client, visit: Uuid, body: Vec<u8>) -> common::Reply {
    let path = format!("/api/lab/visits/{visit}/photos");
    client.send(Request::post(path).header("x-aedes", "1"), Body::from(body)).await
}

/// Someone from the lab who works in C1 only.
async fn setup(pool: &PgPool, name: &str) -> (Client, Client, Uuid) {
    let (boss, organization) = admin(pool, name, &format!("jefa@{name}.test")).await;
    let email = format!("lab@{name}.test");
    join(pool, organization, &email, "lab").await;
    let mut lab = Client::new(pool).await;
    lab.login(&email, PASSWORD).await;
    (boss, lab, organization)
}

fn count(bag: &Bag, photo: &Photo, marks: Value, corrects: Value) -> Value {
    json!({ "visit_id": bag.visit_id, "photo_id": photo.id, "marks": marks, "corrects": corrects })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_bag_is_received_counted_and_corrected(pool: PgPool) {
    let (mut boss, mut lab, organization) = setup(&pool, "norte").await;
    bag(&pool, organization, "C1", "B-1").await;
    let center = lab.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let list = format!("/api/lab/bags?center_id={center}");
    assert!(!lab.get(&list).await.read::<Vec<PendingBag>>()[0].is_received);

    let opened: Bag = lab.post("/api/lab/bags/b-1/receive", json!({})).await.read();
    assert!((opened.has_eggs, opened.photo.is_none(), opened.counts.is_empty()) == (true, true, true));
    assert!(lab.get(&list).await.read::<Vec<PendingBag>>()[0].is_received);
    upload(&mut lab, opened.visit_id, b"no".to_vec()).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_photo");
    // A mistyped code can be undone until there is work on the bag.
    let undo = format!("/api/lab/visits/{}/return", opened.visit_id);
    lab.post(&undo, json!({})).await.read::<()>();
    assert!(!lab.get(&list).await.read::<Vec<PendingBag>>()[0].is_received);
    upload(&mut lab, opened.visit_id, png()).await.fails(StatusCode::NOT_FOUND, "not_found");
    lab.post("/api/lab/bags/B-1/receive", json!({})).await.read::<Bag>();
    let photo: Photo = upload(&mut lab, opened.visit_id, png()).await.read();
    lab.post(&undo, json!({})).await.fails(StatusCode::CONFLICT, "already_started");
    assert_eq!((photo.width, photo.height), (40, 20));
    assert_eq!(lab.get(&format!("/api/lab/photos/{}", photo.id)).await.status, StatusCode::OK);

    let outside = count(&opened, &photo, json!([{ "x": 41, "y": 0 }]), Value::Null);
    lab.post("/api/lab/counts", outside).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_mark");
    let two = json!([{ "x": 1, "y": 2 }, { "x": 3, "y": 4 }]);
    lab.post("/api/lab/counts", count(&opened, &photo, two.clone(), Value::Null)).await.read::<()>();
    // The same person sending the same again only lost the answer.
    lab.post("/api/lab/counts", count(&opened, &photo, two.clone(), Value::Null)).await.read::<()>();
    boss.post("/api/lab/counts", count(&opened, &photo, two, Value::Null))
        .await
        .fails(StatusCode::CONFLICT, "already_counted");
    let most: Vec<Value> = (0..5000).map(|_| json!({ "x": 40, "y": 20 })).collect();
    lab.post("/api/lab/counts", count(&opened, &photo, json!(most), Value::Null))
        .await
        .fails(StatusCode::CONFLICT, "already_counted");
    assert!(lab.get(&list).await.read::<Vec<PendingBag>>().is_empty());

    let counted: Bag = lab.post("/api/lab/bags/B-1/receive", json!({})).await.read();
    assert_eq!((counted.counts[0].marks.len(), counted.photo.as_ref()), (2, Some(&photo)));
    let correct = |reason: &str| {
        let corrects = json!({ "count_id": counted.counts[0].id, "reason": reason });
        count(&opened, &photo, json!([]), corrects)
    };
    boss.post("/api/lab/counts", correct(" x ")).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_reason");
    boss.post("/api/lab/counts", correct("Era polvo")).await.read::<()>();
    lab.post("/api/lab/counts", correct("Otra vez")).await.fails(StatusCode::CONFLICT, "already_corrected");
    let bag: Bag = lab.post("/api/lab/bags/B-1/receive", json!({})).await.read();
    let history: Vec<_> = bag.counts.iter().map(|c| (c.marks.len(), c.void_reason.as_deref())).collect();
    assert_eq!(history, [(0, None), (2, Some("Era polvo"))]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn bags_stay_inside_their_center_and_organization(pool: PgPool) {
    let (mut boss, mut lab, north) = setup(&pool, "norte").await;
    let (_, mut other, _) = setup(&pool, "sur").await;
    bag(&pool, north, "C1", "B-1").await;
    bag(&pool, north, "C2", "B-2").await;
    let bag: Bag = lab.post("/api/lab/bags/B-1/receive", json!({})).await.read();
    let photo: Photo = upload(&mut lab, bag.visit_id, png()).await.read();
    let far: Bag = boss.post("/api/lab/bags/B-2/receive", json!({})).await.read();
    let far_photo: Photo = upload(&mut boss, far.visit_id, png()).await.read();

    for (client, code, bag, photo) in [(&mut lab, "B-2", &far, &far_photo), (&mut other, "B-1", &bag, &photo)] {
        client
            .post(&format!("/api/lab/bags/{code}/receive"), json!({}))
            .await
            .fails(StatusCode::UNPROCESSABLE_ENTITY, "unknown_bag");
        client.get(&format!("/api/lab/photos/{}", photo.id)).await.fails(StatusCode::NOT_FOUND, "not_found");
        upload(client, bag.visit_id, png()).await.fails(StatusCode::NOT_FOUND, "not_found");
        client
            .post("/api/lab/counts", count(bag, photo, json!([]), Value::Null))
            .await
            .fails(StatusCode::NOT_FOUND, "not_found");
    }
    // A photo of another bag is not proof of this one.
    boss.post("/api/lab/counts", count(&bag, &far_photo, json!([]), Value::Null))
        .await
        .fails(StatusCode::NOT_FOUND, "not_found");

    join(&pool, north, "leo@norte.test", "field").await;
    let mut field = Client::new(&pool).await;
    field.login("leo@norte.test", PASSWORD).await;
    field.post("/api/lab/bags/B-1/receive", json!({})).await.fails(StatusCode::FORBIDDEN, "forbidden");
}

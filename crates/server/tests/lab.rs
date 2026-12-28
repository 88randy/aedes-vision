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
use common::{Client, PASSWORD, Seed, admin, join};
use image::{DynamicImage, ImageFormat};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn bag(pool: &PgPool, organization: Uuid, center: &str, code: &str) {
    let point = format!("P-{code}");
    Seed { center, point: &point, bag: Some(code), ..Seed::default() }.save(pool, organization).await;
}

fn png() -> Vec<u8> {
    let mut png = Vec::new();
    DynamicImage::new_rgb8(40, 20).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
    png
}

/// Almost 4 MB, like the ones of a phone. Noise does not compress.
fn large_png() -> Vec<u8> {
    let mut state = 1u32;
    let noise = image::RgbImage::from_fn(1200, 1000, |_, _| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        image::Rgb([(state >> 8) as u8, (state >> 16) as u8, (state >> 24) as u8])
    });
    let mut png = Vec::new();
    noise.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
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
    let large = large_png();
    assert!(large.len() > 3_000_000);
    let taken: Photo = upload(&mut lab, opened.visit_id, large).await.read();
    assert_eq!((taken.width, taken.height), (1200, 1000));
    let photo: Photo = upload(&mut lab, opened.visit_id, png()).await.read();
    lab.post(&undo, json!({})).await.fails(StatusCode::CONFLICT, "already_started");
    assert_eq!((photo.width, photo.height), (40, 20));
    assert_eq!(lab.get(&format!("/api/lab/photos/{}", photo.id)).await.status, StatusCode::OK);

    let outside = count(&opened, &photo, json!([{ "x": 41, "y": 0 }]), Value::Null);
    lab.post("/api/lab/counts", outside).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_mark");
    let cut = count(&opened, &photo, json!([{ "x": 30, "y": 0, "size": [11, 5] }]), Value::Null);
    lab.post("/api/lab/counts", cut).await.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_mark");
    let two = json!([{ "x": 1, "y": 2 }, { "x": 3, "y": 4, "size": [5, 6] }]);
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
    assert_eq!(counted.counts[0].marks[1].size, Some((5, 6)));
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

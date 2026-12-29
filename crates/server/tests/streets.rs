//! The streets arrive by themselves around the places that are saved.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use aedes_domain::{
    access::{Center, City},
    streets::Streets as State,
};
use aedes_server::{
    App,
    photos::Photos,
    router,
    streets::{Streets, update},
};
use axum::http::StatusCode;
use common::{Client, admin, developer};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use uuid::Uuid;

/// Does what the real program does with its arguments, without any map.
const TOOL: &str = r#"#!/bin/sh
here=$(dirname "$0")
[ -e "$here/broken" ] && { echo "no such day" >&2; exit 1; }
echo "$@" >> "$here/asked"
case "$1" in
  extract) echo "PMTiles $4 $5" > "$3" ;;
  merge) cat "$2" "$3" > "$4" ;;
esac
"#;

struct Setup {
    folder: PathBuf,
    app: App,
}

impl Setup {
    async fn new(pool: &PgPool) -> Self {
        let folder = std::env::temp_dir().join(format!("aedes-streets-{}", Uuid::now_v7()));
        fs::create_dir_all(folder.join("files")).unwrap();
        let tool = folder.join("tool");
        fs::write(&tool, TOOL).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        let app = app(pool, &folder).await;
        Self { folder, app }
    }

    /// How many times the program ran.
    fn asked(&self) -> usize {
        fs::read_to_string(self.folder.join("asked")).unwrap_or_default().lines().count()
    }

    fn map(&self) -> String {
        fs::read_to_string(self.folder.join("files/map.pmtiles")).unwrap()
    }

    fn squares(&self) -> usize {
        let areas = fs::read(self.folder.join("files/areas.geojson")).unwrap();
        serde_json::from_slice::<Value>(&areas).unwrap()["coordinates"].as_array().unwrap().len()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

async fn app(pool: &PgPool, folder: &Path) -> App {
    let pool = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move { sqlx::query("set role aedes_app").execute(conn).await.map(|_| ()) })
        })
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let photos = Photos::from_url(&format!("file://{}", folder.display())).unwrap();
    let streets = Streets::new(folder.join("tool"), "https://maps.test/{day}".into(), folder.join("files"));
    App::new(pool, [7; 32], true, false, photos).with_streets(Some(streets))
}

/// The same person, on a server that brings streets.
fn on(client: Client, setup: &Setup) -> Client {
    Client { app: router(setup.app.clone(), None, Some(&setup.folder.join("files"))), ..client }
}

fn center(code: &str, latitude: f64, longitude: f64) -> Value {
    let home = json!({ "latitude": latitude, "longitude": longitude, "zoom": 12.0 });
    let place = json!({ "time_zone": null, "work_days": null, "home": home });
    json!({ "code": code, "name": code, "place": place })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_place_brings_its_streets_once(pool: PgPool) {
    let setup = Setup::new(&pool).await;
    let (client, _) = admin(&pool, "Norte", "ana@example.test").await;
    let mut ana = on(client, &setup);

    // Before the first center there is only the world.
    update(&setup.app).await.unwrap();
    assert_eq!((setup.asked(), setup.map().contains("--region")), (1, false));
    assert_eq!(ana.get("/api/streets").await.read::<State>(), State::Ready);

    // A center that does not say where it is has no streets, until it or one of its points does.
    let nowhere =
        json!({ "code": "N", "name": "Nuevo", "place": { "time_zone": null, "work_days": null, "home": null } });
    let nowhere: Center = ana.post("/api/centers", nowhere).await.read();
    let unplaced = State::Unplaced { id: nowhere.id, name: "Nuevo".into() };
    assert_eq!(ana.get("/api/streets").await.read::<State>(), unplaced);
    let mut closed = json!({ "name": "Nuevo", "is_active": false });
    closed["place"] = json!({ "time_zone": null, "work_days": null, "home": null });
    ana.put(&format!("/api/centers/{}", nowhere.id), closed).await.read::<()>();
    assert_eq!(ana.get("/api/streets").await.read::<State>(), State::Ready);

    let mexico: Center = ana.post("/api/centers", center("MX", 19.41, -99.17)).await.read();
    assert_eq!(ana.get("/api/streets").await.read::<State>(), State::Coming);
    update(&setup.app).await.unwrap();
    assert_eq!(ana.get("/api/streets").await.read::<State>(), State::Ready);
    assert_eq!((setup.asked(), setup.squares()), (4, 25));
    assert!(setup.map().contains("--region"));

    // What fits in what there is downloads nothing, also after starting again.
    let point =
        json!({ "center_id": mexico.id, "code": "P-1", "name": "Casa", "latitude": "19.42", "longitude": "-99.16" });
    ana.post("/api/points", point).await.read::<Uuid>();
    update(&setup.app).await.unwrap();
    update(&app(&pool, &setup.folder).await).await.unwrap();
    assert_eq!(setup.asked(), 4);

    // Another country is added, and what is no longer used leaves.
    let bogota: Center = ana.post("/api/centers", center("CO", 4.65, -74.08)).await.read();
    update(&setup.app).await.unwrap();
    assert_eq!((setup.asked(), setup.squares()), (7, 50));
    let mut closed = center("CO", 4.65, -74.08);
    closed["is_active"] = json!(false);
    ana.put(&format!("/api/centers/{}", bogota.id), closed).await.read::<()>();
    assert_eq!(ana.get("/api/streets").await.read::<State>(), State::Ready);
    update(&setup.app).await.unwrap();
    assert_eq!((setup.asked(), setup.squares()), (10, 25));
    assert_eq!(fs::read_dir(setup.folder.join("files")).unwrap().count(), 3, "no parts are left");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_failure_is_told_and_an_admin_tries_again(pool: PgPool) {
    let setup = Setup::new(&pool).await;
    let (client, _) = admin(&pool, "Norte", "ana@example.test").await;
    let mut ana = on(client, &setup);
    ana.post("/api/centers", center("MX", 19.41, -99.17)).await.read::<Center>();
    update(&setup.app).await.unwrap();
    let before = setup.map();

    fs::write(setup.folder.join("broken"), "").unwrap();
    ana.post("/api/centers", center("CO", 4.65, -74.08)).await.read::<Center>();
    let working = tokio::spawn(aedes_server::streets::keep_current(setup.app.clone()));
    let wait = async |ana: &mut Client, expected: State| {
        for _ in 0..200 {
            if ana.get("/api/streets").await.read::<State>() == expected {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("never {expected:?}");
    };
    wait(&mut ana, State::Failed).await;
    assert_eq!(setup.map(), before, "the earlier streets stay");

    // Another organization does not wait for these streets.
    let (other, _) = admin(&pool, "Sur", "sol@example.test").await;
    assert_eq!(on(other, &setup).get("/api/streets").await.read::<State>(), State::Ready);

    fs::remove_file(setup.folder.join("broken")).unwrap();
    ana.post("/api/streets", json!(null)).await.read::<State>();
    wait(&mut ana, State::Ready).await;
    assert_eq!(setup.squares(), 50);
    working.abort();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_finds_a_city(pool: PgPool) {
    Client::new(&pool).await.get("/api/cities?name=bogota").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    let (mut ana, _) = admin(&pool, "Norte", "ana@example.test").await;
    let found: Vec<City> = ana.get("/api/cities?name=bogota").await.read();
    assert_eq!((found[0].name.as_str(), found[0].country.as_str()), ("Bogotá", "CO"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_an_admin_asks_again_and_only_the_map_is_public(pool: PgPool) {
    let setup = Setup::new(&pool).await;
    update(&setup.app).await.unwrap();
    let mut anyone = on(Client::new(&pool).await, &setup);
    anyone.get("/api/streets").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    let mut dani = on(developer(&pool, "dani@example.test").await, &setup);
    assert_ne!(dani.post("/api/streets", json!(null)).await.status, StatusCode::OK);
    for private in ["areas.json", "areas.geojson"] {
        assert_ne!(anyone.get(&format!("/files/{private}")).await.status, StatusCode::OK);
    }
}

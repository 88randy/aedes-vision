//! What Firebase is told, by whom and about which phone. The text of a message never leaves this way.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};

use aedes_domain::{
    access::Center,
    inventory::{Lot, Saved, Supply},
    points::FieldPerson,
    push::PushApp,
};
use aedes_server::{App, push::Push, router};
use axum::{
    Form, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use common::{Client, admin, connect, developer, field_person};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};
use uuid::Uuid;

/// With the shape of the real ones, which are public.
const API_KEY: &str = "A-only-for-tests-0000000000000000000000";

/// What Google received: the project, the pass and the message.
type Sent = (String, String, Value);

#[derive(Clone)]
struct Google {
    sent: UnboundedSender<Sent>,
    passes: Arc<Mutex<Vec<String>>>,
    /// Phones that no longer have the app.
    gone: Arc<Mutex<Vec<String>>>,
}

struct Setup {
    folder: PathBuf,
    google: Google,
    url: String,
    sent: UnboundedReceiver<Sent>,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn openssl(folder: &std::path::Path, args: &str) {
    assert!(Command::new("openssl").args(args.split(' ')).current_dir(folder).output().unwrap().status.success());
}

async fn give_pass(State(google): State<Google>, Form(form): Form<HashMap<String, String>>) -> Json<Value> {
    assert_eq!(form["grant_type"], "urn:ietf:params:oauth:grant-type:jwt-bearer");
    google.passes.lock().unwrap().push(form["assertion"].clone());
    Json(json!({ "access_token": "pass", "expires_in": 3600, "token_type": "Bearer" }))
}

async fn send(
    State(google): State<Google>,
    Path((project, _)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> StatusCode {
    let phone = body["message"]["fid"].as_str().unwrap().to_owned();
    google.sent.send((project, headers["authorization"].to_str().unwrap().to_owned(), body)).unwrap();
    if google.gone.lock().unwrap().contains(&phone) { StatusCode::NOT_FOUND } else { StatusCode::OK }
}

impl Setup {
    async fn new() -> Self {
        let (sender, sent) = unbounded_channel();
        let google = Google { sent: sender, passes: Arc::default(), gone: Arc::default() };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/token", post(give_pass))
            .route("/v1/projects/{project}/{action}", post(send))
            .with_state(google.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });

        let folder = std::env::temp_dir().join(format!("aedes-push-{}", Uuid::now_v7()));
        fs::create_dir_all(&folder).unwrap();
        openssl(&folder, "genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out private.pem");
        openssl(&folder, "rsa -in private.pem -RSAPublicKey_out -outform DER -out public.der");
        let setup = Self { folder, google, url, sent };
        setup.write_key("mosquitos");
        setup.write_services("mx.aedesvision.field");
        setup
    }

    fn write_key(&self, project: &str) {
        let pem = fs::read_to_string(self.folder.join("private.pem")).unwrap();
        let key = json!({ "type": "service_account", "project_id": project, "private_key": pem,
                          "client_email": "server@mosquitos.test", "token_uri": format!("{}/token", self.url) });
        fs::write(self.folder.join("key.json"), key.to_string()).unwrap();
    }

    fn write_services(&self, package: &str) {
        let app = |package: &str, id: &str| {
            json!({ "client_info": { "mobilesdk_app_id": id, "android_client_info": { "package_name": package } },
                    "api_key": [{ "current_key": API_KEY }] })
        };
        let services = json!({ "project_info": { "project_number": "42", "project_id": "mosquitos" },
                               "client": [app("test.other", "1:42:android:0"), app(package, "1:42:android:1")] });
        fs::write(self.folder.join("google-services.json"), services.to_string()).unwrap();
    }

    fn push(&self) -> Result<Option<Push>, String> {
        Push::read(&self.folder, &self.url)
    }

    async fn app(&self, pool: &PgPool) -> App {
        Client::server(pool, false).await.with_push(self.push().unwrap())
    }

    /// What each phone was told, in any order.
    async fn told(&mut self, phones: usize) -> Vec<(String, String)> {
        let mut told = Vec::new();
        for _ in 0..phones {
            let (project, pass, body) = timeout(Duration::from_secs(10), self.sent.recv()).await.unwrap().unwrap();
            assert_eq!((project.as_str(), pass.as_str()), ("mosquitos", "Bearer pass"));
            assert_eq!(body["message"]["android"], json!({ "priority": "HIGH", "collapseKey": "news" }));
            assert_eq!(body["message"].as_object().unwrap().len(), 3, "{body}");
            let text = |value: &Value| value.as_str().unwrap().to_owned();
            told.push((text(&body["message"]["fid"]), text(&body["message"]["data"]["news"])));
        }
        told.sort();
        told
    }
}

fn on(client: Client, app: &App) -> Client {
    Client { app: router(app.clone(), None, None), ..client }
}

fn message(audience: Value) -> Value {
    json!({ "id": Uuid::now_v7(), "audience": audience, "body": "Traigan impermeable" })
}

fn told(phone: &str, news: &str) -> (String, String) {
    (phone.to_owned(), news.to_owned())
}

async fn saved(pool: &PgPool, device: Uuid) -> Option<String> {
    sqlx::query_scalar("select push_id from device where id = $1").bind(device).fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_phone_hears_what_is_for_its_person(pool: PgPool) {
    let mut setup = Setup::new().await;
    let app = setup.app(&pool).await;
    let (boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let (other, _) = admin(&pool, "sur", "jefa@sur.test").await;
    let (mut boss, mut other) = (on(boss, &app), on(other, &app));
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "Norte" })).await.read::<Center>().id;
    let south = other.post("/api/centers", json!({ "code": "S1", "name": "Sur" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut boss, "norte", center).await;
    let far = field_person(&pool, &mut other, "sur", south).await;
    let (phone, leo_phone) = connect(&pool, &mut boss, leo, "visits").await;
    let (far_phone, _) = connect(&pool, &mut other, far, "visits").await;
    let (mut phone, mut far_phone) = (on(phone, &app), on(far_phone, &app));

    let project = PushApp {
        project_id: "mosquitos".into(),
        app_id: "1:42:android:1".into(),
        api_key: API_KEY.into(),
        sender_id: "42".into(),
    };
    // First it asks which project, and later it tells where it is.
    assert_eq!(phone.post("/api/field/push", json!({ "id": null })).await.read::<Option<PushApp>>(), Some(project));
    phone.post("/api/field/push", json!({ "id": "leo" })).await.read::<Option<PushApp>>();
    far_phone.post("/api/field/push", json!({ "id": "far" })).await.read::<Option<PushApp>>();
    for id in ["", "con espacio", &"a".repeat(513)] {
        let reply = phone.post("/api/field/push", json!({ "id": id })).await;
        reply.fails(StatusCode::UNPROCESSABLE_ENTITY, "invalid_record");
    }
    boss.post("/api/field/push", json!({ "id": "web" })).await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");

    boss.post("/api/messages", message(json!({ "to": "everyone" }))).await.read::<Uuid>();
    assert_eq!(setup.told(1).await, [told("leo", "message")]);

    let new = json!({ "name": "Bolsas", "unit": "piece", "expires": false, "min_stock": null });
    let supply = boss.post("/api/inventory/supplies", new).await.read::<Supply>().id;
    let entry = json!({ "id": Uuid::now_v7(), "center_id": center, "supply_id": supply, "quantity": 100,
                        "maker_code": null, "expires_on": null });
    let lot = boss.post("/api/inventory/entries", entry).await.read::<Lot>().id;
    let delivery = json!({ "id": Uuid::now_v7(), "center_id": center, "action": { "kind": "hand_out", "person_id": leo },
                           "items": [{ "lot_id": lot, "quantity": 5 }] });
    boss.post("/api/inventory/operations", delivery).await.read::<Saved>();
    assert_eq!(setup.told(1).await, [told("leo", "paper")]);

    let mut dev = on(developer(&pool, "dev@taller.test").await, &app);
    let everyone = json!({ "id": Uuid::now_v7(), "client_id": null, "body": "Hoy se actualiza" });
    dev.post("/api/developer/announcements", everyone).await.read::<()>();
    assert_eq!(setup.told(2).await, [told("far", "message"), told("leo", "message")]);

    // Who we are is proved once, and the pass serves for the rest.
    let passes = setup.google.passes.lock().unwrap().clone();
    assert_eq!(passes.len(), 1);
    let (text, signature) = passes[0].rsplit_once('.').unwrap();
    let public = fs::read(setup.folder.join("public.der")).unwrap();
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public)
        .verify(text.as_bytes(), &BASE64_URL_SAFE_NO_PAD.decode(signature).unwrap())
        .unwrap();
    let claims = BASE64_URL_SAFE_NO_PAD.decode(text.split_once('.').unwrap().1).unwrap();
    let claims: Value = serde_json::from_slice(&claims).unwrap();
    assert_eq!(claims["iss"], "server@mosquitos.test");
    assert_eq!(claims["aud"], format!("{}/token", setup.url));
    assert_eq!(claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(), 3600);

    // Without the app, Firebase does not know the phone and it is forgotten.
    setup.google.gone.lock().unwrap().push("leo".into());
    boss.post("/api/messages", message(json!({ "to": "person", "who": leo }))).await.read::<Uuid>();
    setup.told(1).await;
    for _ in 0..200 {
        if saved(&pool, leo_phone).await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(saved(&pool, leo_phone).await, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_that_changed_hands_hears_only_about_its_new_person(pool: PgPool) {
    let mut setup = Setup::new().await;
    let app = setup.app(&pool).await;
    let mut boss = on(admin(&pool, "norte", "jefa@norte.test").await.0, &app);
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "Norte" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut boss, "norte", center).await;
    field_person(&pool, &mut boss, "otra", center).await;
    let people: Vec<FieldPerson> = boss.get("/api/devices/people").await.read();
    let mia = people.iter().find(|person| person.id != leo).unwrap().id;
    let (phone, before) = connect(&pool, &mut boss, leo, "visits").await;
    on(phone, &app).post("/api/field/push", json!({ "id": "moto" })).await.read::<Option<PushApp>>();
    let (phone, now) = connect(&pool, &mut boss, mia, "visits").await;
    let mut phone = on(phone, &app);
    phone.post("/api/field/push", json!({ "id": "moto" })).await.read::<Option<PushApp>>();
    assert_eq!((saved(&pool, before).await, saved(&pool, now).await), (None, Some("moto".into())));

    boss.post("/api/messages", message(json!({ "to": "everyone" }))).await.read::<Uuid>();
    assert_eq!(setup.told(1).await, [told("moto", "message")]);

    // Disconnected, it hears nothing: the next message is for whoever is connected later.
    boss.post(&format!("/api/devices/{now}/revoke"), json!({})).await.read::<()>();
    boss.post("/api/messages", message(json!({ "to": "everyone" }))).await.read::<Uuid>();
    let (phone, _) = connect(&pool, &mut boss, leo, "visits").await;
    on(phone, &app).post("/api/field/push", json!({ "id": "nuevo" })).await.read::<Option<PushApp>>();
    boss.post("/api/messages", message(json!({ "to": "person", "who": leo }))).await.read::<Uuid>();
    assert_eq!(setup.told(1).await, [told("nuevo", "message")]);
}

#[tokio::test]
async fn the_files_of_firebase_are_checked_at_the_start() {
    let setup = Setup::new().await;
    assert!(setup.push().unwrap().is_some());
    let problem = || setup.push().err().unwrap();
    setup.write_services("test.wrong");
    assert_eq!(problem(), "google-services.json does not have the Android app mx.aedesvision.field");
    setup.write_services("mx.aedesvision.field");
    setup.write_key("another");
    assert_eq!(problem(), "google-services.json and key.json are from different projects of Firebase");
    fs::write(setup.folder.join("key.json"), "{\"private_key\": \"hidden\"").unwrap();
    assert!(problem().ends_with("key.json is not the file that Firebase gives"));
    fs::remove_file(setup.folder.join("key.json")).unwrap();
    assert_eq!(problem(), "Firebase needs both google-services.json and key.json");
    fs::remove_file(setup.folder.join("google-services.json")).unwrap();
    assert!(setup.push().unwrap().is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_firebase_everything_else_works(pool: PgPool) {
    let (mut boss, _) = admin(&pool, "norte", "jefa@norte.test").await;
    let center = boss.post("/api/centers", json!({ "code": "N1", "name": "Norte" })).await.read::<Center>().id;
    let leo = field_person(&pool, &mut boss, "norte", center).await;
    let (mut phone, _) = connect(&pool, &mut boss, leo, "visits").await;
    assert_eq!(phone.post("/api/field/push", json!({ "id": null })).await.read::<Option<PushApp>>(), None);
    boss.post("/api/messages", message(json!({ "to": "everyone" }))).await.read::<Uuid>();
}

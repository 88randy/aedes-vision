//! Tells phones through Firebase that something is new. Optional: without it, an open app finds out within a minute.

use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use aedes_domain::{
    push::{News, PushApp, PushId},
    signatures::Paper,
};
use axum::{Json, Router, extract::State, routing::post};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use reqwest::{Client, StatusCode, header::CONTENT_TYPE, redirect::Policy};
use ring::{rand::SystemRandom, rsa::KeyPair, signature::RSA_PKCS1_SHA256};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use tokio::{sync::Mutex, task::JoinSet};
use uuid::Uuid;

use crate::{
    App, db,
    devices::FieldDevice,
    error::{ApiError, Result},
};

pub const GOOGLE: &str = "https://fcm.googleapis.com";
/// How the phone app is called in Firebase.
const PACKAGE: &str = "mx.aedesvision.field";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
/// Phones told at the same time.
const TOGETHER: usize = 20;

type Problem = Box<dyn std::error::Error + Send + Sync>;

pub fn routes() -> Router<App> {
    Router::new().route("/field/push", post(register))
}

/// The files of Firebase, and the pass that Google gives for an hour.
pub struct Push {
    app: PushApp,
    account: Account,
    key: KeyPair,
    client: Client,
    send_to: String,
    pass: Mutex<Option<(String, Instant)>>,
}

#[derive(Deserialize)]
struct Account {
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
}

#[derive(Deserialize)]
struct Services {
    project_info: Project,
    client: Vec<Installed>,
}

#[derive(Deserialize)]
struct Project {
    project_id: String,
    project_number: String,
}

#[derive(Deserialize)]
struct Installed {
    client_info: Info,
    api_key: Vec<Key>,
}

#[derive(Deserialize)]
struct Info {
    mobilesdk_app_id: String,
    android_client_info: Android,
}

#[derive(Deserialize)]
struct Android {
    package_name: String,
}

#[derive(Deserialize)]
struct Key {
    current_key: String,
}

#[derive(Deserialize)]
struct Pass {
    access_token: String,
    expires_in: u64,
}

impl Push {
    /// The two files that Firebase gives. Without any of them it is off.
    pub fn read(folder: &Path, google: &str) -> std::result::Result<Option<Self>, String> {
        let (services, account) = (folder.join("google-services.json"), folder.join("key.json"));
        match (services.is_file(), account.is_file()) {
            (false, false) => return Ok(None),
            (true, true) => {}
            _ => return Err("Firebase needs both google-services.json and key.json".to_owned()),
        }
        let services: Services = parse(&services)?;
        let account: Account = parse(&account)?;
        if services.project_info.project_id != account.project_id {
            return Err("google-services.json and key.json are from different projects of Firebase".to_owned());
        }
        let installed = services
            .client
            .into_iter()
            .find(|client| client.client_info.android_client_info.package_name == PACKAGE)
            .ok_or_else(|| format!("google-services.json does not have the Android app {PACKAGE}"))?;
        let api_key = installed.api_key.into_iter().next().ok_or("google-services.json has no API key")?.current_key;
        let app = PushApp {
            project_id: services.project_info.project_id,
            app_id: installed.client_info.mobilesdk_app_id,
            api_key,
            sender_id: services.project_info.project_number,
        };
        // Firebase stops the phone app when these are not as it expects.
        let is_key = app.api_key.len() == 39
            && app.api_key.starts_with('A')
            && app.api_key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
        if !is_key || !app.app_id.contains(':') || app.sender_id.is_empty() {
            return Err("google-services.json is incomplete".to_owned());
        }
        let key = private_key(&account.private_key).ok_or("the private key of key.json cannot be read")?;
        // A redirect could take the pass to another server.
        let client = Client::builder().timeout(Duration::from_secs(20)).redirect(Policy::none()).build();
        Ok(Some(Self {
            send_to: format!("{google}/v1/projects/{}/messages:send", account.project_id),
            app,
            account,
            key,
            client: client.map_err(|e| e.to_string())?,
            pass: Mutex::default(),
        }))
    }

    async fn pass(&self) -> std::result::Result<String, Problem> {
        // Whoever comes first asks for it and the rest wait.
        let mut pass = self.pass.lock().await;
        if let Some((pass, until)) = &*pass
            && Instant::now() < *until
        {
            return Ok(pass.clone());
        }
        let body = format!(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={}",
            self.assertion(OffsetDateTime::now_utc().unix_timestamp())?
        );
        let answer = self
            .client
            .post(&self.account.token_uri)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await?;
        if !answer.status().is_success() {
            return Err(format!("Google refused key.json with {}", answer.status()).into());
        }
        let new: Pass = serde_json::from_slice(&answer.bytes().await?)?;
        let until = Instant::now() + Duration::from_secs(new.expires_in.saturating_sub(60));
        *pass = Some((new.access_token.clone(), until));
        Ok(new.access_token)
    }

    /// Proves who we are, signed with the key of the project.
    fn assertion(&self, now: i64) -> std::result::Result<String, Problem> {
        let claims = json!({ "iss": self.account.client_email, "scope": SCOPE, "aud": self.account.token_uri,
                             "iat": now, "exp": now + 3600 });
        let part = |value: serde_json::Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
        let text = format!("{}.{}", part(json!({ "alg": "RS256", "typ": "JWT" })), part(claims));
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), text.as_bytes(), &mut signature)
            .map_err(|_| "the key did not sign")?;
        Ok(format!("{text}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature)))
    }

    /// Whether Firebase still knows this phone.
    async fn tell(&self, phone: &str, news: News) -> std::result::Result<bool, Problem> {
        let pass = self.pass().await?;
        // Several notices while the phone is off arrive as one, because they all say the same.
        let message = json!({ "message": { "fid": phone, "data": { "news": news.as_str() },
                                           "android": { "priority": "HIGH", "collapseKey": "news" } } });
        let answer = self
            .client
            .post(&self.send_to)
            .bearer_auth(pass)
            .header(CONTENT_TYPE, "application/json")
            .body(message.to_string())
            .send()
            .await?;
        match answer.status() {
            StatusCode::NOT_FOUND => Ok(false),
            status if status.is_success() => Ok(true),
            status => {
                if status == StatusCode::UNAUTHORIZED {
                    *self.pass.lock().await = None;
                }
                Err(format!("Firebase answered {status}").into())
            }
        }
    }
}

fn parse<T: serde::de::DeserializeOwned>(path: &Path) -> std::result::Result<T, String> {
    let text = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // The error does not show the content, which has the key.
    serde_json::from_slice(&text).map_err(|_| format!("{} is not the file that Firebase gives", path.display()))
}

fn private_key(pem: &str) -> Option<KeyPair> {
    let body: String = pem.lines().filter(|line| !line.starts_with("-----")).map(str::trim).collect();
    KeyPair::from_pkcs8(&BASE64_STANDARD.decode(body).ok()?).ok()
}

/// The phone tells where Firebase finds it, and hears which project to ask.
async fn register(
    State(app): State<App>,
    device: FieldDevice,
    Json(push): Json<PushId>,
) -> Result<Json<Option<PushApp>>> {
    if !push.is_valid() {
        return Err(ApiError::Invalid("invalid_record"));
    }
    if let Some(id) = push.id {
        let mut tx = device.begin(&app).await?;
        // A phone that changed hands only hears about its person of today.
        sqlx::query(
            "update device set push_id = case when id = $1 then $2 end
             where (id = $1 and push_id is distinct from $2) or (id <> $1 and push_id = $2)",
        )
        .bind(device.id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    Ok(Json(app.push.as_ref().map(|push| push.app.clone())))
}

/// Who has to hear.
enum To {
    People(Uuid, Vec<Uuid>),
    /// The person of the field staff who has to sign it, if there is one.
    Signer(Uuid, Paper, i32),
    /// Everyone in one organization, or in all.
    Everyone(Option<Uuid>),
}

impl App {
    pub(crate) fn tell_people(&self, organization: Uuid, people: Vec<Uuid>) {
        self.tell(To::People(organization, people), News::Message);
    }

    pub(crate) fn tell_everyone(&self, organization: Option<Uuid>) {
        self.tell(To::Everyone(organization), News::Message);
    }

    pub(crate) fn tell_signer(&self, organization: Uuid, paper: Paper, folio: i32) {
        self.tell(To::Signer(organization, paper, folio), News::Paper);
    }

    /// Nobody waits for it, and nothing is lost if it fails: the phone finds everything when it asks the server.
    fn tell(&self, to: To, news: News) {
        let Some(push) = self.push.clone() else { return };
        let app = self.clone();
        tokio::spawn(async move {
            if let Err(error) = app.deliver(&push, to, news).await {
                tracing::error!(%error, "phones were not told");
            }
        });
    }

    async fn deliver(&self, push: &Arc<Push>, to: To, news: News) -> std::result::Result<(), Problem> {
        let organizations = match &to {
            To::People(one, _) | To::Signer(one, ..) | To::Everyone(Some(one)) => vec![*one],
            To::Everyone(None) => sqlx::query_scalar("select organization_ids()").fetch_all(&self.pool).await?,
        };
        let mut broken = 0;
        for organization in organizations {
            let phones = self.phones(organization, &to).await?;
            for group in phones.chunks(TOGETHER) {
                let mut sending = JoinSet::new();
                for (device, phone) in group.iter().cloned() {
                    let push = push.clone();
                    sending.spawn(async move { (push.tell(&phone, news).await, device, phone) });
                }
                let mut failed = 0;
                while let Some(sent) = sending.join_next().await {
                    let (result, device, phone) = sent?;
                    match result {
                        Ok(true) => {}
                        Ok(false) => self.forget_phone(organization, device, &phone).await?,
                        Err(error) => {
                            failed += 1;
                            tracing::warn!(%device, %error, "a phone was not told");
                        }
                    }
                }
                if failed == group.len() {
                    // One organization can have a single phone that fails. Several in a row are not a coincidence.
                    broken += 1;
                    if broken == 3 {
                        return Err("Firebase is not working".into());
                    }
                    break;
                }
                broken = 0;
            }
        }
        Ok(())
    }

    async fn phones(&self, organization: Uuid, to: &To) -> sqlx::Result<Vec<(Uuid, String)>> {
        let mut tx = db::begin(&self.pool, Uuid::nil(), Some(organization)).await?;
        let people = match to {
            To::People(_, people) => Some(people.clone()),
            To::Everyone(_) => None,
            To::Signer(_, paper, folio) => Some(
                sqlx::query_scalar(
                    "select awaited_id from unsigned_paper
                     where kind = $1::signed_paper and folio = $2 and awaited_id is not null",
                )
                .bind(paper.as_str())
                .bind(folio)
                .fetch_all(&mut *tx)
                .await?,
            ),
        };
        sqlx::query_as(
            "select d.id, d.push_id from device d join membership m on m.id = d.membership_id
             where d.push_id is not null and d.revoked_at is null and m.is_active and m.role = 'field'
               and is_organization_open($1) and ($2::uuid[] is null or m.id = any($2))",
        )
        .bind(organization)
        .bind(people)
        .fetch_all(&mut *tx)
        .await
    }

    async fn forget_phone(&self, organization: Uuid, device: Uuid, phone: &str) -> sqlx::Result<()> {
        let mut tx = db::begin(&self.pool, Uuid::nil(), Some(organization)).await?;
        // Unless it registered again meanwhile.
        sqlx::query("update device set push_id = null where id = $1 and push_id = $2")
            .bind(device)
            .bind(phone)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }
}

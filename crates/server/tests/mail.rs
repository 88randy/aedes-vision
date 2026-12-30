//! Letters to people: a new password, invitations and what changed.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};

use aedes_domain::{
    access::{Me, Recovery, SecondFactor},
    people::{LinkDetails, LinkKind, NewLink},
};
use aedes_server::{mail::Mail, router};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, developer, person};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

const NEW: &str = "otra frase larga de prueba";
const ASK: &str = "/api/auth/recovery";

/// A mail service that keeps what it receives.
#[derive(Clone, Default)]
struct Post(Arc<Mutex<Vec<String>>>);

impl Post {
    async fn open() -> (Self, String) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("smtp://{}", listener.local_addr().unwrap());
        let post = Self::default();
        let keep = post.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(keep.clone().talk(stream));
            }
        });
        (post, url)
    }

    async fn talk(self, stream: TcpStream) {
        let mut stream = BufReader::new(stream);
        stream.write_all(b"220 ready\r\n").await.unwrap();
        let mut letter = None::<String>;
        let mut line = String::new();
        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let answer = match &mut letter {
                Some(text) if line == ".\r\n" => {
                    self.0.lock().unwrap().push(text.replace("=\r\n", "").replace("=3D", "="));
                    letter = None;
                    "250 kept\r\n"
                }
                Some(text) => {
                    text.push_str(&line);
                    ""
                }
                None if line.starts_with("DATA") => {
                    letter = Some(String::new());
                    "354 go on\r\n"
                }
                None => "250 fine\r\n",
            };
            stream.write_all(answer.as_bytes()).await.unwrap();
            line.clear();
        }
    }

    /// Waits for this many, because nobody waits for them on the web.
    async fn letters(&self, many: usize) -> Vec<String> {
        for _ in 0..500 {
            let letters = self.0.lock().unwrap().clone();
            if letters.len() >= many {
                return letters;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the letters did not arrive");
    }
}

fn token(letter: &str) -> String {
    letter.split_once("/enlace#").unwrap().1.split_whitespace().next().unwrap().to_owned()
}

async fn with_mail(pool: &PgPool, url: &str) -> Client {
    let mail = Mail::new(url, "Aedes <avisos@example.test>", "https://aedes.example.test", false).unwrap();
    let mut client = Client::new(pool).await;
    client.app = router(Client::server(pool, false).await.with_mail(Some(mail)), None, None);
    client
}

fn ask(email: &str) -> Value {
    json!({ "email": email, "language": "es" })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_forgotten_password_changes_with_a_link(pool: PgPool) {
    person(&pool, "Norte", "luz@example.test", "field").await;
    let (post, url) = Post::open().await;
    let mut luz = with_mail(&pool, &url).await;
    let mut before = Client::new(&pool).await;
    before.login("luz@example.test", PASSWORD).await.read::<Me>();
    assert!(luz.get(ASK).await.read::<Recovery>().by_email);

    luz.post(ASK, ask(" Luz@Example.test ")).await.read::<()>();
    luz.post(ASK, ask("luz@example.test")).await.read::<()>();
    let letters = post.letters(2).await;
    let (first, second) = (token(&letters[0]), token(&letters[1]));
    let details: LinkDetails = luz.post("/api/links/inspect", json!({ "token": first })).await.read();
    assert_eq!((details.kind, details.email.as_str()), (LinkKind::Password, "luz@example.test"));
    let accept = |token: &str, password: &str| json!({ "token": token, "password": password });
    luz.post("/api/links/accept", accept(&first, "corta"))
        .await
        .fails(StatusCode::UNPROCESSABLE_ENTITY, "weak_password");
    let me: Me = luz.post("/api/links/accept", accept(&first, NEW)).await.read();
    assert_eq!(me.second_factor, SecondFactor::Done);

    // The session that was open closes, and no other link works.
    before.get("/api/me").await.fails(StatusCode::UNAUTHORIZED, "unauthenticated");
    for used in [&first, &second] {
        luz.post("/api/links/accept", accept(used, PASSWORD)).await.fails(StatusCode::NOT_FOUND, "invalid_link");
    }
    let mut again = Client::new(&pool).await;
    again.login("luz@example.test", PASSWORD).await.fails(StatusCode::UNAUTHORIZED, "invalid_credentials");
    again.login("luz@example.test", NEW).await.read::<Me>();
    assert!(!post.letters(3).await[2].contains("/enlace#"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn asking_says_nothing_about_who_exists(pool: PgPool) {
    person(&pool, "Norte", "luz@example.test", "field").await;
    let (post, url) = Post::open().await;
    let mut someone = with_mail(&pool, &url).await;
    someone.post(ASK, ask("nadie@example.test")).await.read::<()>();
    // Three links in an hour, and the answer is still the same.
    for _ in 0..5 {
        someone.post(ASK, ask("luz@example.test")).await.read::<()>();
    }
    someone.post(ASK, ask("luz@example.test")).await.fails(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts");
    someone.ip = [10, 0, 0, 2].into();
    someone.post(ASK, ask("luz@example.test")).await.read::<()>();
    post.letters(3).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let letters = post.letters(3).await;
    assert_eq!(letters.len(), 3);
    assert!(letters.iter().all(|letter| letter.contains("To: ") && letter.contains("<luz@example.test>")));

    // Old links and people without an account in use.
    sqlx::query("update password_reset set expires_at = now()").execute(&pool).await.unwrap();
    someone
        .post("/api/links/inspect", json!({ "token": token(&letters[0]) }))
        .await
        .fails(StatusCode::NOT_FOUND, "invalid_link");
    someone.post("/api/links/inspect", json!({ "token": "me.x" })).await.fails(StatusCode::NOT_FOUND, "invalid_link");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_second_factor_stays(pool: PgPool) {
    admin(&pool, "Norte", "jefa@example.test").await;
    let (post, url) = Post::open().await;
    let mut boss = with_mail(&pool, &url).await;
    boss.post(ASK, ask("jefa@example.test")).await.read::<()>();
    let link = json!({ "token": token(&post.letters(1).await[0]), "password": NEW });
    let me: Me = boss.post("/api/links/accept", link).await.read();
    assert_eq!(me.second_factor, SecondFactor::Verify);
    boss.get("/api/people").await.fails(StatusCode::FORBIDDEN, "second_factor_required");
}

#[sqlx::test(migrations = "../../migrations")]
async fn links_of_an_admin_go_by_email(pool: PgPool) {
    let (boss, _) = admin(&pool, "Norte <Uno>", "jefa@example.test").await;
    let (post, url) = Post::open().await;
    let mut writer = with_mail(&pool, &url).await;
    writer.cookie = boss.cookie;
    let new = json!({ "email": "leo@example.test", "display_name": "Leo", "role": "admin", "center_ids": [] });
    let link: NewLink = writer.post("/api/people/invitations", new.clone()).await.read();
    assert!(link.is_emailed);
    let letter = post.letters(1).await.remove(0);
    assert_eq!(token(&letter), link.token);
    assert!(letter.contains("&lt;Uno&gt;"));

    // Without a mail service, or when it fails, the admin still has the link.
    let mut dev = developer(&pool, "dani@taller.test").await;
    assert!(dev.get(ASK).await.read::<Recovery>() == Recovery { by_email: false });
    dev.post(ASK, ask("dani@taller.test")).await.fails(StatusCode::NOT_FOUND, "not_found");
    let mut broken = with_mail(&pool, "smtp://127.0.0.1:1").await;
    broken.cookie = writer.cookie;
    let link: NewLink = broken.post("/api/people/invitations", new).await.read();
    assert!(!link.is_emailed);
    broken.post("/api/links/inspect", json!({ "token": link.token })).await.read::<LinkDetails>();
}

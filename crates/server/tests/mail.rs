//! Letters to people: a new password, invitations and what changed.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};

use aedes_domain::{
    access::{Center, Me, Recovery, SecondFactor},
    notices::Notice,
    people::{LinkDetails, LinkKind, NewLink},
};
use aedes_server::{letters, mail::Mail, router};
use axum::http::StatusCode;
use common::{Client, PASSWORD, admin, developer, join, person};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::format_description::well_known::Rfc3339;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};
use uuid::Uuid;

const NEW: &str = "otra frase larga de prueba";
const ASK: &str = "/api/auth/recovery";

/// A mail service that keeps what it receives.
#[derive(Clone, Default)]
struct Post(Arc<Mutex<Vec<String>>>, Arc<Mutex<Vec<(&'static str, &'static str)>>>);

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
                None if self.answer(&line).is_some() => self.answer(&line).unwrap(),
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

    /// What it says to the lines that have a text, like an address.
    fn answer(&self, line: &str) -> Option<&'static str> {
        self.1.lock().unwrap().iter().find(|(text, _)| line.contains(text)).map(|(_, answer)| *answer)
    }

    fn fails(&self, with: &[(&'static str, &'static str)]) {
        *self.1.lock().unwrap() = with.to_vec();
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
async fn whoever_uses_the_link_of_an_admin_the_owner_of_the_account_hears(pool: PgPool) {
    let (boss, north) = admin(&pool, "Norte", "jefa@example.test").await;
    join(&pool, north, "luz@example.test", "field").await;
    let (post, url) = Post::open().await;
    let mut writer = with_mail(&pool, &url).await;
    writer.cookie = boss.cookie;
    let luz = "select m.id from membership m join app_user u on u.id = m.user_id where u.email = 'luz@example.test'";
    let luz: Uuid = sqlx::query_scalar(luz).fetch_one(&pool).await.unwrap();
    let link: NewLink = writer.post(&format!("/api/people/{luz}/recovery"), json!({})).await.read();
    let mut anyone = with_mail(&pool, &url).await;
    anyone.post("/api/links/accept", json!({ "token": link.token, "password": NEW })).await.read::<Me>();
    let letters = post.letters(2).await;
    assert!(letters[1].contains("<luz@example.test>") && !letters[1].contains("/enlace#"));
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

#[sqlx::test(migrations = "../../migrations")]
async fn notices_that_nobody_saw_go_by_email(pool: PgPool) {
    let (mut boss, north) = admin(&pool, "Norte", "jefa@example.test").await;
    admin(&pool, "Sur", "jefe@example.test").await;
    join(&pool, north, "sol@example.test", "supervisor").await;
    join(&pool, north, "leo@example.test", "field").await;
    let center = boss.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let (post, url) = Post::open().await;
    let mail = Mail::new(&url, "Aedes <avisos@example.test>", "https://aedes.example.test", false).unwrap();
    let app = Client::server(&pool, false).await.with_mail(Some(mail));
    let report = |text: &str, is_urgent: bool| {
        json!({ "id": Uuid::now_v7(), "center_id": center, "kind": "other", "description": text,
                "is_urgent": is_urgent })
    };
    let mut sol = Client::new(&pool).await;
    sol.app = router(app.clone(), None, None);
    sol.login("sol@example.test", PASSWORD).await.read::<Me>();

    // What just happened waits, in case the person is looking at the page.
    boss.post("/api/incidents", report("Se cayó una rama", false)).await.read::<Value>();
    assert!(letters::write(&app).await.unwrap());
    assert!(post.letters(0).await.is_empty());
    sqlx::query("update incident set received_at = received_at - interval '11 minutes'").execute(&pool).await.unwrap();
    sqlx::query(
        "update membership set notices_emailed_at = now() - interval '1 hour',
                                       notices_seen_at = now() - interval '1 hour'",
    )
    .execute(&pool)
    .await
    .unwrap();
    boss.post("/api/incidents", report("Hay un perro <suelto>", true)).await.read::<Value>();
    assert!(letters::write(&app).await.unwrap() && letters::write(&app).await.unwrap());
    let received = post.letters(1).await;
    // One letter with both, for the supervisor: who reported them, the field staff and the other company hear nothing.
    assert_eq!(received.len(), 1);
    for part in ["<sol@example.test>", "Se cay=C3=B3 una rama", "&lt;suelto&gt;", "/incidencias/I-000002"] {
        assert!(received[0].contains(part), "{part}: {}", received[0]);
    }

    // Seen on the page, or turned off, nothing leaves.
    boss.post("/api/incidents", report("Otra urgente", true)).await.read::<Value>();
    let until = sol.get("/api/notices").await.read::<Vec<Notice>>()[0].at.format(&Rfc3339).unwrap();
    sol.post("/api/notices/seen", json!({ "until": until })).await.read::<()>();
    assert_eq!(sol.get("/api/notices/email").await.read::<Option<bool>>(), Some(true));
    sol.put("/api/notices/email", json!(false)).await.read::<()>();
    assert_eq!(sol.get("/api/notices/email").await.read::<Option<bool>>(), Some(false));
    boss.post("/api/incidents", report("La última urgente", true)).await.read::<Value>();
    assert!(letters::write(&app).await.unwrap());
    assert_eq!(post.letters(1).await.len(), 1);
    assert_eq!(boss.get("/api/notices/email").await.read::<Option<bool>>(), None);

    // When the service fails, it goes out later.
    sol.put("/api/notices/email", json!(true)).await.read::<()>();
    boss.post("/api/incidents", report("Con el correo caído", true)).await.read::<Value>();
    let broken = Mail::new("smtp://127.0.0.1:1", "avisos@example.test", "https://aedes.example.test", false).unwrap();
    assert!(!letters::write(&app.clone().with_mail(Some(broken))).await.unwrap());
    assert!(letters::write(&app).await.unwrap());
    assert_eq!(post.letters(2).await.len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_bad_address_stops_nobody_and_a_failure_loses_nothing(pool: PgPool) {
    let (mut boss, north) = admin(&pool, "Norte", "jefa@example.test").await;
    for name in ["bad", "full", "sol", "eva"] {
        join(&pool, north, &format!("{name}@example.test"), "supervisor").await;
    }
    let center = boss.get("/api/centers").await.read::<Vec<Center>>()[0].id;
    let (post, url) = Post::open().await;
    let mail = Mail::new(&url, "Aedes <avisos@example.test>", "https://aedes.example.test", false).unwrap();
    let app = Client::server(&pool, false).await.with_mail(Some(mail));
    let report = json!({ "id": Uuid::now_v7(), "center_id": center, "kind": "other", "description": "Hay un perro",
                         "is_urgent": true });
    boss.post("/api/incidents", report).await.read::<Value>();
    sqlx::query("update membership set notices_emailed_at = now() - interval '1 hour'").execute(&pool).await.unwrap();
    let told = || async {
        sqlx::query_scalar::<_, String>(
            "select u.email from membership m join app_user u on u.id = m.user_id
             where m.notices_emailed_at > now() - interval '30 minutes' order by 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };

    // The whole service refuses, for example because its password expired.
    post.fails(&[("MAIL FROM", "550 not yours\r\n")]);
    assert!(!letters::write(&app).await.unwrap());
    assert!(told().await.is_empty());

    // Two addresses fail, and the others receive theirs, whoever goes first.
    post.fails(&[("bad@", "550 nobody here\r\n"), ("full@", "452 no room\r\n")]);
    for _ in 0..200 {
        letters::write(&app).await.unwrap();
        if told().await == ["bad@example.test", "eva@example.test", "sol@example.test"] {
            break;
        }
        // A refused address counts only when a letter for someone else goes out later.
        sqlx::query(
            "update membership m set notices_emailed_at = now() - interval '1 hour' from app_user u
             where u.id = m.user_id and u.email = 'sol@example.test'",
        )
        .execute(&pool)
        .await
        .unwrap();
    }
    assert_eq!(told().await, ["bad@example.test", "eva@example.test", "sol@example.test"]);

    // The full one receives it when there is room.
    post.fails(&[]);
    assert!(letters::write(&app).await.unwrap());
    assert!(post.letters(1).await.last().unwrap().contains("<full@example.test>"));
}

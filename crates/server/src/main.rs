use std::{env, error::Error, io::Read, net::SocketAddr, path::Path, time::Duration};

use aedes_server::{
    App, admin, cleaning, db, demo, letters, mail::Mail, photos::Photos, push, router, streets, weather, web,
};
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tracing_subscriber::EnvFilter;

type Outcome = Result<(), Box<dyn Error>>;

const USAGE: &str = "usage:
  aedes-server serve
  aedes-server health                                         (whether the server here answers)
  aedes-server migrate
  aedes-server create-developer <email> <name>                (the first account; password on standard input)
  aedes-server allow-developer <email>                        (this person joins the development team)
  aedes-server deny-developer <email>
  aedes-server create-admin <organization> <email> <name>     (to try it out; password on standard input)
  aedes-server create-demo <admin email>                      (invented data to try it out; needs PHOTOS_URL and a
                                                               password for its people on standard input)
  aedes-server reset-password <email>                         (password on standard input)";

#[tokio::main]
async fn main() -> Outcome {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().json().with_env_filter(filter).init();

    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["serve"] => serve().await,
        ["health"] => health().await,
        ["migrate"] => migrate().await,
        ["create-admin", organization, email, name] => create_admin(organization, email, name).await,
        ["create-demo", email] => {
            let photos = Photos::from_url(&required("PHOTOS_URL")?)?;
            Ok(demo::create(&owner().await?, &photos, email, &password()?).await?)
        }
        ["reset-password", email] => {
            admin::reset_password(&owner().await?, email, &password()?).await?;
            Ok(())
        }
        ["create-developer", email, name] => {
            Ok(admin::create_developer(&owner().await?, email, name, &password()?).await?)
        }
        ["allow-developer", email] => Ok(admin::set_developer(&owner().await?, email, true).await?),
        ["deny-developer", email] => Ok(admin::set_developer(&owner().await?, email, false).await?),
        _ => Err(USAGE.into()),
    }
}

fn required(name: &str) -> Result<String, String> {
    env::var(name).map_err(|_| format!("{name} is not set"))
}

fn enabled(name: &str, default: bool) -> Result<bool, String> {
    match env::var(name).as_deref() {
        Err(_) => Ok(default),
        Ok("true") => Ok(true),
        Ok("false") => Ok(false),
        Ok(_) => Err(format!("{name} has to be true or false")),
    }
}

/// 32 bytes written as 64 hexadecimal digits, for example from `openssl rand -hex 32`.
fn secret_key(value: &str) -> Result<[u8; 32], String> {
    let invalid = || "SECRET_KEY needs 64 hexadecimal digits".to_owned();
    if value.len() != 64 || !value.is_ascii() {
        return Err(invalid());
    }
    let mut key = [0; 32];
    for (byte, start) in key.iter_mut().zip((0..64).step_by(2)) {
        *byte = u8::from_str_radix(&value[start..start + 2], 16).map_err(|_| invalid())?;
    }
    Ok(key)
}

async fn serve() -> Outcome {
    let pool = PgPoolOptions::new()
        .max_connections(20)
        .acquire_timeout(Duration::from_secs(5))
        // Compiling a query takes longer than running any of these. And after five uses PostgreSQL may keep one plan
        // for every value, which with filters that can be empty reads whole tables.
        .connect_with(
            required("DATABASE_URL")?
                .parse::<PgConnectOptions>()?
                .options([("jit", "off"), ("plan_cache_mode", "force_custom_plan")]),
        )
        .await?;
    db::check_role(&pool).await?;
    let secure_cookies = enabled("SECURE_COOKIES", true)?;
    if secure_cookies {
        // HTTPS means a proxy. Guessing wrong would make every person share one attempt limit.
        required("BEHIND_PROXY")?;
    }
    let behind_proxy = enabled("BEHIND_PROXY", false)?;
    let photos = Photos::from_url(&required("PHOTOS_URL")?)?;
    let optional = |name| env::var(name).ok().filter(|value| !value.is_empty());
    let service =
        optional("WEATHER_URL").map(|url| weather::Service::new(&url, optional("WEATHER_KEY"))).transpose()?;
    let files = optional("FILES_DIR");
    let streets = optional("MAP_TOOL").zip(files.clone()).map(|(tool, files)| {
        let source = optional("MAP_SOURCE").unwrap_or_else(|| streets::SOURCE.to_owned());
        streets::Streets::new(tool.into(), source, files.into())
    });
    let push =
        optional("FIREBASE_DIR").map(|folder| push::Push::read(folder.as_ref(), push::GOOGLE)).transpose()?.flatten();
    let mail = optional("MAIL_URL")
        .map(|url| Mail::new(&url, &required("MAIL_FROM")?, &required("SITE_URL")?, secure_cookies))
        .transpose()?;
    let app = App::new(pool, secret_key(&required("SECRET_KEY")?)?, secure_cookies, behind_proxy, photos)
        .with_weather(service)
        .with_streets(streets)
        .with_push(push)
        .with_mail(mail);
    if app.tells_phones() {
        tracing::info!("phones hear at once through Firebase");
    }
    let web = env::var("WEB_DIR").ok().map(|directory| web::load(directory.as_ref())).transpose()?;
    tokio::spawn(cleaning::keep_clean(app.clone()));
    tokio::spawn(letters::keep_writing(app.clone()));
    tokio::spawn(weather::keep_current(app.clone()));
    tokio::spawn(streets::keep_current(app.clone()));
    let address = listen();
    let listener = tokio::net::TcpListener::bind(&address).await?;
    tracing::info!(%address, "listening");
    axum::serve(
        listener,
        router(app, web, files.as_deref().map(Path::new)).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stop_requested())
    .await?;
    Ok(())
}

fn listen() -> String {
    env::var("LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
}

/// For the container, which has no other program that could ask.
async fn health() -> Outcome {
    let port = listen().rsplit(':').next().unwrap_or_default().parse::<u16>()?;
    let ask = async {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
        stream.write_all(b"GET /health HTTP/1.0\r\n\r\n").await?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await?;
        Ok::<_, std::io::Error>(answer)
    };
    let answer = tokio::time::timeout(Duration::from_secs(5), ask).await??;
    if answer.split(' ').nth(1) == Some("200") { Ok(()) } else { Err("the server is not healthy".into()) }
}

async fn stop_requested() {
    let interrupt = async { tokio::signal::ctrl_c().await.ok() };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => signal.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = interrupt => {}, _ = terminate => {} }
}

/// Migrations and administration connect as the owner; the server never does.
async fn owner() -> Result<sqlx::PgPool, Box<dyn Error>> {
    // A long script is expected here, and the warning about it prints the whole script.
    let options = required("OWNER_DATABASE_URL")?.parse::<PgConnectOptions>()?.disable_statement_logging();
    Ok(PgPoolOptions::new().max_connections(1).connect_with(options).await?)
}

async fn migrate() -> Outcome {
    admin::migrate(&owner().await?).await
}

fn password() -> std::io::Result<String> {
    let mut password = String::new();
    std::io::stdin().read_to_string(&mut password)?;
    Ok(password.trim_end_matches(['\r', '\n']).to_owned())
}

async fn create_admin(organization: &str, email: &str, name: &str) -> Outcome {
    let id = admin::create_admin(&owner().await?, organization, email, name, &password()?).await?;
    println!("{id}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::secret_key;

    #[test]
    fn secret_keys_are_exactly_32_bytes() {
        assert_eq!(secret_key(&"0f".repeat(32)), Ok([15; 32]));
        for bad in ["", "0f", &"0g".repeat(32), &"é".repeat(32)] {
            assert!(secret_key(bad).is_err());
        }
    }
}

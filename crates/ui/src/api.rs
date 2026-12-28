//! Calls to the server. Failures arrive as codes and leave as something a person can act on.

use aedes_domain::access::ErrorBody;
use gloo_net::http::{Request, Response};
use serde::{Serialize, de::DeserializeOwned};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Offline,
    Code(String),
}

impl Failure {
    pub fn is(&self, expected: &str) -> bool {
        matches!(self, Self::Code(code) if code == expected)
    }

    pub fn text(&self) -> &'static str {
        match self {
            Self::Offline => "No hay conexión. Revisa tu internet e intenta de nuevo.",
            Self::Code(code) => match code.as_str() {
                "invalid_credentials" => "El correo o la contraseña no coinciden.",
                "invalid_code" => "Ese código no es válido. Escribe el que aparece ahora.",
                "too_many_attempts" => "Demasiados intentos. Espera 15 minutos.",
                "unauthenticated" => "Tu sesión terminó. Entra de nuevo.",
                "no_organization" | "forbidden" => "No tienes acceso. Pídelo a quien administra tu organización.",
                _ => "Algo falló en el servidor. Intenta de nuevo.",
            },
        }
    }
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, Failure> {
    let response = Request::get(path).send().await.map_err(|_| Failure::Offline)?;
    read(response).await
}

pub async fn post<T: DeserializeOwned>(path: &str, body: &impl Serialize) -> Result<T, Failure> {
    let request = Request::post(path).header("x-aedes", "1").json(body).map_err(|_| unexpected())?;
    read(request.send().await.map_err(|_| Failure::Offline)?).await
}

async fn read<T: DeserializeOwned>(response: Response) -> Result<T, Failure> {
    if response.status() == 204 {
        return serde_json::from_str("null").map_err(|_| unexpected());
    }
    if response.ok() {
        return response.json().await.map_err(|_| unexpected());
    }
    Err(response.json::<ErrorBody>().await.map_or_else(|_| unexpected(), |body| Failure::Code(body.code)))
}

fn unexpected() -> Failure {
    Failure::Code("internal".to_owned())
}

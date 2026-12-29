//! Typed access to `web/phone.ts`.

use crate::region::is_imperial;
use crate::words::t;
use aedes_domain::field::Location;
use js_sys::{Array, Function, Promise, Reflect};
use leptos::prelude::window;
use serde::{Serialize, de::DeserializeOwned};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

async fn ask(method: &str, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let phone = Reflect::get(&window(), &"aedes".into())?;
    let method: Function = Reflect::get(&phone, &method.into())?.dyn_into()?;
    let args: Array = args.iter().collect();
    JsFuture::from(method.apply(&phone, &args)?.dyn_into::<Promise>()?).await
}

/// Fails with the code of the problem.
pub async fn call<T: DeserializeOwned>(name: &str, args: &impl Serialize) -> Result<T, String> {
    let args = serde_json::to_string(args).map_err(|_| "storage")?;
    let answer = ask("call", &[name.into(), args.into()]).await;
    let text = answer.map_err(|code| code.as_string().unwrap_or_else(|| "storage".to_owned()))?;
    serde_json::from_str(&text.as_string().unwrap_or_default()).map_err(|_| "storage".to_owned())
}

/// When it works, the app closes.
pub async fn install() -> Result<(), String> {
    let answer = ask("install", &[]).await;
    answer.map(|_| ()).map_err(|code| code.as_string().unwrap_or_else(|| "app_problem".to_owned()))
}

/// Nothing when the person goes back without scanning.
pub async fn scan() -> Result<Option<String>, String> {
    let answer = ask("scan", &[]).await;
    answer.map(|text| text.as_string()).map_err(|_| "no_camera".to_owned())
}

pub async fn locate() -> Option<Location> {
    serde_json::from_str(&ask("locate", &[]).await.ok()?.as_string()?).ok()
}

pub async fn directions(latitude: f64, longitude: f64) {
    let _ = ask("directions", &[latitude.into(), longitude.into()]).await;
}

/// What happened and what to do, for each code of the phone or of the server.
pub fn explain(code: &str) -> &'static str {
    match code {
        "offline" => t!("No hay conexión. Intenta cuando tengas señal."),
        "no_camera" => t!("Permite usar la cámara en los ajustes del teléfono."),
        "not_a_pairing_code" => t!("Ese código no conecta teléfonos. Pídelo a quien administra tu organización."),
        "invalid_link" => t!("Ese código ya se usó o venció. Pide uno nuevo."),
        "not_a_point" => t!("Ese código no es de una ovitrampa de tu centro."),
        "not_a_bag" => t!("Ese código no es de una bolsa. Escanea el de la bolsa."),
        "not_a_trap" => t!("Ese código no es de una ovitrampa. Escanea el que tiene la ovitrampa."),
        "not_a_paddle" => t!("Ese código no es de una papeleta. Escanea el que tiene la papeleta."),
        "missing_trap" => t!("Escanea la ovitrampa que dejaste."),
        "same_label" => t!("Escaneaste el mismo código dos veces. Revisa cada etiqueta."),
        "paddle_used" => t!("Esa papeleta ya se usó en otra visita. Usa otra."),
        "invalid_quantity" => t!("Revisa la cantidad de insumos."),
        "correct_first" => t!("Este punto tiene una visita por corregir. Ábrela desde la lista."),
        "already_visited" => t!("Este punto ya se visitó hoy."),
        "already_released" => t!("Esta liberación ya está registrada."),
        "invalid_release_quantity" => t!("Escribe cuántas cápsulas liberaste."),
        "invalid_liters" if is_imperial() => t!("Escribe los galones, hasta 26."),
        "invalid_liters" => t!("Escribe los litros, hasta 100."),
        "invalid_amount" => t!("Revisa el importe."),
        "invalid_odometer" if is_imperial() => t!("Escribe el millaje, entre 0 y 621,370."),
        "invalid_odometer" => t!("Escribe el kilometraje, entre 0 y 999,999."),
        "unknown_motorcycle" => t!("Esa moto no está a tu nombre. Avisa a tu supervisor."),
        "unknown_lot" => t!("Ese lote no es de este centro. Elige otro."),
        "invalid_signature" => t!("Falta la firma, o es muy corta. Firma dentro del recuadro."),
        "already_signed" => t!("Esto ya se firmó."),
        "bag_used" => t!("Esa bolsa ya se usó. Usa otra."),
        "invalid_code_format" => t!("Ese código no es válido. Usa letras, números y guiones."),
        "invalid_note" => t!("Escribe qué pasó, con al menos 3 letras."),
        "no_workday" => t!("Primero inicia tu jornada."),
        "unknown_point" => t!("Este punto ya no existe. Avisa a tu supervisor."),
        "unauthenticated" | "disconnected" => t!("Este teléfono fue desconectado."),
        "organization_suspended" => t!("Tu organización está en pausa. Lo que registres se guarda en el teléfono."),
        "no_map" => t!("Tu organización todavía no tiene mapa de calles. Los puntos sí aparecen."),
        "app_problem" => t!("No se pudo actualizar. Revisa si el teléfono tiene espacio libre e intenta otra vez."),
        "storage" => t!("El teléfono no pudo guardar. Revisa si tiene espacio libre."),
        _ => t!("El servidor no aceptó este registro. Avisa a tu supervisor."),
    }
}

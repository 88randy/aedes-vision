//! Typed access to `web/phone.ts`.

use crate::region::is_imperial;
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
        "offline" => "No hay conexión. Intenta cuando tengas señal.",
        "no_camera" => "Permite usar la cámara en los ajustes del teléfono.",
        "not_a_pairing_code" => "Ese código no conecta teléfonos. Pídelo a quien administra tu organización.",
        "invalid_link" => "Ese código ya se usó o venció. Pide uno nuevo.",
        "not_a_point" => "Ese código no es de una ovitrampa de tu centro.",
        "not_a_bag" => "Ese código no es de una bolsa. Escanea el de la bolsa.",
        "not_a_trap" => "Ese código no es de una ovitrampa. Escanea el que tiene la ovitrampa.",
        "not_a_paddle" => "Ese código no es de una papeleta. Escanea el que tiene la papeleta.",
        "missing_trap" => "Escanea la ovitrampa que dejaste.",
        "same_label" => "Escaneaste el mismo código dos veces. Revisa cada etiqueta.",
        "paddle_used" => "Esa papeleta ya se usó en otra visita. Usa otra.",
        "invalid_quantity" => "Revisa la cantidad de insumos.",
        "correct_first" => "Este punto tiene una visita por corregir. Ábrela desde la lista.",
        "already_visited" => "Este punto ya se visitó hoy.",
        "already_released" => "Esta liberación ya está registrada.",
        "invalid_release_quantity" => "Escribe cuántas cápsulas liberaste.",
        "invalid_liters" if is_imperial() => "Escribe los galones, hasta 26.",
        "invalid_liters" => "Escribe los litros, hasta 100.",
        "invalid_amount" => "Revisa el importe.",
        "invalid_odometer" if is_imperial() => "Escribe el millaje, entre 0 y 621,370.",
        "invalid_odometer" => "Escribe el kilometraje, entre 0 y 999,999.",
        "unknown_motorcycle" => "Esa moto no está a tu nombre. Avisa a tu supervisor.",
        "unknown_lot" => "Ese lote no es de este centro. Elige otro.",
        "invalid_signature" => "Falta la firma, o es muy corta. Firma dentro del recuadro.",
        "already_signed" => "Esto ya se firmó.",
        "bag_used" => "Esa bolsa ya se usó. Usa otra.",
        "invalid_code_format" => "Ese código no es válido. Usa letras, números y guiones.",
        "invalid_note" => "Escribe qué pasó, con al menos 3 letras.",
        "no_workday" => "Primero inicia tu jornada.",
        "unknown_point" => "Este punto ya no existe. Avisa a tu supervisor.",
        "unauthenticated" | "disconnected" => "Este teléfono fue desconectado.",
        "no_map" => "Tu organización todavía no tiene mapa de calles. Los puntos sí aparecen.",
        "storage" => "El teléfono no pudo guardar. Revisa si tiene espacio libre.",
        _ => "El servidor no aceptó este registro. Avisa a tu supervisor.",
    }
}

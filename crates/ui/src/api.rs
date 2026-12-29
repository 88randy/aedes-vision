//! Calls to the server. Failures arrive as codes and leave as something a person can act on.

use crate::region::is_imperial;
use aedes_domain::access::ErrorBody;
use gloo_net::http::{Method, Request, Response};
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
            Self::Code(code) => explain(code),
        }
    }
}

/// What happened and what to do, for each code of the server.
pub fn explain(code: &str) -> &'static str {
    match code {
        "invalid_credentials" => "El correo o la contraseña no coinciden.",
        "invalid_code" => "Ese código no es válido. Escribe el que aparece ahora.",
        "too_many_attempts" => "Demasiados intentos. Espera 15 minutos.",
        "unauthenticated" => "Tu sesión terminó. Entra de nuevo.",
        "no_organization" | "forbidden" => "No tienes acceso. Pídelo a quien administra tu organización.",
        "invalid_link" => "Este enlace ya se usó o venció",
        "other_account" => "Este enlace es para otra cuenta. Sal y entra con el correo invitado.",
        "wrong_password" => "Esa no es tu contraseña actual.",
        "weak_password" => "La contraseña necesita al menos 12 caracteres.",
        "belongs_elsewhere" => {
            "Esta persona también trabaja en otra organización. Cada quien recupera su propia cuenta."
        }
        "last_admin" => "Es la única persona que administra. Primero da ese permiso a alguien más.",
        "already_member" => "Esta persona ya está en tu organización.",
        "center_required" => "Elige al menos un centro.",
        "unknown_center" => "Ese centro ya no existe. Actualiza la página.",
        "invalid_name" => "Falta el nombre, o es muy largo.",
        "invalid_email" => "El correo no está completo.",
        "invalid_note" => "Escribe qué pasó, con al menos 3 letras.",
        "invalid_code_format" => "El código solo puede tener letras, números y guiones, hasta 20.",
        "code_taken" => "Ese código ya existe.",
        "repeated_code" => "El código se repite en el archivo.",
        "invalid_latitude" => "La latitud no es válida. Ejemplo: 19.4326",
        "invalid_longitude" => "La longitud no es válida. Ejemplo: -99.1332",
        "missing_location" => "Falta la ubicación.",
        "empty_file" => "El archivo no tiene puntos.",
        "unreadable_file" => "No se pudo leer el archivo. Guárdalo como Excel o CSV.",
        "missing_columns" => "Faltan columnas. Necesita código, nombre, latitud y longitud.",
        "too_many_rows" => "El archivo tiene más de 5,000 filas. Divídelo.",
        "unknown_bag" => "No encontramos esa bolsa. Quizá el teléfono de campo todavía no la envía.",
        "invalid_photo" => "No se pudo leer la foto. Usa una imagen JPG, PNG o WebP.",
        "photo_too_large" => "La foto es demasiado grande. Puede tener hasta 25 MB y 50 megapíxeles.",
        "slow_upload" => "La foto tardó demasiado en subir. Revisa tu internet e intenta de nuevo.",
        "busy" => "Se están guardando varias fotos. Intenta de nuevo en unos segundos.",
        "already_started" => "Esta bolsa ya tiene foto, así que ya no se puede devolver.",
        "already_counted" => "Alguien más ya contó esta bolsa. Ábrela otra vez para ver el resultado.",
        "already_corrected" => "Alguien más ya corrigió este conteo. Abre la bolsa otra vez.",
        "already_resolved" => "Alguien más ya lo revisó. Actualiza la página.",
        "invalid_time_zone" => "Esa zona horaria no existe. Elige una de la lista.",
        "invalid_region" => "Revisa el país y la moneda. Elige los dos de la lista.",
        "invalid_center" => "Revisa la meta por día, los días de trabajo y dónde abre el mapa.",
        "invalid_logo" => "No se pudo leer la imagen. Usa un archivo PNG, JPG o WebP más sencillo.",
        "invalid_settings" => {
            "Revisa los ajustes. Alguna cantidad es muy chica o muy grande, o faltan los días de trabajo o el texto de la carta."
        }
        "invalid_reason" => "Explica el motivo en pocas palabras.",
        "too_many_marks" => "Son demasiadas marcas en una foto.",
        "invalid_count" => "Escribe una cantidad de 1 a 500.",
        "invalid_date" => "Elige una fecha de hoy en adelante, dentro de un año.",
        "unknown_person" => "Esa persona ya no trabaja en este centro. Elige a otra.",
        "person_away" => "Esa persona descansa o está ausente ese día. Elige otro día u otra persona.",
        "plan_changed" => "Alguien más cambió el plan. Ya lo actualizamos: revisa cómo quedó.",
        "invalid_moves" => "No se pudo mover. Actualiza la página.",
        "already_undone" => "Ese cambio ya se había deshecho.",
        "cannot_undo" => "Ya no se puede deshacer, porque parte de ese trabajo se hizo o se volvió a mover.",
        "invalid_absence" => "Revisa las fechas: la última no puede ser antes que la primera, y es máximo un año.",
        "unknown_point" => "Un punto ya no está activo. Actualiza la página.",
        "changed_meanwhile" => "Alguien más hizo un cambio. Actualiza la página y revisa cómo quedó.",
        "outside_block" => "El punto queda fuera de las manzanas. Muévelo en el mapa.",
        "other_center" => "El punto no puede pasar a otro centro.",
        "point_retired" => "Este punto está retirado. Actívalo para moverlo.",
        "area_retired" => "Está dentro de un cuadrante o una manzana que se retiró. Reactívalo primero.",
        "outside_its_quadrant" => "La manzana ya no cabe en su cuadrante. Dibuja una nueva en el mapa.",
        "too_many_changes" => "Son demasiados cambios juntos. Guarda hasta 500 a la vez.",
        "invalid_geojson" => "No es un archivo GeoJSON con una colección de figuras.",
        "unknown_coordinates" => "Las coordenadas no son longitud y latitud (WGS84). Conviértelas antes.",
        "empty_geojson" => "El archivo no tiene cuadrantes.",
        "too_many_areas" => "El archivo tiene más de 2,000 cuadrantes. Divídelo.",
        "invalid_shape" => "La forma no es válida.",
        "crossing_lines" => "Las líneas se cruzan.",
        "too_many_corners" => "Tiene más de 2,000 esquinas.",
        "missing_code" => "Le falta el nombre.",
        "several_parts" => "Tiene varias partes. Un cuadrante es una sola figura.",
        "has_height" => "Tiene altura. Usa solo longitud y latitud.",
        "not_an_area" => "No es una figura cerrada.",
        "choose_warehouse" => "Elige el almacén.",
        "unknown_warehouse" => "Ese almacén ya no está abierto. Actualiza la página.",
        "same_warehouse" => "Elige un almacén distinto del que sale.",
        "warehouse_taken" => "Este centro ya tiene un almacén con ese nombre.",
        "warehouse_not_empty" => "Todavía guarda insumos. Envíalos a otro almacén y vuelve a intentar.",
        "last_warehouse" => "Es el único almacén abierto del centro.",
        "warehouse_closed" => "El almacén de donde salió ya está cerrado. Ábrelo primero.",
        "not_a_trap" => "Ese código no es de una ovitrampa. Revisa la etiqueta.",
        "no_trap" => "Este punto ya no tiene ovitrampa. Actualiza la página.",
        "not_enough" => "No hay tanta cantidad. Revisa cuánto queda.",
        "lot_expired" => "Este lote ya venció. Solo se puede registrar como pérdida.",
        "already_expired" => "Esa fecha ya pasó. Revisa la caducidad.",
        "missing_expiry" => "Falta la fecha de caducidad.",
        "invalid_quantity" => "Escribe una cantidad de 1 a 1,000,000.",
        "invalid_maker_code" => "El lote del fabricante es muy largo. Puede tener hasta 40 letras.",
        "unknown_supply" => "Ese insumo ya no está activo. Actualiza la página.",
        "name_taken" => "Ya existe un insumo con ese nombre.",
        "already_reversed" => "Ese movimiento ya se deshizo.",
        "invalid_signature" => "Falta la firma, o es muy corta. Firma dentro del recuadro.",
        "already_signed" => "Ya se firmó. Actualiza la página.",
        "plate_taken" => "Ya hay una moto con esa placa.",
        "invalid_plate" => "Escribe la placa solo con letras, números y guiones.",
        "invalid_odometer" => "Escribe el kilometraje, entre 0 y 999,999.",
        "odometer_went_back" => "El kilometraje no puede ser menor al de la entrega.",
        "invalid_service_plan" if is_imperial() => "El servicio va cada 62 a 62,137 millas, o cada 7 a 1,000 días.",
        "invalid_service_plan" => "El servicio va cada 100 a 100,000 km, o cada 7 a 1,000 días.",
        "invalid_liters" if is_imperial() => "Escribe los galones, hasta 26.",
        "invalid_liters" => "Escribe los litros, hasta 100.",
        "invalid_amount" => "Revisa el importe.",
        "motorcycle_lent" => "Alguien tiene esa moto. Primero recíbela de vuelta.",
        "motorcycle_retired" => "Esa moto ya se dio de baja.",
        "invalid_eggs_per_capsule" => "Escribe cuántos huevos trae cada cápsula, o déjalo vacío.",
        "invalid_release_quantity" => "Escribe cuántas cápsulas, entre 1 y 1,000,000.",
        "invalid_lot_quantity" => "Escribe cuántas cápsulas tiene el lote, entre 1 y 10,000,000.",
        "invalid_strain" => "La cepa es muy larga. Puede tener hasta 60 letras.",
        "invalid_made_on" => "La fecha de elaboración debe ser de los últimos dos años.",
        "invalid_sample_quantity" => "Escribe cuántos mosquitos, entre 1 y 1,000.",
        "invalid_past_date" => "Elige una fecha de hoy o de los últimos 12 meses.",
        "bag_without_quadrant" => "El punto de esa bolsa no está dentro de un cuadrante. Elige el cuadrante.",
        "unknown_quadrant" => "Ese cuadrante ya no está activo. Actualiza la página.",
        "no_samples" => "Elige entre 1 y 500 muestras.",
        "samples_changed" => "Alguna muestra ya cambió. Actualiza la página y elígelas otra vez.",
        "invalid_tracking" => "La guía es muy larga. Puede tener hasta 60 letras.",
        "result_mismatch" => "Revisa las cantidades. Alguna suma más mosquitos de los que hay.",
        "not_found" => "Ya no existe. Actualiza la página.",
        _ => "Algo falló en el servidor. Intenta de nuevo.",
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

pub async fn upload<T: DeserializeOwned>(path: &str, file: web_sys::File) -> Result<T, Failure> {
    let request = Request::post(path).header("x-aedes", "1").body(file).map_err(|_| unexpected())?;
    read(request.send().await.map_err(|_| Failure::Offline)?).await
}

/// A picture, or nothing to take away the one there is.
pub async fn send_logo(png: Option<web_sys::Blob>) -> Result<(), Failure> {
    const PATH: &str = "/api/organization/logo";
    let request = match png {
        Some(png) => Request::put(PATH).header("x-aedes", "1").body(png),
        None => Request::delete(PATH).header("x-aedes", "1").build(),
    };
    read(request.map_err(|_| unexpected())?.send().await.map_err(|_| Failure::Offline)?).await
}

pub async fn put<T: DeserializeOwned>(path: &str, body: &impl Serialize) -> Result<T, Failure> {
    let request = Request::put(path).header("x-aedes", "1").json(body).map_err(|_| unexpected())?;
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

/// Whether the server has this optional file.
pub async fn file_exists(path: &str) -> bool {
    Request::get(path).method(Method::HEAD).send().await.is_ok_and(|r| r.status() == 200)
}

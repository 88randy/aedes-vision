//! Calls to the server. Failures arrive as codes and leave as something a person can act on.

use crate::region::is_imperial;
use crate::words::t;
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
            Self::Offline => t!("No hay conexión. Revisa tu internet e intenta de nuevo."),
            Self::Code(code) => explain(code),
        }
    }
}

/// What happened and what to do, for each code of the server.
pub fn explain(code: &str) -> &'static str {
    match code {
        "invalid_credentials" => t!("El correo o la contraseña no coinciden."),
        "invalid_code" => t!("Ese código no es válido. Escribe el que aparece ahora."),
        "too_many_attempts" => t!("Demasiados intentos. Espera 15 minutos."),
        "unauthenticated" => t!("Tu sesión terminó. Entra de nuevo."),
        "no_organization" | "forbidden" => t!("No tienes acceso. Pídelo a quien administra tu organización."),
        "invalid_link" => t!("Este enlace ya se usó o venció"),
        "other_account" => t!("Este enlace es para otra cuenta. Sal y entra con el correo invitado."),
        "wrong_password" => t!("Esa no es tu contraseña actual."),
        "weak_password" => t!("La contraseña necesita al menos 12 caracteres."),
        "belongs_elsewhere" => {
            t!("Esta persona también trabaja en otra organización. Cada quien recupera su propia cuenta.")
        }
        "developer_account" => t!("Es una cuenta del equipo de desarrollo. Solo se recupera desde el servidor."),
        "already_developer" => t!("Esta persona ya está en el equipo."),
        "last_developer" => t!("No puedes quitarte a ti. Pídelo a otra persona del equipo."),
        "last_admin" => t!("Es la única persona que administra. Primero da ese permiso a alguien más."),
        "already_member" => t!("Esta persona ya está en tu organización."),
        "center_required" => t!("Elige al menos un centro."),
        "unknown_center" => t!("Ese centro ya no existe. Actualiza la página."),
        "invalid_name" => t!("Falta el nombre, o es muy largo."),
        "invalid_email" => t!("El correo no está completo."),
        "invalid_message" => t!("Escribe el mensaje, con al menos 3 letras."),
        "no_recipients" => t!("No hay personal de campo que lo reciba. Elige a otra persona o centro."),
        "invalid_note" => t!("Escribe qué pasó, con al menos 3 letras."),
        "invalid_code_format" => t!("El código solo puede tener letras, números y guiones, hasta 20."),
        "code_taken" => t!("Ese código ya existe."),
        "repeated_code" => t!("El código se repite en el archivo."),
        "invalid_latitude" => t!("La latitud no es válida. Ejemplo: 19.4326"),
        "invalid_longitude" => t!("La longitud no es válida. Ejemplo: -99.1332"),
        "missing_location" => t!("Falta la ubicación."),
        "unsigned_app" => {
            t!("Ese archivo no es una app firmada, o llegó incompleto. Usa el APK que genera la publicación.")
        }
        "not_an_app" => t!("No se pudo leer esa app. Usa el APK que genera la publicación."),
        "other_app" => t!("Ese APK es de otra app."),
        "development_app" => t!("Ese APK es de desarrollo. Usa el que genera la publicación."),
        "old_app" => t!("Ya hay una versión igual o más nueva. Los teléfonos solo aceptan una más alta."),
        "other_signature" => t!("Tiene otra firma, y los teléfonos la rechazarían. Fírmala con la llave de siempre."),
        "app_too_large" => t!("El archivo pesa más de 150 MB."),
        "long_notes" => t!("Escribe qué cambió en menos de 1000 letras."),
        "empty_file" => t!("El archivo no tiene datos."),
        "unreadable_file" => t!("No se pudo leer el archivo. Guárdalo como Excel o CSV."),
        "missing_columns" => t!("Faltan columnas. Necesita código, nombre, latitud y longitud."),
        "missing_answer_columns" => t!("Faltan columnas. Necesita muestra, con Wolbachia y sin Wolbachia."),
        "invalid_paper" => t!("Usa un PDF o una foto JPG, PNG o WebP."),
        "too_many_papers" => t!("Este envío ya tiene 20 documentos. Quita uno para agregar otro."),
        "received_before_sent" => t!("No pudo llegar antes de salir. Revisa la fecha."),
        "shipment_has_results" => t!("Este envío ya tiene resultados. Deshaz primero los resultados de sus muestras."),
        "sample_sent_again" => t!("La muestra ya se envió otra vez. Anula primero ese envío."),
        "too_many_rows" => t!("El archivo tiene más de 5,000 filas. Divídelo."),
        "unknown_bag" => t!("No encontramos esa bolsa. Quizá el teléfono de campo todavía no la envía."),
        "invalid_photo" => t!("No se pudo leer la foto. Usa una imagen JPG, PNG o WebP."),
        "photo_too_large" => t!("La foto es demasiado grande. Puede tener hasta 25 MB y 50 megapíxeles."),
        "slow_upload" => t!("La foto tardó demasiado en subir. Revisa tu internet e intenta de nuevo."),
        "busy" => t!("Se están guardando varias fotos. Intenta de nuevo en unos segundos."),
        "already_started" => t!("Esta bolsa ya tiene foto, así que ya no se puede devolver."),
        "already_counted" => t!("Alguien más ya contó esta bolsa. Ábrela otra vez para ver el resultado."),
        "already_corrected" => t!("Alguien más ya corrigió este conteo. Abre la bolsa otra vez."),
        "already_resolved" => t!("Alguien más ya lo revisó. Actualiza la página."),
        "invalid_time_zone" => t!("Esa zona horaria no existe. Elige una de la lista."),
        "invalid_region" => t!("Revisa el país y la moneda. Elige los dos de la lista."),
        "invalid_center" => t!("Revisa los días de trabajo y dónde abre el mapa."),
        "invalid_logo" => t!("No se pudo leer la imagen. Usa un archivo PNG, JPG o WebP más sencillo."),
        "invalid_settings" => {
            t!(
                "Revisa los ajustes. Alguna cantidad es muy chica o muy grande, o faltan los días de trabajo o el texto de la carta."
            )
        }
        "invalid_reason" => t!("Explica el motivo en pocas palabras."),
        "file_too_long" => t!("Son demasiados renglones para un archivo. Elige menos días."),
        "too_many_marks" => t!("Son demasiadas marcas en una foto."),
        "invalid_count" => t!("Escribe una cantidad de 1 a 500."),
        "invalid_date" => t!("Elige una fecha de hoy en adelante, dentro de un año."),
        "unknown_person" => t!("Esa persona ya no trabaja en este centro. Elige a otra."),
        "person_away" => t!("Esa persona descansa o está ausente ese día. Elige otro día u otra persona."),
        "plan_changed" => t!("Alguien más cambió el plan. Ya lo actualizamos: revisa cómo quedó."),
        "invalid_moves" => t!("No se pudo mover. Actualiza la página."),
        "already_undone" => t!("Ese cambio ya se había deshecho."),
        "cannot_undo" => t!("Ya no se puede deshacer, porque parte de ese trabajo se hizo o se volvió a mover."),
        "invalid_absence" => t!("Revisa las fechas: la última no puede ser antes que la primera, y es máximo un año."),
        "unknown_point" => t!("Un punto ya no está activo. Actualiza la página."),
        "changed_meanwhile" => t!("Alguien más hizo un cambio. Actualiza la página y revisa cómo quedó."),
        "outside_block" => t!("El punto queda fuera de las manzanas. Muévelo en el mapa."),
        "other_center" => t!("El punto no puede pasar a otro centro."),
        "point_retired" => t!("Este punto está retirado. Actívalo para moverlo."),
        "area_retired" => t!("Está dentro de un cuadrante o una manzana que se retiró. Reactívalo primero."),
        "outside_its_quadrant" => t!("La manzana ya no cabe en su cuadrante. Dibuja una nueva en el mapa."),
        "too_many_changes" => t!("Son demasiados cambios juntos. Guarda hasta 500 a la vez."),
        "invalid_geojson" => t!("No es un archivo GeoJSON con una colección de figuras."),
        "unknown_coordinates" => t!("Las coordenadas no son longitud y latitud (WGS84). Conviértelas antes."),
        "empty_geojson" => t!("El archivo no tiene cuadrantes."),
        "too_many_areas" => t!("El archivo tiene más de 2,000 cuadrantes. Divídelo."),
        "invalid_shape" => t!("La forma no es válida."),
        "crossing_lines" => t!("Las líneas se cruzan."),
        "too_many_corners" => t!("Tiene más de 2,000 esquinas."),
        "missing_code" => t!("Le falta el nombre."),
        "several_parts" => t!("Tiene varias partes. Un cuadrante es una sola figura."),
        "has_height" => t!("Tiene altura. Usa solo longitud y latitud."),
        "not_an_area" => t!("No es una figura cerrada."),
        "choose_warehouse" => t!("Elige el almacén."),
        "unknown_warehouse" => t!("Ese almacén ya no está abierto. Actualiza la página."),
        "same_warehouse" => t!("Elige un almacén distinto del que sale."),
        "warehouse_taken" => t!("Este centro ya tiene un almacén con ese nombre."),
        "warehouse_not_empty" => t!("Todavía guarda insumos. Envíalos a otro almacén y vuelve a intentar."),
        "last_warehouse" => t!("Es el único almacén abierto del centro."),
        "warehouse_closed" => t!("El almacén de donde salió ya está cerrado. Ábrelo primero."),
        "not_a_trap" => t!("Ese código no es de una ovitrampa. Revisa la etiqueta."),
        "no_trap" => t!("Este punto ya no tiene ovitrampa. Actualiza la página."),
        "not_enough" => t!("No hay tanta cantidad. Revisa cuánto queda."),
        "lot_expired" => t!("Este lote ya venció. Solo se puede registrar como pérdida."),
        "already_expired" => t!("Esa fecha ya pasó. Revisa la caducidad."),
        "missing_expiry" => t!("Falta la fecha de caducidad."),
        "invalid_quantity" => t!("Escribe una cantidad de 1 a 1,000,000."),
        "invalid_maker_code" => t!("El lote del fabricante es muy largo. Puede tener hasta 40 letras."),
        "unknown_supply" => t!("Ese insumo ya no está activo. Actualiza la página."),
        "name_taken" => t!("Ya existe un insumo con ese nombre."),
        "already_reversed" => t!("Ese movimiento ya se deshizo."),
        "invalid_signature" => t!("Falta la firma, o es muy corta. Firma dentro del recuadro."),
        "already_signed" => t!("Ya se firmó. Actualiza la página."),
        "plate_taken" => t!("Ya hay una moto con esa placa."),
        "invalid_plate" => t!("Escribe la placa solo con letras, números y guiones."),
        "invalid_odometer" => t!("Escribe el kilometraje, entre 0 y 999,999."),
        "odometer_went_back" => t!("El kilometraje no puede ser menor al de la entrega."),
        "invalid_service_plan" if is_imperial() => t!("El servicio va cada 62 a 62,137 millas, o cada 7 a 1,000 días."),
        "invalid_service_plan" => t!("El servicio va cada 100 a 100,000 km, o cada 7 a 1,000 días."),
        "invalid_liters" if is_imperial() => t!("Escribe los galones, hasta 26."),
        "invalid_liters" => t!("Escribe los litros, hasta 100."),
        "invalid_amount" => t!("Revisa el importe."),
        "motorcycle_lent" => t!("Alguien tiene esa moto. Primero recíbela de vuelta."),
        "motorcycle_retired" => t!("Esa moto ya se dio de baja."),
        "invalid_eggs_per_capsule" => t!("Escribe cuántos huevos trae cada cápsula, o déjalo vacío."),
        "invalid_release_quantity" => t!("Escribe cuántas cápsulas, entre 1 y 1,000,000."),
        "invalid_lot_quantity" => t!("Escribe cuántas cápsulas tiene el lote, entre 1 y 10,000,000."),
        "invalid_strain" => t!("La cepa es muy larga. Puede tener hasta 60 letras."),
        "invalid_made_on" => t!("La fecha de elaboración debe ser de los últimos dos años."),
        "invalid_sample_quantity" => t!("Escribe cuántos mosquitos, entre 1 y 1,000."),
        "invalid_past_date" => t!("Elige una fecha de hoy o de los últimos 12 meses."),
        "bag_without_quadrant" => t!("El punto de esa bolsa no está dentro de un cuadrante. Elige el cuadrante."),
        "unknown_quadrant" => t!("Ese cuadrante ya no está activo. Actualiza la página."),
        "no_samples" => t!("Elige entre 1 y 500 muestras."),
        "samples_changed" => t!("Alguna muestra ya cambió. Actualiza la página y elígelas otra vez."),
        "invalid_tracking" => t!("La guía es muy larga. Puede tener hasta 60 letras."),
        "invalid_ct" => t!("Revisa el Ct. Es un número mayor que 0 y hasta 60."),
        "result_mismatch" => t!("Revisa las cantidades. Alguna suma más mosquitos de los que hay."),
        "not_found" => t!("Ya no existe. Actualiza la página."),
        _ => t!("Algo falló en el servidor. Intenta de nuevo."),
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

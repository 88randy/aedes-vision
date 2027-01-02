//! How each page is used, in the few steps that its buttons do not say. The same steps open beside
//! the page and make up the page with all of them.

use aedes_domain::access::Role;
use leptos::prelude::*;
use leptos_router::hooks::use_location;

use crate::{
    parts::{Icon, Panel, work},
    shell,
    words::t,
};

pub const HOME: &str = "/ayuda";
pub const ICON: &str =
    "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM9.5 9.5a2.5 2.5 0 1 1 3.6 2.2c-.7.4-1.1.9-1.1 1.8M12 16.8v.1";

/// The steps of a page for this role. Nothing for what explains itself.
pub fn steps(page: &str, role: Role) -> Vec<&'static str> {
    let is_admin = role == Role::Admin;
    let is_planner = matches!(role, Role::Admin | Role::Supervisor);
    match page {
        "/resultados" => vec![
            t!("Elige el centro y la semana."),
            t!("Haz clic en un número para ver abajo las visitas que cuenta."),
            t!("Haz clic en un punto del mapa o de la lista para ver su historial."),
            t!("Con Descargar te llevas las visitas de un periodo a Excel."),
        ],
        "/wolbachia" => vec![
            t!("Elige el periodo. El porcentaje sale de los mosquitos que ya tienen resultado del laboratorio."),
            t!("El rango probable dice entre qué valores está el porcentaje real. Con más mosquitos, es más angosto."),
            t!("La situación de cada cuadrante dice si está arriba del objetivo y cuántas mediciones seguidas lleva. El mapa usa los mismos colores."),
            t!("El objetivo, las mediciones seguidas y los mosquitos mínimos por semana se cambian en Organización, Ajustes."),
            t!("Las semanas rayadas siguen a un día de calor. El calor daña a Wolbachia; la app solo señala la coincidencia en el tiempo."),
        ],
        "/dengue" => vec![
            t!("Compara los casos de dengue de la zona con liberaciones contra los de una zona parecida que no las recibe."),
            t!("Primero marca cuál cuadrante es la zona de comparación, cuándo fue la primera liberación y cuántos habitantes tiene cada uno."),
            t!("Los casos se capturan por semana, como los comparte la autoridad de salud, o se importan del archivo nacional."),
            t!("El archivo nacional llega por municipio, no por cuadrante: sirve de contexto y de línea base."),
            t!("La app pone las dos series lado a lado; no dice cuánto del cambio se debe a Wolbachia."),
        ],
        "/programa" => vec![
            t!("Junta en una hoja todo lo del centro: cobertura, Wolbachia, ovitrampas, lectura y dengue, cuadrante por cuadrante."),
            t!("Cada cifra es la de su propia pantalla; aquí solo se ponen lado a lado para el periodo que elijas."),
            t!("Un cuadrante sin trabajo en el periodo aparece marcado, no se esconde ni se cuenta como cero."),
            t!("La hoja se imprime con la hora de corte y con cómo se calcula cada indicador."),
            t!("El archivo para Excel trae una fila por cuadrante y semana, para quien quiera analizarlo aparte."),
        ],
        "/cobertura" => vec![
            t!("Dice cuánto terreno tiene el centro, cuánto alcanzan las liberaciones y qué tanto se cumplió el plan."),
            t!("La superficie sale de la forma con la que se dibujó cada cuadrante; no se captura a mano."),
            t!("Los habitantes y las viviendas son opcionales y siempre llevan la fuente y el año de donde salieron."),
            t!("El mapa pinta cada cuadrante por manzanas con punto o por semanas desde la última liberación."),
            t!("Lo omitido se desglosa por motivo. El ritmo de las rondas se cambia en Organización, Ajustes."),
        ],
        "/manzanas" => vec![
            t!("La hoja semanal de ovitrampas por manzana, como la pide la guía de CENAPRECE en México."),
            t!("Las manzanas revisadas son las que tuvieron al menos una ovitrampa revisada esa semana."),
            t!("Una manzana sin revisar no cuenta como cero: queda fuera de los promedios y se lista aparte."),
            t!("Las manzanas se ordenan por los huevos de la semana, que la guía usa como riesgo relativo."),
            t!("El botón de imprimir deja la hoja lista para entregar o guardar en PDF."),
        ],
        "/supresion" => vec![
            t!("Para centros que liberan machos: lo que se mide es que los huevos silvestres dejen de eclosionar."),
            t!("La tasa de eclosión solo usa los conteos donde el laboratorio anotó cuántos huevos eclosionaron."),
            t!("Las colectas de adultos se leen por trampa y por noche, con las horas que estuvo puesta la trampa."),
            t!("Cada cifra se compara con la zona que no recibe liberaciones; sin esa zona, se leen solas."),
            t!("Una colecta o una liberación equivocada se anula con motivo; nada se borra."),
        ],
        "/monitoreo" => vec![
            t!("Dice cuántas trampas hay por hectárea o kilómetro cuadrado, qué tanto se leen y qué tan seguido."),
            t!("Cada cuadrante tiene una fase: antes de liberar, liberando, después de liberar o establecido."),
            t!("La fase dice cada cuántos días se busca leer sus trampas; los días se cambian en Organización, Ajustes."),
            t!("Una trampa sin leer por más tiempo del que pide su fase aparece en la lista de rezagadas."),
            t!("La app no decide cuántas trampas debe haber: solo muestra las que hay y cómo se leen."),
        ],
        "/clima" => vec![
            t!("El clima llega solo. Elige qué ver en el mapa: temperatura, lluvia o viento."),
            t!("Elige un día o presiona el botón de reproducir para ver toda la semana."),
            t!("Abajo se compara el clima con los huevos, las liberaciones y Wolbachia. Necesita 8 semanas."),
        ],
        "/reporte" => vec![
            t!("Elige una semana o un mes. El reporte se arma solo."),
            t!("Presiona Imprimir o guardar PDF para compartirlo."),
        ],
        "/revisar" => vec![
            t!("Aquí llegan solas las visitas con algo raro, por ejemplo lejos de su punto o con la hora mal."),
            t!("Abre una para ver el mapa y qué pasó."),
            t!("Apruébala si está bien. Si no, anúlala con el motivo y asígnala para otro día."),
            if is_admin { t!("En Ajustes decides desde cuándo una visita necesita revisión.") } else { "" },
        ],
        "/incidencias" => vec![
            t!("Aquí llega lo que reporta el personal de campo desde el teléfono. También puedes reportar tú."),
            t!("Ábrela, elige a quién le toca y escribe lo que se va haciendo."),
            t!("Al resolverla escribe qué se hizo. Quien la reportó lo lee en su teléfono."),
        ],
        "/historial" => vec![
            t!("Busca una visita con los filtros, o escanea el código de un punto, una ovitrampa, una papeleta o una bolsa."),
            t!("Ábrela para ver todo lo que pasó, quién lo hizo y cuándo."),
        ],
        "/asignacion" => vec![
            t!("Arrastra un cuadrante a una persona y un día. También puedes hacer clic en él y elegir."),
            t!("Repartir asigna lo pendiente entre quienes trabajan esa semana."),
            t!("Repetir semana copia las personas y los días de otra semana."),
            t!("Marca los descansos en el botón junto al nombre de cada persona."),
            t!("Si algo no quedó como querías, deshazlo en Cambios."),
        ],
        "/visitas" => vec![
            t!("Usa esta página para asignar punto por punto. Para cuadrantes completos usa Asignación."),
            t!("Marca los puntos, elige a la persona y el día, y asígnalos."),
            t!("La visita aparece sola en el teléfono de esa persona."),
        ],
        "/recorridos" => vec![
            t!("El mapa muestra a quien está en campo hoy. Se actualiza solo."),
            t!("Elige a una persona para ver su recorrido, sus visitas y lo que le falta."),
            t!("Cambia el día para ver un recorrido anterior y mueve la barra para repetirlo."),
        ],
        "/liberaciones" => vec![
            t!("Compara lo planeado con lo que se liberó en la semana."),
            t!("Si un registro está mal, anúlalo con el motivo. Las cápsulas regresan a su lote."),
        ],
        "/plan-liberaciones" => vec![
            t!("Marca los puntos, elige a la persona, el día y cuántas cápsulas van en cada uno."),
            t!("Para cuadrantes completos usa Asignación."),
        ],
        "/mensajes" => vec![
            t!("Escribe a una persona, a un centro o a todo el personal de campo."),
            t!("El mensaje aparece en sus teléfonos hasta que presionan Enterado."),
            t!("Abre un mensaje para ver quién ya lo leyó."),
        ],
        "/laboratorio" => vec![
            t!("Escanea la bolsa. Eso registra que llegó al laboratorio."),
            t!("Sube o toma la foto de la papeleta."),
            t!("Marca cada huevo y guarda el conteo. Después escanea la siguiente."),
        ],
        "/muestras" if is_planner && !is_admin => vec![
            t!("Aquí ves las muestras de mosquitos de cada cuadrante y su resultado. Las captura el laboratorio."),
        ],
        "/muestras" => vec![
            t!("Agrega una muestra con cuántos mosquitos tiene y de qué cuadrante o bolsa viene."),
            t!("Marca las que vas a mandar y presiona Enviar a laboratorio."),
            t!("Cuando tengas la respuesta, marca las muestras y presiona Capturar resultados."),
        ],
        "/envios" if is_planner && !is_admin => vec![
            t!("Aquí ves qué se mandó a cada laboratorio y qué falta por contestar."),
        ],
        "/envios" => vec![
            t!("Cada envío se crea desde Muestras de mosquitos."),
            t!("Ábrelo para imprimir la lista que lo acompaña y guardar la guía y el informe."),
            t!("Captura los resultados a mano, o descarga la plantilla, llénala y súbela."),
        ],
        "/existencias" => vec![
            t!("Cuando llegue algo, presiona Registrar entrada. Cada lote recibe su código QR."),
            t!("Imprime el código y pégalo en las cajas."),
            t!("Para entregar, trasladar, usar o dar por perdido, presiona Registrar salida y escanea las cajas."),
        ],
        "/capsulas" => vec![
            t!("Agrega cada lote que recibes con su fecha y cuántas cápsulas trae."),
            t!("El personal de campo elige el lote en el teléfono al liberar, y aquí baja lo que queda."),
            t!("Cierra un lote cuando ya no se va a usar."),
        ],
        "/entregas" => vec![
            t!("Aquí está lo que cada persona tiene en sus manos."),
            t!("Al final del día presiona Cerrar su día: escribe qué usó, qué regresó y qué se perdió."),
        ],
        "/movimientos" => vec![
            t!("Todo lo que entró y salió, en orden. Abre un folio para ver su vale, firmarlo o imprimirlo."),
            t!("Si algo está mal, deshaz el movimiento. Nada se borra."),
        ],
        "/insumos" => vec![
            t!("Es la lista de lo que usa tu equipo. Lo que hay de cada uno se registra en Existencias."),
            t!("Escribe desde qué cantidad quieres que avise que queda poco."),
        ],
        "/almacenes" => vec![
            t!("Agrega un almacén por cada lugar donde se guardan cosas. Con uno basta para empezar."),
        ],
        "/codigos" => vec![
            t!("Elige cuántos códigos necesitas de cada lote, imprímelos y pégalos en las cajas."),
        ],
        "/motos" => vec![
            t!("Agrega cada moto y entrégala a una persona. Eso crea su carta responsiva para firmar."),
            t!("Ábrela para registrar servicios y gasolina, o para recibirla de vuelta."),
            t!("Avisa sola cuando se acerca el próximo servicio."),
        ],
        "/gasolina" => vec![
            t!("Muestra lo que se cargó en el mes. Cada persona lo registra en su teléfono."),
            t!("El rendimiento se calcula entre un tanque lleno y el siguiente."),
        ],
        "/mapa" if is_admin => vec![
            t!("Dibuja el cuadrante: un clic en cada esquina y doble clic para terminar."),
            t!("Dentro del cuadrante, dibuja sus manzanas."),
            t!("Coloca los puntos de muestreo en las manzanas y los de liberación en el cuadrante."),
            t!("Guarda. Hasta entonces nada cambia para los demás."),
        ],
        "/cuadrantes" if is_admin => vec![
            t!("Dibuja un cuadrante en el mapa, o importa los que ya tienes en un archivo."),
            t!("Ábrelo para ver cómo ha cambiado."),
        ],
        "/puntos" if is_admin => vec![
            t!("Agrega los puntos uno por uno, en el mapa, o todos juntos desde Excel con la plantilla."),
            t!("Un punto que ya no se usa se desactiva. Su historial se conserva."),
        ],
        "/mapa" => vec![t!("Aquí están los cuadrantes, las manzanas y los puntos. Toca uno para ver sus datos.")],
        "/cuadrantes" => vec![t!("Abre un cuadrante para ver cómo ha cambiado.")],
        "/puntos" => vec![t!("Busca un punto por su código o su nombre. Administración los agrega y los cambia.")],
        "/ovitrampas" => vec![
            t!("Muestra qué ovitrampa está en cada punto. El teléfono la registra al escanear su etiqueta."),
            t!("Si ya estaba puesta, regístrala aquí. Si se quitó, presiona Ya no está."),
        ],
        "/papeletas" => vec![
            t!("Muestra cuánto tiempo estuvo cada papeleta en campo, en qué bolsa llegó y cuántos huevos tuvo."),
        ],
        "/etiquetas" => vec![
            t!("Elige para qué son las etiquetas y cuántas necesitas."),
            t!("Imprímelas y pégalas antes de salir a campo. El teléfono y el laboratorio las escanean."),
        ],
        "/personas" if is_admin => vec![
            t!("Invita a cada persona con su correo y elige su perfil. Con el enlace crea su contraseña."),
            t!("El perfil decide qué puede ver y hacer. A quien trabaja en campo conéctale después un teléfono."),
            t!("Si alguien se va, quítale el acceso. Lo que hizo se conserva."),
        ],
        "/personas" => vec![
            t!("Abre a una persona para ver su trabajo, lo que tiene a su cargo y lo que le falta firmar."),
        ],
        "/telefonos" => vec![
            t!("Presiona Conectar teléfono y elige de quién es."),
            t!("En el teléfono, instala la app y escanea el código. Vence en 15 minutos."),
            t!("Si un teléfono se pierde, desconéctalo y deja de recibir datos."),
        ],
        "/centros" => vec![
            t!("Agrega un centro por cada lugar de trabajo. Los puntos, el inventario y las personas pertenecen a un centro."),
            t!("Si está en otra zona horaria o trabaja otros días, dilo en el centro."),
        ],
        "/organizacion" => vec![
            t!("Aquí van el logo, el país, la moneda y las medidas. Salen en toda la aplicación y en lo que se imprime."),
        ],
        "/ajustes" => vec![
            t!("Decide cuándo una visita necesita revisión y cuánto tiempo se guardan los recorridos."),
            t!("Escribe el texto de la carta responsiva de las motos."),
        ],
        "/actividad" => vec![
            t!("Muestra quién hizo cada cambio y cuándo. Úsala para aclarar una duda."),
        ],
        "/cuenta" => vec![
            t!("Cambia tu contraseña, activa el código de seguridad y elige si quieres avisos por correo."),
        ],
        _ => Vec::new(),
    }
    .into_iter()
    .filter(|step| !step.is_empty())
    .collect()
}

/// The way of the work from one role to the next, for who sees it for the first time.
fn week() -> [&'static str; 6] {
    [
        t!("Administración agrega los centros, los puntos y las personas."),
        t!("Supervisión asigna el trabajo de la semana."),
        t!("El personal de campo visita los puntos con su teléfono y recolecta las papeletas en bolsas."),
        t!("El laboratorio recibe las bolsas y cuenta los huevos."),
        t!("Supervisión revisa lo que se vea raro."),
        t!("Los resultados se actualizan solos."),
    ]
}

pub fn list(steps: Vec<&'static str>) -> impl IntoView {
    if let [only] = steps[..] {
        return view! { <p>{only}</p> }.into_any();
    }
    view! { <ol class="steps">{steps.into_iter().map(|step| view! { <li>{step}</li> }).collect_view()}</ol> }.into_any()
}

/// Opens the steps of the page on screen. The map has its own, with its keys.
#[component]
pub fn HowTo() -> impl IntoView {
    let role = work().role;
    let path = use_location().pathname;
    let open = RwSignal::new(false);
    let page = Memo::new(move |_| {
        let path = path.get();
        let found = shell::places(role).into_iter().find(|(.., href)| shell::is_open(&path, href));
        found.filter(|(.., href)| *href != "/mapa" && !steps(href, role).is_empty())
    });
    // Going to another page with the keys leaves nothing open.
    Effect::new(move |_| {
        path.track();
        open.set(false);
    });
    view! {
        {move || {
            page.get().map(|_| {
                view! {
                    <button class="how" aria-label=t!("¿Cómo se usa?") on:click=move |_| open.set(true)>
                        <Icon path=ICON />
                        <span>{t!("¿Cómo se usa?")}</span>
                    </button>
                 }
            })
        }}
        {move || {
            let (_, name, _, href) = page.get().filter(|_| open.get())?;
            Some(view! {
                <Panel title=name close=Callback::new(move |()| open.set(false))>
                    <div class="stack">
                        {list(steps(href, role))}
                        <a href=HOME>{t!("Ver toda la ayuda")}</a>
                    </div>
                </Panel>
            })
        }}
    }
}

/// Every page this person can open, with its steps.
#[component]
pub fn Help() -> impl IntoView {
    let role = work().role;
    let mut sections: Vec<(&'static str, Vec<_>)> = Vec::new();
    for (_, name, section, href) in shell::places(role) {
        let steps = steps(href, role);
        if steps.is_empty() {
            continue;
        }
        let body = view! { <div class="stack">{list(steps)} <a href=href>{t!("Ir a {name}")}</a></div> };
        // The only page of its section already has its name above.
        let page = if name == section {
            body.into_any()
        } else {
            view! { <details><summary>{name}</summary>{body}</details> }.into_any()
        };
        match sections.last_mut().filter(|(last, _)| *last == section) {
            Some((_, pages)) => pages.push(page),
            None => sections.push((section, vec![page])),
        }
    }
    let sections = sections
        .into_iter()
        .map(|(name, pages)| view! { <section class="card"><h2>{name}</h2>{pages}</section> })
        .collect_view();
    view! {
        <header class="title"><h1>{t!("Ayuda")}</h1></header>
        <div class="help">
            <section class="card">
                <h2>{t!("Así va el trabajo de la semana")}</h2>
                {list(week().to_vec())}
            </section>
            {sections}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_says_how_it_is_used() {
        for role in [Role::Admin, Role::Supervisor, Role::Lab] {
            for (.., page) in shell::places(role) {
                assert!(page == HOME || !steps(page, role).is_empty(), "{page}");
            }
        }
    }
}

//! How the day goes, for who uses the phone for the first time. It works without signal, like the rest.

use leptos::prelude::*;

use super::shared;
use crate::look::ChooseTheme;
use crate::words::{ChooseLanguage, t};

fn parts() -> [(&'static str, Vec<&'static str>); 6] {
    [
        (
            t!("Empezar el día"),
            vec![
                t!("Toca Iniciar jornada y acepta los permisos que pide el teléfono."),
                t!("Arriba está el punto más cercano. Toca Cómo llegar para ver el camino."),
            ],
        ),
        (
            t!("Visitar un punto"),
            vec![
                t!("Escanea la etiqueta de la ovitrampa, o toca el punto en la lista."),
                t!("Elige qué pasó."),
                t!("Si recolectaste la papeleta, di si tiene huevos y escanea la bolsa."),
                t!("Toca Guardar visita."),
            ],
        ),
        (
            t!("Liberar cápsulas"),
            vec![
                t!("Toca el punto de liberación en la lista."),
                t!("Elige el lote que dice la caja y cuántas cápsulas dejaste."),
                t!("Si no se pudo, toca No pude liberar y di por qué."),
            ],
        ),
        (
            t!("Si algo sale mal"),
            vec![
                t!("¿No hay nadie? Elige Casa cerrada. Puedes volver más tarde el mismo día."),
                t!("¿El código no se lee? Toca Escribir el código."),
                t!("¿Un punto dice que hay que corregirlo? Tócalo, arregla lo que indica y guárdalo otra vez."),
                t!("Para cualquier otra cosa, toca Reportar un problema."),
            ],
        ),
        (
            t!("Trabajar sin señal"),
            vec![
                t!("Sigue como siempre. Todo se guarda en el teléfono y se envía solo cuando hay internet."),
                t!("Debajo de tu nombre dice cuánto falta por enviar."),
            ],
        ),
        (
            t!("Terminar el día"),
            vec![
                t!("Toca Terminar jornada. Desde ese momento ya no se registra tu recorrido."),
                t!("Regresa lo que te sobró. Si hay algo por firmar, aparece en la pantalla principal."),
            ],
        ),
    ]
}

#[component]
pub fn Help() -> impl IntoView {
    let parts = parts()
        .into_iter()
        .map(|(title, steps)| {
            let steps = steps.into_iter().map(|step| view! { <li>{step}</li> }).collect_view();
            view! { <details><summary>{title}</summary><ol class="steps">{steps}</ol></details> }
        })
        .collect_view();
    view! {
        <main class="phone">
            <h1>{t!("Ayuda")}</h1>
            <section class="help">{parts}</section>
            <section class="looks stack">
                <h2>{t!("Cómo se ve")}</h2>
                <ChooseTheme />
                <ChooseLanguage />
            </section>
            <footer>
                <button class="secondary" on:click=move |_| shared().back()>{t!("Volver")}</button>
            </footer>
        </main>
    }
}

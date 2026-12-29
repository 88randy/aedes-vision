//! The next version of the app. It waits for the end of the workday, so it never gets in the way.

use aedes_domain::phone::NextApp;
use leptos::prelude::*;

use super::{
    bridge::{self, call},
    shared,
};
use crate::{measures::megabytes, words::t};

/// Whether it goes before the next workday. After a problem it does not, because the work comes first.
pub fn is_first(next: Option<&NextApp>) -> bool {
    next.is_some_and(|next| next.is_required && next.is_ready && !next.has_problem)
}

#[component]
pub fn NextVersion(next: NextApp) -> impl IntoView {
    let shared = shared();
    let first = is_first(Some(&next));
    let install = move |_| shared.run(bridge::install());
    let download = move |_| shared.run(async { call("download_app", &()).await });
    let (title, about) = match (next.is_ready, first) {
        (true, true) => (t!("Actualiza para empezar"), t!("Tarda un minuto. Tus registros se conservan.")),
        (true, false) => (t!("Hay una versión nueva lista"), t!("Tarda un minuto. Tus registros se conservan.")),
        (false, _) => (t!("Hay una versión nueva"), t!("Se descarga sola cuando tengas Wi-Fi.")),
    };
    let size = megabytes(next.size);
    view! {
        <section class="card stack" aria-label=title>
            <div class="two"><strong>{title}</strong><span class="soft">{about}</span></div>
            {(!next.notes.is_empty()).then(|| view! { <p class="notes">{next.notes}</p> })}
            {match (next.is_ready, first) {
                (true, true) => {
                    view! { <button class="primary" disabled=shared.busy on:click=install>{t!("Actualizar")}</button> }.into_any()
                }
                (true, false) => {
                    view! { <button class="secondary" disabled=shared.busy on:click=install>{t!("Actualizar")}</button> }.into_any()
                }
                _ => view! {
                    <button class="secondary" disabled=shared.busy on:click=download>
                        {move || if shared.busy.get() { t!("Descargando…").to_owned() } else { t!("Descargar ahora, {size}") }}
                    </button>
                }
                .into_any(),
            }}
        </section>
    }
}

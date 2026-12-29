//! Says when the streets of a new place are on their way.

use std::time::Duration;

use aedes_domain::streets::Streets;
use leptos::prelude::*;

use crate::words::t;
use crate::{
    api,
    feedback::tell,
    parts::{Remote, Sending, remote, work},
};

#[component]
pub fn StreetsNotice(
    /// It looks again when this changes, because something was saved.
    #[prop(into)]
    after: Signal<()>,
) -> impl IntoView {
    let work = work();
    let streets: Remote<Streets> = remote(work.state, || Some("/api/streets".to_owned()));
    let sending = Sending::new(work.state);
    let state = Memo::new(move |_| streets.value());
    let look = move || {
        if state.get_untracked().is_some_and(|state| state != Streets::Ready) {
            streets.reload();
        }
    };
    if let Ok(timer) = set_interval_with_handle(look, Duration::from_secs(3)) {
        on_cleanup(move || timer.clear());
    }
    Effect::new(move |before: Option<()>| {
        after.track();
        if before.is_some() {
            streets.reload();
        }
    });
    Effect::new(move |before: Option<Option<Streets>>| {
        let now = state.get();
        if before.flatten() == Some(Streets::Coming) && now == Some(Streets::Ready) {
            // The maps that are open draw them.
            if let Ok(event) = web_sys::Event::new("streets") {
                let _ = window().dispatch_event(&event);
            }
            tell(t!("Las calles ya están en el mapa"));
        }
        now
    });
    let retry = move |_| {
        sending.run(async move { api::post::<Streets>("/api/streets", &()).await }, move |_| streets.reload());
    };
    move || {
        match state.get() {
        Some(Streets::Coming) => view! {
            <p class="hint" role="status">
                {t!("Descargando las calles de tu zona. Puedes seguir trabajando.")}
            </p>
        }
        .into_any(),
        Some(Streets::Failed) => view! {
            <div class="hint" role="status">
                <span>{t!("No se pudieron descargar las calles de tu zona.")}</span>
                {work
                    .is_admin()
                    .then(|| view! { <button class="quiet" disabled=sending.busy on:click=retry>{t!("Reintentar")}</button> })}
            </div>
        }
        .into_any(),
        _ => ().into_any(),
    }
    }
}

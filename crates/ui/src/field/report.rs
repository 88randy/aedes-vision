//! Telling the supervisor that something went wrong, and reading what was done about it.

use aedes_domain::{
    incidents::{IncidentKind, OwnIncident, OwnState},
    phone::{Phone, SaveIncident},
};
use leptos::prelude::*;
use serde_json::json;

use super::{
    Problem,
    bridge::{call, explain},
    pieces::{BIKE, BOX, CROSS, Choice, MORE, PEOPLE, PHONE, Place, SHIELD, TRAP},
    shared,
};
use crate::words::t;
use crate::{
    dates,
    feedback::tell,
    incidents::{LongText, kind_name},
    parts::Check,
};

fn icon(kind: IncidentKind) -> &'static str {
    match kind {
        IncidentKind::Ovitrap => TRAP,
        IncidentKind::Community => PEOPLE,
        IncidentKind::Safety => SHIELD,
        IncidentKind::Accident => CROSS,
        IncidentKind::Motorcycle => BIKE,
        IncidentKind::Phone => PHONE,
        IncidentKind::Supplies => BOX,
        IncidentKind::Other => MORE,
    }
}

#[component]
pub fn Report() -> impl IntoView {
    let shared = shared();
    let kind = RwSignal::new(None::<IncidentKind>);
    let description = RwSignal::new(String::new());
    let is_urgent = RwSignal::new(false);
    let place = Place::look(true);
    let is_ready = move || kind.get().is_some() && description.get().trim().chars().count() >= 3;
    let save = move |_| {
        let Some(kind) = kind.get_untracked() else { return };
        // Before waiting: with the back button of the phone this screen may no longer be here.
        let (description, is_urgent) = (description.get_untracked(), is_urgent.get_untracked());
        shared.run(async move {
            let location = place.now().await;
            let incident = SaveIncident { kind, description, is_urgent, location };
            call::<()>("report", &json!({ "today": dates::today(), "incident": incident })).await?;
            shared.finish().await;
            tell(t!("Reporte guardado"));
            Ok(())
        });
    };
    let kinds = IncidentKind::ALL
        .map(|which| {
            let chosen = Signal::derive(move || kind.get() == Some(which));
            view! { <Choice text=kind_name(which) icon=icon(which) chosen choose=Callback::new(move |()| kind.set(Some(which))) /> }
        })
        .into_iter()
        .collect_view();
    // Answers can arrive while the form is being filled in, and only this list changes.
    let own = Memo::new(move |_| match shared.phone.get() {
        Some(Phone::Ready(today)) => today.incidents,
        _ => Vec::new(),
    });
    let reports = move || {
        let own = own.get();
        (!own.is_empty()).then(|| {
            let rows = own.into_iter().map(|incident| view! { <Own incident /> }).collect_view();
            view! { <section class="stack"><h2>{t!("Tus reportes")}</h2><ul class="rows">{rows}</ul></section> }
        })
    };
    view! {
        <main class="phone">
            <h1>{t!("Reportar un problema")}</h1>
            <div class="choices tiles" role="group" aria-label=t!("De qué se trata")>{kinds}</div>
            <Show when=move || kind.get().is_some()>
                <LongText label=t!("Qué pasó") value=description />
                <Check label=t!("Es urgente") checked=is_urgent change=Callback::new(move |v| is_urgent.set(v)) />
            </Show>
            {reports}
            <footer>
                <Problem />
                <p role="status">{move || place.message()}</p>
                <button class="primary" disabled=move || !is_ready() || shared.busy.get() on:click=save>{t!("Guardar reporte")}</button>
                <button class="quiet" disabled=shared.busy on:click=move |_| shared.back()>{t!("Volver")}</button>
            </footer>
        </main>
    }
}

#[component]
fn Own(incident: OwnIncident) -> impl IntoView {
    let state = match incident.state {
        OwnState::Waiting => view! { <span class="soft">{t!("Por enviar")}</span> }.into_any(),
        OwnState::Rejected(code) => view! { <span class="problem">{explain(&code)}</span> }.into_any(),
        OwnState::Open { assignee: None } => view! { <span class="soft">{t!("Enviado")}</span> }.into_any(),
        OwnState::Open { assignee: Some(name) } => {
            view! { <span class="soft">{t!("A cargo de {name}")}</span> }.into_any()
        }
        OwnState::Closed { reason } => view! { <span class="done">{t!("Resuelto: {reason}")}</span> }.into_any(),
    };
    view! {
        <li class="row">
            <span class="two">
                <span>{incident.description}</span>
                <span class="soft">{format!("{}, {}", kind_name(incident.kind), dates::moment(incident.at))}</span>
                {state}
            </span>
        </li>
    }
}

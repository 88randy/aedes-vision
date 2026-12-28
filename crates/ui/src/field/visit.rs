//! One visit: what happened, whether there are eggs, and which bag.

use aedes_domain::{
    field::{Location, Outcome},
    phone::{Done, SaveVisit, Stop},
};
use leptos::{prelude::*, task::spawn_local};
use serde_json::json;

use super::{
    Problem,
    bridge::{self, call, explain},
    home::{Directions, outcome_name},
    shared,
};
use crate::dates;

/// A position older than this may be from another place.
const RECENT_MS: f64 = 60_000.0;

#[derive(Clone, Copy, PartialEq)]
enum Result {
    Collected,
    Closed,
    Damaged,
}

#[component]
pub fn Visit(stop: Stop, working: bool) -> impl IntoView {
    let shared = shared();
    let point = stop.point;
    let rejected = stop.done.as_ref().filter(|d| d.problem.is_some()).cloned();
    let finished = stop.done.clone().filter(|d| d.problem.is_none());
    // A closed house can be tried again; a collected paddle cannot.
    let again = RwSignal::new(false);
    let is_final = finished.as_ref().is_some_and(|d| !matches!(d.outcome, Some(Outcome::Closed)));
    let body = move || {
        match (&finished, again.get()) {
        (Some(done), false) => view! {
            <p>{outcome_name(done)}</p>
            <footer>
                {(!is_final && working)
                    .then(|| {
                        view! { <button class="primary" on:click=move |_| again.set(true)>"Visitar otra vez"</button> }
                    })}
                <button class="quiet" on:click=move |_| shared.back()>"Volver"</button>
            </footer>
        }
        .into_any(),
        _ if !working && rejected.is_none() => view! {
            <footer>
                <Problem />
                <button class="primary" disabled=shared.busy on:click=move |_| shared.start_workday()>"Iniciar jornada"</button>
                <button class="quiet" on:click=move |_| shared.back()>"Volver"</button>
            </footer>
        }
        .into_any(),
        _ => view! { <Form point_id=point.id rejected=rejected.clone() /> }.into_any(),
    }
    };
    view! {
        <main class="phone">
            <div class="title">
                <div class="two"><h1>{point.name}</h1><span class="code soft">{point.code}</span></div>
                <Directions latitude=point.latitude longitude=point.longitude />
            </div>
            {body}
        </main>
    }
}

#[component]
fn Choice(text: &'static str, chosen: Signal<bool>, choose: Callback<()>) -> impl IntoView {
    view! {
        <button type="button" class="choice" aria-pressed=move || chosen.get().to_string() on:click=move |_| choose.run(())>
            {text}
        </button>
    }
}

#[component]
fn Form(point_id: uuid::Uuid, rejected: Option<Done>) -> impl IntoView {
    let shared = shared();
    let corrects = rejected.as_ref().and_then(|d| d.visit);
    let reason = rejected.as_ref().and_then(|d| d.problem.as_deref()).map(explain);
    let before = rejected.and_then(|d| d.outcome);
    let (result, eggs) = match &before {
        Some(Outcome::Collected { has_eggs, .. }) => (Some(Result::Collected), Some(*has_eggs)),
        Some(Outcome::Closed) => (Some(Result::Closed), None),
        Some(Outcome::Damaged) => (Some(Result::Damaged), None),
        None => (None, None),
    };
    let result = RwSignal::new(result);
    let eggs = RwSignal::new(eggs);
    let bag = RwSignal::new(String::new());
    let typing = RwSignal::new(false);

    // Looking for the position starts now, so saving rarely has to wait for it.
    let place = RwSignal::new(None::<(Location, f64)>);
    let looking = RwSignal::new(false);
    if corrects.is_none() {
        spawn_local(async move {
            let found = bridge::locate().await;
            place.try_set(found.map(|found| (found, js_sys::Date::now())));
        });
    }

    let outcome = move || match (result.get()?, eggs.get(), bag.get()) {
        (Result::Closed, ..) => Some(Outcome::Closed),
        (Result::Damaged, ..) => Some(Outcome::Damaged),
        (Result::Collected, Some(has_eggs), bag_code) if !bag_code.trim().is_empty() => {
            Some(Outcome::Collected { has_eggs, bag_code })
        }
        _ => None,
    };
    let needs_bag =
        move || result.get() == Some(Result::Collected) && eggs.get().is_some() && bag.get().trim().is_empty();
    let scan = move |_| {
        shared.problem.set("");
        spawn_local(async move {
            match bridge::scan().await {
                Ok(Some(code)) => _ = bag.try_set(code.trim().to_uppercase()),
                Ok(None) => {}
                Err(code) => {
                    shared.problem.set(explain(&code));
                    typing.try_set(true);
                }
            }
        });
    };
    let save = move |_| {
        let Some(outcome) = outcome() else { return };
        shared.run(async move {
            // The form may have been opened before walking to the point.
            let recent = place.try_get_untracked().flatten().filter(|(_, at)| js_sys::Date::now() - at < RECENT_MS);
            let location = match recent {
                Some((location, _)) => Some(location),
                None if corrects.is_some() => None,
                None => {
                    looking.try_set(true);
                    let found = bridge::locate().await;
                    looking.try_set(false);
                    found
                }
            };
            let visit = SaveVisit { point_id, corrects, outcome, location };
            call::<()>("save_visit", &json!({ "today": dates::today(), "visit": visit })).await?;
            shared.finish();
            let located = location.is_some() || corrects.is_some();
            shared.notice.set(if located { "Visita guardada" } else { "Visita guardada sin ubicación" });
            Ok(())
        });
    };
    let is = move |value| Signal::derive(move || result.get() == Some(value));
    let set = move |value| Callback::new(move |()| result.set(Some(value)));
    view! {
        {reason.map(|text| view! { <p class="problem">{text}</p> })}
        <div class="choices" role="group" aria-label="Qué pasó">
            <Choice text="Papeleta recolectada" chosen=is(Result::Collected) choose=set(Result::Collected) />
            <Choice text="Casa cerrada" chosen=is(Result::Closed) choose=set(Result::Closed) />
            <Choice text="Ovitrampa dañada o perdida" chosen=is(Result::Damaged) choose=set(Result::Damaged) />
        </div>
        <Show when=move || result.get() == Some(Result::Collected)>
            <div class="field">
                <h2 id="eggs">"¿Tiene huevos?"</h2>
                <div class="pair" role="group" aria-labelledby="eggs">
                    <Choice
                        text="Sí"
                        chosen=Signal::derive(move || eggs.get() == Some(true))
                        choose=Callback::new(move |()| eggs.set(Some(true)))
                    />
                    <Choice
                        text="No"
                        chosen=Signal::derive(move || eggs.get() == Some(false))
                        choose=Callback::new(move |()| eggs.set(Some(false)))
                    />
                </div>
            </div>
            <Show when=move || !bag.get().is_empty() || typing.get()>
                <div class="field">
                    <label for="bag">"Bolsa"</label>
                    <input id="bag" autocomplete="off" autocapitalize="characters" bind:value=bag />
                </div>
            </Show>
        </Show>
        <footer>
            <Problem />
            <p role="status">{move || looking.get().then_some("Buscando tu ubicación")}</p>
            <Show
                when=needs_bag
                fallback=move || {
                    view! {
                        <button class="primary" disabled=move || outcome().is_none() || shared.busy.get() on:click=save>
                            "Guardar visita"
                        </button>
                    }
                }
            >
                <button class="primary" on:click=scan>"Escanear bolsa"</button>
                <Show when=move || !typing.get()>
                    <button class="quiet" on:click=move |_| typing.set(true)>"Escribir el código"</button>
                </Show>
            </Show>
            <button class="quiet" disabled=shared.busy on:click=move |_| shared.back()>"Volver"</button>
        </footer>
    }
}

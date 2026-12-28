use aedes_domain::{
    field::Outcome,
    phone::{Done, Route, Stop, Today},
};
use leptos::{prelude::*, task::spawn_local};
use serde_json::json;

use super::{
    Problem, Screen,
    bridge::{self, call, explain},
    shared,
};
use crate::{
    dates,
    map::{Mark, PointMap},
    parts::count,
};

#[component]
pub fn Home(today: Today) -> impl IntoView {
    let shared = shared();
    let working = today.workday_started_at.is_some();
    let on_map = shared.on_map;
    let left = today.stops.iter().filter(|s| s.done.is_none()).count();
    let scan = move |_| {
        shared.run(async move {
            let Some(text) = bridge::scan().await? else { return Ok(()) };
            let stop: Stop = call("find_point", &json!({ "today": dates::today(), "code": text })).await?;
            shared.open(Screen::Visit(stop));
            Ok(())
        });
    };
    let marks: Vec<Mark> = today
        .stops
        .iter()
        .map(|s| Mark {
            id: s.point.id.to_string(),
            code: s.point.code.clone(),
            lat: s.point.latitude,
            lon: s.point.longitude,
            look: if s.done.is_some() { "assigned" } else { "selected" },
        })
        .collect();
    let stops = StoredValue::new(today.stops.clone());
    let pick = Callback::new(move |id: String| {
        if let Some(stop) = stops.get_value().into_iter().find(|s| s.point.id.to_string() == id) {
            shared.open(Screen::Visit(stop));
        }
    });
    let rows = today.stops.into_iter().map(|stop| view! { <Row stop /> }).collect_view();
    let title = match left {
        0 if stops.with_value(Vec::is_empty) => "Hoy no tienes visitas".to_owned(),
        0 => "Terminaste tus visitas".to_owned(),
        n => count(n, "visita por hacer", "visitas por hacer"),
    };
    let route = today.route.map(|route| match route {
        Route::Recording => {
            view! { <p class="live"><span aria-hidden="true"></span>"Se registra tu recorrido"</p> }.into_any()
        }
        Route::Blocked => view! {
            <p class="problem">"No se registra tu recorrido. Permite la ubicación en los ajustes del teléfono."</p>
        }
        .into_any(),
    });
    let waiting = match today.waiting {
        0 if today.rejected > 0 => {
            format!("{} por corregir", count(today.rejected as usize, "registro", "registros"))
        }
        0 => "Todo está enviado".to_owned(),
        n => format!("{} por enviar", count(n as usize, "registro", "registros")),
    };
    let has_stops = left > 0 || stops.with_value(|s| !s.is_empty());
    view! {
        <main class="phone">
            <header>
                <span class="two"><strong>{today.person_name}</strong><span class="soft">{waiting}</span></span>
                {working
                    .then(|| {
                        view! {
                            <button class="quiet" on:click=move |_| shared.open(Screen::EndWorkday)>"Terminar jornada"</button>
                        }
                    })}
            </header>
            {route}
            <div class="title">
                <h1>{title}</h1>
                {has_stops
                    .then(|| {
                        view! {
                            <button class="quiet" on:click=move |_| on_map.update(|v| *v = !*v)>
                                {move || if on_map.get() { "Ver lista" } else { "Ver mapa" }}
                            </button>
                        }
                    })}
            </div>
            {move || if on_map.get() {
                let marks = marks.clone();
                view! { <Streets marks pick /> }.into_any()
            } else {
                ().into_any()
            }}
            <ul class="rows" hidden=on_map>{rows}</ul>
            <footer>
                <p role="status">{shared.notice}</p>
                <Problem />
                {if working {
                    view! {
                        <button class="primary" disabled=shared.busy on:click=scan>"Escanear ovitrampa"</button>
                    }
                    .into_any()
                } else {
                    view! {
                        <button class="primary" disabled=shared.busy on:click=move |_| shared.start_workday()>
                            "Iniciar jornada"
                        </button>
                    }
                    .into_any()
                }}
            </footer>
        </main>
    }
}

/// The points over the streets, which are downloaded once because the field has no signal.
#[component]
fn Streets(marks: Vec<Mark>, pick: Callback<String>) -> impl IntoView {
    let has_streets = RwSignal::new(None::<bool>);
    let downloading = RwSignal::new(false);
    let problem = RwSignal::new("");
    spawn_local(async move {
        has_streets.try_set(Some(call("has_map", &json!(null)).await.unwrap_or(false)));
    });
    let download = move |_| {
        downloading.set(true);
        problem.set("");
        spawn_local(async move {
            let result = call::<()>("download_map", &json!(null)).await;
            // The person may have left this screen; the download still counts.
            downloading.try_set(false);
            match result {
                Ok(()) => drop(has_streets.try_set(Some(true))),
                Err(code) => drop(problem.try_set(explain(&code))),
            }
        });
    };
    let marks = Signal::stored(marks);
    move || {
        has_streets
            .get()
            .map(|has_streets| {
                view! {
                    <PointMap marks pick />
                    {(!has_streets)
                        .then(|| {
                            view! {
                                <button class="quiet" disabled=downloading on:click=download>
                                    {move || if downloading.get() { "Descargando calles…" } else { "Descargar calles (usa Wi-Fi)" }}
                                </button>
                                <p class="problem">{problem}</p>
                            }
                        })}
                }
            })
    }
}

pub fn outcome_name(done: &Done) -> &'static str {
    match done.outcome {
        Some(Outcome::Collected { has_eggs: true, .. }) => "Con huevos",
        Some(Outcome::Collected { has_eggs: false, .. }) => "Sin huevos",
        Some(Outcome::Closed) => "Casa cerrada",
        Some(Outcome::Damaged) => "Ovitrampa dañada o perdida",
        None => "Visitado",
    }
}

#[component]
fn Row(stop: Stop) -> impl IntoView {
    let shared = shared();
    let open = stop.clone();
    let status = match &stop.done {
        Some(Done { problem: Some(code), .. }) => view! { <span class="problem">{explain(code)}</span> }.into_any(),
        Some(done) => view! { <span class="done">{outcome_name(done)}</span> }.into_any(),
        None => stop
            .late_since
            .map(|day| view! { <span class="badge">{format!("Pendiente desde {}", dates::day(day))}</span> })
            .into_any(),
    };
    view! {
        <li>
            <button class="row" on:click=move |_| shared.open(Screen::Visit(open.clone()))>
                <span class="two"><span>{stop.point.name}</span><span class="code soft">{stop.point.code}</span></span>
                <span class="end">{status}</span>
            </button>
        </li>
    }
}

/// Opens the maps app of the phone.
#[component]
pub fn Directions(latitude: f64, longitude: f64) -> impl IntoView {
    view! {
        <button class="quiet" on:click=move |_| spawn_local(bridge::directions(latitude, longitude))>"Cómo llegar"</button>
    }
}

use aedes_domain::{
    field::{FieldLot, Outcome},
    phone::{Done, ReleaseDone, ReleaseStop, Route, Stop, Today},
    releases::ReleaseOutcome,
};
use leptos::{prelude::*, task::spawn_local};
use serde_json::json;

use super::{
    Problem, Screen,
    bridge::{self, call, explain},
    shared,
    sign::ToSign,
};
use crate::words::t;
use crate::{
    dates,
    map::{Mark, PointMap},
    measures::{count, number},
    releases::skip_name,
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
    let to_release = today.releases.iter().filter(|s| s.done.is_none()).count();
    let places = today.stops.iter().map(|s| (&s.point, s.done.is_some()));
    let marks: Vec<Mark> = places
        .chain(today.releases.iter().map(|s| (&s.point, s.done.is_some())))
        .map(|(point, is_done)| Mark {
            id: point.id.to_string(),
            code: point.code.clone(),
            lat: point.latitude,
            lon: point.longitude,
            look: if is_done { "assigned" } else { "selected" },
        })
        .collect();
    let stops = StoredValue::new(today.stops.clone());
    let releases = StoredValue::new((today.releases.clone(), today.lots.clone()));
    let pick = Callback::new(move |id: String| {
        if let Some(stop) = stops.get_value().into_iter().find(|s| s.point.id.to_string() == id) {
            shared.open(Screen::Visit(stop));
        } else if let (Some(stop), lots) = releases
            .with_value(|(all, lots)| (all.iter().find(|s| s.point.id.to_string() == id).cloned(), lots.clone()))
        {
            shared.open(Screen::Release(stop, lots));
        }
    });
    let release_rows =
        today.releases.into_iter().map(|stop| view! { <ReleaseRow stop lots=today.lots.clone() /> }).collect_view();
    let rows = today.stops.into_iter().map(|stop| view! { <Row stop /> }).collect_view();
    let has_releases = releases.with_value(|(all, _)| !all.is_empty());
    let title = match (left, to_release) {
        (0, 0) if stops.with_value(Vec::is_empty) && !has_releases => t!("Hoy no tienes visitas").to_owned(),
        (0, 0) if has_releases => t!("Terminaste lo de hoy").to_owned(),
        (0, 0) => t!("Terminaste tus visitas").to_owned(),
        (n, 0) => count(n, t!("visita por hacer"), t!("visitas por hacer")),
        (0, n) => count(n, t!("liberación por hacer"), t!("liberaciones por hacer")),
        (n, m) => {
            t!(
                "{} y {} por hacer",
                count(n, t!("visita"), t!("visitas")),
                count(m, t!("liberación"), t!("liberaciones"))
            )
        }
    };
    let route = today.route.map(|route| match route {
        Route::Recording => {
            view! { <p class="live"><span aria-hidden="true"></span>{t!("Se registra tu recorrido")}</p> }.into_any()
        }
        Route::Blocked => view! {
            <p class="problem">{t!("No se registra tu recorrido. Permite la ubicación en los ajustes del teléfono.")}</p>
        }
        .into_any(),
    });
    let waiting = match today.waiting {
        0 if today.rejected > 0 => {
            t!("{} por corregir", count(today.rejected as usize, t!("registro"), t!("registros")))
        }
        0 => t!("Todo está enviado").to_owned(),
        n => t!("{} por enviar", count(n as usize, t!("registro"), t!("registros"))),
    };
    let has_stops = has_releases || stops.with_value(|s| !s.is_empty());
    let has_motorcycle = !today.motorcycles.is_empty();
    let has_visits = stops.with_value(|s| !s.is_empty());
    view! {
        <main class="phone">
            <header>
                <span class="two"><strong>{today.person_name}</strong><span class="soft">{waiting}</span></span>
                {working
                    .then(|| {
                        view! {
                            <button class="quiet" on:click=move |_| shared.open(Screen::EndWorkday)>{t!("Terminar jornada")}</button>
                        }
                    })}
            </header>
            {route}
            <ToSign papers=today.papers />
            <div class="title">
                <h1>{title}</h1>
                {has_stops
                    .then(|| {
                        view! {
                            <button class="quiet" on:click=move |_| on_map.update(|v| *v = !*v)>
                                {move || if on_map.get() { t!("Ver lista") } else { t!("Ver mapa") }}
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
            {has_releases
                .then(|| {
                    view! {
                        <section class="stack" hidden=on_map>
                            {has_visits.then(|| view! { <h2>{t!("Liberaciones")}</h2> })}
                            <ul class="rows">{release_rows}</ul>
                        </section>
                    }
                })}
            <footer>
                <Problem />
                {if working {
                    view! {
                        <button class=if has_visits { "primary" } else { "quiet" } disabled=shared.busy on:click=scan>
                            {t!("Escanear ovitrampa")}
                        </button>
                    }
                    .into_any()
                } else {
                    view! {
                        <button class="primary" disabled=shared.busy on:click=move |_| shared.start_workday()>
                            {t!("Iniciar jornada")}
                        </button>
                    }
                    .into_any()
                }}
                {has_motorcycle
                    .then(|| {
                        view! {
                            <button class="quiet" disabled=shared.busy on:click=move |_| shared.open(Screen::Fuel)>
                                {t!("Registrar gasolina")}
                            </button>
                        }
                    })}
                <button class="quiet" disabled=shared.busy on:click=move |_| shared.open(Screen::Report)>
                    {t!("Reportar un problema")}
                </button>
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
                                    {move || if downloading.get() { t!("Descargando calles…") } else { t!("Descargar calles (usa Wi-Fi)") }}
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
        Some(Outcome::Collected { has_eggs: true, .. }) => t!("Con huevos"),
        Some(Outcome::Collected { has_eggs: false, .. }) => t!("Sin huevos"),
        Some(Outcome::Closed) => t!("Casa cerrada"),
        Some(Outcome::Damaged) => t!("Ovitrampa dañada"),
        Some(Outcome::Lost) => t!("Ovitrampa perdida"),
        Some(Outcome::Installed) => t!("Ovitrampa instalada"),
        Some(Outcome::Removed) => t!("Ovitrampa retirada"),
        None => t!("Visitado"),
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
            .map(|day| view! { <span class="badge">{t!("Pendiente desde {}", dates::day(day))}</span> })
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

#[component]
fn ReleaseRow(stop: ReleaseStop, lots: Vec<FieldLot>) -> impl IntoView {
    let shared = shared();
    let open = stop.clone();
    let status = match (&stop.done, stop.late_since) {
        (Some(ReleaseDone { problem: Some(code), .. }), _) => {
            view! { <span class="problem">{explain(code)}</span> }.into_any()
        }
        (Some(done), _) => view! { <span class="done">{released(done)}</span> }.into_any(),
        (None, Some(day)) => {
            view! { <span class="badge">{t!("Pendiente desde {}", dates::day(day))}</span> }.into_any()
        }
        (None, None) => view! { <span class="soft">{capsules(stop.quantity)}</span> }.into_any(),
    };
    view! {
        <li>
            <button class="row" on:click=move |_| shared.open(Screen::Release(open.clone(), lots.clone()))>
                <span class="two"><span>{stop.point.name}</span><span class="code soft">{stop.point.code}</span></span>
                <span class="end">{status}</span>
            </button>
        </li>
    }
}

pub fn capsules(quantity: i32) -> String {
    count(usize::try_from(quantity).unwrap_or(0), t!("cápsula"), t!("cápsulas"))
}

pub fn released(done: &ReleaseDone) -> String {
    match done.outcome {
        Some(ReleaseOutcome::Released { quantity, .. }) => {
            t!("Liberadas: {}", number(usize::try_from(quantity).unwrap_or(0)))
        }
        Some(ReleaseOutcome::Skipped { reason }) => skip_name(reason).to_owned(),
        None => t!("Hecha").to_owned(),
    }
}

/// Opens the maps app of the phone.
#[component]
pub fn Directions(latitude: f64, longitude: f64) -> impl IntoView {
    view! {
        <button class="quiet" on:click=move |_| spawn_local(bridge::directions(latitude, longitude))>{t!("Cómo llegar")}</button>
    }
}

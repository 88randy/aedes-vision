use aedes_domain::{
    field::{FieldLot, FieldPoint, Outcome},
    phone::{Done, ReleaseDone, ReleaseStop, Route, Stop, Today},
    releases::ReleaseOutcome,
    shapes::distance_m,
};
use leptos::{prelude::*, task::spawn_local};
use serde_json::json;

use super::{
    Problem, Screen,
    bridge::{self, call, explain},
    messages::Unread,
    pieces::{ALERT, CHAT, CODE, DONE, END, FUEL, LIST, MAP, MOSQUITO, PIN, SENDING, SENT, WAY},
    shared,
    sign::ToSign,
    update::{NextVersion, is_first},
};
use crate::words::t;
use crate::{
    dates, help,
    map::{Mark, PointMap},
    measures::{count, distance, number},
    parts::{Icon, initials},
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
    let all = today.stops.len() + today.releases.len();
    let done = all - left - to_release;
    if working && left + to_release > 0 {
        shared.look_around();
    }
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
    let (sent, waiting) = match today.waiting {
        0 if today.rejected > 0 => {
            (ALERT, t!("{} por corregir", count(today.rejected as usize, t!("registro"), t!("registros"))))
        }
        0 => (SENT, t!("Todo está enviado").to_owned()),
        n => (SENDING, t!("{} por enviar", count(n as usize, t!("registro"), t!("registros")))),
    };
    // In the middle of the work it says nothing.
    let next = today.update.filter(|_| !working);
    let updates_first = is_first(next.as_ref());
    let has_messages = !today.messages.is_empty();
    let has_motorcycle = !today.motorcycles.is_empty();
    let has_visits = stops.with_value(|s| !s.is_empty());
    view! {
        <main class="phone home">
            <header>
                <span class="who">
                    <span class="avatar" aria-hidden="true">{initials(&today.person_name)}</span>
                    <span class="two">
                        <strong>{today.person_name}</strong>
                        <span class="soft sent"><Icon path=sent />{waiting}</span>
                    </span>
                </span>
            </header>
            {route}
            {today
                .is_outdated
                .then(|| {
                    view! {
                        <p class="problem">
                            {t!("Tu plan no se actualiza porque esta app es antigua. Instala la versión nueva.")}
                        </p>
                    }
                })}
            {next.map(|next| view! { <NextVersion next /> })}
            <Unread messages=today.messages />
            <ToSign papers=today.papers />
            <section class="day">
                <h1>{title}</h1>
                {(all > 0)
                    .then(|| {
                        let told = t!("{} de {}", number(done), number(all));
                        view! {
                            <div class="advance">
                                <progress max=all.to_string() value=done.to_string() aria-label=t!("Avance del día")></progress>
                                <span>{told}</span>
                                <button class="secondary" on:click=move |_| on_map.update(|v| *v = !*v)>
                                    {move || if on_map.get() {
                                        view! { <Icon path=LIST />{t!("Ver lista")} }
                                    } else {
                                        view! { <Icon path=MAP />{t!("Ver mapa")} }
                                    }}
                                </button>
                            </div>
                        }
                    })}
            </section>
            {(all == 0)
                .then(|| {
                    view! {
                        <div class="saved">
                            <span class="mark" aria-hidden="true"><Icon path=PIN /></span>
                            <p class="soft">{t!("Lo que te asignen aparece aquí solo.")}</p>
                        </div>
                    }
                })}
            {move || if on_map.get() {
                let marks = marks.clone();
                view! { <Streets marks pick /> }.into_any()
            } else {
                view! { <Tasks stops releases working /> }.into_any()
            }}
            <footer>
                <Problem />
                {if working {
                    view! {
                        <button class=if has_visits { "primary" } else { "secondary" } disabled=shared.busy on:click=scan>
                            <Icon path=CODE />
                            {t!("Escanear ovitrampa")}
                        </button>
                    }
                    .into_any()
                } else if updates_first {
                    ().into_any()
                } else {
                    view! {
                        <button class="primary" disabled=shared.busy on:click=move |_| shared.start_workday()>
                            {t!("Iniciar jornada")}
                        </button>
                    }
                    .into_any()
                }}
                <div class="besides">
                    {has_motorcycle
                        .then(|| {
                            view! {
                                <button class="quiet" disabled=shared.busy on:click=move |_| shared.open(Screen::Fuel)>
                                    <Icon path=FUEL />
                                    {t!("Registrar gasolina")}
                                </button>
                            }
                        })}
                    {has_messages
                        .then(|| {
                            view! {
                                <button class="quiet" disabled=shared.busy on:click=move |_| shared.open(Screen::Messages)>
                                    <Icon path=CHAT />
                                    {t!("Mensajes")}
                                </button>
                            }
                        })}
                    <button class="quiet" disabled=shared.busy on:click=move |_| shared.open(Screen::Report)>
                        <Icon path=ALERT />
                        {t!("Reportar un problema")}
                    </button>
                    <button class="quiet" disabled=shared.busy on:click=move |_| shared.open(Screen::Help)>
                        <Icon path=help::ICON />
                        {t!("Ayuda")}
                    </button>
                    {working
                        .then(|| {
                            view! {
                                <button class="quiet" disabled=shared.busy on:click=move |_| shared.open(Screen::EndWorkday)>
                                    <Icon path=END />
                                    {t!("Terminar jornada")}
                                </button>
                            }
                        })}
                </div>
            </footer>
        </main>
    }
}

/// Closer than this, the position of a phone cannot tell.
const HERE_M: f64 = 25.0;

/// What a row of the list opens.
#[derive(Clone)]
enum Task {
    Visit(Stop),
    Release(ReleaseStop),
}

impl Task {
    fn point(&self) -> &FieldPoint {
        match self {
            Self::Visit(stop) => &stop.point,
            Self::Release(stop) => &stop.point,
        }
    }

    fn state(&self) -> State {
        let of = |is_done: bool, has_problem: bool| match (is_done, has_problem) {
            (_, true) => State::Wrong,
            (true, _) => State::Done,
            _ => State::Pending,
        };
        match self {
            Self::Visit(s) => of(s.done.is_some(), s.done.as_ref().is_some_and(|d| d.problem.is_some())),
            Self::Release(s) => of(s.done.is_some(), s.done.as_ref().is_some_and(|d| d.problem.is_some())),
        }
    }
}

/// In the order of the list: what has to be corrected goes first, and what is done goes last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Wrong,
    Pending,
    Done,
}

/// The closest one goes first, as soon as the phone knows where it is.
#[component]
fn Tasks(
    stops: StoredValue<Vec<Stop>>,
    releases: StoredValue<(Vec<ReleaseStop>, Vec<FieldLot>)>,
    working: bool,
) -> impl IntoView {
    let shared = shared();
    let lots = StoredValue::new(releases.with_value(|(_, lots)| lots.clone()));
    let rows =
        move |tasks: Vec<Task>| tasks.into_iter().map(|task| view! { <li><Row task lots /></li> }).collect_view();
    move || {
        let here = shared.here.get().map(|(here, _)| [here.longitude, here.latitude]);
        let far = |task: &Task| here.map(|here| distance_m(here, [task.point().longitude, task.point().latitude]));
        let is_release = |task: &Task| matches!(task, Task::Release(_));
        let visits = stops.get_value().into_iter().map(Task::Visit);
        let mut left: Vec<_> = visits.chain(releases.get_value().0.into_iter().map(Task::Release)).collect();
        left.sort_by_key(Task::state);
        let done = left.split_off(left.partition_point(|task| task.state() < State::Done));
        let next = left.first().filter(|_| working).map(Task::state).map(|first| {
            // Without a position, or while something has to be corrected, the first of the list is as good as any.
            let nearest = |a: &&Task, b: &&Task| far(a).unwrap_or(0.0).total_cmp(&far(b).unwrap_or(0.0));
            let closest = left.iter().filter(|task| task.state() == first).min_by(nearest);
            let id = closest.map(|task| (task.point().id, is_release(task)));
            left.remove(left.iter().position(|task| Some((task.point().id, is_release(task))) == id).unwrap_or(0))
        });
        let next = next.map(|task| {
            let point = task.point().clone();
            let away = far(&task).map(|meters| {
                let away = if meters < HERE_M { t!("Estás aquí").to_owned() } else { t!("A {}", distance(meters)) };
                view! { <span class="soft">{away}</span> }
            });
            view! {
                <section class="next">
                    <header><h2>{t!("Siguiente")}</h2>{away}</header>
                    <Row task lots />
                    <Directions latitude=point.latitude longitude=point.longitude />
                </section>
            }
        });
        let (releases, visits): (Vec<_>, Vec<_>) = left.into_iter().partition(is_release);
        let part = |title: Option<&'static str>, tasks: Vec<Task>| {
            (!tasks.is_empty()).then(|| {
                let title = title.map(|title| view! { <h2>{title}</h2> });
                view! { <section class="part">{title}<ul class="rows">{rows(tasks)}</ul></section> }
            })
        };
        let both = !visits.is_empty() && !releases.is_empty();
        view! {
            {next}
            {part(both.then_some(t!("Visitas")), visits)}
            {part(both.then_some(t!("Liberaciones")), releases)}
            {part(Some(t!("Hecho hoy")), done)}
        }
    }
}

/// The points over the streets, which are downloaded once because the field has no signal.
#[component]
fn Streets(marks: Vec<Mark>, pick: Callback<String>) -> impl IntoView {
    // Changes when the map has to be drawn, and not when there is something to offer under it.
    let drawn = RwSignal::new(false);
    let offered = RwSignal::new(false);
    let downloading = RwSignal::new(false);
    // After downloading, what is missing is missing on the server too.
    let is_new = StoredValue::new(false);
    let problem = RwSignal::new("");
    spawn_local(async move {
        offered.try_set(!call("has_map", &json!(null)).await.unwrap_or(false));
        drawn.try_set(true);
    });
    let download = move |_| {
        downloading.set(true);
        problem.set("");
        spawn_local(async move {
            let result = call::<()>("download_map", &json!(null)).await;
            // The person may have left this screen; the download still counts.
            downloading.try_set(false);
            match result {
                Ok(()) => {
                    is_new.try_set_value(true);
                    offered.try_set(false);
                    drawn.try_set(true);
                }
                Err(code) => drop(problem.try_set(explain(&code))),
            }
        });
    };
    let uncovered = Callback::new(move |()| {
        if !is_new.get_value() {
            offered.set(true);
        }
    });
    let marks = Signal::stored(marks);
    view! {
        {move || drawn.get().then(|| view! { <PointMap marks pick uncovered /> })}
        <Show when=move || drawn.get() && offered.get()>
            <button class="quiet" disabled=downloading on:click=download>
                {move || if downloading.get() { t!("Descargando calles…") } else { t!("Descargar calles (usa Wi-Fi)") }}
            </button>
            <p class="problem">{problem}</p>
        </Show>
    }
}

/// A release point has no name of its own, so its quadrant says where it is.
pub fn place_name(stop: &ReleaseStop) -> String {
    stop.quadrant.as_ref().map_or_else(|| stop.point.name.clone(), |code| t!("Cuadrante {}", code))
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
fn Row(task: Task, lots: StoredValue<Vec<FieldLot>>) -> impl IntoView {
    let shared = shared();
    let point = task.point();
    let code = point.code.clone();
    let name = match &task {
        Task::Visit(stop) => stop.point.name.clone(),
        Task::Release(stop) => place_name(stop),
    };
    let late = |day| view! { <span class="badge">{t!("Pendiente desde {}", dates::day(day))}</span> }.into_any();
    let wrong = |code: &str| view! { <span class="problem">{explain(code)}</span> }.into_any();
    let told = match &task {
        Task::Visit(stop) => match (&stop.done, stop.late_since) {
            (Some(Done { problem: Some(code), .. }), _) => wrong(code),
            (Some(done), _) => view! { <span class="done">{outcome_name(done)}</span> }.into_any(),
            (None, Some(day)) => late(day),
            (None, None) => ().into_any(),
        },
        Task::Release(stop) => match (&stop.done, stop.late_since) {
            (Some(ReleaseDone { problem: Some(code), .. }), _) => wrong(code),
            (Some(done), _) => view! { <span class="done">{released(done)}</span> }.into_any(),
            (None, Some(day)) => late(day),
            (None, None) => view! { <span class="soft">{capsules(stop.quantity)}</span> }.into_any(),
        },
    };
    let (look, icon) = match (task.state(), &task) {
        (State::Wrong, _) => ("mark wrong", ALERT),
        (State::Done, _) => ("mark made", DONE),
        (State::Pending, Task::Visit(_)) => ("mark", PIN),
        (State::Pending, Task::Release(_)) => ("mark", MOSQUITO),
    };
    let open = move |_| {
        shared.open(match task.clone() {
            Task::Visit(stop) => Screen::Visit(stop),
            Task::Release(stop) => Screen::Release(stop, lots.get_value()),
        });
    };
    view! {
        <button class="row" disabled=shared.busy on:click=open>
            <span class=look aria-hidden="true"><Icon path=icon /></span>
            <span class="two">
                <span>{name}</span>
                <span class="about"><span class="code soft">{code}</span>{told}</span>
            </span>
        </button>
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
        <button class="secondary" on:click=move |_| spawn_local(bridge::directions(latitude, longitude))>
            <Icon path=WAY />
            {t!("Cómo llegar")}
        </button>
    }
}

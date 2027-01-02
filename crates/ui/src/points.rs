use aedes_domain::points::{ImportReport, ImportRequest, MAX_IMPORT_ROWS, NewPoint, Point, PointChange, RawPoint};
use leptos::{ev, prelude::*, task::spawn_local};
use uuid::Uuid;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::words::t;
use crate::{
    api,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, QuadrantFilter, Search},
    map::{Mark, PointMap},
    measures::{count, number},
    parts::{CenterChoice, Check, Form, Nothing, Panel, Remote, Sending, TextField, matches, remote, work},
    spreadsheet::{self, Row},
    streets::StreetsNotice,
};

/// Rows on screen. Searching is faster than scrolling through more.
pub const SHOWN: usize = 200;

pub fn load() -> Remote<Vec<Point>> {
    let work = work();
    remote(work.state, move || work.center().map(|id| format!("/api/points?center_id={id}")))
}

#[derive(Clone)]
enum Open {
    Point(Option<Point>),
    Import,
}

#[component]
pub fn Points() -> impl IntoView {
    let work = work();
    let points = load();
    let [text, quadrant, state] = ["text", "quadrant", "state"].map(Filter::new);
    let filters = Filters::new([text, quadrant, state]);
    let of = InCenter::new(&[quadrant]);
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| open.set(None));
    let actions = work.is_admin().then(|| {
        view! {
            <button class="quiet" on:click=move |_| open.set(Some(Open::Import))>{t!("Importar puntos")}</button>
            <button class="primary" on:click=move |_| open.set(Some(Open::Point(None)))>{t!("Agregar punto")}</button>
        }
    });
    view! {
        <header class="title">
            <h1>{t!("Puntos")}</h1>
            <div class="actions"><CenterChoice />{actions}</div>
        </header>
        <StreetsNotice after=Signal::derive(move || drop(points.value())) />
        <FilterBar filters>
            <Search filter=text label=t!("Buscar punto") placeholder=t!("Buscar por código o nombre") />
            <QuadrantFilter of filter=quadrant />
            <Few label=t!("Estado") filter=state options=[("active", t!("Activos")), ("inactive", t!("Inactivos"))] />
        </FilterBar>
        {points.show(move |points| {
            if points.is_empty() {
                let text = if work.is_admin() {
                    t!("Importa tu lista de puntos desde Excel o agrega el primero.")
                } else {
                    t!("Todavía no hay puntos en este centro.")
                };
                return view! { <Nothing text /> }.into_any();
            }
            let list = move || {
                let (search, state) = (text.get(), state.get());
                let takes = |p: &&Point| {
                    matches(&search, &p.code, &p.name)
                        && quadrant.takes(p.quadrant_id)
                        && (state.is_empty() || p.is_active == (state == "active"))
                };
                let found: Vec<Point> = points.iter().filter(takes).cloned().collect();
                let total = found.len();
                let rows = found
                    .into_iter()
                    .take(SHOWN)
                    .map(|point| view! { <PointRow point open /> })
                    .collect_view();
                view! { <ul class="rows">{rows}</ul><More total /> }
            };
            view! { <div class="stack">{list}</div> }.into_any()
        })}
        {move || {
            open.get()
                .zip(work.center())
                .map(|(which, center)| match which {
                    Open::Point(point) => view! { <Edit center point points close /> }.into_any(),
                    Open::Import => view! { <Import center points close /> }.into_any(),
                })
        }}
    }
}

/// Says when the list is longer than what is shown.
#[component]
pub fn More(total: usize) -> impl IntoView {
    let text = match total {
        0 => return view! { <Nothing text=t!("Ningún punto coincide.") /> }.into_any(),
        n if n > SHOWN => t!("Se muestran {SHOWN} de {}. Busca para encontrar los demás.", number(n)),
        n => count(n, t!("punto"), t!("puntos")),
    };
    view! { <p class="soft">{text}</p> }.into_any()
}

/// The same for what is not a point, only when something was left out.
#[component]
pub fn Cut(total: usize) -> impl IntoView {
    (total > SHOWN).then(|| {
        view! { <p class="soft">{t!("Se muestran {SHOWN} de {}. Busca para encontrar los demás.", number(total))}</p> }
    })
}

#[component]
fn PointRow(point: Point, open: RwSignal<Option<Open>>) -> impl IntoView {
    let admin = work().is_admin();
    let inside = view! {
        <span>{point.name.clone()}</span>
        <span class="end">
            {(!point.is_active).then(|| view! { <span class="badge">{t!("Inactivo")}</span> })}
            <span class="code soft">{point.code.clone()}</span>
        </span>
    };
    if admin {
        let edit = move |_| open.set(Some(Open::Point(Some(point.clone()))));
        view! { <li><button class="row" on:click=edit>{inside}</button></li> }.into_any()
    } else {
        view! { <li class="row">{inside}</li> }.into_any()
    }
}

#[component]
fn Edit(center: Uuid, point: Option<Point>, points: Remote<Vec<Point>>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let is_new = point.is_none();
    let id = point.as_ref().map(|p| p.id);
    let field = |read: fn(&Point) -> String| RwSignal::new(point.as_ref().map(read).unwrap_or_default());
    let code = field(|p| p.code.clone());
    let name = field(|p| p.name.clone());
    let latitude = field(|p| p.latitude.to_string());
    let longitude = field(|p| p.longitude.to_string());
    let active = RwSignal::new(point.as_ref().is_none_or(|p| p.is_active));
    let mark = move || {
        let raw = RawPoint { code: "P".into(), name: "P".into(), latitude: latitude.get(), longitude: longitude.get() };
        let place = raw.clean().ok()?;
        Some(Mark {
            id: "here".to_owned(),
            code: String::new(),
            lat: place.latitude,
            lon: place.longitude,
            look: "selected",
        })
    };
    let pick = Callback::new(move |place: String| {
        if let Some((lat, lon)) = place.split_once(',') {
            latitude.set(lat.to_owned());
            longitude.set(lon.to_owned());
        }
    });
    let submit = move || {
        let raw = RawPoint {
            code: code.get_untracked(),
            name: name.get_untracked(),
            latitude: latitude.get_untracked(),
            longitude: longitude.get_untracked(),
        };
        let is_active = active.get_untracked();
        let request = async move {
            match id {
                None => api::post::<Uuid>("/api/points", &NewPoint { center_id: center, point: raw }).await.map(|_| ()),
                Some(id) => {
                    let RawPoint { name, latitude, longitude, .. } = raw;
                    let change = PointChange { name, latitude, longitude, is_active };
                    api::put(&format!("/api/points/{id}"), &change).await
                }
            }
        };
        sending.run(request, move |()| {
            points.reload();
            close.run(());
            tell(if is_new { t!("Punto agregado") } else { t!("Cambios guardados") });
        });
    };
    view! {
        <Panel title=if is_new { t!("Agregar punto") } else { t!("Punto") } close>
            <Form sending action=if is_new { t!("Agregar punto") } else { t!("Guardar cambios") } submit>
                <TextField label=t!("Nombre o dirección") value=name />
                <TextField label=t!("Código") value=code disabled=!is_new />
                <p class="soft">{t!("Toca el mapa donde está el punto, o escribe sus coordenadas.")}</p>
                <PointMap marks=Signal::derive(move || mark().into_iter().collect::<Vec<_>>()) pick place=true />
                <div class="pair">
                    <TextField label=t!("Latitud") value=latitude />
                    <TextField label=t!("Longitud") value=longitude />
                </div>
                {(!is_new)
                    .then(|| view! { <Check label=t!("Activo") checked=active change=Callback::new(move |v| active.set(v)) /> })}
            </Form>
        </Panel>
    }
}

#[derive(Clone)]
enum Checked {
    Nothing,
    Unreadable(&'static str),
    Ready(Vec<Row>),
    Problems(Vec<(usize, &'static str)>),
}

#[component]
fn Import(center: Uuid, points: Remote<Vec<Point>>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let checked = RwSignal::new(Checked::Nothing);
    let name = RwSignal::new(None::<String>);
    let is_reading = RwSignal::new(false);

    let send = move |rows: Vec<Row>, save: bool| {
        let body = ImportRequest { center_id: center, rows: rows.iter().map(|(_, row)| row.clone()).collect(), save };
        let request = async move { api::post::<ImportReport>("/api/points/import", &body).await };
        sending.run(request, move |report| {
            if report.saved {
                points.reload();
                close.run(());
                tell(count(rows.len(), t!("punto importado"), t!("puntos importados")));
            } else if report.problems.is_empty() {
                checked.set(Checked::Ready(rows));
            } else {
                let line = |index: usize| rows.get(index).map_or(0, |(line, _)| *line);
                let problems = report.problems.iter().map(|p| (line(p.index), api::explain(&p.code))).collect();
                checked.set(Checked::Problems(problems));
            }
        });
    };
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let Some(file) = input.files().and_then(|files| files.get(0)) else { return };
        checked.set(Checked::Nothing);
        sending.message.set("");
        name.set(Some(file.name()));
        is_reading.set(true);
        spawn_local(async move {
            let read = JsFuture::from(file.array_buffer()).await;
            // The panel may have been closed while reading.
            if is_reading.try_set(false).is_some() {
                return;
            }
            let Ok(buffer) = read else {
                return checked.set(Checked::Unreadable(api::explain("unreadable_file")));
            };
            // Choosing the same file again, once corrected, has to work.
            input.set_value("");
            let bytes = js_sys::Uint8Array::new(buffer.unchecked_ref()).to_vec();
            match spreadsheet::read(bytes) {
                Ok(rows) if rows.len() > MAX_IMPORT_ROWS => {
                    checked.set(Checked::Unreadable(api::explain("too_many_rows")));
                }
                Ok(rows) => send(rows, false),
                Err(code) => checked.set(Checked::Unreadable(api::explain(code))),
            }
        });
    };
    let result = move || match checked.get() {
        Checked::Nothing => ().into_any(),
        Checked::Unreadable(text) => view! { <p class="message" role="alert">{text}</p> }.into_any(),
        Checked::Problems(problems) => {
            let total = problems.len();
            let rows = problems
                .into_iter()
                .take(SHOWN)
                .map(|(line, text)| view! { <li class="row"><span>{t!("Fila {line}")}</span><span>{text}</span></li> })
                .collect_view();
            view! {
                <p class="message" role="alert">
                    {t!("Corrige {} en tu archivo y elígelo otra vez.", count(total, t!("fila"), t!("filas")))}
                </p>
                <ul class="rows">{rows}</ul>
            }
            .into_any()
        }
        Checked::Ready(rows) => {
            let total = rows.len();
            // The first ones are enough to notice a wrong column.
            let sample = rows
                .iter()
                .take(3)
                .map(|(_, p)| {
                    view! { <li class="row"><span>{p.name.clone()}</span><span class="code soft">{p.code.clone()}</span></li> }
                })
                .collect_view();
            let save = move |_| send(rows.clone(), true);
            view! {
                <p role="status">{t!("Todo está bien: {}.", count(total, t!("punto listo"), t!("puntos listos")))}</p>
                <ul class="rows">{sample}</ul>
                <button class="primary" disabled=sending.busy on:click=save>
                    {t!("Guardar {}", count(total, t!("punto"), t!("puntos")))}
                </button>
            }
            .into_any()
        }
    };
    view! {
        <Panel title=t!("Importar puntos") close>
            <div class="stack">
                <p>
                    {t!("Usa un archivo de Excel o CSV con las columnas código, nombre, latitud y longitud. ")}
                    <a href=t!("/assets/plantilla-puntos.csv") download=t!("plantilla-puntos.csv") rel="external">{t!("Descargar plantilla")}</a>
                </p>
                <label class="file">
                    <input type="file" accept=".xlsx,.xls,.ods,.csv" disabled=move || sending.busy.get() || is_reading.get() on:change=choose />
                    <span>{move || name.get().unwrap_or_else(|| t!("Elegir archivo").to_owned())}</span>
                </label>
                <p class="message" role="alert">{sending.message}</p>
                {result}
            </div>
        </Panel>
    }
}

//! Quadrants from a file: choose it, review each one on the map, and save them all.

use aedes_domain::territory::{AreaImport, ImportedArea, Kind, MAX_IMPORT_BYTES, Place, Row, read_geojson, review};
use leptos::{ev, prelude::*, task::spawn_local};
use leptos_router::hooks::use_navigate;
use uuid::Uuid;
use wasm_bindgen_futures::JsFuture;

use super::{Thing, json, load};
use crate::trail::name_page;
use crate::words::t;
use crate::{
    api,
    feedback::tell,
    measures::{count, surface},
    parts::{CenterChoice, Sending, work},
};

#[component]
pub fn ImportQuadrants() -> impl IntoView {
    let work = work();
    let territory = load();
    let property = RwSignal::new("codigo".to_owned());
    let file = RwSignal::new(None::<(String, String)>);
    let unreadable = RwSignal::new("");
    let rows = Memo::new(move |_| {
        let territory = territory.value()?;
        let (_, text) = file.get()?;
        let mut rows = read_geojson(&text, property.get().trim());
        if let Ok(rows) = &mut rows {
            review(&territory, rows);
        }
        Some(rows)
    });
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let Some(chosen) = input.files().and_then(|files| files.get(0)) else { return };
        file.set(None);
        unreadable.set("");
        if chosen.size() > MAX_IMPORT_BYTES as f64 {
            input.set_value("");
            return unreadable.set(t!("El archivo pesa más de 10 MB. Divídelo."));
        }
        spawn_local(async move {
            let text = JsFuture::from(chosen.text()).await.ok().and_then(|text| text.as_string());
            input.set_value("");
            match text {
                Some(text) => file.set(Some((chosen.name(), text))),
                None => unreadable.set(api::explain("invalid_geojson")),
            }
        });
    };
    name_page(t!("Importar cuadrantes"));
    view! {
        <header class="title">
            <h1>{t!("Importar cuadrantes")}</h1>
            <div class="actions"><CenterChoice /></div>
        </header>
        <div class="form-page">
            <p>{t!("Usa un archivo GeoJSON con un polígono por cuadrante. Nada se guarda hasta que lo revises.")}</p>
            <div class="field">
                <label for="property">{t!("Propiedad que tiene el nombre")}</label>
                <input id="property" class="code" autocomplete="off" bind:value=property />
            </div>
            <label class="file">
                <input type="file" accept=".geojson,.json,application/geo+json" on:change=choose />
                <span>{move || file.get().map_or_else(|| t!("Elegir archivo").to_owned(), |(name, _)| name)}</span>
            </label>
            <p class="message" role="alert">
                {move || rows.get().and_then(Result::err).map_or_else(|| unreadable.get(), api::explain)}
            </p>
        </div>
        {move || rows.get().and_then(Result::ok).map(|rows| view! { <Review rows center=work.center() /> })}
    }
}

#[component]
fn Review(rows: Vec<Row>, center: Option<Uuid>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let navigate = use_navigate();
    let wrong = rows.iter().filter(|row| row.problem.is_some()).count();
    let total = rows.len();
    let things: Vec<Thing> = (1_u128..)
        .zip(&rows)
        .filter_map(|(n, row)| {
            let place = Place::Area(row.shape.clone()?);
            Some(Thing::new(Uuid::from_u128(n), Kind::Quadrant, row.code.clone(), place, row.problem.is_some()))
        })
        .collect();
    let list = (1..)
        .zip(&rows)
        .map(|(n, row)| {
            let result = match &row.problem {
                None => view! { <td>{t!("Listo")}</td> }.into_any(),
                Some((code, other)) => {
                    let text = match (*code, other) {
                        ("overlap", Some(other)) => t!("Se encima con {other}."),
                        ("code_taken", _) => t!("El nombre ya existe o se repite.").to_owned(),
                        (code, _) => api::explain(code).to_owned(),
                    };
                    view! { <td class="problem">{text}</td> }.into_any()
                }
            };
            let size = row.shape.as_ref().map(|shape| surface(shape.size().area_m2));
            view! { <tr><td>{n}</td><th scope="row" class="code">{row.code.clone()}</th><td>{size}</td>{result}</tr> }
        })
        .collect_view();
    let save = move |_| {
        let Some(center_id) = center else { return };
        let areas =
            rows.iter().filter_map(|row| Some(ImportedArea { code: row.code.clone(), shape: row.shape.clone()? }));
        let body = AreaImport { center_id, areas: areas.collect() };
        let navigate = navigate.clone();
        let request = async move { api::post::<usize>("/api/territory/import", &body).await };
        sending.run(request, move |saved| {
            navigate("/cuadrantes", Default::default());
            tell(count(saved, t!("cuadrante importado"), t!("cuadrantes importados")));
        });
    };
    let found = count(total, t!("cuadrante"), t!("cuadrantes"));
    view! {
        <section class="stack">
            {if wrong == 0 {
                view! {
                    <div class="filters">
                        <p role="status">{t!("Todo está bien: {found}.")}</p>
                        <button class="primary" disabled=sending.busy on:click=save>{t!("Guardar {found}")}</button>
                    </div>
                }
                    .into_any()
            } else {
                let verb = if wrong == 1 { t!("tiene un problema") } else { t!("tienen problemas") };
                let text = t!("{wrong} de {found} {verb}. Corrige el archivo y elígelo otra vez.");
                view! { <p class="problem" role="alert">{text}</p> }.into_any()
            }}
            <p class="message" role="alert">{sending.message}</p>
            <territory-map prop:saved=json(&things)></territory-map>
            <p class="soft">{t!("Línea continua: listo. Línea punteada: con problema.")}</p>
            <div class="scroll">
                <table class="listing">
                    <thead><tr><th>{t!("N.º")}</th><th>{t!("Cuadrante")}</th><th>{t!("Área")}</th><th>{t!("Resultado")}</th></tr></thead>
                    <tbody>{list}</tbody>
                </table>
            </div>
        </section>
    }
}

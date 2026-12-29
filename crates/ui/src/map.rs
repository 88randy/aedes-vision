use crate::words::t;
use aedes_domain::access::Home;
use leptos::prelude::*;
use serde::Serialize;
use wasm_bindgen::JsCast;
use web_sys::CustomEvent;

#[derive(Serialize, PartialEq, Clone)]
pub struct Mark {
    pub id: String,
    pub code: String,
    pub lat: f64,
    pub lon: f64,
    pub look: &'static str,
}

/// Draws the marks. `pick` receives the touched mark, or `latitude,longitude` when placing.
#[component]
pub fn PointMap(
    #[prop(into)] marks: Signal<Vec<Mark>>,
    pick: Callback<String>,
    #[prop(optional)] place: bool,
    /// Some mark has no streets in the file of the phone.
    #[prop(optional, into)]
    uncovered: Option<Callback<()>>,
) -> impl IntoView {
    let json = Memo::new(move |_| serde_json::to_string(&marks.get()).unwrap_or_else(|_| "[]".to_owned()));
    let heard = move |event: web_sys::Event| {
        let event: CustomEvent = event.unchecked_into();
        if let Some(detail) = event.detail().as_string() {
            pick.run(detail);
        }
    };
    let place = place.then_some("");
    view! {
        <point-map
            place=place
            prop:points=move || json.get()
            on:pick=heard
            on:uncovered=move |_: web_sys::Event| {
                if let Some(uncovered) = uncovered {
                    uncovered.run(());
                }
            }
        ></point-map>
    }
}

/// Moving it says where the maps of a center open while there are no points.
#[component]
pub fn HomeMap(home: RwSignal<Option<Home>>) -> impl IntoView {
    let start = home.get_untracked().map(|h| format!("{},{},{}", h.longitude, h.latitude, h.zoom));
    let heard = move |event: web_sys::Event| {
        let event: CustomEvent = event.unchecked_into();
        let Some(detail) = event.detail().as_string() else { return };
        let numbers: Vec<f64> = detail.split(',').filter_map(|part| part.parse().ok()).collect();
        if let [longitude, latitude, zoom] = numbers[..] {
            home.set(Some(Home { latitude, longitude, zoom }));
        }
    };
    view! {
        <div class="field">
            <span>{t!("Dónde abre el mapa")}</span>
            <home-map data-home=start on:pick=heard></home-map>
            <span class="soft">
                {move || match home.get() {
                    Some(_) => t!("Abre como lo ves aquí mientras no haya puntos. Después abre donde están."),
                    None => t!("Muévelo a tu zona. Mientras no haya puntos, abre en tu país."),
                }}
            </span>
        </div>
    }
}

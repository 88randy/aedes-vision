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
        ></point-map>
    }
}

use crate::{
    parts::{remote, work},
    region::country_name,
    words::t,
};
use aedes_domain::access::{City, Home};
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
    /// The marks are a few steps apart.
    #[prop(optional)]
    close: bool,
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
            close=close.then_some("")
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

/// From here on a city fills the map, so its middle is a place and not a country.
const CITY_ZOOM: f64 = 9.0;
const CHOSEN_ZOOM: f64 = 11.0;

/// The city of a center, or a closer place inside it: its streets come from there, and its maps open there.
#[component]
pub fn HomeMap(home: RwSignal<Option<Home>>, chosen: Callback<City>) -> impl IntoView {
    let at = |h: Home| format!("{},{},{}", h.longitude, h.latitude, h.zoom);
    let shown = RwSignal::new(home.get_untracked().map(at));
    let search = RwSignal::new(String::new());
    let found = remote::<Vec<City>>(work().state, move || {
        let name = search.with(|search| search.trim().to_owned());
        let name = String::from(js_sys::encode_uri_component(&name));
        (search.with(|search| search.trim().chars().count() > 1)).then(|| format!("/api/cities?name={name}"))
    });
    let go = move |city: City| {
        let place = Home { latitude: city.latitude, longitude: city.longitude, zoom: CHOSEN_ZOOM };
        home.set(Some(place));
        shown.set(Some(at(place)));
        search.set(String::new());
        chosen.run(city);
    };
    let press = move |event: web_sys::KeyboardEvent| {
        if event.key() == "Enter" {
            // It chooses the city; it does not send the form.
            event.prevent_default();
            if let Some(city) = found.value().and_then(|found| found.into_iter().next()) {
                go(city);
            }
        }
    };
    let heard = move |event: web_sys::Event| {
        let event: CustomEvent = event.unchecked_into();
        let Some(detail) = event.detail().as_string() else { return };
        let numbers: Vec<f64> = detail.split(',').filter_map(|part| part.parse().ok()).collect();
        if let [longitude, latitude, zoom] = numbers[..] {
            home.set((zoom >= CITY_ZOOM).then_some(Home { latitude, longitude, zoom }));
        }
    };
    let rows = move || {
        if let Some(problem) = found.problem() {
            return Some(view! { <p class="message" role="alert">{problem}</p> }.into_any());
        }
        let found = found.value().filter(|_| search.with(|search| !search.is_empty()))?;
        if found.is_empty() {
            return Some(view! { <p class="soft">{t!("No está en la lista. Búscala en el mapa.")}</p> }.into_any());
        }
        let rows = found.into_iter().map(|city| {
            let (name, country) = (city.name.clone(), country_name(&city.country));
            view! {
                <li>
                    <button type="button" on:click=move |_| go(city.clone())>
                        {name}
                        " "
                        <span class="soft">{country}</span>
                    </button>
                </li>
            }
        });
        Some(view! { <ul class="cities">{rows.collect_view()}</ul> }.into_any())
    };
    view! {
        <div class="field">
            <label for="center-city">{t!("Dónde está")}</label>
            <input
                id="center-city"
                type="search"
                autocomplete="off"
                placeholder=t!("Busca la ciudad")
                bind:value=search
                on:keydown=press
            />
            {rows}
            <home-map data-home=move || shown.get() on:pick=heard></home-map>
            <span class="soft">
                {move || match home.get() {
                    Some(_) => t!("Al guardar se descargan las calles de aquí."),
                    None => t!("Busca la ciudad, o acércate a ella en el mapa. Así se descargan sus calles."),
                }}
            </span>
        </div>
    }
}

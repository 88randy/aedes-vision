use crate::{
    parts::{Remote, Work, remote, work},
    region::country_name,
    words::t,
};
use aedes_domain::{
    access::{City, Home},
    filters::{CenterMap, Dot, Outline},
    shapes::{Position, Shape},
};
use leptos::prelude::*;
use serde::Serialize;
use uuid::Uuid;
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

/// A quadrant as the map draws it.
#[derive(Serialize, PartialEq, Clone)]
pub struct AreaMark {
    id: Uuid,
    code: String,
    note: String,
    look: &'static str,
    label: Position,
    shape: Shape,
}

impl AreaMark {
    /// The note goes below the code. The look is `far`, `free`, `taken` or `chosen`.
    pub fn new(outline: &Outline, look: &'static str, note: String) -> Self {
        let Outline { id, code, shape } = outline.clone();
        Self { id, code, note, look, label: shape.middle(), shape }
    }
}

pub fn small(dot: &Dot) -> Mark {
    Mark { id: dot.id.to_string(), code: String::new(), lat: dot.latitude, lon: dot.longitude, look: "dot" }
}

/// The quadrants of a center, asked for when someone wants to see them.
pub fn center_map(work: Work, is_needed: impl Fn() -> bool + Send + Sync + 'static) -> Remote<CenterMap> {
    remote(work.state, move || {
        let center = work.center()?;
        is_needed().then(|| format!("/api/choices/map?center_id={center}"))
    })
}

/// Draws quadrants, and the points inside when there are any. `pick` receives the touched one.
#[component]
pub fn AreaMap(
    #[prop(into)] areas: Signal<Vec<AreaMark>>,
    #[prop(optional, into)] points: Signal<Vec<Mark>>,
    /// The one that has to be in sight.
    #[prop(into)]
    focus: Signal<String>,
    #[prop(default = Callback::new(|_| ()))] pick: Callback<String>,
) -> impl IntoView {
    fn json<T: Serialize>(list: &T) -> String {
        serde_json::to_string(list).unwrap_or_else(|_| "[]".to_owned())
    }
    let areas = Memo::new(move |_| areas.with(json));
    let points = Memo::new(move |_| points.with(json));
    let heard = move |event: web_sys::Event| {
        if let Some(id) = event.unchecked_into::<CustomEvent>().detail().as_string() {
            pick.run(id);
        }
    };
    view! {
        <point-map
            areas=""
            prop:areas=move || areas.get()
            prop:points=move || points.get()
            prop:goal=move || focus.get()
            on:pick=heard
        ></point-map>
    }
}

/// Every quadrant of the center, to touch the one that is wanted.
#[component]
pub fn QuadrantMap(
    #[prop(into)] map: Signal<Option<CenterMap>>,
    #[prop(into)] value: Signal<String>,
    pick: Callback<String>,
) -> impl IntoView {
    let areas = Signal::derive(move || {
        let chosen = value.get();
        let quadrants = map.get().map(|map| map.quadrants).unwrap_or_default();
        let look = |o: &Outline| if o.id.to_string() == chosen { "chosen" } else { "free" };
        quadrants.iter().map(|o| AreaMark::new(o, look(o), String::new())).collect::<Vec<_>>()
    });
    view! { <AreaMap areas focus=value pick /> }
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

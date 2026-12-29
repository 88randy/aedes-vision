use aedes_domain::{
    access::{Center, CenterPlace, City},
    people::{CenterChange, NewCenter},
};
use leptos::prelude::*;
use leptos_router::{
    NavigateOptions,
    hooks::{use_navigate, use_query_map},
};

use crate::words::t;
use crate::{
    api,
    feedback::tell,
    map::HomeMap,
    organization::{ZoneOptions, zones_of},
    parts::{Check, DaysChoice, Form, Nothing, Panel, Sending, TextField, work},
    region::zone_name,
    streets::StreetsNotice,
};

#[component]
pub fn Centers() -> impl IntoView {
    let work = work();
    let open = RwSignal::new(None::<Option<Center>>);
    let query = use_query_map();
    let asked = Memo::new(move |_| query.with(|query| query.get("ubicar")));
    let navigate = use_navigate();
    let close = Callback::new(move |()| {
        open.set(None);
        if asked.with_untracked(Option::is_some) {
            navigate("/centros", NavigateOptions { replace: true, ..Default::default() });
        }
    });
    Effect::new(move |_| {
        let Some(id) = asked.get() else { return };
        let center = work.centers.value().and_then(|all| all.into_iter().find(|c| c.id.to_string() == id));
        if center.is_some() && open.with_untracked(Option::is_none) {
            open.set(Some(center));
        }
    });
    view! {
        <header class="title">
            <h1>{t!("Centros")}</h1>
            <button class="primary" on:click=move |_| open.set(Some(None))>{t!("Agregar centro")}</button>
        </header>
        <StreetsNotice after=Signal::derive(move || drop(work.centers.value())) />
        {work.centers.show(move |centers| {
            if centers.is_empty() {
                return view! { <Nothing text=t!("Agrega el primer centro para empezar.") /> }.into_any();
            }
            let rows = centers
                .into_iter()
                .map(|center| {
                    let edit = center.clone();
                    view! {
                        <li>
                            <button class="row" on:click=move |_| open.set(Some(Some(edit.clone())))>
                                <span>{center.name}</span>
                                <span class="end">
                                    {(!center.is_active).then(|| view! { <span class="badge">{t!("Inactivo")}</span> })}
                                    <span class="code soft">{center.code}</span>
                                </span>
                            </button>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="rows">{rows}</ul> }.into_any()
        })}
        {move || open.get().map(|center| view! { <Edit center close /> })}
    }
}

#[component]
fn Edit(center: Option<Center>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let is_new = center.is_none();
    let id = center.as_ref().map(|c| c.id);
    let code = RwSignal::new(center.as_ref().map(|c| c.code.clone()).unwrap_or_default());
    let name = RwSignal::new(center.as_ref().map(|c| c.name.clone()).unwrap_or_default());
    let active = RwSignal::new(center.as_ref().is_none_or(|c| c.is_active));
    let place = center.map(|c| c.place).unwrap_or_default();
    let zone = RwSignal::new(place.time_zone.unwrap_or_default());
    let has_own_days = RwSignal::new(place.work_days.is_some());
    let days = RwSignal::new(place.work_days.unwrap_or_else(|| vec![1, 2, 3, 4, 5]));
    let home = RwSignal::new(place.home);
    let has_more = RwSignal::new(has_own_days.get_untracked() || zone.with_untracked(|zone| !zone.is_empty()));
    let region = Signal::derive(move || work.organization.value().map(|o| o.region));
    // In a country with a single hour there is nothing else to ask.
    let arrived = move |city: City| {
        let own = region.with_untracked(|region| region.as_ref().map(|region| region.country.clone()));
        let zones = zones_of(&city.country);
        let is_abroad = own.is_some_and(|own| own != city.country);
        if let ([only], true) = (&zones[..], is_abroad) {
            zone.set(only.clone());
            has_more.set(true);
        } else if !is_abroad {
            zone.set(String::new());
        }
    };
    let submit = move || {
        let (code, name, is_active) = (code.get_untracked(), name.get_untracked(), active.get_untracked());
        let zone = zone.get_untracked();
        let place = CenterPlace {
            time_zone: (!zone.is_empty()).then_some(zone),
            work_days: has_own_days.get_untracked().then(|| days.get_untracked()),
            home: home.get_untracked(),
        };
        let request = async move {
            match id {
                None => api::post::<Center>("/api/centers", &NewCenter { code, name, place }).await.map(|_| ()),
                Some(id) => api::put(&format!("/api/centers/{id}"), &CenterChange { name, is_active, place }).await,
            }
        };
        sending.run(request, move |()| {
            work.centers.reload();
            close.run(());
            tell(if is_new { t!("Centro agregado") } else { t!("Cambios guardados") });
        });
    };
    view! {
        <Panel title=if is_new { t!("Agregar centro") } else { t!("Centro") } close>
            <Form sending action=if is_new { t!("Agregar centro") } else { t!("Guardar cambios") } submit>
                <TextField label=t!("Nombre") value=name />
                <TextField label=t!("Clave") value=code disabled=!is_new />
                <HomeMap home chosen=Callback::new(arrived) />
                <details class="more" open=has_more>
                    <summary>{t!("Lo propio de este centro")}</summary>
                    <div class="stack">
                        <div class="field">
                            <label for="center-zone">{t!("Zona horaria")}</label>
                            <select id="center-zone" on:change=move |e| zone.set(event_target_value(&e))>
                                <option value="" selected=move || zone.with(String::is_empty)>
                                    {move || {
                                        let own = region.get().map(|r| format!(": {}", zone_name(&r.time_zone)));
                                        t!("La de la organización{}", own.unwrap_or_default())
                                    }}
                                </option>
                                <ZoneOptions
                                    country=Signal::derive(move || region.get().map(|r| r.country).unwrap_or_default())
                                    value=zone
                                />
                            </select>
                        </div>
                        <Check
                            label=t!("Trabaja otros días que la organización")
                            checked=has_own_days
                            change=Callback::new(move |v| has_own_days.set(v))
                        />
                        <Show when=move || has_own_days.get()><DaysChoice days /></Show>
                    </div>
                </details>
                {(!is_new)
                    .then(|| view! { <Check label=t!("Activo") checked=active change=Callback::new(move |v| active.set(v)) /> })}
            </Form>
        </Panel>
    }
}

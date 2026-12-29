//! Fuel for the motorcycle this person signed for.

use aedes_domain::phone::{OwnFuel, Phone, SaveFuel};
use leptos::prelude::*;
use serde_json::json;
use uuid::Uuid;

use super::{
    Problem,
    bridge::{call, explain},
    pieces::Choice,
    shared,
};
use crate::words::t;
use crate::{
    dates,
    feedback::tell,
    measures::{fuel, money, road},
    motorcycles::FuelFields,
};

#[component]
pub fn Refuel() -> impl IntoView {
    let shared = shared();
    // News can arrive while the form is being filled in, and only these change.
    let motorcycles = Memo::new(move |_| match shared.phone.get() {
        Some(Phone::Ready(today)) => today.motorcycles,
        _ => Vec::new(),
    });
    let own = Memo::new(move |_| match shared.phone.get() {
        Some(Phone::Ready(today)) => today.fuel,
        _ => Vec::new(),
    });
    let chosen = RwSignal::new(None::<Uuid>);
    let current =
        move || motorcycles.with(|all| all.iter().find(|m| Some(m.id) == chosen.get()).or(all.first()).cloned());
    let fields = FuelFields::new();
    let save = move |_| {
        let Some(motorcycle) = untrack(current) else { return };
        shared.run(async move {
            let load = SaveFuel { motorcycle_id: motorcycle.id, fuel: fields.read() };
            call::<()>("save_fuel", &json!({ "today": dates::today(), "load": load })).await?;
            shared.finish().await;
            tell(t!("Gasolina guardada"));
            Ok(())
        });
    };
    let choices = move || {
        let all = motorcycles.get();
        if all.len() < 2 {
            return all.first().map(|m| view! { <p class="soft">{format!("{}, {}", m.name, m.plate)}</p> }).into_any();
        }
        let choices = all
            .into_iter()
            .map(|m| {
                let is_chosen = Signal::derive(move || current().is_some_and(|c| c.id == m.id));
                let text = format!("{}, {}", m.name, m.plate);
                view! { <Choice text chosen=is_chosen choose=Callback::new(move |()| chosen.set(Some(m.id))) /> }
            })
            .collect_view();
        view! { <div class="choices" role="group" aria-label=t!("Moto")>{choices}</div> }.into_any()
    };
    let loads = move || {
        let own = own.get();
        (!own.is_empty()).then(|| {
            let rows = own.into_iter().map(|load| view! { <Own load /> }).collect_view();
            view! { <section class="stack"><h2>{t!("Tus cargas")}</h2><ul class="rows">{rows}</ul></section> }
        })
    };
    view! {
        <main class="phone">
            <h1>{t!("Registrar gasolina")}</h1>
            {choices}
            {fields.show(move || current().map_or(0, |m| m.odometer))}
            {loads}
            <footer>
                <Problem />
                <button class="primary" disabled=move || !fields.is_ready() || shared.busy.get() on:click=save>
                    {t!("Guardar gasolina")}
                </button>
                <button class="quiet" disabled=shared.busy on:click=move |_| shared.back()>{t!("Volver")}</button>
            </footer>
        </main>
    }
}

#[component]
fn Own(load: OwnFuel) -> impl IntoView {
    view! {
        <li class="row">
            <span class="two">
                <span>
                    {format!("{}, {}", fuel(load.fuel.milliliters.into()), money(load.fuel.cost_cents.into()))}
                </span>
                <span class="soft">{format!("{}, {}", dates::moment(load.at), road(load.fuel.odometer))}</span>
                {load.problem.map(|code| view! { <span class="problem">{explain(&code)}</span> })}
            </span>
        </li>
    }
}

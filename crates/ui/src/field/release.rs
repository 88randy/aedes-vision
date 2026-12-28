//! One release: how many mosquitoes and from which lot, or why it was not possible.

use aedes_domain::{
    field::FieldLot,
    phone::{ReleaseDone, ReleaseStop, SaveRelease},
    releases::{ReleaseOutcome, Skip},
};
use leptos::prelude::*;
use serde_json::json;
use uuid::Uuid;

use super::{
    Problem,
    bridge::{call, explain},
    home::{Directions, mosquitoes, released},
    pieces::{Choice, Place},
    shared,
};
use crate::{
    dates,
    parts::number,
    releases::{sex_name, skip_name},
};

#[component]
pub fn Release(stop: ReleaseStop, lots: Vec<FieldLot>, working: bool) -> impl IntoView {
    let shared = shared();
    let point = stop.point;
    let (plan, planned) = (stop.plan_id, stop.quantity);
    let is_wrong = stop.done.as_ref().is_some_and(|d| d.problem.is_some());
    let body = match stop.done {
        Some(done) if !is_wrong => view! {
            <p>{released(&done)}</p>
            <footer><button class="quiet" on:click=move |_| shared.back()>"Volver"</button></footer>
        }
        .into_any(),
        None if !working => view! {
            <p>{format!("Planeado: {}", mosquitoes(planned))}</p>
            <footer>
                <Problem />
                <button class="primary" disabled=shared.busy on:click=move |_| shared.start_workday()>"Iniciar jornada"</button>
                <button class="quiet" on:click=move |_| shared.back()>"Volver"</button>
            </footer>
        }
        .into_any(),
        rejected => view! { <Form plan planned lots rejected /> }.into_any(),
    };
    view! {
        <main class="phone">
            <div class="title">
                <div class="two"><h1>{point.name}</h1><span class="code soft">{point.code}</span></div>
                <Directions latitude=point.latitude longitude=point.longitude />
            </div>
            {body}
        </main>
    }
}

#[component]
fn Form(plan: Uuid, planned: i32, lots: Vec<FieldLot>, rejected: Option<ReleaseDone>) -> impl IntoView {
    let shared = shared();
    let corrects = rejected.as_ref().and_then(|d| d.release);
    let reason = rejected.as_ref().and_then(|d| d.problem.as_deref()).map(explain);
    let (made, lot, quantity, skip) = match rejected.and_then(|d| d.outcome) {
        Some(ReleaseOutcome::Released { lot_id, quantity }) => (Some(true), Some(lot_id), quantity, None),
        Some(ReleaseOutcome::Skipped { reason }) => (Some(false), None, planned, Some(reason)),
        None => (None, None, planned, None),
    };
    let made = RwSignal::new(made);
    let skip = RwSignal::new(skip);
    let quantity = RwSignal::new(quantity.to_string());
    // The lot used last comes first, and almost always is the same one.
    let known = lot.filter(|lot| lots.iter().any(|l| l.id == *lot));
    let lot = RwSignal::new(known.or(lots.first().map(|l| l.id)));
    let has_lots = !lots.is_empty();
    let place = Place::look(corrects.is_none());

    let outcome = move || match made.get()? {
        true => {
            let quantity = quantity.get().trim().parse().ok().filter(|q| *q > 0)?;
            Some(ReleaseOutcome::Released { lot_id: lot.get()?, quantity })
        }
        false => skip.get().map(|reason| ReleaseOutcome::Skipped { reason }),
    };
    let save = move |_| {
        let Some(outcome) = outcome() else { return };
        shared.run(async move {
            let location = place.now().await;
            let release = SaveRelease { plan_id: plan, corrects, outcome, location };
            call::<()>("save_release", &json!({ "today": dates::today(), "release": release })).await?;
            shared.finish();
            let located = location.is_some() || corrects.is_some();
            shared.notice.set(if located { "Liberación guardada" } else { "Liberación guardada sin ubicación" });
            Ok(())
        });
    };
    let kinds: Vec<_> = lots.iter().map(|l| (l.id, l.sex)).collect();
    let kind = move || kinds.iter().find(|(id, _)| Some(*id) == lot.get()).map(|(_, sex)| sex_name(*sex));
    let options = lots
        .into_iter()
        .map(|l| {
            let left = number(usize::try_from(l.left).unwrap_or(0));
            let text = format!("{}, quedan {left}", l.code);
            view! { <option value=l.id.to_string() selected=move || lot.get() == Some(l.id)>{text}</option> }
        })
        .collect_view();
    let is = move |value| Signal::derive(move || made.get() == Some(value));
    let set = move |value| Callback::new(move |()| made.set(Some(value)));
    let reasons = move || {
        Skip::ALL
            .map(|reason| {
                let chosen = Signal::derive(move || skip.get() == Some(reason));
                view! { <Choice text=skip_name(reason) chosen choose=Callback::new(move |()| skip.set(Some(reason))) /> }
            })
            .collect_view()
    };
    view! {
        {reason.map(|text| view! { <p class="problem">{text}</p> })}
        <div class="choices" role="group" aria-label="Qué pasó">
            <Choice text="Liberé los mosquitos" chosen=is(true) choose=set(true) />
            <Choice text="No pude liberar" chosen=is(false) choose=set(false) />
        </div>
        <div class="stack" hidden=move || made.get() != Some(true)>
            {if has_lots {
                view! {
                    <div class="field">
                        <label for="quantity">"Cuántos"</label>
                        <input id="quantity" type="number" min="1" bind:value=quantity />
                        <span class="soft">{format!("Planeado: {}", mosquitoes(planned))}</span>
                    </div>
                    <div class="field">
                        <label for="lot">"Lote"</label>
                        <select id="lot" on:change=move |e| lot.set(event_target_value(&e).parse().ok())>
                            {options}
                        </select>
                        <span class="soft">{kind}</span>
                    </div>
                }
                    .into_any()
            } else {
                view! { <p>"Tu centro no tiene lotes de mosquitos abiertos. Avisa a tu supervisor."</p> }.into_any()
            }}
        </div>
        <Show when=move || made.get() == Some(false)>
            <div class="field">
                <h2 id="why">"¿Por qué?"</h2>
                <div class="choices" role="group" aria-labelledby="why">{reasons()}</div>
            </div>
        </Show>
        <footer>
            <Problem />
            <p role="status">{move || place.message()}</p>
            <button class="primary" disabled=move || outcome().is_none() || shared.busy.get() on:click=save>
                "Guardar liberación"
            </button>
            <button class="quiet" disabled=shared.busy on:click=move |_| shared.back()>"Volver"</button>
        </footer>
    }
}

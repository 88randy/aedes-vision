//! The ledger: everything that moved, day by day. Mistakes are undone here, never erased.

use aedes_domain::{
    inventory::{MAX_MOVEMENTS, Movement, MovementKind, Movements as Found},
    results::Reason,
};
use leptos::prelude::*;
use time::Duration;
use uuid::Uuid;

use super::{folio, kind_name, load, table::MovementTable, warehouses::WarehouseChoice};
use crate::words::{language, t};
use crate::{
    api, dates,
    feedback::tell,
    measures::number,
    parts::{CenterChoice, Form, Panel, Remote, Sending, Shape, TextField, matches, remote, work},
};

#[component]
pub fn Movements() -> impl IntoView {
    view! {
        <header class="title">
            <h1>{t!("Movimientos")}</h1>
            <div class="actions"><CenterChoice /></div>
        </header>
        <Ledger />
    }
}

/// What moved in the center, of every supply or of one.
#[component]
pub fn Ledger(
    #[prop(optional_no_strip)] supply: Option<Uuid>,
    #[prop(optional)] changed: Option<Callback<()>>,
) -> impl IntoView {
    let work = work();
    let today = dates::today();
    let from = RwSignal::new((today - Duration::days(6)).to_string());
    let to = RwSignal::new(today.to_string());
    let kind = RwSignal::new(None::<MovementKind>);
    let search = RwSignal::new(String::new());
    let undoing = RwSignal::new(None::<Uuid>);
    let stock = load();
    let warehouse = RwSignal::new(None::<Uuid>);
    Effect::new(move |_| {
        work.center();
        warehouse.set(None);
    });
    let left = move || if warehouse.get().is_some() { t!("Queda en el almacén") } else { t!("Queda en el centro") };
    let query = move || {
        let (first, last) = (dates::parse(&from.get())?, dates::parse(&to.get())?);
        let is_valid = first <= last && last - first <= Duration::days(366);
        let center = work.center().filter(|_| is_valid)?;
        let kind = kind.get().map(|k| format!("&kind={}", k.as_str())).unwrap_or_default();
        let supply = supply.map(|id| format!("&supply_id={id}")).unwrap_or_default();
        let place = warehouse.get().map(|id| format!("&warehouse_id={id}")).unwrap_or_default();
        Some(format!("?center_id={center}&from={first}&to={last}{kind}{supply}{place}"))
    };
    let found: Remote<Found> =
        remote(work.state, move || query().map(|query| format!("/api/inventory/movements{query}")));
    let quick = [(t!("Hoy"), 0), (t!("7 días"), 6), (t!("30 días"), 29), (t!("Un año"), 364)].map(|(text, days)| {
        let start = (today - Duration::days(days)).to_string();
        let is_on = {
            let start = start.clone();
            move || (from.get() == start && to.get() == today.to_string()).to_string()
        };
        view! {
            <button
                class="chip"
                aria-pressed=is_on
                on:click=move |_| {
                    from.set(start.clone());
                    to.set(today.to_string());
                }
            >
                {text}
            </button>
        }
    });
    let kinds = MovementKind::ALL.map(|kind| view! { <option value=kind.as_str()>{kind_name(kind)}</option> });
    view! {
        <div class="finders">
            <div class="chips" role="group" aria-label=t!("Periodo")>{quick}</div>
            {move || {
                query()
                    .map(|query| {
                        view! {
                            <a class="button" rel="external" download=t!("movimientos.csv") href=format!("/api/inventory/movements.csv{query}&language={}", language().as_str())>
                                {t!("Descargar para Excel")}
                            </a>
                        }
                    })
            }}
        </div>
        <div class="finders">
            <div class="field"><label for="from">{t!("Desde")}</label><input id="from" type="date" bind:value=from /></div>
            <div class="field"><label for="to">{t!("Hasta")}</label><input id="to" type="date" bind:value=to /></div>
            <div class="field">
                <label for="kind">{t!("Tipo")}</label>
                <select id="kind" on:change=move |e| kind.set(MovementKind::parse(&event_target_value(&e)))>
                    <option value="">{t!("Todos")}</option>
                    {kinds}
                </select>
            </div>
            <WarehouseChoice stock chosen=warehouse all=true />
            <div class="field">
                <label for="movement-search">{t!("Buscar")}</label>
                <input id="movement-search" type="search" placeholder=t!("Folio, insumo, lote o persona") bind:value=search />
            </div>
        </div>
        <Show when=move || query().is_none() && work.center().is_some()>
            <p class="message">{t!("Elige un periodo de hasta un año.")}</p>
        </Show>
        <Show when=move || query().is_some()>
            {found.show_after(Shape::Table, move |found| {
                let has_more = found.has_more;
                view! {
                    {has_more
                        .then(|| {
                            view! {
                                <p class="hint">
                                    {t!("Se muestran los {} más recientes. Elige menos días para ver el resto.", number(MAX_MOVEMENTS))}
                                </p>
                            }
                        })}
                    {move || {
                        let search = search.get();
                        let shown = found.movements.iter().filter(|m| finds(&search, m)).cloned().collect();
                        view! { <MovementTable movements=shown shelf=true place=left() undo=Callback::new(move |id| undoing.set(Some(id))) /> }
                    }}
                }
            })}
        </Show>
        {move || {
            undoing
                .get()
                .map(|id| {
                    view! {
                        <Undo id done=Callback::new(move |()| {
                            found.reload();
                            if let Some(changed) = changed {
                                changed.run(());
                            }
                        }) close=Callback::new(move |()| undoing.set(None)) />
                    }
                })
        }}
    }
}

fn finds(search: &str, movement: &Movement) -> bool {
    let people = [&movement.from, &movement.to].into_iter().flatten().filter_map(|h| h.person_name.as_deref());
    matches(search, &movement.lot_code, &movement.supply_name)
        || matches(search, &folio(movement.folio), "")
        || people.chain([movement.made_by.as_str()]).any(|name| matches(search, "", name))
}

#[component]
pub fn Undo(id: Uuid, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let reason = RwSignal::new(String::new());
    let submit = move || {
        let body = Reason { reason: reason.get_untracked() };
        let request = async move { api::post::<()>(&format!("/api/inventory/movements/{id}/reverse"), &body).await };
        sending.run(request, move |()| {
            done.run(());
            close.run(());
            tell(t!("Movimiento deshecho"));
        });
    };
    view! {
        <Panel title=t!("Deshacer movimiento") close>
            <Form sending action=t!("Deshacer movimiento") submit>
                <p>{t!("La cantidad regresa a donde estaba. El movimiento y su corrección se quedan en la lista.")}</p>
                <TextField label=t!("Motivo") value=reason />
            </Form>
        </Panel>
    }
}

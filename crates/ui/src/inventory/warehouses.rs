//! The places of a center where supplies are kept.

use aedes_domain::inventory::{NewWarehouse, Stock, Warehouse, WarehouseChange};
use leptos::prelude::*;
use uuid::Uuid;

use super::load;
use crate::words::t;
use crate::{
    api,
    feedback::tell,
    measures::count,
    parts::{CenterChoice, Check, Form, Panel, Remote, Sending, TextField, work},
};

pub fn active(stock: &Stock) -> Vec<Warehouse> {
    stock.warehouses.iter().filter(|w| w.is_active).cloned().collect()
}

/// Appears only when there is something to choose. Without `all` a choice is needed.
#[component]
pub fn WarehouseChoice(
    stock: Remote<Stock>,
    chosen: RwSignal<Option<Uuid>>,
    #[prop(default = t!("Almacén"))] label: &'static str,
    #[prop(optional)] all: bool,
) -> impl IntoView {
    let id = format!("warehouse-{}", Uuid::now_v7().simple());
    move || {
        let warehouses = active(&stock.value()?);
        (warehouses.len() > 1).then(|| {
            let options = warehouses
                .into_iter()
                .map(|w| {
                    let is_chosen = move || chosen.get() == Some(w.id);
                    view! { <option value=w.id.to_string() prop:selected=is_chosen>{w.name}</option> }
                })
                .collect_view();
            view! {
                <div class="field">
                    <label for=id.clone()>{label}</label>
                    <select id=id.clone() required=!all on:change=move |e| chosen.set(event_target_value(&e).parse().ok())>
                        <option value="" prop:selected=move || chosen.get().is_none()>{if all { t!("Todos") } else { t!("Elige") }}</option>
                        {options}
                    </select>
                </div>
            }
        })
    }
}

#[component]
pub fn Warehouses() -> impl IntoView {
    let stock = load();
    let open = RwSignal::new(None::<Option<Warehouse>>);
    let close = Callback::new(move |()| open.set(None));
    view! {
        <header class="title">
            <h1>{t!("Almacenes")}</h1>
            <div class="actions">
                <CenterChoice />
                <button class="primary" on:click=move |_| open.set(Some(None))>{t!("Agregar almacén")}</button>
            </div>
        </header>
        {stock.show(move |stock| {
            let rows = stock
                .warehouses
                .iter()
                .map(|warehouse| {
                    let edit = warehouse.clone();
                    let lots = stock.lots.iter().filter(|l| l.at(Some(warehouse.id)) > 0).count();
                    let inside = if lots == 0 { t!("Vacío").to_owned() } else { count(lots, t!("lote"), t!("lotes")) };
                    view! {
                        <li>
                            <button class="row" on:click=move |_| open.set(Some(Some(edit.clone())))>
                                <span>{warehouse.name.clone()}</span>
                                <span class="end">
                                    {(!warehouse.is_active).then(|| view! { <span class="badge">{t!("Cerrado")}</span> })}
                                    <span class="soft">{inside}</span>
                                </span>
                            </button>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="rows">{rows}</ul> }
        })}
        {move || open.get().map(|warehouse| view! { <Edit warehouse stock close /> })}
    }
}

#[component]
fn Edit(warehouse: Option<Warehouse>, stock: Remote<Stock>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let is_new = warehouse.is_none();
    let id = warehouse.as_ref().map(|w| w.id);
    let name = RwSignal::new(warehouse.as_ref().map(|w| w.name.clone()).unwrap_or_default());
    let active = RwSignal::new(warehouse.is_none_or(|w| w.is_active));
    let submit = move || {
        let Some(center_id) = work.center() else { return };
        let (name, is_active) = (name.get_untracked(), active.get_untracked());
        let request = async move {
            match id {
                None => {
                    let new = NewWarehouse { center_id, name };
                    api::post::<Warehouse>("/api/inventory/warehouses", &new).await.map(|_| ())
                }
                Some(id) => {
                    api::put(&format!("/api/inventory/warehouses/{id}"), &WarehouseChange { name, is_active }).await
                }
            }
        };
        sending.run(request, move |()| {
            stock.reload();
            close.run(());
            tell(if is_new { t!("Almacén agregado") } else { t!("Cambios guardados") });
        });
    };
    view! {
        <Panel title=if is_new { t!("Agregar almacén") } else { t!("Almacén") } close>
            <Form sending action=if is_new { t!("Agregar almacén") } else { t!("Guardar cambios") } submit>
                <TextField label=t!("Nombre") value=name />
                {(!is_new)
                    .then(|| view! { <Check label=t!("Abierto") checked=active change=Callback::new(move |v| active.set(v)) /> })}
            </Form>
        </Panel>
    }
}

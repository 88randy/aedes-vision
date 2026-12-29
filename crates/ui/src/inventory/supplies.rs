//! The list of what the organization uses.

use aedes_domain::inventory::{NewSupply, Supply, SupplyChange, Unit};
use leptos::prelude::*;

use super::unit_name;
use crate::words::t;
use crate::{
    api,
    feedback::tell,
    measures::number,
    parts::{Check, Form, Nothing, Panel, Remote, Sending, Shape, TextField, remote, work},
};

#[component]
pub fn Supplies() -> impl IntoView {
    let supplies: Remote<Vec<Supply>> = remote(work().state, || Some("/api/inventory/supplies".to_owned()));
    let open = RwSignal::new(None::<Option<Supply>>);
    let close = Callback::new(move |()| open.set(None));
    view! {
        <header class="title">
            <h1>{t!("Insumos")}</h1>
            <button class="primary" on:click=move |_| open.set(Some(None))>{t!("Agregar insumo")}</button>
        </header>
        {supplies.show_after(Shape::Table, move |supplies| {
            if supplies.is_empty() {
                return view! { <Nothing text=t!("Agrega lo que usa tu equipo: bolsas, papeletas, larvicida.") /> }.into_any();
            }
            let rows = supplies
                .into_iter()
                .map(|supply| {
                    let edit = supply.clone();
                    let minimum = supply
                        .min_stock
                        .map(|min| t!("Avisar con menos de {}", number(min as usize)))
                        .unwrap_or_else(|| t!("Sin aviso").to_owned());
                    view! {
                        <li>
                            <button class="row" on:click=move |_| open.set(Some(Some(edit.clone())))>
                                <span class="two">
                                    <strong>{supply.name}</strong>
                                    <span class="soft">{t!("Se cuenta en {}", unit_name(supply.unit, true))}</span>
                                </span>
                                <span class="end">
                                    {(!supply.is_active).then(|| view! { <span class="badge">{t!("Inactivo")}</span> })}
                                    {supply.expires.then(|| view! { <span class="badge">{t!("Caduca")}</span> })}
                                    <span class="soft">{minimum}</span>
                                </span>
                            </button>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="rows">{rows}</ul> }.into_any()
        })}
        {move || open.get().map(|supply| view! { <Edit supply supplies close /> })}
    }
}

#[component]
fn Edit(supply: Option<Supply>, supplies: Remote<Vec<Supply>>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let id = supply.as_ref().map(|s| s.id);
    let is_new = supply.is_none();
    let name = RwSignal::new(supply.as_ref().map(|s| s.name.clone()).unwrap_or_default());
    let minimum = RwSignal::new(supply.as_ref().and_then(|s| s.min_stock).map(|n| n.to_string()).unwrap_or_default());
    let unit = RwSignal::new(supply.as_ref().map_or(Unit::Piece, |s| s.unit));
    let expires = RwSignal::new(false);
    let active = RwSignal::new(supply.as_ref().is_none_or(|s| s.is_active));
    let submit = move || {
        let minimum = minimum.get_untracked();
        // What cannot be read is sent as zero, and the server explains it.
        let min_stock = (!minimum.trim().is_empty()).then(|| minimum.trim().parse().unwrap_or(0));
        let (name, unit, expires) = (name.get_untracked(), unit.get_untracked(), expires.get_untracked());
        let is_active = active.get_untracked();
        let request = async move {
            match id {
                None => {
                    let new = NewSupply { name, unit, min_stock, expires };
                    api::post::<Supply>("/api/inventory/supplies", &new).await.map(|_| ())
                }
                Some(id) => {
                    let change = SupplyChange { name, min_stock, is_active };
                    api::put(&format!("/api/inventory/supplies/{id}"), &change).await
                }
            }
        };
        sending.run(request, move |()| {
            supplies.reload();
            close.run(());
            tell(if is_new { t!("Insumo agregado") } else { t!("Cambios guardados") });
        });
    };
    let units = Unit::ALL
        .map(|u| view! { <option value=u.as_str() selected=u == unit.get_untracked()>{unit_name(u, true)}</option> });
    view! {
        <Panel title=if is_new { t!("Agregar insumo") } else { t!("Insumo") } close>
            <Form sending action=if is_new { t!("Agregar insumo") } else { t!("Guardar cambios") } submit>
                <TextField label=t!("Nombre") value=name />
                {is_new
                    .then(|| {
                        view! {
                            <div class="field">
                                <label for="unit">{t!("Se cuenta en")}</label>
                                <select
                                    id="unit"
                                    on:change=move |e| unit.set(Unit::parse(&event_target_value(&e)).unwrap_or(Unit::Piece))
                                >
                                    {units}
                                </select>
                            </div>
                        }
                    })}
                <TextField label=t!("Avisar con menos de (opcional)") value=minimum kind="number" optional=true />
                {if is_new {
                    view! { <Check label=t!("Tiene fecha de caducidad") checked=expires change=Callback::new(move |v| expires.set(v)) /> }
                } else {
                    view! { <Check label=t!("Activo") checked=active change=Callback::new(move |v| active.set(v)) /> }
                }}
            </Form>
        </Panel>
    }
}

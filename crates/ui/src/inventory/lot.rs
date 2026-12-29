//! What opens when someone scans a box.

use aedes_domain::inventory::{Action, Expiry, Holder, Item, LotDetail, Operation, Saved, expiry};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use uuid::Uuid;

use super::{
    Expires, amount, load, lot_name, moves::Undo, read_number, table::MovementTable, unit_name,
    warehouses::WarehouseChoice,
};
use crate::parts::Nothing;
use crate::trail::name_page;
use crate::words::t;
use crate::{
    api,
    feedback::tell,
    parts::{CenterChoice, Form, Panel, Remote, Sending, Shape, TextField, remote, work},
    qr::Qr,
};

#[component]
pub fn LotPage() -> impl IntoView {
    let work = work();
    let params = use_params_map();
    let detail: Remote<LotDetail> = remote(work.state, move || {
        let code = params.with(|p| p.get("code"))?;
        Some(format!("/api/inventory/lots/{}", String::from(js_sys::encode_uri_component(&code))))
    });
    let adding = RwSignal::new(None::<LotDetail>);
    let undoing = RwSignal::new(None::<Uuid>);
    let reload = Callback::new(move |()| detail.reload());
    view! {
        {detail
            .show_after(Shape::Text, move |detail| {
                let LotDetail { lot, today, held, movements } = detail.clone();
                let unit = lot.unit;
                let code = lot.code.clone();
                name_page(code.clone());
                let expired = expiry(lot.expires_on, today) == Expiry::Expired;
                let shelves: Vec<_> =
                    held.iter().filter(|h| h.holder.person_name.is_none()).map(|h| h.center_id).collect();
                let actions = {
                    let code = code.clone();
                    move || {
                        let here = work.center().is_some_and(|center| shelves.contains(&center));
                        let link = |what: &str, text: &'static str| {
                            let href = format!("/existencias/registrar/{what}?lote={code}");
                            view! { <a class="button" href=href>{text}</a> }
                        };
                        let detail = detail.clone();
                        view! {
                            {(here && !expired)
                                .then(|| view! { {link("entrega", t!("Entregar"))} {link("traslado", t!("Trasladar"))} {link("uso", t!("Registrar uso"))} })}
                            {here.then(|| view! { {link("perdida", t!("Registrar pérdida"))} {link("conteo", t!("Corregir con conteo"))} })}
                            {(!expired)
                                .then(|| view! { <button class="button" on:click=move |_| adding.set(Some(detail.clone()))>{t!("Agregar más")}</button> })}
                        }
                    }
                };
                let places = held
                    .into_iter()
                    .map(|place| {
                        let (name, detail) = match place.holder {
                            Holder { person_name: Some(person), center_name, .. } => {
                                (person, t!("Lo lleva, de {center_name}"))
                            }
                            Holder { warehouse_name: Some(warehouse), center_name, .. } => (warehouse, center_name),
                            Holder { center_name, .. } => (center_name, t!("En el centro").to_owned()),
                        };
                        view! {
                            <li class="row">
                                <span class="two"><strong>{name}</strong><span class="soft">{detail}</span></span>
                                <strong class="end">{amount(place.quantity, unit)}</strong>
                            </li>
                        }
                    })
                    .collect::<Vec<_>>();
                view! {
                    <header class="lot">
                        <div class="qr"><Qr text=code.clone() label=t!("Código {code}") /></div>
                        <div>
                            <h1><a href=format!("/existencias/insumo/{}", lot.supply_id)>{lot.supply_name.clone()}</a></h1>
                            <p><strong class="code">{code.clone()}</strong>" "<span class="soft">{lot_name(&lot)}</span></p>
                            <p><Expires on=lot.expires_on today /></p>
                            <a href=format!("/codigos?lote={code}")>{t!("Imprimir códigos")}</a>
                        </div>
                    </header>
                    <div class="filters lot-actions"><CenterChoice />{actions}</div>
                    <h2>{t!("Dónde está")}</h2>
                    {if places.is_empty() {
                        view! { <Nothing text=t!("Ya no queda nada de este lote.") /> }.into_any()
                    } else {
                        view! { <ul class="rows">{places}</ul> }.into_any()
                    }}
                    <h2>{t!("Qué ha pasado")}</h2>
                    <MovementTable movements shelf=false undo=Callback::new(move |id| undoing.set(Some(id))) />
                }
            })}
        {move || {
            adding.get().map(|detail| view! { <AddMore detail done=reload close=Callback::new(move |()| adding.set(None)) /> })
        }}
        {move || {
            undoing.get().map(|id| view! { <Undo id done=reload close=Callback::new(move |()| undoing.set(None)) /> })
        }}
    }
}

#[component]
fn AddMore(detail: LotDetail, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let quantity = RwSignal::new(String::new());
    let stock = load();
    let warehouse = RwSignal::new(None::<Uuid>);
    let (id, lot_id) = (Uuid::now_v7(), detail.lot.id);
    let submit = move || {
        let Some(center_id) = work.center() else { return };
        let items = vec![Item { lot_id, quantity: read_number(quantity) }];
        let body = Operation { id, center_id, warehouse_id: warehouse.get_untracked(), action: Action::Add, items };
        sending.run(async move { api::post::<Saved>("/api/inventory/operations", &body).await }, move |_| {
            done.run(());
            close.run(());
            tell(t!("Entrada registrada"));
        });
    };
    let center = move || {
        work.active_centers().into_iter().find(|c| Some(c.id) == work.center()).map(|c| c.name).unwrap_or_default()
    };
    view! {
        <Panel title=t!("Agregar más de este lote") close>
            <Form sending action=t!("Registrar entrada") submit>
                <p>{move || t!("Llegaron más cajas del mismo lote a {}. Si la caducidad es otra, registra una entrada nueva.", center())}</p>
                <TextField label=t!("Cantidad") value=quantity kind="number" />
                <p class="hint">{t!("En {}.", unit_name(detail.lot.unit, true))}</p>
                <WarehouseChoice stock chosen=warehouse label=t!("¿Dónde se guarda?") />
            </Form>
        </Panel>
    }
}

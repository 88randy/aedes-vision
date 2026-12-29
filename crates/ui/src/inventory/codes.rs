//! QR codes to print and stick on the boxes.

use std::collections::HashMap;

use aedes_domain::inventory::StockLot;
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use uuid::Uuid;

use super::{Expires, load, lot_name};
use crate::parts::Nothing;
use crate::words::t;
use crate::{
    dates,
    labels::{Label, Sheet},
    measures::count,
    parts::{CenterChoice, matches},
};

/// Labels in one sheet.
const MOST: usize = 500;

#[component]
pub fn QrCodes() -> impl IntoView {
    let stock = load();
    let copies = RwSignal::new(HashMap::<Uuid, usize>::new());
    let search = RwSignal::new(String::new());
    let first = StoredValue::new(use_query_map().with_untracked(|q| q.get("lote")));
    Effect::new(move |_| {
        let Some(stock) = stock.value() else { return };
        if let Some(code) = first.try_update_value(Option::take).flatten()
            && let Some(found) = stock.lots.iter().find(|l| l.lot.code == code)
        {
            copies.update(|copies| {
                copies.insert(found.lot.id, 1);
            });
            search.set(code);
        }
    });
    view! {
        <header class="title no-print">
            <h1>{t!("Códigos QR")}</h1>
            <div class="actions"><CenterChoice /></div>
        </header>
        {stock
            .show(move |stock| {
                if stock.lots.is_empty() {
                    return view! { <Nothing text=t!("Registra una entrada en Existencias y aquí podrás imprimir su código.") /> }
                        .into_any();
                }
                let today = stock.today;
                let lots = StoredValue::new(stock.lots);
                let one_each = move |_| {
                    copies.set(lots.with_value(|lots| lots.iter().map(|l| (l.lot.id, 1)).collect()));
                };
                let rows = move || {
                    let search = search.get();
                    lots.get_value()
                        .into_iter()
                        .filter(|l| matches(&search, &l.lot.code, &l.lot.supply_name))
                        .map(|l| view! { <Copies lot=l today copies /> })
                        .collect_view()
                };
                let sheet = move || {
                    let copies = copies.get();
                    let labels: Vec<_> = lots
                        .get_value()
                        .into_iter()
                        .flat_map(|StockLot { lot, .. }| {
                            let label = Label {
                                code: lot.code.clone(),
                                name: lot.supply_name.clone(),
                                detail: lot.expires_on.map(|d| t!("Vence {}", dates::full(d))).unwrap_or_default(),
                            };
                            std::iter::repeat_n(label, copies.get(&lot.id).copied().unwrap_or(0))
                        })
                        .take(MOST)
                        .collect();
                    let total = labels.len();
                    view! {
                        <h2 class="no-print" aria-live="polite">
                            {if total == 0 { t!("Elige cuántos códigos necesitas").to_owned() } else { t!("Hoja con {}", count(total, t!("código"), t!("códigos"))) }}
                        </h2>
                        <Sheet labels />
                    }
                };
                view! {
                    <div class="stack">
                        <div class="finders no-print">
                            <div class="field">
                                <label for="code-search">{t!("Buscar")}</label>
                                <input id="code-search" type="search" placeholder=t!("Insumo o lote") bind:value=search />
                            </div>
                            <button class="secondary" on:click=one_each>{t!("Uno de cada lote")}</button>
                            <button class="quiet" on:click=move |_| copies.set(HashMap::new())>{t!("Quitar todos")}</button>
                        </div>
                        <ul class="rows no-print">{rows}</ul>
                        {sheet}
                    </div>
                }
                    .into_any()
            })}
    }
}

#[component]
fn Copies(lot: StockLot, today: time::Date, copies: RwSignal<HashMap<Uuid, usize>>) -> impl IntoView {
    let StockLot { lot, .. } = lot;
    let id = lot.id;
    let change = move |event| {
        let wanted = event_target_value(&event).trim().parse::<usize>().unwrap_or(0).min(MOST);
        copies.update(|copies| {
            copies.insert(id, wanted);
        });
    };
    view! {
        <li class="row">
            <span class="two">
                <strong>{lot.supply_name.clone()}</strong>
                <span class="soft"><span class="code">{lot.code.clone()}</span>" "{lot_name(&lot)}</span>
            </span>
            <span class="end">
                <Expires on=lot.expires_on today />
                <input
                    type="number"
                    min="0"
                    max=MOST.to_string()
                    aria-label=t!("Códigos de {} {}", lot.supply_name, lot.code)
                    prop:value=move || copies.with(|copies| copies.get(&id).copied().unwrap_or(0).to_string())
                    on:change=change
                />
                <span class="unit">{t!("códigos")}</span>
            </span>
        </li>
    }
}

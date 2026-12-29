//! One supply in one center: what there is, in which lots, and its ledger.

use crate::measures::number;
use crate::parts::Nothing;
use crate::trail::name_page;
use crate::words::t;
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use uuid::Uuid;

use super::{
    load,
    moves::Ledger,
    stock::{LotTable, Shelf, States},
    unit_name,
};
use crate::parts::{CenterChoice, Shape};

#[component]
pub fn SupplyPage() -> impl IntoView {
    let stock = load();
    let params = use_params_map();
    let id = Memo::new(move |_| params.with(|p| p.get("id")).and_then(|id| id.parse::<Uuid>().ok()));
    view! {
        {stock
            .show_after(Shape::Figures, move |stock| {
                let Some(shelf) = Shelf::read(&stock, None).into_iter().find(|s| Some(s.supply.id) == id.get()) else {
                    return view! { <p class="message">{t!("No encontramos ese insumo.")}</p> }.into_any();
                };
                let unit = shelf.supply.unit;
                name_page(shelf.supply.name.clone());
                let tile = |text: &'static str, value: Option<i64>| {
                    view! {
                        <div class="tile">
                            <strong>{value.map_or("-".to_owned(), |n| number(usize::try_from(n).unwrap_or(0)))}</strong>
                            <span>{text}</span>
                        </div>
                    }
                };
                view! {
                    <header class="title">
                        <div>
                            <h1>{shelf.supply.name.clone()}</h1>
                            <p class="filters"><span class="soft">{t!("Se cuenta en {}", unit_name(unit, true))}</span><States shelf=shelf.clone() today=stock.today /></p>
                        </div>
                        <div class="actions"><CenterChoice /></div>
                    </header>
                    <div class="tiles">
                        {tile(t!("En el centro"), Some(shelf.usable))} {tile(t!("Con personal"), Some(shelf.carried))}
                        {tile(t!("Vencido, sin tirar"), Some(shelf.expired(stock.today)))}
                        {tile(t!("Mínimo"), shelf.supply.min_stock.map(i64::from))}
                    </div>
                    <h2>{t!("Lotes con existencia")}</h2>
                    {if shelf.lots.is_empty() {
                        view! { <Nothing text=t!("No queda ningún lote en este centro.") /> }.into_any()
                    } else {
                        view! { <LotTable lots=shelf.lots today=stock.today /> }.into_any()
                    }}
                }
                    .into_any()
            })}
        <h2>{t!("Kárdex")}</h2>
        {move || id.get().map(|id| view! { <Ledger supply=Some(id) changed=Callback::new(move |()| stock.reload()) /> })}
    }
}

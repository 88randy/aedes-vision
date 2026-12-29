//! What the center has, and what needs attention first.

use aedes_domain::inventory::{Expiry, Lot, NewEntry, Stock, StockLot, Supply, expiry, is_low, usable};
use leptos::prelude::*;
use leptos_router::{components::A, hooks::use_navigate};
use time::Date;
use uuid::Uuid;

use super::{
    Expires, amount, load, read_number,
    table::{Heading, Key, Sort, Sorted, in_order},
    unit_name,
    warehouses::WarehouseChoice,
};
use crate::words::t;
use crate::{
    api, dates,
    measures::number,
    parts::{CenterChoice, Form, Panel, Remote, Sending, Shape, TextField, matches, work},
    qr::Qr,
    scan::Scan,
};

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Low,
    Soon,
    Expired,
}

/// One supply with its lots in this center.
#[derive(Clone)]
pub struct Shelf {
    pub supply: Supply,
    pub lots: Vec<StockLot>,
    pub usable: i64,
    pub carried: i64,
    /// Compares the whole center, also when one warehouse is on screen.
    pub is_low: bool,
}

impl Shelf {
    /// Of the center, or only of one of its warehouses.
    pub fn read(stock: &Stock, warehouse: Option<Uuid>) -> Vec<Self> {
        let shelves = stock.supplies.iter().map(|supply| {
            let lots: Vec<_> = stock.lots.iter().filter(|l| l.lot.supply_id == supply.id).cloned().collect();
            let is_low = is_low(supply, usable(&lots, stock.today));
            // People carry goods of the center, not of a warehouse.
            let carried = lots.iter().map(|l| l.carried).sum();
            let lots: Vec<_> = match warehouse {
                None => lots,
                Some(_) => lots
                    .into_iter()
                    .map(|lot| StockLot { here: lot.at(warehouse), ..lot })
                    .filter(|lot| lot.here > 0)
                    .collect(),
            };
            let usable = usable(&lots, stock.today);
            Self { supply: supply.clone(), lots, usable, carried, is_low }
        });
        // Supplies no longer in use matter only while something is left.
        shelves.filter(|s| s.supply.is_active || !s.lots.is_empty()).collect()
    }

    fn has(&self, wanted: Expiry, today: Date) -> bool {
        self.lots.iter().any(|l| expiry(l.lot.expires_on, today) == wanted)
    }

    /// Only waits to be thrown away.
    pub fn expired(&self, today: Date) -> i64 {
        self.lots.iter().filter(|l| expiry(l.lot.expires_on, today) == Expiry::Expired).map(|l| l.here).sum()
    }

    fn passes(&self, filter: Filter, stock: &Stock) -> bool {
        match filter {
            Filter::All => true,
            Filter::Low => self.is_low,
            Filter::Soon => self.has(Expiry::Soon, stock.today),
            Filter::Expired => self.has(Expiry::Expired, stock.today),
        }
    }
}

#[component]
pub fn StockPage() -> impl IntoView {
    let work = work();
    let stock = load();
    let source = stock;
    let entering = RwSignal::new(false);
    let filter = RwSignal::new(Filter::All);
    let search = RwSignal::new(String::new());
    let by_lot = RwSignal::new(false);
    let warehouse = RwSignal::new(None::<Uuid>);
    // The warehouses of another center are other ones.
    Effect::new(move |_| {
        work.center();
        warehouse.set(None);
    });
    let typed = RwSignal::new(String::new());
    let navigate = use_navigate();
    let found = Callback::new(move |code: String| {
        navigate(&format!("/existencias/{}", String::from(js_sys::encode_uri_component(&code))), Default::default());
    });
    let close = Callback::new(move |()| entering.set(false));
    view! {
        <header class="title">
            <h1>{t!("Existencias")}</h1>
            <div class="actions">
                <CenterChoice />
                <A href="/existencias/registrar/salida" attr:class="button">{t!("Registrar salida")}</A>
                <button class="primary" on:click=move |_| entering.set(true)>{t!("Registrar entrada")}</button>
            </div>
        </header>
        {move || {
            (work.centers.value().is_some() && work.center().is_none())
                .then(|| view! { <p>{t!("Primero agrega un centro en Organización.")}</p> })
        }}
        {stock.show_after(Shape::Figures, move |stock| {
            let shelves = Shelf::read(&stock, warehouse.get());
            let place = if warehouse.get().is_some() { t!("En el almacén") } else { t!("En el centro") };
            if shelves.is_empty() {
                return view! {
                    <section class="empty">
                        <h2>{t!("Empieza con tu lista de insumos")}</h2>
                        <p>{t!("Agrega lo que usa el centro: bolsas, papeletas, larvicida. Después registra lo que llegó y cada lote tendrá su código QR.")}</p>
                        <A href="/insumos" attr:class="primary">{t!("Agregar insumos")}</A>
                    </section>
                }
                .into_any();
            }
            let tally = |wanted| shelves.iter().filter(|s| s.passes(wanted, &stock)).count();
            let tiles = [
                (Filter::All, t!("Insumos"), tally(Filter::All)),
                (Filter::Low, t!("Con poca existencia"), tally(Filter::Low)),
                (Filter::Soon, t!("Por vencer"), tally(Filter::Soon)),
                (Filter::Expired, t!("Vencidos"), tally(Filter::Expired)),
            ]
                .map(|(value, text, total)| {
                    let tone = match value {
                        Filter::Low | Filter::Soon if total > 0 => "tile warn",
                        Filter::Expired if total > 0 => "tile bad",
                        _ => "tile",
                    };
                    view! {
                        <button
                            class=tone
                            aria-pressed=move || (filter.get() == value).to_string()
                            on:click=move |_| filter.set(value)
                        >
                            <strong>{number(total)}</strong>
                            <span>{text}</span>
                        </button>
                    }
                });
            let list = move || {
                let search = search.get();
                let shown = shelves.iter().filter(|s| s.passes(filter.get(), &stock));
                if by_lot.get() {
                    let lots: Vec<_> = shown
                        .flat_map(|s| s.lots.iter())
                        .filter(|l| match filter.get() {
                            Filter::Soon => expiry(l.lot.expires_on, stock.today) == Expiry::Soon,
                            Filter::Expired => expiry(l.lot.expires_on, stock.today) == Expiry::Expired,
                            Filter::All | Filter::Low => true,
                        })
                        .filter(|l| {
                            matches(&search, &l.lot.code, &l.lot.supply_name)
                                || matches(&search, l.lot.maker_code.as_deref().unwrap_or_default(), "")
                        })
                        .cloned()
                        .collect();
                    if !lots.is_empty() {
                        return view! { <LotTable lots today=stock.today named=true place /> }.into_any();
                    }
                } else {
                    let shelves: Vec<_> = shown
                        .filter(|s| {
                            matches(&search, "", &s.supply.name) || s.lots.iter().any(|l| matches(&search, &l.lot.code, ""))
                        })
                        .cloned()
                        .collect();
                    if !shelves.is_empty() {
                        return view! { <SupplyTable shelves today=stock.today place /> }.into_any();
                    }
                }
                view! { <p class="soft">{t!("Nada con este filtro.")}</p> }.into_any()
            };
            view! {
                <div class="tiles" role="group" aria-label=t!("Mostrar")>{tiles}</div>
                <div class="finders">
                    <Scan label=t!("Escanea un código QR") action=t!("Abrir") value=typed found message="" focus=true />
                    <div class="field">
                        <label for="supply-search">{t!("Buscar")}</label>
                        <input id="supply-search" type="search" placeholder=t!("Insumo o lote") bind:value=search />
                    </div>
                    <WarehouseChoice stock=source chosen=warehouse all=true />
                    <div class="chips" role="group" aria-label=t!("Ver por")>
                        <button class="chip" aria-pressed=move || (!by_lot.get()).to_string() on:click=move |_| by_lot.set(false)>
                            {t!("Por insumo")}
                        </button>
                        <button class="chip" aria-pressed=move || by_lot.get().to_string() on:click=move |_| by_lot.set(true)>
                            {t!("Por lote")}
                        </button>
                    </div>
                </div>
                {list}
            }
                .into_any()
        })}
        <Show when=move || entering.get()>
            <Entry stock saved=Callback::new(move |()| stock.reload()) close />
        </Show>
    }
}

/// Everything that needs attention in one supply. Most have nothing to say.
#[component]
pub fn States(shelf: Shelf, today: Date) -> impl IntoView {
    let expired = shelf.has(Expiry::Expired, today);
    let soon = shelf.has(Expiry::Soon, today);
    view! {
        {expired.then(|| view! { <span class="badge bad">{t!("Vencido")}</span> })}
        {shelf.is_low.then(|| view! { <span class="badge warn">{t!("Poca existencia")}</span> })}
        {soon.then(|| view! { <span class="badge warn">{t!("Por vencer")}</span> })}
        {(!shelf.supply.is_active).then(|| view! { <span class="badge">{t!("Inactivo")}</span> })}
    }
}

fn figure(value: i64) -> String {
    number(usize::try_from(value).unwrap_or(0))
}

/// Dates that are missing go last.
fn date_key(date: Option<Date>) -> Key {
    Key::Number(date.map_or(i64::MAX, |d| d.to_julian_day().into()))
}

#[component]
fn SupplyTable(shelves: Vec<Shelf>, today: Date, place: &'static str) -> impl IntoView {
    let sort: Sort = RwSignal::new((0, false));
    let rows = move || {
        let rows = shelves
            .iter()
            .map(|shelf| {
                let next = shelf.lots.iter().filter_map(|l| l.lot.expires_on).min();
                let supply = &shelf.supply;
                let row = view! {
                    <tr>
                        <td><a class="open" href=format!("/existencias/insumo/{}", supply.id)>{supply.name.clone()}</a></td>
                        <td data-label=place class="figures"><strong>{amount(shelf.usable, supply.unit)}</strong></td>
                        <td data-label=t!("Con personal") class="figures">{figure(shelf.carried)}</td>
                        <td data-label=t!("Próxima caducidad")>{next.map_or("-".to_owned(), dates::full)}</td>
                        <td data-label=t!("Estado")><span class="states"><States shelf=shelf.clone() today /></span></td>
                    </tr>
                };
                let name = Key::Text(supply.name.to_lowercase());
                Sorted { keys: vec![name, Key::Number(shelf.usable), Key::Number(shelf.carried), date_key(next)], row }
            })
            .collect();
        in_order(rows, sort.get())
    };
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <Heading sort column=0 text=t!("Insumo") />
                        <Heading sort column=1 text=place figure=true />
                        <Heading sort column=2 text=t!("Con personal") figure=true />
                        <Heading sort column=3 text=t!("Próxima caducidad") />
                        <th scope="col">{t!("Estado")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// With `named`, each lot says which supply it is.
#[component]
pub fn LotTable(
    lots: Vec<StockLot>,
    today: Date,
    #[prop(optional)] named: bool,
    #[prop(default = t!("En el centro"))] place: &'static str,
) -> impl IntoView {
    // What expires first goes out first.
    let sort: Sort = RwSignal::new((1, false));
    let rows = move || {
        let rows = lots
            .iter()
            .map(|StockLot { lot, here, carried, .. }| {
                let row = view! {
                    <tr>
                        <td><a class="open code" href=format!("/existencias/{}", lot.code)>{lot.code.clone()}</a></td>
                        {named.then(|| view! { <td data-label=t!("Insumo")>{lot.supply_name.clone()}</td> })}
                        <td data-label=t!("Caducidad")>
                            {match lot.expires_on {
                                Some(_) => view! { <Expires on=lot.expires_on today /> }.into_any(),
                                None => t!("No caduca").into_any(),
                            }}
                        </td>
                        <td data-label=place class="figures"><strong>{amount(*here, lot.unit)}</strong></td>
                        <td data-label=t!("Con personal") class="figures">{figure(*carried)}</td>
                    </tr>
                };
                let supply = Key::Text(lot.supply_name.to_lowercase());
                let code = Key::Text(lot.code.clone());
                Sorted {
                    keys: vec![code, date_key(lot.expires_on), Key::Number(*here), Key::Number(*carried), supply],
                    row,
                }
            })
            .collect();
        in_order(rows, sort.get())
    };
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <Heading sort column=0 text=t!("Lote") />
                        {named.then(|| view! { <Heading sort column=4 text=t!("Insumo") /> })}
                        <Heading sort column=1 text=t!("Caducidad") />
                        <Heading sort column=2 text=place figure=true />
                        <Heading sort column=3 text=t!("Con personal") figure=true />
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// Something arrived. It gets its own code, ready to print.
#[component]
fn Entry(stock: Remote<Stock>, saved: Callback<()>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let supplies = untrack(|| stock.value()).map(|s| s.supplies).unwrap_or_default();
    let warehouse = RwSignal::new(None::<Uuid>);
    let supplies: Vec<_> = supplies.into_iter().filter(|s| s.is_active).collect();
    let id = StoredValue::new(Uuid::now_v7());
    let chosen = RwSignal::new(supplies.first().map(|s| s.id));
    let quantity = RwSignal::new(String::new());
    let maker = RwSignal::new(String::new());
    let expires_on = RwSignal::new(String::new());
    let created = RwSignal::new(None::<(Lot, i32)>);
    let list = StoredValue::new(supplies);
    let current = move || list.with_value(|list| list.iter().find(|s| Some(s.id) == chosen.get()).cloned());
    let submit = move || {
        let (Some(center_id), Some(supply)) = (work.center(), untrack(current)) else { return };
        let body = NewEntry {
            id: id.get_value(),
            center_id,
            warehouse_id: warehouse.get_untracked(),
            supply_id: supply.id,
            quantity: read_number(quantity),
            maker_code: Some(maker.get_untracked()),
            expires_on: dates::parse(&expires_on.get_untracked()).filter(|_| supply.expires),
        };
        let arrived = body.quantity;
        sending.run(async move { api::post::<Lot>("/api/inventory/entries", &body).await }, move |lot| {
            saved.run(());
            created.set(Some((lot, arrived)));
        });
    };
    let again = move |_| {
        id.set_value(Uuid::now_v7());
        for field in [quantity, maker, expires_on] {
            field.set(String::new());
        }
        created.set(None);
    };
    view! {
        <Panel title=t!("Registrar entrada") close>
            {move || {
                if let Some((lot, arrived)) = created.get() {
                    return view! {
                        <div class="stack made" role="status">
                            <div class="qr"><Qr text=lot.code.clone() label=t!("Código {}", lot.code) /></div>
                            <h3 class="code">{lot.code.clone()}</h3>
                            <p>{t!("Entraron {} de {}. Pega este código en las cajas.", amount(arrived.into(), lot.unit), lot.supply_name)}</p>
                            <a class="primary" href=format!("/codigos?lote={}", lot.code)>{t!("Imprimir códigos")}</a>
                            <button class="secondary" on:click=again>{t!("Registrar otra entrada")}</button>
                        </div>
                    }
                    .into_any();
                }
                let options = list
                    .get_value()
                    .into_iter()
                    .map(|s| view! { <option value=s.id.to_string() selected=Some(s.id) == chosen.get_untracked()>{s.name}</option> })
                    .collect_view();
                view! {
                    <Form sending action=t!("Registrar entrada") submit>
                        <div class="field">
                            <label for="entry-supply">{t!("Insumo")}</label>
                            <select id="entry-supply" required on:change=move |e| chosen.set(event_target_value(&e).parse().ok())>
                                {options}
                            </select>
                        </div>
                        <TextField label=t!("Cantidad") value=quantity kind="number" />
                        <p class="hint">{move || current().map(|s| t!("En {}.", unit_name(s.unit, true)))}</p>
                        <Show when=move || current().is_some_and(|s| s.expires)>
                            <TextField label=t!("Fecha de caducidad") value=expires_on kind="date" />
                        </Show>
                        <WarehouseChoice stock chosen=warehouse label=t!("¿Dónde se guarda?") />
                        <TextField label=t!("Lote del fabricante (opcional)") value=maker optional=true />
                    </Form>
                }
                    .into_any()
            }}
        </Panel>
    }
}

//! One screen for everything that leaves a shelf: say what happens, scan the boxes, confirm.

use aedes_domain::{
    inventory::{Action, Expiry, Item, Operation, Saved, Stock, StockLot, expiry},
    points::FieldPerson,
};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};
use uuid::Uuid;

use super::{
    Expires, amount, load, unit_name,
    warehouses::{WarehouseChoice, active},
};
use crate::parts::Nothing;
use crate::trail::name_page;
use crate::words::t;
use crate::{
    api,
    feedback::tell,
    measures::count,
    parts::{CenterChoice, Form, Remote, Sending, TextField, remote, work},
    scan::Scan,
};

#[derive(Clone, Copy, PartialEq)]
enum What {
    HandOut,
    Transfer,
    Use,
    Lose,
    Count,
}

fn uses() -> [(What, &'static str, &'static str, &'static str); 5] {
    [
        (What::HandOut, "entrega", t!("Entregar a una persona"), t!("Entregar")),
        (What::Transfer, "traslado", t!("Trasladar a otro almacén o centro"), t!("Trasladar")),
        (What::Use, "uso", t!("Usar en el centro"), t!("Registrar uso")),
        (What::Lose, "perdida", t!("Pérdida o caducado"), t!("Registrar pérdida")),
        (What::Count, "conteo", t!("Corregir con un conteo"), t!("Guardar conteo")),
    ]
}

#[derive(Clone, Copy, PartialEq)]
struct Line {
    lot: Uuid,
    quantity: RwSignal<String>,
}

#[component]
pub fn Move() -> impl IntoView {
    let work = work();
    let full = load();
    let warehouse = RwSignal::new(None::<Uuid>);
    // What the chosen warehouse has. Nothing until one is chosen.
    let stock = move || {
        let mut stock = full.value()?;
        let open = active(&stock);
        let here = if open.len() > 1 { Some(warehouse.get()?) } else { None };
        for lot in &mut stock.lots {
            lot.here = lot.at(here);
        }
        Some(stock)
    };
    let params = use_params_map();
    let asked = params.with_untracked(|p| p.get("what")).unwrap_or_default();
    let what =
        RwSignal::new(uses().iter().find(|(_, slug, _, _)| *slug == asked).map_or(What::HandOut, |(what, ..)| *what));
    let lines = RwSignal::new(Vec::<Line>::new());
    let typed = RwSignal::new(String::new());
    let message = RwSignal::new("");
    // Kept until it is saved, so trying again never moves the goods twice.
    let operation = StoredValue::new(Uuid::now_v7());
    let target = RwSignal::new(None::<Uuid>);
    let shelf = RwSignal::new(None::<Uuid>);
    let reason = RwSignal::new(String::new());
    let sending = Sending::new(work.state);
    let people: Remote<Vec<FieldPerson>> =
        remote(work.state, move || work.center().map(|id| format!("/api/centers/{id}/field-people")));

    // The lots of another center are other lots.
    Effect::new(move |previous: Option<Option<Uuid>>| {
        let center = work.center();
        if previous.is_some_and(|previous| previous.is_some() && previous != center) {
            lines.set(Vec::new());
            target.set(None);
            warehouse.set(None);
        }
        center
    });
    // And so are the ones of another warehouse.
    Effect::new(move |previous: Option<Option<Uuid>>| {
        let chosen = warehouse.get();
        if previous.is_some_and(|previous| previous.is_some() && previous != chosen) {
            lines.set(Vec::new());
            // The person who receives is still the same. The place could be the warehouse just chosen.
            if what.get_untracked() == What::Transfer {
                target.set(None);
            }
        }
        chosen
    });

    let add = move |lot: &StockLot, today| {
        let expired = expiry(lot.lot.expires_on, today) == Expiry::Expired;
        if expired && !matches!(what.get_untracked(), What::Lose | What::Count) {
            message.set(t!("Este lote ya venció. Solo se puede registrar como pérdida."));
            return;
        }
        message.set("");
        let known = lines.with_untracked(|lines| lines.iter().find(|l| l.lot == lot.lot.id).copied());
        match known {
            // Each scan of the same code is one more.
            Some(line) if what.get_untracked() != What::Count => {
                line.quantity.update(|q| *q = (q.trim().parse::<i32>().unwrap_or(0) + 1).to_string());
            }
            Some(_) => {}
            None => {
                let start = if what.get_untracked() == What::Count { String::new() } else { "1".to_owned() };
                lines.update(|lines| lines.push(Line { lot: lot.lot.id, quantity: RwSignal::new(start) }));
            }
        }
    };
    let find = move |code: &str| {
        let Some(stock) = untrack(stock) else {
            message.set(t!("Primero elige de qué almacén sale."));
            return;
        };
        match stock.lots.iter().find(|l| l.lot.code.eq_ignore_ascii_case(code) && l.here > 0) {
            Some(lot) => add(lot, stock.today),
            None => message.set(t!("Ese código no tiene existencias aquí.")),
        }
    };
    let found = Callback::new(move |code: String| {
        find(&code);
        typed.set(String::new());
    });
    // Arriving from the page of a lot, it is already on the list.
    let first = StoredValue::new(use_query_map().with_untracked(|q| q.get("lote")));
    Effect::new(move |_| {
        if stock().is_some()
            && let Some(code) = first.try_update_value(Option::take).flatten()
        {
            find(&code);
        }
    });

    let navigate = use_navigate();
    let submit = move || {
        let Some(center_id) = work.center() else { return };
        let action = match (what.get_untracked(), target.get_untracked()) {
            (What::HandOut, Some(person_id)) => Action::HandOut { person_id },
            (What::Transfer, Some(to_center_id)) => {
                Action::Transfer { to_center_id, to_warehouse_id: shelf.get_untracked() }
            }
            (What::HandOut | What::Transfer, None) => return,
            (What::Use, _) => Action::Use,
            (What::Lose, _) => Action::Lose { reason: reason.get_untracked() },
            (What::Count, _) => Action::Count { reason: reason.get_untracked() },
        };
        let items = lines
            .get_untracked()
            .into_iter()
            .map(|line| Item { lot_id: line.lot, quantity: line.quantity.get_untracked().trim().parse().unwrap_or(-1) })
            .collect();
        let body =
            Operation { id: operation.get_value(), center_id, warehouse_id: warehouse.get_untracked(), action, items };
        let navigate = navigate.clone();
        sending.run(async move { api::post::<Saved>("/api/inventory/operations", &body).await }, move |saved| {
            // Counting what was already right has nothing to show.
            let after = saved.folio.map_or("/movimientos".to_owned(), |folio| format!("/movimientos/{folio}"));
            navigate(&after, Default::default());
            tell(t!("Movimiento registrado"));
        });
    };

    let choices = uses().map(|(value, _, text, _)| {
        view! {
            <label class="choice">
                <input
                    type="radio"
                    name="what"
                    prop:checked=move || what.get() == value
                    on:change=move |_| {
                        what.set(value);
                        target.set(None);
                        message.set("");
                    }
                />
                <span>{text}</span>
            </label>
        }
    });
    let action = Signal::derive(move || {
        let name = uses().iter().find(|(value, ..)| *value == what.get()).map_or("", |(.., name)| *name);
        match lines.with(Vec::len) {
            0 => name.to_owned(),
            total => format!("{name}: {}", count(total, t!("lote"), t!("lotes"))),
        }
    });
    let destination = move || {
        let (id, label, empty, options): (_, _, _, Vec<(String, String)>) = match what.get() {
            What::HandOut => (
                "to-person",
                t!("¿A quién?"),
                t!("Este centro no tiene personal de campo. Invita a alguien desde Personas."),
                people.value()?.into_iter().map(|p| (p.id.to_string(), p.display_name)).collect(),
            ),
            What::Transfer => (
                "to-place",
                t!("¿A dónde?"),
                t!("No hay a dónde enviarlo. Agrega otro almacén u otro centro."),
                places(&full.value()?, work.center()?, warehouse.get()),
            ),
            _ => return None,
        };
        if options.is_empty() {
            return Some(view! { <p class="message">{empty}</p> }.into_any());
        }
        let options = options.into_iter().map(|(id, name)| view! { <option value=id>{name}</option> }).collect_view();
        let choose = move |event| {
            let value = event_target_value(&event);
            let (first, second) = value.split_once('/').unwrap_or((&value, ""));
            target.set(first.parse().ok());
            shelf.set(second.parse().ok());
        };
        Some(
            view! {
                <div class="field">
                    <label for=id>{label}</label>
                    <select id=id required on:change=choose>
                        <option value="">{t!("Elige")}</option>
                        {options}
                    </select>
                </div>
            }
            .into_any(),
        )
    };
    name_page(t!("Registrar salida"));
    view! {
        <header class="title">
            <h1>{t!("Registrar salida")}</h1>
            <div class="actions"><CenterChoice /></div>
        </header>
        <fieldset class="choices">
            <legend>{t!("¿Qué pasa con el insumo?")}</legend>
            {choices}
        </fieldset>
        <section class="form-page">
            <WarehouseChoice stock=full chosen=warehouse label=t!("¿De qué almacén sale?") />
            <Scan label=t!("Escanea cada caja") action=t!("Agregar") value=typed found message focus=true />
            {full.show(move |_| {
                let add = Callback::new(move |(lot, today): (StockLot, _)| add(&lot, today));
                stock().map(|stock| view! { <Pick stock lines add /> })
            })}
            <Form sending action submit>
                {move || {
                    let stock = stock()?;
                    Some(view! { <Lines stock lines is_count=what.get() == What::Count /> })
                }}
                {destination}
                <Show when=move || matches!(what.get(), What::Lose | What::Count)>
                    <TextField label=t!("Motivo") value=reason />
                </Show>
            </Form>
        </section>
    }
}

/// Where goods can be sent, as `center/warehouse`: first the other warehouses here, then the other centers.
fn places(stock: &Stock, center: Uuid, from: Option<Uuid>) -> Vec<(String, String)> {
    let here = active(stock);
    let near = here.iter().filter(|w| here.len() > 1 && Some(w.id) != from);
    let near = near.map(|w| (format!("{center}/{}", w.id), w.name.clone()));
    let far = stock.destinations.iter().flat_map(|d| {
        d.warehouses.iter().map(|w| {
            let name = if d.warehouses.len() > 1 { format!("{}, {}", d.name, w.name) } else { d.name.clone() };
            (format!("{}/{}", d.id, w.id), name)
        })
    });
    near.chain(far).collect()
}

/// For boxes without a label.
#[component]
fn Pick(stock: Stock, lines: RwSignal<Vec<Line>>, add: Callback<(StockLot, time::Date)>) -> impl IntoView {
    let today = stock.today;
    let lots: Vec<_> = stock.lots.into_iter().filter(|l| l.here > 0).collect();
    if lots.is_empty() {
        return view! { <Nothing text=t!("Aquí no hay existencias. Primero registra una entrada.") /> }.into_any();
    }
    let options = {
        let lots = lots.clone();
        move || {
            let added = lines.with(|lines| lines.iter().map(|l| l.lot).collect::<Vec<_>>());
            lots.iter()
                .filter(|l| !added.contains(&l.lot.id))
                .map(|l| {
                    let text = format!("{}, {} ({})", l.lot.supply_name, l.lot.code, amount(l.here, l.lot.unit));
                    view! { <option value=l.lot.id.to_string()>{text}</option> }
                })
                .collect_view()
        }
    };
    let choose = move |event: leptos::ev::Event| {
        let id: Option<Uuid> = event_target_value(&event).parse().ok();
        if let Some(lot) = lots.iter().find(|l| Some(l.lot.id) == id) {
            add.run((lot.clone(), today));
        }
        // Ready for the next one.
        let select: web_sys::HtmlSelectElement = event_target(&event);
        request_animation_frame(move || select.set_value(""));
    };
    view! {
        <div class="field">
            <label for="pick">{t!("O elígelo de la lista")}</label>
            <select id="pick" on:change=choose>
                <option value="">{t!("Elige un lote")}</option>
                {options}
            </select>
        </div>
    }
    .into_any()
}

#[component]
fn Lines(stock: Stock, lines: RwSignal<Vec<Line>>, is_count: bool) -> impl IntoView {
    let today = stock.today;
    move || {
        let rows: Vec<_> = lines
            .get()
            .into_iter()
            .filter_map(|line| Some((line, stock.lots.iter().find(|l| l.lot.id == line.lot)?.clone())))
            .map(|(line, StockLot { lot, here, .. })| {
                let label = t!("Cantidad de {} {}", lot.supply_name, lot.code);
                view! {
                    <li class="row">
                        <span class="two">
                            <strong>{lot.supply_name}</strong>
                            <span class="soft"><span class="code">{lot.code}</span>{t!(", hay {}", amount(here, lot.unit))}</span>
                            <Expires on=lot.expires_on today />
                        </span>
                        <span class="end">
                            <input
                                type="number"
                                aria-label=label
                                required
                                min=if is_count { "0" } else { "1" }
                                max=(!is_count).then(|| here.to_string())
                                bind:value=line.quantity
                            />
                            <span class="unit">{unit_name(lot.unit, true)}</span>
                            <button
                                type="button"
                                class="quiet"
                                on:click=move |_| lines.update(|lines| lines.retain(|l| l.lot != line.lot))
                            >
                                {t!("Quitar")}
                            </button>
                        </span>
                    </li>
                }
            })
            .collect();
        if rows.is_empty() {
            view! { <p class="soft">{t!("Aquí aparecen los lotes que agregues.")}</p> }.into_any()
        } else {
            view! { <ul class="rows">{rows}</ul> }.into_any()
        }
    }
}

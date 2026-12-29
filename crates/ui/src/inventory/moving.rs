//! One screen for everything that leaves a shelf: say what happens, scan the boxes, confirm.

use aedes_domain::{
    inventory::{Action, Expiry, Item, Operation, Saved, Stock, StockLot, expiry},
    points::FieldPerson,
};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};
use uuid::Uuid;

use super::{Expires, amount, load, unit_name};
use crate::{
    api,
    feedback::tell,
    parts::{CenterChoice, Form, Remote, Sending, TextField, count, remote, work},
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

const CHOICES: [(What, &str, &str, &str); 5] = [
    (What::HandOut, "entrega", "Entregar a una persona", "Entregar"),
    (What::Transfer, "traslado", "Enviar a otro centro", "Enviar"),
    (What::Use, "uso", "Usar en el centro", "Registrar uso"),
    (What::Lose, "perdida", "Pérdida o caducado", "Registrar pérdida"),
    (What::Count, "conteo", "Corregir con un conteo", "Guardar conteo"),
];

#[derive(Clone, Copy, PartialEq)]
struct Line {
    lot: Uuid,
    quantity: RwSignal<String>,
}

#[component]
pub fn Move() -> impl IntoView {
    let work = work();
    let stock = load();
    let params = use_params_map();
    let asked = params.with_untracked(|p| p.get("what")).unwrap_or_default();
    let what =
        RwSignal::new(CHOICES.iter().find(|(_, slug, _, _)| *slug == asked).map_or(What::HandOut, |(what, ..)| *what));
    let lines = RwSignal::new(Vec::<Line>::new());
    let typed = RwSignal::new(String::new());
    let message = RwSignal::new("");
    // Kept until it is saved, so trying again never moves the goods twice.
    let operation = StoredValue::new(Uuid::now_v7());
    let target = RwSignal::new(None::<Uuid>);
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
        }
        center
    });

    let add = move |lot: &StockLot, today| {
        let expired = expiry(lot.lot.expires_on, today) == Expiry::Expired;
        if expired && !matches!(what.get_untracked(), What::Lose | What::Count) {
            message.set("Este lote ya venció. Solo se puede registrar como pérdida.");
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
        let Some(stock) = untrack(|| stock.value()) else { return };
        match stock.lots.iter().find(|l| l.lot.code.eq_ignore_ascii_case(code) && l.here > 0) {
            Some(lot) => add(lot, stock.today),
            None => message.set("Ese código no tiene existencias en este centro."),
        }
    };
    let found = Callback::new(move |code: String| {
        find(&code);
        typed.set(String::new());
    });
    // Arriving from the page of a lot, it is already on the list.
    let first = StoredValue::new(use_query_map().with_untracked(|q| q.get("lote")));
    Effect::new(move |_| {
        if stock.value().is_some()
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
            (What::Transfer, Some(to_center_id)) => Action::Transfer { to_center_id },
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
        let body = Operation { id: operation.get_value(), center_id, action, items };
        let navigate = navigate.clone();
        sending.run(async move { api::post::<Saved>("/api/inventory/operations", &body).await }, move |saved| {
            // Counting what was already right has nothing to show.
            let after = saved.folio.map_or("/movimientos".to_owned(), |folio| format!("/movimientos/{folio}"));
            navigate(&after, Default::default());
            tell("Movimiento registrado");
        });
    };

    let choices = CHOICES.map(|(value, _, text, _)| {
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
        let name = CHOICES.iter().find(|(value, ..)| *value == what.get()).map_or("", |(.., name)| *name);
        match lines.with(Vec::len) {
            0 => name.to_owned(),
            total => format!("{name}: {}", count(total, "lote", "lotes")),
        }
    });
    let destination = move || {
        let (id, label, empty, options): (_, _, _, Vec<(Uuid, String)>) = match what.get() {
            What::HandOut => (
                "to-person",
                "¿A quién?",
                "Este centro no tiene personal de campo. Invita a alguien desde Personas.",
                people.value()?.into_iter().map(|p| (p.id, p.display_name)).collect(),
            ),
            What::Transfer => (
                "to-center",
                "¿A qué centro?",
                "Tu organización solo tiene este centro.",
                stock.value()?.destinations.into_iter().map(|d| (d.id, d.name)).collect(),
            ),
            _ => return None,
        };
        if options.is_empty() {
            return Some(view! { <p class="message">{empty}</p> }.into_any());
        }
        let options =
            options.into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view();
        Some(
            view! {
                <div class="field">
                    <label for=id>{label}</label>
                    <select id=id required on:change=move |e| target.set(event_target_value(&e).parse().ok())>
                        <option value="">"Elige"</option>
                        {options}
                    </select>
                </div>
            }
            .into_any(),
        )
    };
    view! {
        <header class="title">
            <h1>"Registrar salida"</h1>
            <div class="actions"><CenterChoice /></div>
        </header>
        <fieldset class="choices">
            <legend>"¿Qué pasa con el insumo?"</legend>
            {choices}
        </fieldset>
        <section class="narrow">
            <Scan label="Escanea cada caja" action="Agregar" value=typed found message focus=true />
            {stock.show(move |stock| view! { <Pick stock lines add=Callback::new(move |(lot, today): (StockLot, _)| add(&lot, today)) /> })}
            <Form sending action submit>
                {move || {
                    let stock = stock.value()?;
                    Some(view! { <Lines stock lines is_count=what.get() == What::Count /> })
                }}
                {destination}
                <Show when=move || matches!(what.get(), What::Lose | What::Count)>
                    <TextField label="Motivo" value=reason />
                </Show>
            </Form>
        </section>
    }
}

/// For boxes without a label.
#[component]
fn Pick(stock: Stock, lines: RwSignal<Vec<Line>>, add: Callback<(StockLot, time::Date)>) -> impl IntoView {
    let today = stock.today;
    let lots: Vec<_> = stock.lots.into_iter().filter(|l| l.here > 0).collect();
    if lots.is_empty() {
        return view! { <p>"Este centro no tiene existencias. Primero registra una entrada."</p> }.into_any();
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
            <label for="pick">"O elígelo de la lista"</label>
            <select id="pick" on:change=choose>
                <option value="">"Elige un lote"</option>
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
                let label = format!("Cantidad de {} {}", lot.supply_name, lot.code);
                view! {
                    <li class="row">
                        <span class="two">
                            <strong>{lot.supply_name}</strong>
                            <span class="soft"><span class="code">{lot.code}</span>{format!(", hay {}", amount(here, lot.unit))}</span>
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
                                "Quitar"
                            </button>
                        </span>
                    </li>
                }
            })
            .collect();
        if rows.is_empty() {
            view! { <p class="soft">"Aquí aparecen los lotes que agregues."</p> }.into_any()
        } else {
            view! { <ul class="rows">{rows}</ul> }.into_any()
        }
    }
}

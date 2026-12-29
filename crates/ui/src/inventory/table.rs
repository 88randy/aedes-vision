//! Tables whose columns can be sorted, and the table of movements.

use std::cmp::Reverse;

use aedes_domain::inventory::{Movement, MovementKind};
use leptos::prelude::*;
use time::Date;
use uuid::Uuid;

use super::{amount, folio, holder_name, kind_name, signed};
use crate::parts::Nothing;
use crate::words::t;
use crate::{
    dates,
    measures::{count, number},
};

/// What a column is sorted by.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Number(i64),
    Text(String),
}

/// The column in charge, and whether it goes from high to low.
pub type Sort = RwSignal<(usize, bool)>;

pub struct Sorted<V> {
    pub keys: Vec<Key>,
    pub row: V,
}

pub fn in_order<V>(mut rows: Vec<Sorted<V>>, (column, down): (usize, bool)) -> Vec<V> {
    if down {
        rows.sort_by_key(|r| Reverse(r.keys.get(column).cloned()));
    } else {
        rows.sort_by_key(|r| r.keys.get(column).cloned());
    }
    rows.into_iter().map(|r| r.row).collect()
}

#[component]
pub fn Heading(sort: Sort, column: usize, text: &'static str, #[prop(optional)] figure: bool) -> impl IntoView {
    let order = move || match sort.get() {
        (current, down) if current == column => Some(if down { "descending" } else { "ascending" }),
        _ => None,
    };
    view! {
        <th scope="col" class:figures=figure aria-sort=order>
            <button on:click=move |_| sort.update(|s| *s = (column, s.0 == column && !s.1))>{text}</button>
        </th>
    }
}

/// Movements under the day they happened. Newest first.
/// With `shelf`, each one says what was left on the shelf of the center.
#[component]
pub fn MovementTable(
    movements: Vec<Movement>,
    shelf: bool,
    undo: Callback<Uuid>,
    #[prop(default = t!("Queda en el centro"))] place: &'static str,
) -> impl IntoView {
    if movements.is_empty() {
        return view! { <Nothing text=t!("No hay movimientos.") /> }.into_any();
    }
    let mut days: Vec<(Date, Vec<Movement>)> = Vec::new();
    for movement in movements {
        let day = dates::day_of(movement.at);
        match days.last_mut().filter(|(last, _)| *last == day) {
            Some((_, list)) => list.push(movement),
            None => days.push((day, vec![movement])),
        }
    }
    let columns = if shelf { "8" } else { "7" };
    let days = days
        .into_iter()
        .map(|(day, list)| {
            let total = count(list.len(), t!("movimiento"), t!("movimientos"));
            let rows = list.into_iter().map(|movement| view! { <MovementRow movement shelf undo place /> }).collect_view();
            view! {
                <tbody>
                    <tr class="day"><th scope="colgroup" colspan=columns>{dates::full(day)}<span class="soft">{total}</span></th></tr>
                    {rows}
                </tbody>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">{t!("Hora")}</th>
                        <th scope="col">{t!("Folio")}</th>
                        <th scope="col">{t!("Movimiento")}</th>
                        <th scope="col">{t!("Insumo y lote")}</th>
                        <th scope="col">{t!("De y para")}</th>
                        <th scope="col" class="figures">{t!("Cantidad")}</th>
                        {shelf.then(|| view! { <th scope="col" class="figures">{place}</th> })}
                        <th scope="col"><span class="hidden">{t!("Acciones")}</span></th>
                    </tr>
                </thead>
                {days}
            </table>
        </div>
    }
    .into_any()
}

#[component]
fn MovementRow(movement: Movement, shelf: bool, undo: Callback<Uuid>, place: &'static str) -> impl IntoView {
    let id = movement.id;
    let kind = movement.kind;
    let tone = match kind {
        MovementKind::Entry | MovementKind::GiveBack => "badge good",
        MovementKind::Loss => "badge bad",
        MovementKind::Reversal | MovementKind::Count => "badge warn",
        MovementKind::Transfer | MovementKind::HandOut | MovementKind::Use => "badge",
    };
    let change = movement.shelf.map(|s| s.change).filter(|change| shelf && *change != 0);
    let quantity = match change {
        Some(change) => signed(change, movement.unit),
        None => amount(movement.quantity.into(), movement.unit),
    };
    let route = match (movement.from.map(holder_name), movement.to.map(holder_name)) {
        (Some(from), Some(to)) => t!("De {from} a {to}"),
        (Some(from), None) => t!("De {from}"),
        (None, Some(to)) => t!("A {to}"),
        (None, None) => String::new(),
    };
    view! {
        <tr class:undone=movement.is_reversed>
            <td data-label=t!("Hora")>{dates::hour(movement.at)}</td>
            <td data-label=t!("Folio")><a class="code" href=format!("/movimientos/{}", movement.folio)>{folio(movement.folio)}</a></td>
            <td data-label=t!("Movimiento")><span class=tone>{kind_name(kind)}</span></td>
            <td data-label=t!("Insumo y lote")>
                <span class="two">
                    <strong>{movement.supply_name}</strong>
                    <a class="code" href=format!("/existencias/{}", movement.lot_code)>{movement.lot_code.clone()}</a>
                    {movement.reason.map(|reason| view! { <span class="soft">{t!("Motivo: {reason}")}</span> })}
                </span>
            </td>
            <td data-label=t!("De y para")>
                <span class="two"><span>{route}</span><span class="soft">{t!("Registró {}", movement.made_by)}</span></span>
            </td>
            <td data-label=t!("Cantidad") class="figures what">{quantity}</td>
            {shelf
                .then(|| {
                    let balance = movement.shelf.map(|s| number(usize::try_from(s.balance).unwrap_or(0)));
                    view! { <td data-label=place class="figures"><strong>{balance}</strong></td> }
                })}
            <td class="act">
                {if movement.is_reversed {
                    Some(view! { <span class="soft">{t!("Deshecho")}</span> }.into_any())
                } else {
                    (kind != MovementKind::Reversal)
                        .then(|| view! { <button class="quiet" on:click=move |_| undo.run(id)>{t!("Deshacer")}</button> }.into_any())
                }}
            </td>
        </tr>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_follow_the_chosen_column() {
        let rows = || {
            [("b", 2), ("a", 10), ("c", 1)]
                .map(|(name, n)| Sorted { keys: vec![Key::Text(name.into()), Key::Number(n)], row: name })
                .into_iter()
                .collect::<Vec<_>>()
        };
        assert_eq!(in_order(rows(), (0, false)), ["a", "b", "c"]);
        assert_eq!(in_order(rows(), (1, false)), ["c", "b", "a"]);
        assert_eq!(in_order(rows(), (1, true)), ["a", "b", "c"]);
    }
}

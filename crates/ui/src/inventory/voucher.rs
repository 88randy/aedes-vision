//! One operation on paper, with its signatures.

use aedes_domain::{inventory::Movement, signatures::Paper};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;

use super::{amount, folio, holder_name, kind_name};
use crate::{
    State, dates,
    organization::Logo,
    parts::{Remote, Shape, remote, work},
    signatures::Signers,
};

#[component]
pub fn VoucherPage() -> impl IntoView {
    let work = work();
    let params = use_params_map();
    let lines: Remote<Vec<Movement>> = remote(work.state, move || {
        let folio: i32 = params.with(|p| p.get("folio"))?.parse().ok()?;
        Some(format!("/api/inventory/vouchers/{folio}"))
    });
    let organization = move || {
        work.state.with(|state| match state {
            State::In(me) => {
                me.organizations.iter().find(|o| Some(o.id) == me.active_organization).map(|o| o.name.clone())
            }
            _ => None,
        })
    };
    let print = move |_| {
        let _ = window().print();
    };
    view! {
        <nav class="filters no-print">
            <a href="/movimientos">"Ver movimientos"</a>
            <a href="/existencias">"Ver existencias"</a>
        </nav>
        {lines
            .show_after(Shape::Text, move |lines| {
                let first = lines.first().cloned()?;
                let same = lines.iter().all(|m| m.kind == first.kind);
                let title = if same { kind_name(first.kind) } else { "Cierre del día" };
                let reason = lines.iter().find_map(|m| m.reason.clone());
                let place = |holder| Option::map(holder, holder_name).unwrap_or_else(|| "-".to_owned());
                let rows = lines
                    .into_iter()
                    .map(|m| {
                        view! {
                            <tr class:undone=m.is_reversed>
                                <td data-label="Movimiento">{kind_name(m.kind)}</td>
                                <td data-label="Insumo"><strong>{m.supply_name}</strong></td>
                                <td data-label="Lote"><a class="code" href=format!("/existencias/{}", m.lot_code)>{m.lot_code.clone()}</a></td>
                                <td data-label="De">{place(m.from)}</td>
                                <td data-label="Para">{place(m.to)}</td>
                                <td data-label="Cantidad" class="figures what">{amount(m.quantity.into(), m.unit)}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                Some(
                    view! {
                        <article class="voucher">
                            <header>
                                <div>
                                    <Logo />
                        <p class="soft">{organization}</p>
                                    <h1>{title}</h1>
                                </div>
                                <dl>
                                    <div><dt>"Folio"</dt><dd class="code">{folio(first.folio)}</dd></div>
                                    <div><dt>"Fecha"</dt><dd>{format!("{}, {}", dates::full(dates::day_of(first.at)), dates::hour(first.at))}</dd></div>
                                    <div><dt>"Registró"</dt><dd>{first.made_by}</dd></div>
                                </dl>
                            </header>
                            <table class="ledger">
                                <thead>
                                    <tr>
                                        <th scope="col">"Movimiento"</th>
                                        <th scope="col">"Insumo"</th>
                                        <th scope="col">"Lote"</th>
                                        <th scope="col">"De"</th>
                                        <th scope="col">"Para"</th>
                                        <th scope="col" class="figures">"Cantidad"</th>
                                    </tr>
                                </thead>
                                <tbody>{rows}</tbody>
                            </table>
                            {reason.map(|reason| view! { <p>{format!("Motivo: {reason}")}</p> })}
                            <Signers paper=Paper::Voucher folio=first.folio />
                        </article>
                        <div class="no-print"><button class="secondary" on:click=print>"Imprimir vale"</button></div>
                    },
                )
            })}
    }
}

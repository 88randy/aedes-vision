//! One operation on paper, with its signatures.

use aedes_domain::{inventory::Movement, signatures::Paper};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;

use super::{amount, folio, holder_name, kind_name};
use crate::trail::name_page;
use crate::words::t;
use crate::{
    dates,
    document::{Document, PrintButton},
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
    view! {
        {lines
            .show_after(Shape::Text, move |lines| {
                let first = lines.first().cloned()?;
                name_page(folio(first.folio));
                let same = lines.iter().all(|m| m.kind == first.kind);
                let title = if same { kind_name(first.kind) } else { t!("Cierre del día") };
                let reason = lines.iter().find_map(|m| m.reason.clone());
                let place = |holder| Option::map(holder, holder_name).unwrap_or_else(|| "-".to_owned());
                let rows = lines
                    .into_iter()
                    .map(|m| {
                        view! {
                            <tr class:undone=m.is_reversed>
                                <td data-label=t!("Movimiento")>{kind_name(m.kind)}</td>
                                <td data-label=t!("Insumo")><strong>{m.supply_name}</strong></td>
                                <td data-label=t!("Lote")><a class="code" href=format!("/existencias/{}", m.lot_code)>{m.lot_code.clone()}</a></td>
                                <td data-label=t!("De")>{place(m.from)}</td>
                                <td data-label=t!("Para")>{place(m.to)}</td>
                                <td data-label=t!("Cantidad") class="figures what">{amount(m.quantity.into(), m.unit)}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                Some(
                    view! {
                        <div class="print-bar no-print"><PrintButton text=t!("Imprimir vale") /></div>
                        <Document
                            title
                            folio=folio(first.folio)
                            facts=vec![(t!("Fecha"), dates::moment(first.at)), (t!("Registró"), first.made_by)]
                        >
                            <table class="ledger">
                                <thead>
                                    <tr>
                                        <th scope="col">{t!("Movimiento")}</th>
                                        <th scope="col">{t!("Insumo")}</th>
                                        <th scope="col">{t!("Lote")}</th>
                                        <th scope="col">{t!("De")}</th>
                                        <th scope="col">{t!("Para")}</th>
                                        <th scope="col" class="figures">{t!("Cantidad")}</th>
                                    </tr>
                                </thead>
                                <tbody>{rows}</tbody>
                            </table>
                            {reason.map(|reason| view! { <p>{t!("Motivo: {reason}")}</p> })}
                            <Signers paper=Paper::Voucher folio=first.folio />
                        </Document>
                    },
                )
            })}
    }
}

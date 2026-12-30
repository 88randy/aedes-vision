//! What was sent to laboratories, and what is still there.

use aedes_domain::wolbachia::{Shipment, ShipmentState};
use leptos::prelude::*;

use crate::filters::{Few, Filter, FilterBar, Filters, Pages, Period, Search};
use crate::words::t;
use crate::{
    dates,
    measures::whole,
    parts::{CenterChoice, Nothing, work},
    visits::NextStep,
};

/// The class and the words of its state.
pub fn state_text(state: ShipmentState) -> (&'static str, &'static str) {
    match state {
        ShipmentState::OnTheWay => ("", t!("En camino")),
        ShipmentState::Received => ("", t!("En el laboratorio")),
        ShipmentState::Done => ("", t!("Terminado")),
        ShipmentState::Voided => ("badge", t!("Anulado")),
    }
}

#[component]
pub fn ShipmentsPage() -> impl IntoView {
    let work = work();
    let [text, state, from, to] = ["text", "state", "from", "to"].map(Filter::new);
    let filters = Filters::new([text, state, from, to]);
    let shipments: Pages<Shipment> = Pages::new(work, move || {
        work.center().map(|id| format!("/api/pcr/shipments?center_id={id}{}", filters.query()))
    });
    let states = [
        ("on_the_way", ShipmentState::OnTheWay),
        ("received", ShipmentState::Received),
        ("done", ShipmentState::Done),
        ("voided", ShipmentState::Voided),
    ]
    .map(|(value, state)| (value, state_text(state).1));
    view! {
        <header class="title">
            <h1>{t!("Envíos a laboratorio")}</h1>
            <div class="actions"><CenterChoice /></div>
        </header>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar envío") placeholder=t!("Envío, guía, laboratorio o muestra") />
            <Few label=t!("Estado") filter=state options=states />
            <Period from to />
        </FilterBar>
        {shipments
            .show(move |shipments| {
                if shipments.is_empty() {
                    return if filters.any() {
                        view! { <Nothing text=t!("Ningún envío coincide.") /> }.into_any()
                    } else {
                        view! {
                            <NextStep
                                text=t!("Todavía no hay envíos. Elige las muestras que vas a mandar.")
                                href="/muestras"
                                link=t!("Ir a Muestras")
                            />
                        }
                            .into_any()
                    };
                }
                let rows = shipments.into_iter().map(|shipment| view! { <Row shipment /> }).collect_view();
                view! {
                    <div class="table-box">
                        <table class="ledger opens">
                            <thead>
                                <tr>
                                    <th scope="col">{t!("Envío")}</th>
                                    <th scope="col">{t!("Laboratorio")}</th>
                                    <th scope="col">{t!("Enviado")}</th>
                                    <th scope="col">{t!("Estado")}</th>
                                    <th scope="col" class="figures">{t!("Con resultado")}</th>
                                </tr>
                            </thead>
                            <tbody>{rows}</tbody>
                        </table>
                    </div>
                }
                    .into_any()
            })}
    }
}

#[component]
fn Row(shipment: Shipment) -> impl IntoView {
    let (tone, state) = state_text(shipment.state());
    view! {
        <tr class:undone=shipment.is_void>
            <td data-label=t!("Envío")><a class="code open" href=format!("/envios/{}", shipment.id)>{shipment.code}</a></td>
            <td data-label=t!("Laboratorio")>
                <span class="two">
                    <span>{shipment.laboratory}</span>
                    {shipment.tracking.map(|guide| view! { <span class="soft">{t!("Guía {guide}")}</span> })}
                </span>
            </td>
            <td data-label=t!("Enviado")>{dates::full(shipment.sent_on)}</td>
            <td data-label=t!("Estado")><span class=tone>{state}</span></td>
            <td data-label=t!("Con resultado") class="figures">{t!("{} de {}", whole(shipment.answered), whole(shipment.samples))}</td>
        </tr>
    }
}

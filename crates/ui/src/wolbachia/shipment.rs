//! One shipment: where it is, what was answered, its papers, and the list that travels with it.

use aedes_domain::wolbachia::{Arrival, By, Paper, Sample, Sent, Shipment, ShipmentDetail, ShipmentState};
use leptos::{ev, prelude::*};
use leptos_router::hooks::use_params_map;
use uuid::Uuid;

use super::{can_write, found_text, results::Results, shipments::state_text, stage_name};
use crate::trail::name_page;
use crate::words::t;
use crate::{
    api, dates,
    document::{Document, PrintButton},
    feedback::tell,
    measures::whole,
    parts::{Ask, Form, Panel, Remote, Sending, Shape, TextField, WithReason, remote, work},
};

const FORMATS: &str = "application/pdf,image/jpeg,image/png,image/webp";
/// The limit of the server.
const MAX_BYTES: f64 = aedes_domain::lab::MAX_PHOTO_BYTES as f64;

#[derive(Clone)]
enum Open {
    Arrival,
    Tests,
    Void,
    NotReceived,
    Remove(Paper),
}

fn shipment_page() -> (Memo<Uuid>, Remote<ShipmentDetail>) {
    let params = use_params_map();
    let id = Memo::new(move |_| params.read().get("id").and_then(|id| id.parse::<Uuid>().ok()).unwrap_or_default());
    (id, remote(work().state, move || Some(format!("/api/pcr/shipments/{}", id.get()))))
}

#[component]
pub fn ShipmentPage() -> impl IntoView {
    let writes = can_write(work());
    let (id, page) = shipment_page();
    let open = RwSignal::new(None::<Open>);
    let done = Callback::new(move |()| page.reload());
    let close = Callback::new(move |()| open.set(None));
    view! {
        {page.show_after(Shape::Text, move |page| view! { <Detail page open done writes /> })}
        {move || {
            let asked = open.get()?;
            let page = page.for_form()?;
            let path = format!("/api/pcr/shipments/{}", id.get());
            Some(match asked {
                Open::Arrival => view! { <Arrived path done close /> }.into_any(),
                Open::Tests => {
                    let list: Vec<Sample> =
                        page.samples.into_iter().filter(|s| s.answer.is_none()).map(|s| s.sample).collect();
                    view! { <Results list shipment=Some(id.get()) asks_dengue=page.shipment.asks_dengue saved=done close /> }.into_any()
                }
                Open::Void => view! {
                    <WithReason
                        title=t!("Anular envío")
                        told=t!("Envío anulado")
                        text=t!("Sus muestras quedan libres para enviarse otra vez.")
                        path=format!("{path}/void")
                        done
                        close
                    />
                }
                .into_any(),
                Open::NotReceived => {
                    let body = Arrival { received_on: None };
                    let send = Callback::new(move |sending: Sending| {
                        let path = format!("{path}/arrival");
                        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
                            done.run(());
                            close.run(());
                            tell(t!("Llegada deshecha"));
                        });
                    });
                    view! { <Sure title=t!("¿Deshacer la llegada?") text=t!("El envío vuelve a quedar en camino.") action=t!("Deshacer llegada") send close /> }.into_any()
                }
                Open::Remove(paper) => {
                    let send = Callback::new(move |sending: Sending| {
                        let path = format!("/api/pcr/papers/{}/void", paper.id);
                        sending.run(async move { api::post::<()>(&path, &()).await }, move |()| {
                            done.run(());
                            close.run(());
                            tell(t!("Documento quitado"));
                        });
                    });
                    view! { <Sure title=t!("¿Quitar {}?", paper.name) text=t!("Deja de verse en este envío.") action=t!("Quitar documento") send close /> }.into_any()
                }
            })
        }}
    }
}

/// A question with one button that does it.
#[component]
fn Sure(
    #[prop(into)] title: String,
    text: &'static str,
    action: &'static str,
    send: Callback<Sending>,
    close: Callback<()>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    view! {
        <Ask title close>
            <Form sending action submit=move || send.run(sending)><p>{text}</p></Form>
        </Ask>
    }
}

#[component]
fn Arrived(path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let day = RwSignal::new(dates::today().to_string());
    let submit = move || {
        let (path, body) = (format!("{path}/arrival"), Arrival { received_on: dates::parse(&day.get_untracked()) });
        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Llegada registrada"));
        });
    };
    view! {
        <Panel title=t!("Registrar llegada") close>
            <Form sending action=t!("Registrar llegada") submit>
                <TextField label=t!("Llegó al laboratorio el") value=day kind="date" />
            </Form>
        </Panel>
    }
}

#[component]
fn Detail(page: ShipmentDetail, open: RwSignal<Option<Open>>, done: Callback<()>, writes: bool) -> impl IntoView {
    let ShipmentDetail { shipment, made, received, voided, samples, papers, .. } = page;
    name_page(shipment.code.clone());
    let state = shipment.state();
    let (tone, text) = state_text(state);
    let ask = move |what: Open| move |_: ev::MouseEvent| open.set(Some(what.clone()));
    let by = |by: &By| format!("{}, {}", by.name, dates::moment(by.at));
    let is_open = writes && matches!(state, ShipmentState::OnTheWay | ShipmentState::Received);
    let can_undo_arrival = is_open && shipment.received_on.is_some() && shipment.answered == 0;
    let arrival = match (&received, shipment.received_on) {
        (Some(who), Some(day)) => view! {
            <dd><strong>{dates::full(day)}</strong></dd>
            <dd class="soft">{t!("Registró {}", by(who))}</dd>
        }
        .into_any(),
        _ => view! { <dd class="soft">{t!("Sin registrar")}</dd> }.into_any(),
    };
    let actions = view! {
        <div class="actions">
            {(is_open && shipment.answered == 0)
                .then(|| view! { <button class="quiet" on:click=ask(Open::Void)>{t!("Anular envío")}</button> })}
            {can_undo_arrival
                .then(|| view! { <button class="quiet" on:click=ask(Open::NotReceived)>{t!("Deshacer llegada")}</button> })}
            <a class="button" href=format!("/envios/{}/lista", shipment.id)>{t!("Lista para imprimir")}</a>
            {is_open
                .then(|| {
                    let is_there = state == ShipmentState::Received;
                    let tests = if is_there { "primary" } else { "secondary" };
                    view! {
                        <button class=tests on:click=ask(Open::Tests)>{t!("Capturar resultados")}</button>
                        {(!is_there)
                            .then(|| view! { <button class="primary" on:click=ask(Open::Arrival)>{t!("Registrar llegada")}</button> })}
                    }
                })}
        </div>
    };
    view! {
        <header class="title">
            <div class="two"><h1 class="code">{shipment.code.clone()}</h1><span class=tone>{text}</span></div>
            {actions}
        </header>
        {voided.map(|(who, reason)| view! { <p>{t!("Anulado por {}. Motivo: {reason}", by(&who))}</p> })}
        <dl class="figures">
            <div class="figure">
                <dt>{t!("Laboratorio")}</dt>
                <dd><strong>{shipment.laboratory.clone()}</strong></dd>
                {shipment.tracking.clone().map(|guide| view! { <dd class="soft">{t!("Guía {guide}")}</dd> })}
            </div>
            <div class="figure">
                <dt>{t!("Enviado")}</dt>
                <dd><strong>{dates::full(shipment.sent_on)}</strong></dd>
                <dd class="soft">{t!("Registró {}", by(&made))}</dd>
            </div>
            <div class="figure"><dt>{t!("Llegó al laboratorio")}</dt>{arrival}</div>
            <div class="figure">
                <dt>{t!("Con resultado")}</dt>
                <dd><strong>{t!("{} de {}", whole(shipment.answered), whole(shipment.samples))}</strong></dd>
                {shipment.asks_dengue.then(|| view! { <dd class="soft">{t!("También busca dengue")}</dd> })}
            </div>
        </dl>
        <section class="stack">
            <h2>{t!("Muestras")}</h2>
            <Samples samples />
        </section>
        <Papers shipment papers open done writes />
    }
}

#[component]
fn Samples(samples: Vec<Sent>) -> impl IntoView {
    let rows = samples
        .into_iter()
        .map(|sent| {
            let mosquitoes = whole(sent.mosquitoes());
            let answer = match sent.answer {
                Some(answer) => view! {
                    <span class="two">
                        <span>{found_text(answer.found)}</span>
                        <span class="soft">{t!("Analizada el {}", dates::full(answer.tested_on))}</span>
                    </span>
                }
                .into_any(),
                None => view! { <span class="soft">{t!("Sin resultado")}</span> }.into_any(),
            };
            view! {
                <tr>
                    <td data-label=t!("Muestra")><a class="code open" href=format!("/muestras/{}", sent.sample.id)>{sent.sample.code}</a></td>
                    <td data-label=t!("Cuadrante") class="code">{sent.sample.quadrant_code}</td>
                    <td data-label=t!("Recolectada")>{dates::full(sent.sample.collected_on)}</td>
                    <td data-label=t!("Mosquitos") class="figures">{mosquitoes}</td>
                    <td data-label=t!("Resultado")>{answer}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">{t!("Muestra")}</th>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Recolectada")}</th>
                        <th scope="col" class="figures">{t!("Mosquitos")}</th>
                        <th scope="col">{t!("Resultado")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// Without its extension, and short enough to be a name.
fn title_of(file: &str) -> String {
    let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
    name.chars().filter(|c| !c.is_control()).take(100).collect()
}

#[component]
fn Papers(
    shipment: Shipment,
    papers: Vec<Paper>,
    open: RwSignal<Option<Open>>,
    done: Callback<()>,
    writes: bool,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let id = shipment.id;
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let Some(file) = input.files().and_then(|files| files.get(0)) else { return };
        // The same file can be chosen again after a problem.
        input.set_value("");
        if file.size() > MAX_BYTES {
            return sending.message.set(t!("El archivo pesa más de 25 MB."));
        }
        let name = String::from(js_sys::encode_uri_component(&title_of(&file.name())));
        let path = format!("/api/pcr/shipments/{id}/papers?name={name}");
        sending.run(async move { api::upload::<()>(&path, file).await }, move |()| {
            done.run(());
            tell(t!("Documento guardado"));
        });
    };
    let can_add = writes && !shipment.is_void;
    let is_empty = papers.is_empty();
    let rows = papers
        .into_iter()
        .map(|paper| {
            let href = format!("/api/pcr/papers/{}", paper.id);
            let added = format!("{}, {}", paper.added_by, dates::moment(paper.added_at));
            // The browser gives a PDF this name instead of its number.
            let file = paper.is_pdf.then(|| format!("{}.pdf", paper.name));
            let (name, removed) = (paper.name.clone(), paper);
            view! {
                <li class="row">
                    <span class="two">
                        <a href=href target="_blank" rel="external" download=file>{name}</a>
                        <span class="soft">{added}</span>
                    </span>
                    {can_add
                        .then(|| view! { <button class="quiet" on:click=move |_| open.set(Some(Open::Remove(removed.clone())))>{t!("Quitar")}</button> })}
                </li>
            }
        })
        .collect_view();
    view! {
        <section class="stack">
            <header class="title">
                <h2>{t!("Documentos")}</h2>
                {can_add
                    .then(|| {
                        view! {
                            <label class="offer plain">
                                <input type="file" accept=FORMATS disabled=sending.busy on:change=choose />
                                <span>{move || if sending.busy.get() { t!("Subiendo…") } else { t!("Agregar documento") }}</span>
                            </label>
                        }
                    })}
            </header>
            <Show when=move || !sending.message.get().is_empty()>
                <p class="message" role="alert">{sending.message}</p>
            </Show>
            {if is_empty {
                view! { <p class="soft">{t!("Guarda aquí la guía de paquetería y el informe del laboratorio, en PDF o foto.")}</p> }.into_any()
            } else {
                view! { <ul class="rows">{rows}</ul> }.into_any()
            }}
        </section>
    }
}

/// What travels with the samples, for the laboratory to check them.
#[component]
pub fn ShipmentPaper() -> impl IntoView {
    let (_, page) = shipment_page();
    view! {
        {page
            .show_after(Shape::Text, move |page| {
                let ShipmentDetail { shipment, center_name, made, samples, .. } = page;
                name_page(shipment.code.clone());
                let total: i32 = samples.iter().map(Sent::mosquitoes).sum();
                let looks = if !shipment.asks_dengue {
                    "Wolbachia"
                } else if samples.iter().all(|sent| sent.answer.is_none() && sent.sample.pending() == 0) {
                    "Dengue"
                } else {
                    t!("Wolbachia y dengue")
                };
                let mut facts = vec![
                    (t!("Laboratorio"), shipment.laboratory),
                    (t!("Enviado"), dates::full(shipment.sent_on)),
                    (t!("Centro"), center_name),
                    (t!("Preparó"), made.name),
                    (t!("Qué buscar"), looks.to_owned()),
                ];
                facts.extend(shipment.tracking.map(|guide| (t!("Guía"), guide)));
                let rows = samples
                    .into_iter()
                    .map(|sent| {
                        view! {
                            <tr>
                                <td data-label=t!("Muestra") class="code">{sent.sample.code.clone()}</td>
                                <td data-label=t!("Cuadrante") class="code">{sent.sample.quadrant_code.clone()}</td>
                                <td data-label=t!("Etapa")>{stage_name(sent.sample.stage)}</td>
                                <td data-label=t!("Recolectada")>{dates::full(sent.sample.collected_on)}</td>
                                <td data-label=t!("Mosquitos") class="figures">{whole(sent.mosquitoes())}</td>
                            </tr>
                        }
                    })
                    .collect_view();
                view! {
                    <div class="print-bar no-print"><PrintButton text=t!("Imprimir lista") /></div>
                    <Document title=t!("Envío de muestras") folio=shipment.code facts>
                        <table class="ledger">
                            <thead>
                                <tr>
                                    <th scope="col">{t!("Muestra")}</th>
                                    <th scope="col">{t!("Cuadrante")}</th>
                                    <th scope="col">{t!("Etapa")}</th>
                                    <th scope="col">{t!("Recolectada")}</th>
                                    <th scope="col" class="figures">{t!("Mosquitos")}</th>
                                </tr>
                            </thead>
                            <tbody>{rows}</tbody>
                            <tfoot>
                                <tr>
                                    <th scope="row" colspan="4">{t!("Total")}</th>
                                    <td class="figures">{whole(total)}</td>
                                </tr>
                            </tfoot>
                        </table>
                    </Document>
                }
            })}
    }
}

//! One sample and everything that happened to it.

use aedes_domain::{
    access::Role,
    wolbachia::{SampleDetail, SampleMoment, SampleStep},
};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use uuid::Uuid;

use super::{can_write, dengue_text, found_text, result, stage_name, state_text};
use crate::trail::name_page;
use crate::words::t;
use crate::{
    dates,
    measures::whole,
    parts::{Remote, Shape, WithReason, remote, work},
};

#[derive(Clone, Copy)]
enum Open {
    Undo,
    Void,
}

#[component]
pub fn SamplePage() -> impl IntoView {
    let work = work();
    let params = use_params_map();
    let id = Memo::new(move |_| params.read().get("id").and_then(|id| id.parse::<Uuid>().ok()).unwrap_or_default());
    let page: Remote<SampleDetail> = remote(work.state, move || Some(format!("/api/pcr/samples/{}", id.get())));
    let open = RwSignal::new(None::<Open>);
    let done = Callback::new(move |()| page.reload());
    let close = Callback::new(move |()| open.set(None));
    let writes = can_write(work);
    view! {
        {page.show_after(Shape::Text, move |page| view! { <Detail page open writes /> })}
        {move || {
            let path = format!("/api/pcr/samples/{}", id.get());
            open.get()
                .map(|asked| match asked {
                    Open::Undo => {
                        view! {
                            <WithReason
                                title=t!("Deshacer resultado")
                                told=t!("Resultado deshecho")
                                text=t!("La muestra vuelve a esperar su resultado. El anterior se conserva en su historia.")
                                path=format!("{path}/undo")
                                done
                                close
                            />
                        }
                            .into_any()
                    }
                    Open::Void => {
                        view! {
                            <WithReason
                                title=t!("Anular muestra")
                                told=t!("Muestra anulada")
                                text=t!("Deja de contar en la prevalencia. Si solo está mal el resultado, deshaz el resultado.")
                                path=format!("{path}/void")
                                done
                                close
                            />
                        }
                            .into_any()
                    }
                })
        }}
    }
}

#[component]
fn Detail(page: SampleDetail, open: RwSignal<Option<Open>>, writes: bool) -> impl IntoView {
    let SampleDetail { sample, is_void, can_undo, story } = page;
    name_page(sample.code.clone());
    let (tone, state) = if is_void { ("badge", t!("Anulada").to_owned()) } else { state_text(&sample) };
    let state = match &sample.shipment {
        Some((id, _)) if !is_void => view! { <a href=format!("/envios/{id}")>{state}</a> }.into_any(),
        _ => view! { <span class=tone>{state}</span> }.into_any(),
    };
    let bag = sample.bag_code.clone().map(|bag| {
        // The laboratory does not have the history.
        let code = if work().role == Role::Lab {
            view! { <span class="code">{bag}</span> }.into_any()
        } else {
            view! { <a class="code" href=format!("/historial/{bag}")>{bag.clone()}</a> }.into_any()
        };
        view! { <dd class="soft">{t!("De la bolsa")} " " {code}</dd> }
    });
    let steps = story.into_iter().map(|moment| view! { <Step moment /> }).collect_view();
    let (dengue_tone, dengue) = dengue_text(sample.dengue);
    let dengue = if sample.dengue.is_some() { dengue } else { t!("Sin datos") };
    view! {
        <header class="title">
            <div class="two"><h1 class="code">{sample.code}</h1><span>{state}</span></div>
            {(writes && !is_void)
                .then(|| {
                    view! {
                        <div class="actions">
                            <button class="quiet" on:click=move |_| open.set(Some(Open::Void))>{t!("Anular muestra")}</button>
                            {can_undo
                                .then(|| {
                                    view! {
                                        <button class="secondary" on:click=move |_| open.set(Some(Open::Undo))>{t!("Deshacer resultado")}</button>
                                    }
                                })}
                        </div>
                    }
                })}
        </header>
        <dl class="figures">
            <div class="figure"><dt>{t!("Cuadrante")}</dt><dd><strong class="code">{sample.quadrant_code}</strong></dd>{bag}</div>
            <div class="figure">
                <dt>{t!("Mosquitos")}</dt>
                <dd><strong>{whole(sample.quantity)}</strong></dd>
                <dd class="soft">{stage_name(sample.stage)}</dd>
                <dd class="soft">{t!("Recolectada {}", dates::full(sample.collected_on))}</dd>
            </div>
            <div class="figure">
                <dt>{t!("Con Wolbachia")}</dt>
                <dd><strong>{result(sample.tested).unwrap_or_else(|| t!("Sin datos").to_owned())}</strong></dd>
            </div>
            <div class="figure">
                <dt>"Dengue"</dt>
                <dd>
                    <strong class=dengue_tone>{dengue}</strong>
                </dd>
            </div>
        </dl>
        <section class="stack" class:is-void=is_void>
            <h2>{t!("Historia")}</h2>
            <div class="trace"><ol>{steps}</ol></div>
        </section>
    }
}

#[component]
fn Step(moment: SampleMoment) -> impl IntoView {
    let shipment =
        |id: Uuid, code: String| view! { <a class="code" href=format!("/envios/{id}")>{code}</a> }.into_any();
    let (what, detail) = match moment.step {
        SampleStep::Added => (t!("Agregó la muestra").to_owned(), ().into_any()),
        SampleStep::Sent { shipment_id, code, laboratory } => {
            (t!("La envió a {laboratory}"), shipment(shipment_id, code))
        }
        SampleStep::NotSent { shipment_id, code, reason } => {
            (t!("Anuló el envío: {reason}"), shipment(shipment_id, code))
        }
        SampleStep::Tested(answer) => {
            let day = t!("Analizada el {}", dates::full(answer.tested_on));
            (found_text(answer.found), view! { <span>{day}</span> }.into_any())
        }
        SampleStep::Undone { reason } => (t!("Deshizo el resultado: {reason}"), ().into_any()),
        SampleStep::Voided { reason } => (t!("Anuló la muestra: {reason}"), ().into_any()),
    };
    view! {
        <li>
            <strong>{what}</strong>
            {detail}
            <span class="soft">{format!("{}, {}", moment.person_name, dates::moment(moment.at))}</span>
        </li>
    }
}

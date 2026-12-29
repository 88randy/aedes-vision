//! Everything that happened to a point, an ovitrap, a paddle or a bag.

use aedes_domain::{
    results::{Step, VisitHistory, What},
    traps::Trace,
};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use uuid::Uuid;

use crate::trail::name_page;
use crate::words::t;
use crate::{
    dates,
    inventory::amount,
    measures::{count, distance},
    parts::{Nothing, Remote, remote, work},
    reviews::{VoidVisit, accepted},
    scan::Scan,
    traps::Card,
};

#[component]
pub fn History() -> impl IntoView {
    let params = use_params_map();
    let code = Memo::new(move |_| params.read().get("code").unwrap_or_default());
    let typed = RwSignal::new(code.get_untracked());
    Effect::new(move |_| {
        let code = code.get();
        name_page(code.clone());
        typed.set(code);
    });
    let visits: Remote<Vec<VisitHistory>> = remote(work().state, move || {
        let code = code.get();
        (!code.is_empty()).then(|| format!("/api/history/{}", js_sys::encode_uri_component(&code)))
    });
    let trace: Remote<Option<Trace>> = remote(work().state, move || {
        let code = code.get();
        (!code.is_empty()).then(|| format!("/api/trace/{}", js_sys::encode_uri_component(&code)))
    });
    let voiding = RwSignal::new(None::<Uuid>);
    let navigate = use_navigate();
    let found = Callback::new(move |code: String| {
        navigate(&format!("/historial/{}", String::from(js_sys::encode_uri_component(&code))), Default::default());
    });
    view! {
        <header class="title"><h1>{t!("Historial")}</h1></header>
        <Scan label=t!("Código del punto, la ovitrampa, la papeleta o la bolsa") action=t!("Buscar") value=typed found message="" />
        <Show when=move || !code.get().is_empty()>
            {trace
                .show(move |found| found.map(|found| view! { <Card trace=found changed=Callback::new(move |()| trace.reload()) /> }))}
            {visits
                .show(move |visits| {
                    if visits.is_empty() {
                        return view! { <Nothing text=t!("No hay visitas con ese código.") /> }.into_any();
                    }
                    let list = visits.into_iter().map(|visit| view! { <Visit visit voiding /> }).collect_view();
                    view! { <h2>{t!("Visitas")}</h2>{list} }.into_any()
                })}
        </Show>
        {move || {
            voiding
                .get()
                .map(|visit| {
                    let done = Callback::new(move |()| {
                        visits.reload();
                        trace.reload();
                    });
                    view! { <VoidVisit visit done close=Callback::new(move |()| voiding.set(None)) /> }
                })
        }}
    }
}

#[component]
fn Visit(visit: VisitHistory, voiding: RwSignal<Option<Uuid>>) -> impl IntoView {
    let id = visit.visit_id;
    let (is_void, name) = (visit.is_void, visit.point_name.clone());
    let code = match &visit.bag_code {
        Some(bag) => t!("{}, bolsa {bag}", visit.point_code),
        None => visit.point_code.clone(),
    };
    view! {
        <section class="visit-history" class:is-void=is_void>
            <header class="title">
                <div class="two"><h2>{name}</h2><span class="code soft">{code}</span></div>
                {if is_void {
                    view! { <span class="badge">{t!("Anulada")}</span> }.into_any()
                } else {
                    view! { <button class="quiet" on:click=move |_| voiding.set(Some(id))>{t!("Anular visita")}</button> }.into_any()
                }}
            </header>
            <Record visit />
        </section>
    }
}

/// What a visit left, and each step with who did it and when.
#[component]
pub fn Record(visit: VisitHistory) -> impl IntoView {
    let photo = visit.photo_id.map(|photo| {
        let href = format!("/api/lab/photos/{photo}");
        view! {
            <a class="thumb" href=href.clone() target="_blank" rel="external">
                <img src=href.clone() alt=t!("Foto de la papeleta") loading="lazy" />
            </a>
        }
    });
    let mut facts = Vec::new();
    if let Some(paddle) = visit.paddle_code {
        facts.push((t!("Papeleta recogida"), paddle));
    }
    if let Some(days) = visit.days {
        facts.push((t!("Tiempo en el punto"), count(days.unsigned_abs() as usize, t!("día"), t!("días"))));
    }
    if let Some(trap) = visit.left.trap_code.clone() {
        facts.push((t!("Ovitrampa"), trap));
    }
    match visit.left.new_paddle() {
        (Some(true), code) => facts.push((t!("Papeleta nueva"), code.unwrap_or(t!("Sin código")).to_owned())),
        (Some(false), _) => facts.push((t!("Papeleta nueva"), t!("No dejó").to_owned())),
        (None, _) => {}
    }
    if !visit.supplies.is_empty() {
        let used = visit.supplies.iter().map(|s| format!("{}, {}", s.supply_name, amount(s.quantity, s.unit)));
        facts.push((t!("Insumos"), used.collect::<Vec<_>>().join("; ")));
    }
    let facts = (!facts.is_empty()).then(|| {
        let facts = facts.into_iter().map(|(name, value)| view! { <dt>{name}</dt><dd>{value}</dd> }).collect_view();
        view! { <dl class="facts plain">{facts}</dl> }
    });
    let steps = visit.steps.into_iter().map(|step| view! { <OneStep step /> }).collect_view();
    view! {
        {facts}
        <div class="trace">
            <ol>{steps}</ol>
            {photo}
        </div>
    }
}

#[component]
fn OneStep(step: Step) -> impl IntoView {
    let place = |meters: Option<f64>| match meters {
        None => t!("Sin ubicación").to_owned(),
        Some(m) => t!("A {} del punto", distance(m)),
    };
    let eggs = |n: i32| if n == 0 { t!("sin huevos").to_owned() } else { count(n as usize, t!("huevo"), t!("huevos")) };
    let (what, detail) = match step.what {
        What::Assigned { to, due_on } => (t!("Asignó la visita a {to}"), t!("Para el {}", dates::day(due_on))),
        What::Collected { has_eggs, meters } => {
            (t!("Recolectó la papeleta, {}", if has_eggs { t!("con huevos") } else { t!("sin huevos") }), place(meters))
        }
        What::Closed { meters } => (t!("Encontró la casa cerrada").to_owned(), place(meters)),
        What::Damaged { meters } => (t!("Encontró la ovitrampa dañada").to_owned(), place(meters)),
        What::Lost { meters } => (t!("No encontró la ovitrampa").to_owned(), place(meters)),
        What::Installed { meters } => (t!("Instaló la ovitrampa").to_owned(), place(meters)),
        What::Removed { meters } => (t!("Retiró la ovitrampa").to_owned(), place(meters)),
        What::Received => (t!("Recibió la bolsa en el laboratorio").to_owned(), String::new()),
        What::Counted { eggs: n } => (t!("Contó: {}", eggs(n)), String::new()),
        What::Corrected { eggs: n, reason } => (t!("Corrigió el conteo: {}", eggs(n)), reason),
        What::Accepted { kind } => (accepted(kind).to_owned(), String::new()),
        What::Sampled { code, quantity } => (
            t!("Tomó {} para la muestra {code}", count(quantity as usize, t!("mosquito"), t!("mosquitos"))),
            String::new(),
        ),
        What::Tested { code, positive, negative, invalid } => (
            t!("Guardó el resultado de Wolbachia de {code}"),
            t!(
                "{positive} con Wolbachia, {negative} sin Wolbachia, {}",
                count(invalid as usize, t!("inválido"), t!("inválidos"))
            ),
        ),
        What::Voided { reason } => (t!("Anuló la visita").to_owned(), reason),
    };
    view! {
        <li>
            <strong>{what}</strong>
            {(!detail.is_empty()).then(|| view! { <span>{detail}</span> })}
            <span class="soft">{format!("{}, {}", step.person_name, dates::moment(step.at))}</span>
        </li>
    }
}

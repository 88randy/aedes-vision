//! Everything that happened to a point, an ovitrap, a paddle or a bag.

use aedes_domain::{
    field::Outcome,
    results::{Finding, Step, VisitHistory, VisitLine, What},
    traps::Trace,
};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use time::Date;
use uuid::Uuid;

use crate::trail::name_page;
use crate::words::t;
use crate::{
    dates,
    filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, PersonFilter, QuadrantFilter},
    inventory::amount,
    measures::{count, distance},
    parts::{CenterChoice, Nothing, Remote, remote, work},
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
        <header class="title"><h1>{t!("Historial")}</h1><div class="actions"><Show when=move || code.get().is_empty()><CenterChoice /></Show></div></header>
        <Scan label=t!("Código del punto, la ovitrampa, la papeleta o la bolsa") action=t!("Buscar") value=typed found message="" />
        <Show when=move || !code.get().is_empty() fallback=|| view! { <AllVisits /> }>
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

/// Every visit of the center, without knowing any code.
#[component]
fn AllVisits() -> impl IntoView {
    let work = work();
    let (from, to) = (Filter::new("from"), Filter::new("to"));
    let (quadrant, person) = (Filter::new("quadrant"), Filter::new("person"));
    let (finding, void) = (Filter::new("finding"), Filter::new("void"));
    let filters = Filters::new([from, to, quadrant, person, finding, void]);
    let of = InCenter::new(&[quadrant, person]);
    let visits: Pages<VisitLine> =
        Pages::new(work, move || work.center().map(|id| format!("/api/visits?center_id={id}{}", filters.query())));
    let findings = Finding::ALL.map(|finding| (finding.as_str(), finding_name(finding)));
    view! {
        <FilterBar filters>
            <Period from to />
            <QuadrantFilter of filter=quadrant />
            <PersonFilter of filter=person />
            <Few label=t!("Resultado") filter=finding options=findings />
            <Few label=t!("Estado") filter=void any=t!("Válidas") options=[("only", t!("Anuladas")), ("also", t!("Todas"))] />
        </FilterBar>
        {visits
            .show(move |visits| {
                if visits.is_empty() {
                    let text = if filters.any() { t!("Ninguna visita coincide.") } else { t!("Aquí aparecerán las visitas del centro.") };
                    return view! { <Nothing text /> }.into_any();
                }
                view! { <Lines visits /> }.into_any()
            })}
    }
}

fn finding_name(finding: Finding) -> &'static str {
    match finding {
        Finding::WithEggs => t!("Con huevos"),
        Finding::WithoutEggs => t!("Sin huevos"),
        Finding::Closed => t!("Casa cerrada"),
        Finding::Damaged => t!("Ovitrampa dañada"),
        Finding::Lost => t!("Ovitrampa perdida"),
        Finding::Installed => t!("Ovitrampa instalada"),
        Finding::Removed => t!("Ovitrampa retirada"),
    }
}

/// Under the day they happened.
#[component]
fn Lines(visits: Vec<VisitLine>) -> impl IntoView {
    let mut days: Vec<(Date, Vec<VisitLine>)> = Vec::new();
    for visit in visits {
        let day = dates::day_of(visit.at);
        match days.last_mut().filter(|(last, _)| *last == day) {
            Some((_, list)) => list.push(visit),
            None => days.push((day, vec![visit])),
        }
    }
    let days = days
        .into_iter()
        .map(|(day, visits)| {
            let rows = visits.into_iter().map(|visit| view! { <Line visit /> }).collect_view();
            view! {
                <tbody>
                    <tr class="day"><th scope="colgroup" colspan="6">{dates::full(day)}</th></tr>
                    {rows}
                </tbody>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">{t!("Hora")}</th>
                        <th scope="col">{t!("Punto")}</th>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Persona")}</th>
                        <th scope="col">{t!("Resultado")}</th>
                        <th scope="col">{t!("Bolsa")}</th>
                    </tr>
                </thead>
                {days}
            </table>
        </div>
    }
}

#[component]
fn Line(visit: VisitLine) -> impl IntoView {
    let finding = match &visit.outcome {
        Outcome::Collected { has_eggs: true, .. } => Finding::WithEggs,
        Outcome::Collected { has_eggs: false, .. } => Finding::WithoutEggs,
        Outcome::Closed => Finding::Closed,
        Outcome::Damaged => Finding::Damaged,
        Outcome::Lost => Finding::Lost,
        Outcome::Installed => Finding::Installed,
        Outcome::Removed => Finding::Removed,
    };
    let counted = visit.eggs.map(|eggs| count(eggs.unsigned_abs() as usize, t!("huevo"), t!("huevos")));
    let bag = match visit.outcome {
        Outcome::Collected { bag_code, .. } => bag_code,
        _ => "–".to_owned(),
    };
    view! {
        <tr class:undone=visit.is_void>
            <td data-label=t!("Hora")>{dates::hour(visit.at)}</td>
            <td data-label=t!("Punto")>
                <span class="two">
                    <a class="open" href=format!("/historial/visita/{}", visit.visit_id)><strong>{visit.point_name}</strong></a>
                    <span class="code soft">{visit.point_code}</span>
                </span>
            </td>
            <td data-label=t!("Cuadrante") class="code">{visit.quadrant_code.unwrap_or("–".to_owned())}</td>
            <td data-label=t!("Persona")>{visit.person_name}</td>
            <td data-label=t!("Resultado")>
                <span class="two">
                    <span class="what">{finding_name(finding)}</span>
                    {counted.map(|eggs| view! { <span class="soft">{t!("{eggs} en el conteo")}</span> })}
                    {visit.is_void.then(|| view! { <span class="badge">{t!("Anulada")}</span> })}
                </span>
            </td>
            <td data-label=t!("Bolsa") class="code">{bag}</td>
        </tr>
    }
}

#[component]
fn Visit(visit: VisitHistory, voiding: RwSignal<Option<Uuid>>) -> impl IntoView {
    let id = visit.visit_id;
    let (is_void, name, made) = (visit.is_void, visit.point_name.clone(), dates::moment(visit.at));
    let code = match &visit.bag_code {
        Some(bag) => t!("{}, bolsa {bag}", visit.point_code),
        None => visit.point_code.clone(),
    };
    view! {
        <section class="visit-history" class:is-void=is_void>
            <header class="title">
                <div class="two"><h2>{made}</h2><span>{name}" "<span class="code soft">{code}</span></span></div>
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

//! Visits that need someone to look at them, and when that happens.

use aedes_domain::results::{AcceptProblem, Problem, ProblemKind, Settings};
use leptos::prelude::*;
use leptos_router::components::A;
use uuid::Uuid;

use crate::{
    api, dates,
    feedback::tell,
    parts::{CenterChoice, Form, Remote, Sending, WithReason, count, remote, work},
};

fn explain(problem: &Problem) -> String {
    let amount = problem.amount.abs().round() as usize;
    match problem.kind {
        ProblemKind::Far if amount >= 1000 => {
            format!("La visita se guardó a {:.1} km del punto", problem.amount / 1000.0)
        }
        ProblemKind::Far => format!("La visita se guardó a {} del punto", count(amount, "metro", "metros")),
        ProblemKind::Nowhere if amount == 0 => "La visita se guardó sin ubicación".to_owned(),
        ProblemKind::Nowhere => {
            format!("La ubicación de la visita es imprecisa. Puede estar a {} de ahí", count(amount, "metro", "metros"))
        }
        ProblemKind::Clock => format!(
            "El reloj del teléfono iba {} {}",
            count(amount, "minuto", "minutos"),
            if problem.amount < 0.0 { "atrasado" } else { "adelantado" },
        ),
        ProblemKind::Eggs if amount == 0 => "En campo vieron huevos y en el conteo no hay".to_owned(),
        ProblemKind::Eggs => format!("En campo no vieron huevos y el conteo tiene {}", crate::parts::number(amount)),
        ProblemKind::Late => format!(
            "La bolsa {} no ha llegado al laboratorio. Se recolectó hace {}",
            problem.bag_code.as_deref().unwrap_or_default(),
            if amount < 72 { count(amount, "hora", "horas") } else { count(amount / 24, "día", "días") },
        ),
    }
}

/// How the history names a problem that someone accepted.
pub fn accepted(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::Far => "Aceptó la distancia al punto",
        ProblemKind::Nowhere => "Aceptó que no hay una ubicación precisa",
        ProblemKind::Clock => "Aceptó la hora del teléfono",
        ProblemKind::Eggs => "Aceptó la diferencia entre campo y laboratorio",
        ProblemKind::Late => "Aceptó la tardanza de la bolsa",
    }
}

#[component]
pub fn Reviews() -> impl IntoView {
    let work = work();
    let voiding = RwSignal::new(None::<Uuid>);
    // The number in the menu can be old.
    work.problems.reload();
    view! {
        <header class="title"><h1>"Visitas por revisar"</h1><div class="actions"><CenterChoice /></div></header>
        {work
            .problems
            .show(move |problems| {
                if problems.total == 0 {
                    return view! { <p>"Todo está revisado."</p> }.into_any();
                }
                let hidden = problems.total as usize - problems.newest.len();
                let rows = problems.newest.into_iter().map(|problem| view! { <Row problem voiding /> }).collect_view();
                view! {
                    <ul class="rows">{rows}</ul>
                    {(hidden > 0)
                        .then(|| view! { <p class="soft">{format!("Se muestran las más recientes. Faltan {} más.", crate::parts::number(hidden))}</p> })}
                }
                .into_any()
            })}
        {move || {
            voiding
                .get()
                .map(|visit| {
                    let done = Callback::new(move |()| work.problems.reload());
                    view! { <VoidVisit visit done close=Callback::new(move |()| voiding.set(None)) /> }
                })
        }}
    }
}

#[component]
fn Row(problem: Problem, voiding: RwSignal<Option<Uuid>>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let (visit_id, kind) = (problem.visit_id, problem.kind);
    let accept = move |_| {
        let body = AcceptProblem { visit_id, kind };
        sending.run(async move { api::post::<()>("/api/problems/accept", &body).await }, move |()| {
            work.problems.reload();
            tell("Visita aceptada");
        });
    };
    let code = problem.bag_code.clone().unwrap_or_else(|| problem.point_code.clone());
    view! {
        <li class="row">
            <span class="two">
                <strong>{explain(&problem)}</strong>
                <span class="soft">
                    {format!("{} ({}). {}, {}", problem.point_name, problem.point_code, problem.person_name, dates::moment(problem.at))}
                </span>
                <span class="problem" role="alert">{sending.message}</span>
            </span>
            <span class="end">
                <A href=format!("/historial/{code}")>"Historial"</A>
                <button class="quiet" on:click=move |_| voiding.set(Some(visit_id))>"Anular visita"</button>
                <button class="secondary" disabled=sending.busy on:click=accept>"Está bien"</button>
            </span>
        </li>
    }
}

#[component]
pub fn VoidVisit(visit: Uuid, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    view! {
        <WithReason
            title="Anular visita"
            told="Visita anulada"
            text="Sale de los resultados y se queda en el historial. Si hay que repetirla, asígnala para otro día."
            path=format!("/api/visits/{visit}/void")
            done
            close
        />
    }
}

#[component]
pub fn Rules() -> impl IntoView {
    let settings: Remote<Settings> = remote(work().state, || Some("/api/settings".to_owned()));
    view! {
        <header class="title"><h1>"Ajustes"</h1></header>
        {settings.show(|settings| view! { <RulesForm settings /> })}
    }
}

#[component]
fn RulesForm(settings: Settings) -> impl IntoView {
    let sending = Sending::new(work().state);
    let distance = RwSignal::new(settings.max_distance_m.to_string());
    let clock = RwSignal::new(settings.max_clock_min.to_string());
    let bag = RwSignal::new(settings.max_bag_hours.to_string());
    let routes = RwSignal::new(settings.route_days.to_string());
    let goal = RwSignal::new(settings.daily_goal.to_string());
    let work_days = RwSignal::new(settings.work_days);
    let terms = RwSignal::new(settings.loan_terms);
    let submit = move || {
        let read = |value: RwSignal<String>| value.get_untracked().trim().parse().unwrap_or(0);
        let body = Settings {
            max_distance_m: read(distance),
            max_clock_min: read(clock),
            max_bag_hours: read(bag),
            route_days: read(routes),
            daily_goal: read(goal),
            work_days: work_days.get_untracked(),
            loan_terms: terms.get_untracked(),
        };
        sending.run(async move { api::put::<()>("/api/settings", &body).await }, |()| tell("Ajustes guardados."));
    };
    let row = |id: &'static str,
               text: &'static str,
               unit: &'static str,
               value: RwSignal<String>,
               limits: (&'static str, &'static str)| {
        view! {
            <div class="row">
                <label for=id>{text}</label>
                <span class="end">
                    <input id=id type="number" min=limits.0 max=limits.1 required bind:value=value />
                    <span class="unit">{unit}</span>
                </span>
            </div>
        }
    };
    let days = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"]
        .into_iter()
        .zip(0_i16..)
        .map(|(name, day)| {
            let toggle = move |_| {
                work_days.update(|days| {
                    let before = days.len();
                    days.retain(|d| *d != day);
                    if days.len() == before {
                        days.push(day);
                    }
                });
            };
            view! {
                <button
                    type="button"
                    class="chip"
                    aria-pressed=move || work_days.with(|days| days.contains(&day)).to_string()
                    on:click=toggle
                >
                    {name}
                </button>
            }
        })
        .collect_view();
    view! {
        <div class="narrow">
        <h2>"Pedir revisión cuando"</h2>
        <Form sending action="Guardar ajustes" submit>
            <div class="rows">
                {row("distance", "La visita se guarda lejos del punto, a más de", "metros", distance, ("10", "5000"))}
                {row("clock", "El reloj del teléfono está mal por más de", "minutos", clock, ("1", "1440"))}
                {row("bag", "La bolsa no llega al laboratorio en", "horas", bag, ("1", "720"))}
            </div>
            <h2>"Asignación"</h2>
            <div class="rows">
                {row("goal", "Meta de cada persona por día", "puntos", goal, ("1", "500"))}
                <fieldset class="row">
                    <legend>"Días de trabajo"</legend>
                    <span class="chips">{days}</span>
                </fieldset>
            </div>
            <h2>"Recorridos"</h2>
            <div class="rows">
                {row("routes", "Borrar la ruta de cada jornada después de", "días", routes, ("1", "3650"))}
            </div>
            <h2>"Motos"</h2>
            <div class="field">
                <label for="loan-terms">"Texto de la carta responsiva"</label>
                <textarea id="loan-terms" rows="8" minlength="10" maxlength="5000" required bind:value=terms></textarea>
                <p class="soft">"Se usa en las cartas nuevas. Las que ya se hicieron conservan su texto."</p>
            </div>
        </Form>
        </div>
    }
}

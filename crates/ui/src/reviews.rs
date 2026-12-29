//! Visits that need someone to look at them, and when that happens.

use aedes_domain::results::{AcceptProblem, Problem, ProblemKind, Settings};
use leptos::prelude::*;
use leptos_router::components::A;
use uuid::Uuid;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    measures::{count, distance, length_read, length_unit, length_written},
    parts::{CenterChoice, DaysChoice, Form, Remote, Sending, WithReason, remote, work},
    region::is_imperial,
};

fn explain(problem: &Problem) -> String {
    let amount = problem.amount.abs().round() as usize;
    match problem.kind {
        ProblemKind::Far => t!("La visita se guardó a {} del punto", distance(problem.amount)),
        ProblemKind::Nowhere if amount == 0 => t!("La visita se guardó sin ubicación").to_owned(),
        ProblemKind::Nowhere => {
            t!("La ubicación de la visita es imprecisa. Puede estar a {} de ahí", distance(problem.amount))
        }
        ProblemKind::Clock => t!(
            "El reloj del teléfono iba {} {}",
            count(amount, t!("minuto"), t!("minutos")),
            if problem.amount < 0.0 { t!("atrasado") } else { t!("adelantado") },
        ),
        ProblemKind::Eggs if amount == 0 => t!("En campo vieron huevos y en el conteo no hay").to_owned(),
        ProblemKind::Eggs => t!("En campo no vieron huevos y el conteo tiene {}", crate::measures::number(amount)),
        ProblemKind::Late => t!(
            "La bolsa {} no ha llegado al laboratorio. Se recolectó hace {}",
            problem.bag_code.as_deref().unwrap_or_default(),
            if amount < 72 {
                count(amount, t!("hora"), t!("horas"))
            } else {
                count(amount / 24, t!("día"), t!("días"))
            },
        ),
    }
}

/// How the history names a problem that someone accepted.
pub fn accepted(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::Far => t!("Aceptó la distancia al punto"),
        ProblemKind::Nowhere => t!("Aceptó que no hay una ubicación precisa"),
        ProblemKind::Clock => t!("Aceptó la hora del teléfono"),
        ProblemKind::Eggs => t!("Aceptó la diferencia entre campo y laboratorio"),
        ProblemKind::Late => t!("Aceptó la tardanza de la bolsa"),
    }
}

#[component]
pub fn Reviews() -> impl IntoView {
    let work = work();
    let voiding = RwSignal::new(None::<Uuid>);
    // The number in the menu can be old.
    work.problems.reload();
    view! {
        <header class="title"><h1>{t!("Visitas por revisar")}</h1><div class="actions"><CenterChoice /></div></header>
        {work
            .problems
            .show(move |problems| {
                if problems.total == 0 {
                    return view! { <p>{t!("Todo está revisado.")}</p> }.into_any();
                }
                let hidden = problems.total as usize - problems.newest.len();
                let rows = problems.newest.into_iter().map(|problem| view! { <Row problem voiding /> }).collect_view();
                view! {
                    <ul class="rows">{rows}</ul>
                    {(hidden > 0)
                        .then(|| view! { <p class="soft">{t!("Se muestran las más recientes. Faltan {} más.", crate::measures::number(hidden))}</p> })}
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
            tell(t!("Visita aceptada"));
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
                <A href=format!("/historial/{code}")>{t!("Historial")}</A>
                <button class="quiet" on:click=move |_| voiding.set(Some(visit_id))>{t!("Anular visita")}</button>
                <button class="secondary" disabled=sending.busy on:click=accept>{t!("Está bien")}</button>
            </span>
        </li>
    }
}

#[component]
pub fn VoidVisit(visit: Uuid, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    view! {
        <WithReason
            title=t!("Anular visita")
            told=t!("Visita anulada")
            text=t!("Sale de los resultados y se queda en el historial. Si hay que repetirla, asígnala para otro día.")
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
        <header class="title"><h1>{t!("Ajustes")}</h1></header>
        {settings.show(|settings| view! { <RulesForm settings /> })}
    }
}

#[component]
fn RulesForm(settings: Settings) -> impl IntoView {
    let sending = Sending::new(work().state);
    let far = RwSignal::new(length_written(settings.max_distance_m).to_string());
    let clock = RwSignal::new(settings.max_clock_min.to_string());
    let bag = RwSignal::new(settings.max_bag_hours.to_string());
    let routes = RwSignal::new(settings.route_days.to_string());
    let goal = RwSignal::new(settings.daily_goal.to_string());
    let work_days = RwSignal::new(settings.work_days);
    let terms = RwSignal::new(settings.loan_terms);
    let submit = move || {
        let read = |value: RwSignal<String>| value.get_untracked().trim().parse().unwrap_or(0);
        let body = Settings {
            max_distance_m: length_read(read(far)),
            max_clock_min: read(clock),
            max_bag_hours: read(bag),
            route_days: read(routes),
            daily_goal: read(goal),
            work_days: work_days.get_untracked(),
            loan_terms: terms.get_untracked(),
        };
        sending.run(async move { api::put::<()>("/api/settings", &body).await }, |()| tell(t!("Ajustes guardados.")));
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
    view! {
        <div class="narrow">
        <h2>{t!("Pedir revisión cuando")}</h2>
        <Form sending action=t!("Guardar ajustes") submit>
            <div class="rows">
                {row("distance", t!("La visita se guarda lejos del punto, a más de"), length_unit(), far, if is_imperial() { ("40", "16400") } else { ("10", "5000") })}
                {row("clock", t!("El reloj del teléfono está mal por más de"), t!("minutos"), clock, ("1", "1440"))}
                {row("bag", t!("La bolsa no llega al laboratorio en"), t!("horas"), bag, ("1", "720"))}
            </div>
            <h2>{t!("Asignación")}</h2>
            <div class="rows">
                {row("goal", t!("Meta de cada persona por día"), t!("puntos"), goal, ("1", "500"))}
                <fieldset class="row">
                    <legend>{t!("Días de trabajo")}</legend>
                    <DaysChoice days=work_days />
                </fieldset>
            </div>
            <h2>{t!("Recorridos")}</h2>
            <div class="rows">
                {row("routes", t!("Borrar la ruta de cada jornada después de"), t!("días"), routes, ("1", "3650"))}
            </div>
            <h2>{t!("Motos")}</h2>
            <div class="field">
                <label for="loan-terms">{t!("Texto de la carta responsiva")}</label>
                <textarea id="loan-terms" rows="8" minlength="10" maxlength="5000" required bind:value=terms></textarea>
                <p class="soft">{t!("Se usa en las cartas nuevas. Las que ya se hicieron conservan su texto.")}</p>
            </div>
        </Form>
        </div>
    }
}

//! Visits that need someone to look at them, and when that happens.

use aedes_domain::results::{AcceptProblem, Problem, ProblemKind, Review, Settings};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use uuid::Uuid;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    history::Record,
    map::{Mark, PointMap},
    measures::{count, distance, length_read, length_unit, length_written},
    parts::{CenterChoice, DaysChoice, Form, Nothing, Remote, Sending, Shape, WithReason, remote, work},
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

/// A visit can have several problems, and it is reviewed once.
fn by_visit(problems: Vec<Problem>) -> Vec<Vec<Problem>> {
    let mut visits: Vec<Vec<Problem>> = Vec::new();
    for problem in problems {
        match visits.last_mut() {
            Some(visit) if visit[0].visit_id == problem.visit_id => visit.push(problem),
            _ => visits.push(vec![problem]),
        }
    }
    visits
}

#[component]
pub fn Reviews() -> impl IntoView {
    let work = work();
    // The number in the menu can be old.
    work.problems.reload();
    view! {
        <header class="title"><h1>{t!("Visitas por revisar")}</h1><div class="actions"><CenterChoice /></div></header>
        {work
            .problems
            .show(move |problems| {
                if problems.total == 0 {
                    return view! { <Nothing text=t!("Todo está revisado.") icon=DONE /> }.into_any();
                }
                let visits = by_visit(problems.newest);
                let hidden = (problems.total as usize).saturating_sub(visits.len());
                let rows = visits.into_iter().map(|problems| view! { <Row problems /> }).collect_view();
                view! {
                    <ul class="rows">{rows}</ul>
                    {(hidden > 0)
                        .then(|| view! { <p class="soft">{t!("Se muestran las más recientes. Faltan {} más.", crate::measures::number(hidden))}</p> })}
                }
                .into_any()
            })}
    }
}

const DONE: &str = "M20 7 10 17l-5-5";

#[component]
fn Row(problems: Vec<Problem>) -> impl IntoView {
    let first = problems[0].clone();
    let what = problems.iter().map(|problem| view! { <strong>{explain(problem)}</strong> }).collect_view();
    view! {
        <li>
            <a class="row" href=format!("/revisar/{}", first.visit_id)>
                <span class="two">
                    {what}
                    <span class="soft">{format!("{} ({}). {}", first.point_name, first.point_code, first.person_name)}</span>
                </span>
                <time class="end">{dates::moment(first.at)}</time>
            </a>
        </li>
    }
}

/// One visit: what looks wrong, where it was, everything that happened, and the answer.
#[component]
pub fn ReviewPage() -> impl IntoView {
    let work = work();
    let params = use_params_map();
    let review: Remote<Review> = remote(work.state, move || {
        params.with(|p| p.get("visit")).map(|id| format!("/api/problems/{}", js_sys::encode_uri_component(&id)))
    });
    view! { {review.show_after(Shape::Text, move |review| view! { <OneReview review /> })} }
}

#[component]
fn OneReview(review: Review) -> impl IntoView {
    let work = work();
    let Review { visit, problems, point, saved } = review;
    let id = visit.visit_id;
    let sending = Sending::new(work.state);
    let voiding = RwSignal::new(false);
    let navigate = use_navigate();
    // To answer many of them, the next one opens on its own.
    let go_on = Callback::new(move |()| {
        let waiting: Vec<_> =
            work.problems.value().into_iter().flat_map(|list| list.newest).map(|p| p.visit_id).collect();
        let after = waiting.iter().rposition(|visit| *visit == id).map_or(0, |last| last + 1);
        let next = waiting[after..].iter().chain(&waiting).find(|visit| **visit != id);
        work.problems.reload();
        navigate(&next.map_or("/revisar".to_owned(), |next| format!("/revisar/{next}")), Default::default());
    });
    let kinds: Vec<_> = problems.iter().map(|problem| problem.kind).collect();
    let approve = move |_| {
        let body = AcceptProblem { visit_id: id, kinds: kinds.clone() };
        sending.run(async move { api::post::<()>("/api/problems/accept", &body).await }, move |()| {
            tell(t!("Visita aprobada"));
            go_on.run(());
        });
    };
    let mark = |id: &str, name: &str, (lat, lon): (f64, f64), look| Mark {
        id: id.to_owned(),
        code: name.to_owned(),
        lat,
        lon,
        look,
    };
    let mut marks = vec![mark("point", &visit.point_code, point, "assigned")];
    marks.extend(saved.map(|saved| mark("saved", t!("Donde se guardó"), saved, "alert")));
    let marks = Signal::stored(marks);
    let is_pending = !problems.is_empty();
    let is_void = visit.is_void;
    let made = problems.first().map(|problem| {
        view! {
            <dl class="facts plain">
                <dt>{t!("Fecha")}</dt><dd>{dates::full(dates::day_of(problem.at))}</dd>
                <dt>{t!("Hora")}</dt><dd>{dates::hour(problem.at)}</dd>
                <dt>{t!("Persona")}</dt><dd>{problem.person_name.clone()}</dd>
            </dl>
        }
    });
    let what = problems.iter().map(|problem| view! { <li>{explain(problem)}</li> }).collect_view();
    let history = format!("/historial/{}", visit.bag_code.as_ref().unwrap_or(&visit.point_code));
    let code = match &visit.bag_code {
        Some(bag) => t!("{}, bolsa {bag}", visit.point_code),
        None => visit.point_code.clone(),
    };
    view! {
        <header class="title">
            <div class="two">
                <h1>{visit.point_name.clone()}</h1>
                <span class="code soft">{code}</span>
            </div>
            {is_pending
                .then(|| {
                    view! {
                        <div class="actions">
                            <button class="quiet" disabled=sending.busy on:click=move |_| voiding.set(true)>{t!("Anular visita")}</button>
                            <button class="primary" disabled=sending.busy on:click=approve>{t!("Aprobar visita")}</button>
                        </div>
                    }
                })}
        </header>
        <div class="incident">
            <section class="stack">
                <Show when=move || !sending.message.get().is_empty()>
                    <p class="message" role="alert">{sending.message}</p>
                </Show>
                {if is_pending {
                    view! { <ul class="notice asks">{what}</ul> }.into_any()
                } else if is_void {
                    view! { <p class="notice">{t!("Esta visita está anulada.")}</p> }.into_any()
                } else {
                    view! { <p class="notice">{t!("Esta visita ya está revisada.")}</p> }.into_any()
                }}
                {made}
                <div>
                    <PointMap marks close=true pick=Callback::new(|_| ()) />
                    <p class="legend">
                        <span><i class="known"></i>{t!("Punto")}</span>
                        {if saved.is_some() {
                            view! { <span><i class="alert"></i>{t!("Donde se guardó")}</span> }.into_any()
                        } else {
                            view! { <span>{t!("La visita se guardó sin ubicación")}</span> }.into_any()
                        }}
                    </p>
                </div>
            </section>
            <section class="stack">
                <header class="title"><h2>{t!("Qué pasó")}</h2><a href=history>{t!("Ver historial")}</a></header>
                <Record visit />
            </section>
        </div>
        <Show when=move || voiding.get()>
            <VoidVisit visit=id done=go_on close=Callback::new(move |()| voiding.set(false)) />
        </Show>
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
    let work_days = RwSignal::new(settings.work_days);
    let terms = RwSignal::new(settings.loan_terms);
    let submit = move || {
        let read = |value: RwSignal<String>| value.get_untracked().trim().parse().unwrap_or(0);
        let body = Settings {
            max_distance_m: length_read(read(far)),
            max_clock_min: read(clock),
            max_bag_hours: read(bag),
            route_days: read(routes),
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

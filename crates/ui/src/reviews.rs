//! Visits that need someone to look at them, and when that happens.

use aedes_domain::filters::Page;
use aedes_domain::heat::HeatRule;
use aedes_domain::monitoring::Frequency;
use aedes_domain::results::{AcceptProblem, Problem, ProblemKind, Review, Settings};
use aedes_domain::wolbachia::Rule;
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use uuid::Uuid;

use crate::trail::name_page;
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, Pages, Period, PersonFilter, QuadrantFilter, Search},
    history::Record,
    map::{Mark, PointMap},
    measures::{count, decimals, distance, length_read, length_unit, length_written},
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

/// How a filter names what is wrong.
fn problem_name(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::Far => t!("Lejos del punto"),
        ProblemKind::Nowhere => t!("Sin ubicación precisa"),
        ProblemKind::Clock => t!("Hora del teléfono"),
        ProblemKind::Eggs => t!("Campo y conteo no coinciden"),
        ProblemKind::Late => t!("Bolsa que no llega"),
    }
}

/// What the list was searched by goes with each visit, so the next one to answer is also from there.
#[derive(Clone, Copy)]
struct Wanted {
    text: Filter,
    from: Filter,
    to: Filter,
    kind: Filter,
    quadrant: Filter,
    person: Filter,
    all: Filters,
}

impl Wanted {
    fn new() -> Self {
        let [text, from, to, kind, quadrant, person] =
            ["text", "from", "to", "kind", "quadrant", "person"].map(Filter::new);
        let all = Filters::new([text, from, to, kind, quadrant, person]);
        Self { text, from, to, kind, quadrant, person, all }
    }

    fn page(self, visit: Option<Uuid>) -> String {
        let page = visit.map_or("/revisar".to_owned(), |visit| format!("/revisar/{visit}"));
        let query = untrack(|| self.all.query());
        if query.is_empty() { page } else { format!("{page}?{}", &query[1..]) }
    }
}

#[component]
pub fn Reviews() -> impl IntoView {
    let work = work();
    let wanted = Wanted::new();
    let of = InCenter::new(&[wanted.quadrant, wanted.person]);
    let list: Pages<Vec<Problem>> =
        Pages::new(work, move || work.center().map(|id| format!("/api/problems?center_id={id}{}", wanted.all.query())));
    // The number in the menu can be old.
    work.problems.reload();
    let kinds = ProblemKind::ALL.map(|kind| (kind.as_str(), problem_name(kind)));
    view! {
        <header class="title"><h1>{t!("Visitas por revisar")}</h1><div class="actions"><CenterChoice /></div></header>
        <FilterBar filters=wanted.all>
            <Search filter=wanted.text label=t!("Buscar visita") placeholder=t!("Punto, bolsa o persona") />
            <Period from=wanted.from to=wanted.to />
            <Few label=t!("Qué revisar") filter=wanted.kind any=t!("Todo") options=kinds />
            <QuadrantFilter of filter=wanted.quadrant />
            <PersonFilter of filter=wanted.person />
        </FilterBar>
        <p class="soft">{t!("Son las visitas de los últimos 60 días.")}</p>
        {list
            .show(move |visits| {
                if visits.is_empty() {
                    return if wanted.all.any() {
                        view! { <Nothing text=t!("Ninguna visita coincide.") /> }.into_any()
                    } else {
                        view! { <Nothing text=t!("Todo está revisado.") icon=DONE /> }.into_any()
                    };
                }
                let rows = visits
                    .into_iter()
                    .filter(|problems| !problems.is_empty())
                    .map(|problems| view! { <Row href=wanted.page(Some(problems[0].visit_id)) problems /> })
                    .collect_view();
                view! { <ul class="rows">{rows}</ul> }.into_any()
            })}
    }
}

const DONE: &str = "M20 7 10 17l-5-5";

#[component]
fn Row(href: String, problems: Vec<Problem>) -> impl IntoView {
    let first = problems[0].clone();
    let what = problems.iter().map(|problem| view! { <strong>{explain(problem)}</strong> }).collect_view();
    view! {
        <li>
            <a class="row" href=href>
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
    let wanted = Wanted::new();
    let looking = Sending::new(work.state);
    let go_on = Callback::new(move |()| {
        work.problems.reload();
        let navigate = navigate.clone();
        let Some(center) = work.center() else { return };
        let list = format!("/api/problems?center_id={center}{}", untrack(|| wanted.all.query()));
        looking.run(
            async move {
                let after: Page<Vec<Problem>> = api::get(&format!("{list}&after={id}")).await?;
                if after.rows.is_empty() { api::get(&list).await } else { Ok(after) }
            },
            move |page| {
                let next = page.rows.into_iter().flatten().map(|problem| problem.visit_id).find(|visit| *visit != id);
                navigate(&wanted.page(next), Default::default());
            },
        );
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
    name_page(visit.point_code.clone());
    let mut marks = vec![mark("point", &visit.point_code, point, "assigned")];
    marks.extend(saved.map(|saved| mark("saved", t!("Donde se guardó"), saved, "alert")));
    let marks = Signal::stored(marks);
    let is_pending = !problems.is_empty();
    let is_void = visit.is_void;
    let made = view! {
        <dl class="facts plain">
            <dt>{t!("Fecha")}</dt><dd>{dates::full(dates::day_of(visit.at))}</dd>
            <dt>{t!("Hora")}</dt><dd>{dates::hour(visit.at)}</dd>
            <dt>{t!("Persona")}</dt><dd>{visit.person_name.clone()}</dd>
        </dl>
    };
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
            {(!is_void)
                .then(|| {
                    let approve = is_pending
                        .then(|| {
                            view! {
                                <button class="primary" disabled=sending.busy on:click=approve>{t!("Aprobar visita")}</button>
                            }
                        });
                    view! {
                        <div class="actions">
                            <button class="quiet" disabled=sending.busy on:click=move |_| voiding.set(true)>{t!("Anular visita")}</button>
                            {approve}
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
                    ().into_any()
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
    let rounds = RwSignal::new(settings.release_every_days.to_string());
    let work_days = RwSignal::new(settings.work_days);
    let terms = RwSignal::new(settings.loan_terms);
    let threshold = RwSignal::new(settings.wolbachia.threshold.to_string());
    let periods = RwSignal::new(settings.wolbachia.periods.to_string());
    let sample_size = RwSignal::new(settings.wolbachia.sample_size.to_string());
    let stale_weeks = RwSignal::new(settings.wolbachia.stale_weeks.to_string());
    let before = RwSignal::new(settings.reading.before_days.to_string());
    let releasing = RwSignal::new(settings.reading.releasing_days.to_string());
    let after = RwSignal::new(settings.reading.after_days.to_string());
    let established = RwSignal::new(settings.reading.established_days.to_string());
    let density_gap = RwSignal::new(settings.density_gap_percent.to_string());
    // Empty means the organization has not set a threshold: nothing is called heat until it does.
    let heat_above = RwSignal::new(settings.heat.above_c.map(|above| decimals(above, 1)).unwrap_or_default());
    let heat_weeks = RwSignal::new(settings.heat.weeks_after.to_string());
    let submit = move || {
        let read = |value: RwSignal<String>| value.get_untracked().trim().parse().unwrap_or(0);
        let body = Settings {
            max_distance_m: length_read(read(far)),
            max_clock_min: read(clock),
            max_bag_hours: read(bag),
            route_days: read(routes),
            release_every_days: read(rounds),
            work_days: work_days.get_untracked(),
            loan_terms: terms.get_untracked(),
            reading: Frequency {
                before_days: read(before),
                releasing_days: read(releasing),
                after_days: read(after),
                established_days: read(established),
            },
            density_gap_percent: read(density_gap),
            wolbachia: Rule {
                threshold: read(threshold),
                periods: read(periods),
                sample_size: read(sample_size),
                stale_weeks: read(stale_weeks),
            },
            heat: HeatRule {
                above_c: heat_above.get_untracked().trim().replace(',', ".").parse().ok(),
                weeks_after: read(heat_weeks),
            },
        };
        sending.run(async move { api::put::<()>("/api/settings", &body).await }, |()| tell(t!("Ajustes guardados.")));
    };
    let row = |id: &'static str,
               text: &'static str,
               unit: &'static str,
               value: RwSignal<String>,
               limits: (&'static str, &'static str)| {
        view! {
            <div class="field">
                <label for=id>{text}</label>
                <span class="measured">
                    <input id=id type="number" min=limits.0 max=limits.1 required bind:value=value />
                    <span class="soft">{unit}</span>
                </span>
            </div>
        }
    };
    view! {
        <div class="form-page">
        <Form sending action=t!("Guardar ajustes") submit>
            <h2>{t!("Pedir revisión cuando")}</h2>
                {row("distance", t!("La visita se guarda lejos del punto, a más de"), length_unit(), far, if is_imperial() { ("40", "16400") } else { ("10", "5000") })}
                {row("clock", t!("El reloj del teléfono está mal por más de"), t!("minutos"), clock, ("1", "1440"))}
                {row("bag", t!("La bolsa no llega al laboratorio en"), t!("horas"), bag, ("1", "720"))}
            <h2>{t!("Asignación")}</h2>
            <fieldset class="stack">
                <legend>{t!("Días de trabajo")}</legend>
                <DaysChoice days=work_days />
            </fieldset>
            <h2>{t!("Establecimiento de Wolbachia")}</h2>
                {row("threshold", t!("Un cuadrante está arriba del objetivo con"), "%", threshold, ("1", "100"))}
                {row("periods", t!("Mediciones seguidas para decir que ya se estableció"), t!("mediciones"), periods, ("1", "12"))}
                {row("sample-size", t!("Mosquitos mínimos por semana para que el porcentaje cuente"), t!("mosquitos"), sample_size, ("1", "1000"))}
                {row("stale-weeks", t!("La medición es vieja después de"), t!("semanas"), stale_weeks, ("1", "52"))}
            <h2>{t!("Calor")}</h2>
                <div class="field">
                    <label for="heat-above">{t!("Un día cuenta como calor cuando su máxima llega a")}</label>
                    <span class="measured">
                        <input id="heat-above" type="number" min="20" max="60" step="0.1" bind:value=heat_above />
                        <span class="soft">"°C"</span>
                    </span>
                </div>
                {row("heat-weeks", t!("Una medición se lee junto al calor hasta"), t!("semanas"), heat_weeks, ("1", "52"))}
                <p class="soft">
                    {t!(
                        "Sin un número aquí, la app no marca nada: no hay un valor publicado que sirva de estándar. El caso observado en Cairns fue un día de 43.6 °C, con la prevalencia de Wolbachia baja los meses siguientes. La app solo señala la coincidencia en el tiempo; nunca dice que el calor causó el cambio."
                    )}
                </p>
            <h2>{t!("Liberaciones")}</h2>
                {row("rounds", t!("Se vuelve a cada punto de liberación cada"), t!("días"), rounds, ("1", "365"))}
            <h2>{t!("Lectura de trampas")}</h2>
                {row("read-before", t!("Antes de liberar, se lee cada"), t!("días"), before, ("1", "365"))}
                {row("read-releasing", t!("Mientras se libera, se lee cada"), t!("días"), releasing, ("1", "365"))}
                {row("read-after", t!("Después de liberar, se lee cada"), t!("días"), after, ("1", "365"))}
                {row(
                    "read-established",
                    t!("Con Wolbachia establecida, se lee cada"),
                    t!("días"),
                    established,
                    ("1", "365"),
                )}
                {row(
                    "density-gap",
                    t!("Avisar cuando dos zonas comparadas difieran en trampas por superficie más de"),
                    "%",
                    density_gap,
                    ("1", "100"),
                )}
            <h2>{t!("Recorridos")}</h2>
                {row("routes", t!("Borrar la ruta de cada jornada después de"), t!("días"), routes, ("1", "3650"))}
            <h2>{t!("Motos")}</h2>
            <div class="field whole">
                <label for="loan-terms">{t!("Texto de la carta responsiva")}</label>
                <textarea id="loan-terms" rows="8" minlength="10" maxlength="5000" required bind:value=terms></textarea>
                <p class="soft">{t!("Se usa en las cartas nuevas. Las que ya se hicieron conservan su texto.")}</p>
            </div>
        </Form>
        </div>
    }
}

//! Monitoring quality: how dense the trap network is, how much of it gets read, and how much work is behind
//! each week of figures. Every number is arithmetic over what was saved; the phase and its frequency belong to
//! the organization.

use aedes_domain::{
    filters::Outline,
    monitoring::{AreaMonitoring, NewPhase, Phase, Report, StalePoint, Week},
};
use leptos::prelude::*;
use leptos::web_sys::Event;
use time::Date;
use uuid::Uuid;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    map::{AreaMap, AreaMark, center_map},
    measures::{area_unit, count, number, per_surface, short},
    parts::{CenterChoice, Form, Nothing, Panel, Remote, Sending, Shape, remote, work},
    results::Bars,
};

/// How long ago a quadrant was last read, said the same way in the map and in the table.
fn weeks_ago(weeks: i64) -> String {
    t!("Hace {}", count(weeks.max(0) as usize, t!("semana"), t!("semanas")))
}

/// Weeks the bars show, as the other charts of the app do.
const SHOWN_WEEKS: usize = 12;

fn whole(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

/// `73 %`
fn share(value: f64) -> String {
    format!("{} %", short(value * 100.0))
}

pub fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Before => t!("Antes de liberar"),
        Phase::Releasing => t!("Liberando"),
        Phase::After => t!("Después de liberar"),
        Phase::Established => t!("Establecido"),
    }
}

/// What the map paints: how many traps each area carries, or how long ago it was read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paint {
    Density,
    Waited,
}

#[component]
pub fn Monitoring() -> impl IntoView {
    let work = work();
    let report: Remote<Report> =
        remote(work.state, move || work.center().map(|center| format!("/api/monitoring?center_id={center}")));
    let open = RwSignal::new(None::<Uuid>);
    let is_admin = work.is_admin();
    let start = RwSignal::new(dates::this_week());
    let paint = RwSignal::new(Paint::Density);
    let map = center_map(work, || true);
    view! {
        <header class="title">
            <h1>{t!("Calidad del monitoreo")}</h1>
            <div class="actions">
                <CenterChoice />
            </div>
        </header>
        {move || {
            report
                .show_after(
                    Shape::Figures,
                    move |found| {
                        let outlines = map.value().map(|map| map.quadrants).unwrap_or_default();
                        view! { <Found report=found start paint outlines is_admin open /> }
                    },
                )
                .into_any()
        }}
        {move || {
            open.get()
                .map(|area| {
                    let phase = report
                        .value()
                        .and_then(|found| found.areas.iter().find(|one| one.id == area).map(|one| one.phase))
                        .unwrap_or(Phase::Before);
                    let close = Callback::new(move |()| open.set(None));
                    let done = Callback::new(move |()| report.reload());
                    view! { <PhaseForm area phase done close /> }
                })
        }}
    }
}

#[component]
fn Found(
    report: Report,
    start: RwSignal<Date>,
    paint: RwSignal<Paint>,
    outlines: Vec<Outline>,
    is_admin: bool,
    open: RwSignal<Option<Uuid>>,
) -> impl IntoView {
    if report.areas.is_empty() {
        return view! {
            <Nothing text=t!(
                "Todavía no hay cuadrantes en este centro. Los cuadrantes se dibujan en Territorio."
            ) />
        }
        .into_any();
    }
    let today = report.today;
    view! {
        <Summary report=report.clone() />
        <Weeks weeks=report.weeks.clone() start />
        <Ground areas=report.areas.clone() today paint outlines />
        <Areas areas=report.areas.clone() report=report.clone() is_admin open />
        <Stale stale=report.stale.clone() today />
    }
    .into_any()
}

/// The figures of the whole center: density, reading coverage, what is late and the effort behind it all.
#[component]
fn Summary(report: Report) -> impl IntoView {
    let density = report
        .points_per_km2()
        .map(|per| t!("{} por {}", per_surface(per), area_unit()))
        .unwrap_or_else(|| t!("Sin superficie").to_owned());
    let density = if report.loose_points > 0 {
        t!("{}, {} trampas sin manzana", density, number(whole(report.loose_points.into())))
    } else {
        density
    };
    let coverage = report.coverage().map(share).unwrap_or_else(|| t!("Sin trampas").to_owned());
    // The note of the figure says where the late traps are, not how the quadrants pace themselves: a reader
    // who sees eight late traps and "no quadrant is behind" in the same tile believes neither.
    let areas: std::collections::BTreeSet<&str> =
        report.stale.iter().filter_map(|point| point.area_code.as_deref()).collect();
    let drift = if report.stale.is_empty() {
        t!("Ninguna lleva sin leerse más de lo que pide su fase").to_owned()
    } else {
        t!("En {}", count(areas.len(), t!("cuadrante"), t!("cuadrantes")))
    };
    let stale = number(report.stale.len());
    let figure = |title: &str, value: String, note: String| {
        view! {
            <div class="figure">
                <dt>{title.to_owned()}</dt>
                <dd><strong>{value}</strong></dd>
                <dd class="soft">{note}</dd>
            </div>
        }
    };
    view! {
        <dl class="figures">
            {figure(
                t!("Trampas del centro"),
                number(whole(report.points().into())),
                density,
            )}
            {figure(
                t!("Lecturas hechas"),
                coverage,
                t!("De lo que se pudo leer en las últimas 52 semanas").to_owned(),
            )}
            {figure(t!("Trampas rezagadas"), stale, drift)}
            {figure(
                t!("Ovitrampas revisadas"),
                number(whole(report.visits())),
                t!("{} papeletas recogidas", number(whole(report.collected()))).to_owned(),
            )}
            {figure(
                t!("Mosquitos analizados"),
                number(whole(report.mosquitoes())),
                t!("En {} muestras", number(whole(report.samples()))),
            )}
        </dl>
        <p class="soft">
            {t!(
                "Una trampa está rezagada cuando lleva sin leerse más de lo que pide su fase. La app no decide cuántas trampas ni cada cuántos días: eso se configura en Ajustes."
            )}
        </p>
    }
}

/// Week by week: how much of the network was read, and how many mosquitoes were screened.
#[component]
fn Weeks(weeks: Vec<Week>, start: RwSignal<Date>) -> impl IntoView {
    // The figures above cover the year; the bars show the last weeks, as every other chart of the app does.
    let weeks: Vec<Week> = weeks.into_iter().rev().take(SHOWN_WEEKS).rev().collect();
    let read: Vec<(Date, Option<f64>)> =
        weeks.iter().map(|week| (week.week_start, week.coverage().map(|part| part * 100.0))).collect();
    let notes: Vec<(Date, String)> = weeks
        .iter()
        .map(|week| {
            (
                week.week_start,
                t!("{} de {} trampas", number(whole(week.read.into())), number(whole(week.points.into()))),
            )
        })
        .collect();
    let screened: Vec<(Date, Option<f64>)> =
        weeks.iter().map(|week| (week.week_start, Some(week.mosquitoes as f64))).collect();
    let samples: Vec<(Date, String)> =
        weeks.iter().map(|week| (week.week_start, t!("{} muestras", number(whole(week.samples.into()))))).collect();
    view! {
        <section class="stack">
            <Bars title=t!("Trampas leídas") unit="%" top=Some(100.0) values=read start notes />
            <Bars title=t!("Mosquitos analizados") unit="" top=None values=screened start notes=samples />
            <p class="soft">
                {t!(
                    "Una semana que nadie leyó vale cero, no falta. Debajo de cada barra está el esfuerzo que hay detrás de la cifra."
                )}
            </p>
        </section>
    }
}

/// The map, painted by how many traps each quadrant carries, or by how long ago it was read.
#[component]
fn Ground(areas: Vec<AreaMonitoring>, today: Date, paint: RwSignal<Paint>, outlines: Vec<Outline>) -> impl IntoView {
    if outlines.is_empty() {
        return ().into_any();
    }
    // What counts as a dense enough network is a decision of each programme, so the map only says how many.
    let most = areas.iter().filter_map(|area| area.points_per_km2()).fold(0.0, f64::max);
    let marks = Signal::derive({
        let (areas, outlines) = (areas.clone(), outlines.clone());
        move || {
            let which = paint.get();
            outlines
                .iter()
                .map(|outline| {
                    let found = areas.iter().find(|area| area.id == outline.id);
                    let (look, note) = found.map_or(("far", String::new()), |area| match which {
                        Paint::Density => match area.points_per_km2() {
                            Some(per) if per >= most * 0.66 && per > 0.0 => ("good", short(per)),
                            Some(per) if per > 0.0 => ("warn", short(per)),
                            Some(_) => ("bad", t!("Sin trampas").to_owned()),
                            None => ("bad", t!("Sin superficie").to_owned()),
                        },
                        Paint::Waited => match area.weeks_since_read(today) {
                            Some(0) => ("good", t!("Esta semana").to_owned()),
                            Some(weeks) if weeks <= 2 => ("warn", weeks_ago(weeks)),
                            Some(weeks) => ("bad", weeks_ago(weeks)),
                            None => ("bad", t!("Nunca").to_owned()),
                        },
                    });
                    AreaMark::new(outline, look, note)
                })
                .collect::<Vec<_>>()
        }
    });
    let focus = Signal::derive(String::new);
    let choice = |which: Paint, label: String| {
        view! {
            <button
                type="button"
                aria-pressed=move || (paint.get() == which).to_string()
                on:click=move |_| paint.set(which)
            >
                {label}
            </button>
        }
    };
    view! {
        <section class="stack">
            <div class="tools" role="group" aria-label=t!("Qué pinta el mapa")>
                {choice(Paint::Density, t!("Trampas por {}", area_unit()))}
                {choice(Paint::Waited, t!("Semanas desde la última lectura").to_owned())}
            </div>
            <AreaMap areas=marks focus />
            <p class="soft">
                {t!(
                    "Cada cuadrante lleva su cifra escrita, no solo su color. El color compara los cuadrantes entre sí: la densidad correcta la decide el programa."
                )}
            </p>
        </section>
    }
    .into_any()
}

/// Every quadrant, with its network, its phase and how it is being read.
#[component]
fn Areas(areas: Vec<AreaMonitoring>, report: Report, is_admin: bool, open: RwSignal<Option<Uuid>>) -> impl IntoView {
    let frequency = report.frequency;
    let rows = areas
        .into_iter()
        .map(|area| {
            let id = area.id;
            let density = area.points_per_km2().map(per_surface).unwrap_or_else(|| t!("—").to_owned());
            let real = area
                .median_interval_days
                .map(|days| t!("{} días", number(whole(days.into()))))
                .unwrap_or_else(|| t!("—").to_owned());
            let wanted = t!("{} días", number(whole(frequency.every_days(area.phase).into())));
            let late = match area.drifts(&frequency) {
                Some(true) => view! { <span class="tag bad">{t!("Va tarde")}</span> }.into_any(),
                Some(false) => view! { <span class="tag good">{t!("Al día")}</span> }.into_any(),
                None => view! { <span class="soft">{t!("Sin dos lecturas")}</span> }.into_any(),
            };
            let (code, km2, points, stale) = (
                area.code.clone(),
                per_surface(area.area_km2()),
                number(whole(area.points.into())),
                number(whole(area.stale_points.into())),
            );
            let phase = phase_name(area.phase);
            view! {
                <tr>
                    <th scope="row">{code}</th>
                    <td class="figures">{km2}</td>
                    <td class="figures">{points}</td>
                    <td class="figures">{density}</td>
                    <td>{phase}</td>
                    <td class="figures">{wanted}</td>
                    <td class="figures">{real}</td>
                    <td>{late}</td>
                    <td class="figures">{stale}</td>
                    {is_admin
                        .then(|| {
                            view! {
                                <td>
                                    <button class="ghost" on:click=move |_| open.set(Some(id))>
                                        {t!("Cambiar")}
                                    </button>
                                </td>
                            }
                        })}
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <caption>{t!("Cuadrantes del centro")}</caption>
                <thead>
                    <tr>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col" class="figures">{area_unit()}</th>
                        <th scope="col" class="figures">{t!("Trampas")}</th>
                        <th scope="col" class="figures">{t!("Trampas por {}", area_unit())}</th>
                        <th scope="col">{t!("Fase")}</th>
                        <th scope="col" class="figures">{t!("Se busca leer cada")}</th>
                        <th scope="col" class="figures">{t!("Se lee cada")}</th>
                        <th scope="col">{t!("Ritmo")}</th>
                        <th scope="col" class="figures">{t!("Rezagadas")}</th>
                        {is_admin.then(|| view! { <th scope="col"><span class="hidden">{t!("Cambiar")}</span></th> })}
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// The points that nobody has read for longer than their phase intends.
#[component]
fn Stale(stale: Vec<StalePoint>, today: Date) -> impl IntoView {
    if stale.is_empty() {
        return view! {
            <p class="soft">{t!("Ninguna trampa lleva sin leerse más de lo que pide su fase.")}</p>
        }
        .into_any();
    }
    let rows = stale
        .into_iter()
        .map(|point| {
            let waited = point
                .weeks_unread(today)
                .map(|weeks| count(weeks.max(0) as usize, t!("semana"), t!("semanas")))
                .unwrap_or_else(|| t!("Nunca se ha leído").to_owned());
            let last = point.last_read_on.map(dates::day).unwrap_or_else(|| t!("—").to_owned());
            let (code, name, area) = (point.code.clone(), point.name.clone(), point.area_code.clone());
            let href = format!("/historial/{}", point.code);
            view! {
                <tr>
                    <th scope="row"><a href=href>{code}</a></th>
                    <td>{name}</td>
                    <td>{area.unwrap_or_else(|| t!("Sin manzana").to_owned())}</td>
                    <td>{last}</td>
                    <td class="figures">{waited}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <caption>{t!("Trampas rezagadas")}</caption>
                <thead>
                    <tr>
                        <th scope="col">{t!("Trampa")}</th>
                        <th scope="col">{t!("Nombre")}</th>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Última lectura")}</th>
                        <th scope="col" class="figures">{t!("Sin leer")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">
            {t!("Las más olvidadas van primero. Cada trampa abre su historial, con todo lo que se ha hecho en ella.")}
        </p>
    }
    .into_any()
}

/// The phase a quadrant is monitored in, which says how often its traps mean to be read.
#[component]
fn PhaseForm(area: Uuid, phase: Phase, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let chosen = RwSignal::new(phase);
    let submit = move || {
        let asked = NewPhase { phase: chosen.get_untracked() };
        let path = format!("/api/monitoring/areas/{area}");
        sending.run(async move { api::put::<()>(&path, &asked).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Cuadrante guardado"));
        });
    };
    let options = Phase::ALL
        .map(|one| {
            view! { <option value=one.as_str() selected=one == phase>{phase_name(one)}</option> }
        })
        .into_iter()
        .collect_view();
    view! {
        <Panel title=t!("Fase del monitoreo") close>
            <Form sending action=t!("Guardar") submit>
                <div class="field">
                    <label for="monitoring-phase">{t!("En qué fase está el cuadrante")}</label>
                    <select
                        id="monitoring-phase"
                        on:change=move |e: Event| {
                            chosen.set(Phase::parse(&event_target_value(&e)).unwrap_or(Phase::Before))
                        }
                    >
                        {options}
                    </select>
                </div>
                <p class="soft">
                    {t!(
                        "La fase no cambia ningún dato: dice cada cuántos días se busca leer las trampas de este cuadrante, y con eso la app avisa cuándo el ritmo real se queda atrás."
                    )}
                </p>
            </Form>
        </Panel>
    }
}

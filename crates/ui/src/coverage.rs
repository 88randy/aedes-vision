//! Coverage: how much ground the center has, how much of it the releases reach, and how closely the rounds kept
//! to the plan. Every figure comes from what was saved; the screen never says what the right density would be.

use aedes_domain::{
    coverage::{AreaCoverage, NewPeople, People, Report, Week},
    filters::Outline,
    releases::Skip,
};
use leptos::prelude::*;
use time::Date;
use uuid::Uuid;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    map::{AreaMap, AreaMark, center_map},
    measures::{area_unit, count, number, per_surface, short},
    parts::{CenterChoice, Check, Form, Nothing, Panel, Remote, Sending, Shape, TextField, remote, work},
    releases::skip_name,
    results::Bars,
};

/// Weeks the bars show, as the other charts of the app do.
const SHOWN_WEEKS: usize = 12;

fn whole(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

/// `73 %`
fn share(value: f64) -> String {
    format!("{} %", short(value * 100.0))
}

/// What the map paints: how much of an area the releases reach, or how long ago they last came.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paint {
    Reached,
    Waited,
}

#[component]
pub fn Coverage() -> impl IntoView {
    let work = work();
    let report: Remote<Report> =
        remote(work.state, move || work.center().map(|center| format!("/api/coverage?center_id={center}")));
    let open = RwSignal::new(None::<Uuid>);
    let is_admin = work.is_admin();
    let start = RwSignal::new(dates::this_week());
    let paint = RwSignal::new(Paint::Reached);
    let map = center_map(work, || true);
    view! {
        <header class="title">
            <h1>{t!("Cobertura del territorio")}</h1>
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
                    let people = report
                        .value()
                        .and_then(|found| found.areas.iter().find(|one| one.id == area).and_then(|one| one.people.clone()));
                    let close = Callback::new(move |()| open.set(None));
                    let done = Callback::new(move |()| report.reload());
                    view! { <PeopleForm area people done close /> }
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
        <Skips report=report.clone() />
        <Ground areas=report.areas.clone() today paint outlines />
        <Areas areas=report.areas.clone() today is_admin open />
    }
    .into_any()
}

/// The figures of the whole center: ground, density, adherence and people.
#[component]
fn Summary(report: Report) -> impl IntoView {
    let missing = report.without_people();
    // The value of every figure is one number on one line; what it is made of goes in the note below it.
    let people =
        report.total_residents().map(|people| number(whole(people))).unwrap_or_else(|| t!("Sin dato").to_owned());
    let homes = report
        .total_households()
        .map(|homes| t!("{} viviendas", number(whole(homes))))
        .unwrap_or_else(|| t!("Sin viviendas capturadas").to_owned());
    let homes = if missing == 0 {
        homes
    } else {
        t!("{}. Faltan {}", homes, count(missing, t!("cuadrante"), t!("cuadrantes")))
    };
    let kept = report
        .median_interval_days()
        .map(|days| t!("{} días", number(whole(days.into()))))
        .unwrap_or_else(|| t!("Sin dos rondas aún").to_owned());
    let planned = t!("Entre rondas. Se busca cada {} días", number(whole(report.release_every_days.into())));
    let figure = |title: &str, value: String, note: String| {
        view! {
            <div class="figure">
                <dt>{title.to_owned()}</dt>
                <dd><strong>{value}</strong></dd>
                <dd class="soft">{note}</dd>
            </div>
        }
    };
    let density = |value: Option<f64>, what: &'static str| {
        value
            .map(|value| t!("{} {} por {}", per_surface(value), what, area_unit()))
            .unwrap_or_else(|| t!("Sin superficie").to_owned())
    };
    let untouched = report.untouched();
    view! {
        <dl class="figures">
            {figure(
                t!("Superficie del centro"),
                t!("{} {}", per_surface(report.total_km2()), area_unit()),
                t!(
                    "{}, {} sin punto de liberación",
                    count(report.quadrants().count(), t!("cuadrante"), t!("cuadrantes")),
                    number(untouched),
                ),
            )}
            {figure(
                t!("Apego al plan"),
                report.adherence().map(share).unwrap_or_else(|| t!("Sin plan").to_owned()),
                t!(
                    "{} planeadas, {} hechas, {} omitidas",
                    number(whole(report.planned().into())),
                    number(whole(report.released().into())),
                    number(whole(report.skipped().into())),
                ),
            )}
            {figure(t!("Ritmo de las rondas"), kept, planned)}
            {figure(
                t!("Cápsulas liberadas"),
                number(whole(report.capsules())),
                density(report.capsules_per_km2(), t!("cápsulas")),
            )}
            {figure(t!("Huevos liberados"), number(whole(report.eggs())), density(report.eggs_per_km2(), t!("huevos")))}
            {figure(t!("Habitantes del territorio"), people, homes)}
        </dl>
        <p class="soft">
            {t!(
                "Las cifras son de las últimas 52 semanas. La app no decide cuál es la densidad correcta: la compara con lo que la organización fijó."
            )}
        </p>
    }
}

/// Week by week: capsules released, and how much of the plan was kept.
#[component]
fn Weeks(weeks: Vec<Week>, start: RwSignal<Date>) -> impl IntoView {
    // The figures above cover the year; the bars show the last weeks, as every other chart of the app does.
    let weeks: Vec<Week> = weeks.into_iter().rev().take(SHOWN_WEEKS).rev().collect();
    let values = weeks.iter().map(|week| (week.week_start, Some(week.capsules as f64))).collect();
    let notes = weeks
        .iter()
        .map(|week| {
            let done = t!(
                "{} de {} puntos",
                number(whole(week.released.into())),
                number(whole(week.planned.max(week.released).into()))
            );
            (week.week_start, done)
        })
        .collect();
    let kept = weeks.iter().map(|week| (week.week_start, week.adherence().map(|share| share * 100.0))).collect();
    view! {
        <section class="stack">
            <Bars title=t!("Cápsulas liberadas") unit="" top=None values start notes />
            <Bars title=t!("Apego al plan") unit="%" top=Some(100.0) values=kept start />
            <p class="soft">
                {t!(
                    "Una semana sin liberaciones vale cero, no falta. Las semanas sin plan no tienen apego que medir."
                )}
            </p>
        </section>
    }
}

/// Why releases were skipped, so the gap in the plan has a reason.
#[component]
fn Skips(report: Report) -> impl IntoView {
    let skips = report.skips();
    if skips.is_empty() {
        return ().into_any();
    }
    let total = report.skipped();
    let rows = skips
        .into_iter()
        .map(|(skip, count): (Skip, i32)| {
            let of_all = if total > 0 { share(f64::from(count) / f64::from(total)) } else { String::new() };
            view! {
                <tr>
                    <th scope="row">{skip_name(skip)}</th>
                    <td class="figures">{number(whole(count.into()))}</td>
                    <td class="figures">{of_all}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <caption>{t!("Liberaciones omitidas, por motivo")}</caption>
                <thead>
                    <tr>
                        <th scope="col">{t!("Motivo")}</th>
                        <th scope="col" class="figures">{t!("Omitidas")}</th>
                        <th scope="col" class="figures">{t!("Del total")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
    .into_any()
}

/// The map, painted by how much of each quadrant the releases reach, or by how long ago they came.
#[component]
fn Ground(areas: Vec<AreaCoverage>, today: Date, paint: RwSignal<Paint>, outlines: Vec<Outline>) -> impl IntoView {
    if outlines.is_empty() {
        return ().into_any();
    }
    let marks = Signal::derive({
        let (areas, outlines) = (areas.clone(), outlines.clone());
        move || {
            let which = paint.get();
            outlines
                .iter()
                .map(|outline| {
                    let found = areas.iter().find(|area| area.id == outline.id);
                    let (look, note) = found.map_or(("far", String::new()), |area| match which {
                        Paint::Reached => match area.blocks_reached() {
                            Some(part) if part >= 0.9 => ("good", share(part)),
                            Some(part) if part >= 0.5 => ("warn", share(part)),
                            Some(part) => ("bad", share(part)),
                            None if area.active_release_points > 0 => ("warn", t!("Sin manzanas dibujadas").to_owned()),
                            None => ("bad", t!("Sin puntos").to_owned()),
                        },
                        Paint::Waited => match area.weeks_since_release(today) {
                            Some(weeks) if weeks <= 1 => ("good", t!("Esta semana").to_owned()),
                            Some(weeks) if weeks <= 4 => {
                                ("warn", t!("Hace {}", count(weeks.max(0) as usize, t!("semana"), t!("semanas"))))
                            }
                            Some(weeks) => {
                                ("bad", t!("Hace {}", count(weeks.max(0) as usize, t!("semana"), t!("semanas"))))
                            }
                            None => ("bad", t!("Nunca").to_owned()),
                        },
                    });
                    AreaMark::new(outline, look, note)
                })
                .collect::<Vec<_>>()
        }
    });
    let focus = Signal::derive(String::new);
    let choice = |which: Paint, label: &'static str| {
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
                {choice(Paint::Reached, t!("Manzanas con punto"))}
                {choice(Paint::Waited, t!("Semanas desde la última liberación"))}
            </div>
            <AreaMap areas=marks focus />
            <p class="soft">
                {t!(
                    "Cada cuadrante lleva su cifra escrita, no solo su color. Verde: bien. Ámbar: a medias. Rojo: sin cubrir."
                )}
            </p>
        </section>
    }
    .into_any()
}

/// Every quadrant, with its ground, its points and its people.
#[component]
fn Areas(areas: Vec<AreaCoverage>, today: Date, is_admin: bool, open: RwSignal<Option<Uuid>>) -> impl IntoView {
    let rows = areas
        .into_iter()
        .map(|area| {
            let id = area.id;
            let reached = area.blocks_reached().map(share).unwrap_or_else(|| t!("—").to_owned());
            let sampled = area.blocks_sampled().map(share).unwrap_or_else(|| t!("—").to_owned());
            let waited =
                area.weeks_since_release(today).map(|weeks| number(whole(weeks))).unwrap_or_else(|| t!("—").to_owned());
            let people = area
                .people
                .as_ref()
                .and_then(|people| people.residents)
                .map(|people| number(whole(people.into())))
                .unwrap_or_else(|| t!("Falta").to_owned());
            let told = area
                .people
                .as_ref()
                .map(|people| t!("{}, {}", people.source.clone(), people.year.to_string()))
                .unwrap_or_default();
            let density = area.points_per_km2().map(per_surface).unwrap_or_else(|| t!("—").to_owned());
            let (code, size, points) =
                (area.code.clone(), per_surface(area.area_km2()), number(whole(area.active_release_points.into())));
            view! {
                <tr>
                    <th scope="row">{code}</th>
                    <td class="figures">{size}</td>
                    <td class="figures">{points}</td>
                    <td class="figures">{density}</td>
                    <td class="figures">{reached}</td>
                    <td class="figures">{sampled}</td>
                    <td class="figures">{waited}</td>
                    <td class="figures">{people}</td>
                    <td class="soft">{told}</td>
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
                        <th scope="col" class="figures">{t!("Puntos")}</th>
                        <th scope="col" class="figures">{t!("Puntos por {}", area_unit())}</th>
                        <th scope="col" class="figures">{t!("Con punto")}</th>
                        <th scope="col" class="figures">{t!("Con muestreo")}</th>
                        <th scope="col" class="figures">{t!("Sin liberar")}</th>
                        <th scope="col" class="figures">{t!("Habitantes")}</th>
                        <th scope="col">{t!("Fuente")}</th>
                        {is_admin.then(|| view! { <th scope="col"><span class="hidden">{t!("Cambiar")}</span></th> })}
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">
            {t!(
                "La superficie sale de la forma con la que se dibujó cada cuadrante. Los habitantes y las viviendas se capturan a mano, siempre con su fuente y su año."
            )}
        </p>
    }
}

/// The people of one quadrant, with where the figure comes from.
#[component]
fn PeopleForm(area: Uuid, people: Option<People>, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let residents =
        RwSignal::new(people.as_ref().and_then(|one| one.residents).map(|n| n.to_string()).unwrap_or_default());
    let households =
        RwSignal::new(people.as_ref().and_then(|one| one.households).map(|n| n.to_string()).unwrap_or_default());
    let source = RwSignal::new(people.as_ref().map(|one| one.source.clone()).unwrap_or_default());
    let year = RwSignal::new(people.as_ref().map(|one| one.year.to_string()).unwrap_or_default());
    let clear = RwSignal::new(false);
    let submit = move || {
        let asked = if clear.get_untracked() {
            NewPeople { people: None }
        } else {
            NewPeople {
                people: Some(People {
                    residents: residents.get_untracked().trim().parse().ok(),
                    households: households.get_untracked().trim().parse().ok(),
                    source: source.get_untracked().trim().to_owned(),
                    year: year.get_untracked().trim().parse().unwrap_or(0),
                }),
            }
        };
        if !asked.is_valid() {
            return sending.message.set(t!("Hace falta al menos una cifra, con la fuente y el año de donde salió."));
        }
        let path = format!("/api/coverage/areas/{area}");
        sending.run(async move { api::put::<()>(&path, &asked).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Cuadrante guardado"));
        });
    };
    view! {
        <Panel title=t!("Habitantes del cuadrante") close>
            <Form sending action=t!("Guardar") submit>
                <TextField label=t!("Habitantes") value=residents kind="number" optional=true />
                <TextField label=t!("Viviendas") value=households kind="number" optional=true />
                <TextField label=t!("Fuente") value=source optional=true />
                <TextField label=t!("Año de la fuente") value=year kind="number" optional=true />
                <Check
                    label=t!("Borrar lo capturado")
                    checked=Signal::derive(move || clear.get())
                    change=Callback::new(move |on| clear.set(on))
                />
                <p class="soft">
                    {t!(
                        "Escribe de dónde sale la cifra: un censo, un conteo del programa, una estimación municipal. Sin fuente no se guarda."
                    )}
                </p>
            </Form>
        </Panel>
    }
}

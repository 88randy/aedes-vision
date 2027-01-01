//! Ovitrap indicators by block: the sheet a Mexican programme reports, and the ranking of blocks by eggs.

use aedes_domain::blocks::{BlockWeek, Indicators, Ranked, Report};
use leptos::prelude::*;
use time::Date;

use crate::words::t;
use crate::{
    dates,
    document::{Document, PrintButton},
    measures::{count, number, short, whole},
    parts::{CenterChoice, Nothing, Remote, Shape, Stepper, remote, work},
    region,
    results::Bars,
};

fn share(value: Option<f64>) -> Option<String> {
    value.map(|value| format!("{} %", short(value * 100.0)))
}

fn average(value: Option<f64>) -> Option<String> {
    value.map(short)
}

/// The week people report on is the last one that ended.
fn last_week() -> Date {
    region::week_start().of(dates::today()) - time::Duration::weeks(1)
}

#[component]
pub fn Blocks() -> impl IntoView {
    let work = work();
    let on = RwSignal::new(last_week());
    let report: Remote<Report> =
        remote(work.state, move || work.center().map(|id| format!("/api/blocks?center_id={id}&on={}", on.get())));
    let step = move |is_next| {
        on.update(|on| *on += if is_next { time::Duration::weeks(1) } else { -time::Duration::weeks(1) });
    };
    let week = Signal::derive(move || dates::week(on.get()));
    view! {
        <header class="title no-print">
            <h1>{t!("Manzanas")}</h1>
            <div class="actions">
                <CenterChoice />
                <Stepper labels=(t!("Semana anterior"), t!("Semana siguiente")) text=week step />
                {move || report.value().map(|_| view! { <PrintButton text=t!("Imprimir o guardar PDF") class="primary" /> })}
            </div>
        </header>
        {move || report.show_after(Shape::Figures, move |report| view! { <Sheet report /> }).into_any()}
    }
}

#[component]
fn Sheet(report: Report) -> impl IntoView {
    let week = report.week;
    let guide = report.guide_names;
    let blocks = report.blocks();
    let loose = report.loose_traps;
    let short_of_traps = report.blocks_short_of_traps();
    view! {
        <Document
            title=t!("Vigilancia con ovitrampas, por manzana")
            facts=vec![
                (t!("Centro"), report.center_name.clone()),
                (t!("Semana"), dates::week(week.week_start)),
                (t!("Semana epidemiológica"), t!("{} de {}", week.epi_week.to_string(), week.epi_year.to_string())),
                (t!("Consultado"), dates::moment(dates::now())),
            ]
            note=t!(
                "Cada ovitrampa cuenta una vez por semana, con todos los huevos que dejó. Lo anulado no cuenta. Una manzana sin ninguna ovitrampa revisada no entra en los promedios de la semana."
            )
        >
            {(!week.was_reviewed())
                .then(|| {
                    view! {
                        <p class="notice">
                            {t!("Esta semana no se revisó ninguna ovitrampa en este centro. No hay indicadores que calcular.")}
                        </p>
                    }
                })}
            <dl class="figures"><Figures week guide /></dl>
            {(loose > 0)
                .then(|| {
                    view! {
                        <p class="soft">
                            {t!(
                                "{} ovitrampas revisadas no pertenecen a ninguna manzana, así que no entran en estas cifras. Se asignan dibujando la manzana en Territorio.",
                                whole(loose),
                            )}
                        </p>
                    }
                })}
            <Weeks weeks=report.weeks.clone() guide />
            {(!report.ranking.is_empty()).then(|| view! { <Ranking ranking=report.ranking.clone() guide /> })}
            {(!report.unreviewed.is_empty())
                .then(|| view! { <Unreviewed blocks=report.unreviewed.clone() reviewed=week.blocks_reviewed /> })}
            {(blocks == 0)
                .then(|| {
                    view! {
                        <Nothing text=t!(
                            "Este centro todavía no tiene manzanas dibujadas. Las manzanas se dibujan en Territorio."
                        ) />
                    }
                })}
            {(short_of_traps > 0)
                .then(|| {
                    view! {
                        <p class="soft">
                            {t!(
                                "{} de {} manzanas tienen menos de 4 ovitrampas, que es lo que pide la guía: una por vivienda habitada.",
                                number(short_of_traps),
                                number(blocks),
                            )}
                        </p>
                    }
                })}
        </Document>
    }
}

/// The indicators of the week, in the order the guide lists them.
#[component]
fn Figures(week: Indicators, guide: bool) -> impl IntoView {
    let none = || t!("Sin dato").to_owned();
    let tile = move |label: &'static str, short_name: &'static str, value: Option<String>, detail: String| {
        view! {
            <div class="figure">
                <dt>{label}</dt>
                <dd><strong>{value.unwrap_or_else(none)}</strong></dd>
                <dd class="soft">
                    {if guide && !short_name.is_empty() { format!("{short_name} · {detail}") } else { detail }}
                </dd>
            </div>
        }
    };
    let (traps, positive) = (whole(week.traps_reviewed), whole(week.traps_positive));
    let (reviewed, blocks_positive) = (whole(week.blocks_reviewed), whole(week.blocks_positive));
    view! {
        {tile(
            t!("Ovitrampas revisadas"),
            "",
            week.was_reviewed().then(|| traps.clone()),
            t!("{} con huevos", positive.clone()),
        )}
        {tile(
            t!("Ovitrampas con huevos"),
            "IPO",
            share(week.positivity()),
            t!("{} de {} revisadas", positive.clone(), traps),
        )}
        {tile(
            t!("Huevos por ovitrampa positiva"),
            "PHO",
            average(week.eggs_per_positive_trap()),
            t!("{} huevos en total", whole(week.eggs)),
        )}
        {tile(
            t!("Manzanas revisadas"),
            "",
            (week.blocks_reviewed > 0).then(|| reviewed.clone()),
            t!("{} con huevos", blocks_positive.clone()),
        )}
        {tile(
            t!("Manzanas con huevos"),
            "",
            share(week.positive_blocks()),
            t!("{} de {} revisadas", blocks_positive, reviewed),
        )}
        {tile(
            t!("Huevos por manzana revisada"),
            "PHMR",
            average(week.eggs_per_reviewed_block()),
            t!("Todas las manzanas revisadas").to_owned(),
        )}
        {tile(
            t!("Huevos por manzana positiva"),
            "PHMP",
            average(week.eggs_per_positive_block()),
            t!("Solo las manzanas con huevos").to_owned(),
        )}
    }
}

/// The weeks before this one, so the sheet shows where the week sits.
#[component]
fn Weeks(weeks: Vec<Indicators>, guide: bool) -> impl IntoView {
    let start = RwSignal::new(weeks.last().map(|week| week.week_start).unwrap_or_else(dates::today));
    let eggs: Vec<(Date, Option<f64>)> =
        weeks.iter().map(|week| (week.week_start, week.eggs_per_reviewed_block())).collect();
    let positivity: Vec<(Date, Option<f64>)> =
        weeks.iter().map(|week| (week.week_start, week.positivity().map(|part| part * 100.0))).collect();
    let notes: Vec<(Date, String)> = weeks
        .iter()
        .map(|week| {
            (
                week.week_start,
                t!("{} manzanas, {} ovitrampas", whole(week.blocks_reviewed), whole(week.traps_reviewed),),
            )
        })
        .collect();
    let (eggs_title, positivity_title) = if guide {
        (t!("Huevos por manzana revisada (PHMR)"), t!("Índice de positividad (IPO)"))
    } else {
        (t!("Huevos por manzana revisada"), t!("Ovitrampas con huevos"))
    };
    view! {
        <section class="stack">
            <Bars title=eggs_title unit="" top=None values=eggs start notes=notes.clone() />
            <Bars title=positivity_title unit="%" top=Some(100.0) values=positivity start notes />
        </section>
    }
}

/// The blocks of the week, most eggs first: the order the guide uses to rank operational areas.
#[component]
fn Ranking(ranking: Vec<Ranked>, guide: bool) -> impl IntoView {
    let eggs_label = if guide { t!("Huevos (PHO)") } else { t!("Huevos") };
    let rows = ranking
        .into_iter()
        .map(|one| {
            let moved = match one.moved() {
                Some(0) => view! { <span class="soft">{t!("Igual")}</span> }.into_any(),
                Some(places) if places < 0 => {
                    let places = count(usize::try_from(-places).unwrap_or(0), t!("lugar"), t!("lugares"));
                    view! { <span class="tag bad">{t!("Subió {}", places)}</span> }.into_any()
                }
                Some(places) => {
                    let places = count(usize::try_from(places).unwrap_or(0), t!("lugar"), t!("lugares"));
                    view! { <span class="tag good">{t!("Bajó {}", places)}</span> }.into_any()
                }
                None => view! { <span class="soft">{t!("Nueva")}</span> }.into_any(),
            };
            let block = one.block;
            let (code, quadrant) = (block.code.clone(), block.quadrant_code.clone());
            let short_of = block.traps_short();
            view! {
                <tr>
                    <td class="figures" data-label=t!("Lugar")>{whole(one.place)}</td>
                    <th scope="row">{code}</th>
                    <td data-label=t!("Cuadrante")>{quadrant.unwrap_or_else(|| t!("Sin cuadrante").to_owned())}</td>
                    <td class="figures" data-label=t!("Revisadas")>{whole(block.reviewed)}</td>
                    <td class="figures" data-label=t!("Con huevos")>{whole(block.positive)}</td>
                    <td class="figures" data-label=t!("Huevos")>{whole(block.eggs)}</td>
                    <td class="figures" data-label=eggs_label>
                        {average(block.eggs_per_positive_trap()).unwrap_or_else(|| t!("—").to_owned())}
                    </td>
                    <td data-label=t!("Contra la semana pasada")>{moved}</td>
                    <td class="soft">
                        {(short_of > 0).then(|| t!("Faltan {} ovitrampas", whole(short_of)))}
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <caption>{t!("Manzanas de la semana, de más huevos a menos")}</caption>
                <thead>
                    <tr>
                        <th scope="col" class="figures">{t!("Lugar")}</th>
                        <th scope="col">{t!("Manzana")}</th>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col" class="figures">{t!("Revisadas")}</th>
                        <th scope="col" class="figures">{t!("Con huevos")}</th>
                        <th scope="col" class="figures">{t!("Huevos")}</th>
                        <th scope="col" class="figures">{eggs_label}</th>
                        <th scope="col">{t!("Contra la semana pasada")}</th>
                        <th scope="col"><span class="hidden">{t!("Ovitrampas que faltan")}</span></th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">
            {t!(
                "La guía usa el total de huevos de la semana por manzana como riesgo relativo de transmisión, para ordenar las áreas de trabajo. La app ordena; no clasifica el riesgo, porque eso necesita los casos."
            )}
        </p>
    }
}

/// The blocks nobody reviewed this week, which are missing from every average above.
#[component]
fn Unreviewed(blocks: Vec<BlockWeek>, reviewed: i64) -> impl IntoView {
    let names: Vec<String> = blocks.iter().map(|block| block.code.clone()).collect();
    let how_many = number(names.len());
    let all = whole(reviewed + names.len() as i64);
    view! {
        <section class="stack">
            <h2>{t!("Manzanas sin revisar")}</h2>
            <p>{t!("{} de {} manzanas del centro no tuvieron ninguna ovitrampa revisada esta semana:", how_many, all)}</p>
            <p class="soft">{names.join(", ")}</p>
        </section>
    }
}

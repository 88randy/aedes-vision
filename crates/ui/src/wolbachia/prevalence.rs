//! How many mosquitoes carry Wolbachia, in the center and in each quadrant.

use aedes_domain::wolbachia::{DengueSamples, PERIODS, Prevalence, QuadrantPrevalence, Tested};
use leptos::prelude::*;
use time::Date;

use crate::words::t;
use crate::{
    dates,
    measures::{count, number, short},
    parts::{CenterChoice, Nothing, Remote, Shape, WeekChoice, remote, work},
    results::Bars,
};

fn whole(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

fn percent(value: f64) -> String {
    format!("{} %", short(value))
}

/// `Entre 49 % y 94.3 %`
fn range(tested: Tested) -> String {
    tested.interval().map_or_else(String::new, |(low, high)| t!("Entre {} y {}", percent(low), percent(high)))
}

#[component]
pub fn Wolbachia() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(dates::this_week());
    let weeks = RwSignal::new(PERIODS[1]);
    let report: Remote<Prevalence> = remote(work.state, move || {
        let center = work.center()?;
        Some(format!("/api/prevalence?center_id={center}&on={}&weeks={}", start.get(), weeks.get()))
    });
    let options = PERIODS
        .map(|n| {
            let text = if n == 52 { t!("Un año").to_owned() } else { t!("{n} semanas") };
            view! { <option value=n.to_string() selected=n == weeks.get_untracked()>{text}</option> }
        })
        .collect_view();
    view! {
        <header class="title">
            <h1>"Wolbachia"</h1>
            <div class="actions">
                <CenterChoice />
                <select
                    aria-label=t!("Periodo")
                    on:change=move |e| weeks.set(event_target_value(&e).parse().unwrap_or(PERIODS[1]))
                >
                    {options}
                </select>
                <WeekChoice start />
            </div>
        </header>
        {move || {
            report.show_after(Shape::Figures, move |report| view! { <Report report start /> }).into_any()
        }}
    }
}

#[component]
fn Report(report: Prevalence, start: RwSignal<Date>) -> impl IntoView {
    let total = report.quadrants.iter().fold(Tested::default(), |sum, q| sum + q.tested);
    let pending: i64 = report.quadrants.iter().map(|q| q.pending).sum();
    let dengue = report.quadrants.iter().fold(DengueSamples::default(), |sum, q| sum + q.dengue);
    let looked = dengue.tested > 0;
    let measured = report.quadrants.iter().filter(|q| q.tested.total() > 0).count();
    let trend = report.trend.iter().any(|(_, t)| t.total() > 0).then(|| {
        let values = report.trend.iter().map(|(first, t)| (*first, t.prevalence())).collect();
        view! { <Bars title=t!("Mosquitos con Wolbachia") unit=" %" top=Some(100.0) values start /> }
    });
    if report.quadrants.is_empty() {
        return view! {
            {trend}
            <Nothing text=t!("No hay muestras ni liberaciones en este periodo. Las muestras se registran en Laboratorio.") />
        }
        .into_any();
    }
    let rows = report.quadrants.into_iter().map(|q| view! { <Row quadrant=q looked /> }).collect_view();
    view! {
        <dl class="figures">
            <div class="figure">
                <dt>{t!("Mosquitos con Wolbachia")}</dt>
                <dd><strong>{total.prevalence().map_or_else(|| t!("Sin datos").to_owned(), percent)}</strong></dd>
                <dd class="soft">{range(total)}</dd>
            </div>
            <div class="figure">
                <dt>{t!("Mosquitos analizados")}</dt>
                <dd><strong>{number(whole(total.total()))}</strong></dd>
                <dd class="soft">{t!("En {}", count(measured, t!("cuadrante"), t!("cuadrantes")))}</dd>
            </div>
            <div class="figure">
                <dt>{t!("Sin resultado")}</dt>
                <dd><strong>{number(whole(pending))}</strong></dd>
                <dd class="soft">{t!("No cuentan en el porcentaje")}</dd>
            </div>
            {looked
                .then(|| {
                    view! {
                        <div class="figure">
                            <dt>{t!("Muestras con dengue")}</dt>
                            <dd><strong>{number(whole(dengue.positive))}</strong></dd>
                            <dd class="soft">{t!("De {} analizadas", number(whole(dengue.tested)))}</dd>
                        </div>
                    }
                })}
        </dl>
        {trend}
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Con Wolbachia")}</th>
                        <th scope="col">{t!("Rango probable")}</th>
                        <th scope="col" class="figures">{t!("Analizados")}</th>
                        <th scope="col" class="figures">{t!("Sin resultado")}</th>
                        <th scope="col" class="figures">{t!("Liberados")}</th>
                        {looked.then(|| view! { <th scope="col">{t!("Muestras con dengue")}</th> })}
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">{t!("Mientras más mosquitos se analizan, más angosto es el rango.")}</p>
    }
    .into_any()
}

#[component]
fn Row(quadrant: QuadrantPrevalence, looked: bool) -> impl IntoView {
    let tested = quadrant.tested;
    let share = match tested.prevalence() {
        Some(value) => view! {
            <span class="level">
                <span class="share"><i style:width=format!("{value}%")></i></span>
                <span>{percent(value)}</span>
            </span>
        }
        .into_any(),
        None => view! { <span class="soft">{t!("Sin datos")}</span> }.into_any(),
    };
    view! {
        <tr>
            <td data-label=t!("Cuadrante")><a class="code open" href=format!("/muestras?quadrant={}", quadrant.id)>{quadrant.code}</a></td>
            <td data-label=t!("Con Wolbachia")>{share}</td>
            <td data-label=t!("Rango probable")>{range(tested)}</td>
            <td data-label=t!("Analizados") class="figures">{number(whole(tested.total()))}</td>
            <td data-label=t!("Sin resultado") class="figures">{number(whole(quadrant.pending))}</td>
            <td data-label=t!("Liberados") class="figures">{number(whole(quadrant.released))}</td>
            {looked
                .then(|| {
                    let DengueSamples { positive, tested } = quadrant.dengue;
                    let tone = if positive > 0 { "badge bad" } else { "" };
                    let text = if tested == 0 { "–".to_owned() } else { t!("{} de {}", number(whole(positive)), number(whole(tested))) };
                    view! { <td data-label=t!("Muestras con dengue")><span class=tone>{text}</span></td> }
                })}
        </tr>
    }
}

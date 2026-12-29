//! How many mosquitoes carry Wolbachia, in the center and in each quadrant.

use aedes_domain::{
    week,
    wolbachia::{PERIODS, Prevalence, QuadrantPrevalence, Tested},
};
use leptos::prelude::*;
use time::Date;

use crate::{
    dates,
    parts::{CenterChoice, Remote, Shape, WeekChoice, count, number, remote, work},
    results::{Bars, short},
    visits::NextStep,
};

fn whole(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

fn percent(value: f64) -> String {
    format!("{} %", short(value))
}

/// `Entre 49 % y 94.3 %`
fn range(tested: Tested) -> String {
    tested.interval().map_or_else(String::new, |(low, high)| format!("Entre {} y {}", percent(low), percent(high)))
}

#[component]
pub fn Wolbachia() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(week::start(dates::today()));
    let weeks = RwSignal::new(PERIODS[1]);
    let report: Remote<Prevalence> = remote(work.state, move || {
        let center = work.center()?;
        Some(format!("/api/prevalence?center_id={center}&on={}&weeks={}", start.get(), weeks.get()))
    });
    let options = PERIODS
        .map(|n| {
            let text = if n == 52 { "Un año".to_owned() } else { format!("{n} semanas") };
            view! { <option value=n.to_string() selected=n == weeks.get_untracked()>{text}</option> }
        })
        .collect_view();
    view! {
        <header class="title">
            <h1>"Wolbachia"</h1>
            <div class="actions">
                <CenterChoice />
                <select
                    aria-label="Periodo"
                    on:change=move |e| weeks.set(event_target_value(&e).parse().unwrap_or(PERIODS[1]))
                >
                    {options}
                </select>
                <WeekChoice start />
            </div>
        </header>
        {move || {
            if work.centers.value().is_some() && work.center().is_none() {
                return view! { <NextStep text="Para empezar, agrega un centro." href="/centros" link="Ir a Centros" /> }.into_any();
            }
            report.show_after(Shape::Figures, move |report| view! { <Report report start /> }).into_any()
        }}
    }
}

#[component]
fn Report(report: Prevalence, start: RwSignal<Date>) -> impl IntoView {
    let total = report.quadrants.iter().fold(Tested::default(), |sum, q| sum + q.tested);
    let pending: i64 = report.quadrants.iter().map(|q| q.pending).sum();
    let measured = report.quadrants.iter().filter(|q| q.tested.total() > 0).count();
    let trend = report.trend.iter().any(|(_, t)| t.total() > 0).then(|| {
        let values = report.trend.iter().map(|(first, t)| (*first, t.prevalence())).collect();
        view! { <Bars title="Mosquitos con Wolbachia" unit=" %" top=Some(100.0) values start /> }
    });
    if report.quadrants.is_empty() {
        return view! {
            {trend}
            <p>"No hay muestras ni liberaciones en este periodo. Las muestras se registran en Laboratorio."</p>
        }
        .into_any();
    }
    let rows = report.quadrants.into_iter().map(|q| view! { <Row quadrant=q /> }).collect_view();
    view! {
        <dl class="figures">
            <div class="figure">
                <dt>"Mosquitos con Wolbachia"</dt>
                <dd><strong>{total.prevalence().map_or_else(|| "Sin datos".to_owned(), percent)}</strong></dd>
                <dd class="soft">{range(total)}</dd>
            </div>
            <div class="figure">
                <dt>"Mosquitos analizados"</dt>
                <dd><strong>{number(whole(total.total()))}</strong></dd>
                <dd class="soft">{format!("En {}", count(measured, "cuadrante", "cuadrantes"))}</dd>
            </div>
            <div class="figure">
                <dt>"Sin resultado"</dt>
                <dd><strong>{number(whole(pending))}</strong></dd>
                <dd class="soft">"No cuentan en el porcentaje"</dd>
            </div>
        </dl>
        {trend}
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">"Cuadrante"</th>
                        <th scope="col">"Con Wolbachia"</th>
                        <th scope="col">"Rango probable"</th>
                        <th scope="col" class="figures">"Analizados"</th>
                        <th scope="col" class="figures">"Sin resultado"</th>
                        <th scope="col" class="figures">"Liberados"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">"Mientras más mosquitos se analizan, más angosto es el rango."</p>
    }
    .into_any()
}

#[component]
fn Row(quadrant: QuadrantPrevalence) -> impl IntoView {
    let tested = quadrant.tested;
    let share = match tested.prevalence() {
        Some(value) => view! {
            <span class="level">
                <span class="share"><i style:width=format!("{value}%")></i></span>
                <span>{percent(value)}</span>
            </span>
        }
        .into_any(),
        None => view! { <span class="soft">"Sin datos"</span> }.into_any(),
    };
    view! {
        <tr>
            <td data-label="Cuadrante" class="code">{quadrant.code}</td>
            <td data-label="Con Wolbachia">{share}</td>
            <td data-label="Rango probable">{range(tested)}</td>
            <td data-label="Analizados" class="figures">{number(whole(tested.total()))}</td>
            <td data-label="Sin resultado" class="figures">{number(whole(quadrant.pending))}</td>
            <td data-label="Liberados" class="figures">{number(whole(quadrant.released))}</td>
        </tr>
    }
}

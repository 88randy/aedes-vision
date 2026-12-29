//! What a center did in a week or a month, on a sheet to print or to keep as a file.

use aedes_domain::{
    report::{PersonLine, QuadrantLine, Report, Span, SupplyLine, Totals},
    results::Counted,
};
use leptos::prelude::*;
use time::{Date, Duration};

use crate::{
    State, dates,
    inventory::amount,
    measures::{count, degrees, degrees_unit, fuel, money, number, rain_unit, rain_written, short},
    organization::Logo,
    parts::{CenterChoice, Remote, Shape, remote, work},
    region,
    visits::NextStep,
};

fn whole(value: i64) -> String {
    number(usize::try_from(value).unwrap_or(0))
}

fn percent(value: Option<f64>) -> Option<String> {
    value.map(|v| format!("{} %", short(v)))
}

/// The last one that ended, because that is the one people deliver.
fn last_over(by: Span) -> Date {
    by.before(dates::today(), region::week_start()).0
}

#[component]
pub fn ReportPage() -> impl IntoView {
    let work = work();
    let by = RwSignal::new(Span::Week);
    let on = RwSignal::new(last_over(Span::Week));
    let report: Remote<Report> = remote(work.state, move || {
        let (by, on) = (by.get().as_str(), on.get());
        work.center().map(|id| format!("/api/report?center_id={id}&by={by}&on={on}"))
    });
    let span = move |which: Span, name: &'static str| {
        view! {
            <button
                class="chip"
                aria-pressed=move || (by.get() == which).to_string()
                on:click=move |_| {
                    if by.get_untracked() != which {
                        batch(|| {
                            by.set(which);
                            on.set(last_over(which));
                        });
                    }
                }
            >
                {name}
            </button>
        }
    };
    let period = move || match by.get() {
        Span::Week => dates::week(on.get()),
        Span::Month => dates::whole_month(on.get()),
    };
    let print = move |_| {
        let _ = window().print();
    };
    view! {
        <header class="title">
            <h1>"Reporte"</h1>
            <div class="actions">
                <CenterChoice />
                <div class="chips" role="group" aria-label="Periodo">
                    {span(Span::Week, "Semanal")}
                    {span(Span::Month, "Mensual")}
                </div>
                <div class="week">
                    <button
                        class="quiet"
                        aria-label="Periodo anterior"
                        on:click=move |_| on.update(|on| *on = by.get_untracked().before(*on, region::week_start()).0)
                    >
                        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m15 5-7 7 7 7"></path></svg>
                    </button>
                    <span aria-live="polite">{period}</span>
                    <button
                        class="quiet"
                        aria-label="Periodo siguiente"
                        on:click=move |_| on.update(|on| *on = by.get_untracked().after(*on, region::week_start()).0)
                    >
                        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 5 7 7-7 7"></path></svg>
                    </button>
                </div>
                <button class="primary" disabled=move || report.value().is_none() on:click=print>
                    "Imprimir o guardar PDF"
                </button>
            </div>
        </header>
        {move || {
            if work.centers.value().is_some() && work.center().is_none() {
                return view! { <NextStep text="Para empezar, agrega un centro." href="/centros" link="Ir a Centros" /> }.into_any();
            }
            report.show_after(Shape::Text, move |report| view! { <Sheet report by=by.get_untracked() /> }).into_any()
        }}
    }
}

#[component]
fn Sheet(report: Report, by: Span) -> impl IntoView {
    let work = work();
    let organization = work.state.with_untracked(|state| match state {
        State::In(me) => me.organizations.iter().find(|o| Some(o.id) == me.active_organization).map(|o| o.name.clone()),
        _ => None,
    });
    let (title, period) = match by {
        Span::Week => ("Reporte semanal", dates::week(report.from)),
        Span::Month => ("Reporte mensual", format!("{} al {}", dates::full(report.from), dates::full(report.to))),
    };
    let figures = figures(&report, by);
    // Without a map there is one line, which would only repeat the figures.
    let has_quadrants = report.quadrants.iter().any(|line| line.code.is_some());
    let is_empty = report.quadrants.is_empty() && report.people.is_empty() && report.supplies.is_empty();
    view! {
        <article class="voucher report">
            <header>
                <div>
                    <Logo />
                        <p class="soft">{organization}</p>
                    <h1>{title}</h1>
                </div>
                <dl>
                    <div><dt>"Centro"</dt><dd>{report.center_name}</dd></div>
                    <div><dt>"Periodo"</dt><dd>{period}</dd></div>
                    <div><dt>"Consultado"</dt><dd>{dates::full(dates::today())}</dd></div>
                </dl>
            </header>
            {(!report.is_over).then(|| view! { <p class="notice">"Este periodo no ha terminado. Las cifras pueden cambiar."</p> })}
            <dl class="figures">{figures}</dl>
            {has_quadrants.then(|| view! { <Quadrants lines=report.quadrants /> })}
            {(!report.people.is_empty()).then(|| view! { <People lines=report.people /> })}
            {(!report.supplies.is_empty()).then(|| view! { <Supplies lines=report.supplies /> })}
            {is_empty.then(|| view! { <p>"No hay trabajo registrado en este periodo."</p> })}
            <p class="soft">
                "Cada ovitrampa cuenta una vez por semana. Lo que se anuló no cuenta. Un conteo o un resultado que llega después cambia el reporte."
            </p>
        </article>
    }
}

fn figures(report: &Report, by: Span) -> impl IntoView + use<> {
    let (now, before) = (&report.now, &report.before);
    let name = if by == Span::Week { "Semana anterior" } else { "Mes anterior" };
    let figure = |label: &'static str, detail: String, read: &dyn Fn(&Totals) -> Option<String>| {
        let none = || "Sin datos".to_owned();
        tile(label, read(now).unwrap_or_else(none), detail, format!("{name}: {}", read(before).unwrap_or_else(none)))
    };
    let some = |read: fn(&Totals) -> i64| read(now) + read(before) > 0;
    let visits = now.visits;
    let pending: Vec<_> = [
        (visits.missed, "sin hacer"),
        (visits.waiting, "por hacer"),
        (visits.closed, "con casa cerrada"),
        (visits.damaged, "con ovitrampa dañada o perdida"),
        (visits.installed, "para instalar ovitrampa"),
        (visits.removed, "para retirar ovitrampa"),
        (visits.uncounted, "sin contar"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{} {what}", whole(n)))
    .collect();
    let of = |counted: Counted| format!("{} de {} contadas", whole(counted.positive), whole(counted.traps));
    view! {
        {figure("Visitas hechas", pending.join(", "), &|t| Some(whole(t.visits.made)))}
        {figure("Ovitrampas con huevos", of(now.counted), &|t| percent(t.counted.positivity()))}
        {figure(
            "Promedio de huevos",
            count(usize::try_from(now.counted.eggs).unwrap_or(0), "huevo en total", "huevos en total"),
            &|t| t.counted.density().map(short),
        )}
        {some(|t| t.releases_made + t.releases_missed)
            .then(|| {
                let missed = (now.releases_missed > 0).then(|| format!("{} sin hacer", whole(now.releases_missed)));
                let eggs = now.released_eggs.filter(|eggs| *eggs > 0).map(|eggs| format!("{} huevos", whole(eggs)));
                let detail = [eggs, missed].into_iter().flatten().collect::<Vec<_>>().join(", ");
                figure("Cápsulas liberadas", detail, &|t| Some(whole(t.capsules)))
            })}
        {some(|t| t.tested.total())
            .then(|| {
                let detail = format!("{} de {} mosquitos", whole(now.tested.positive), whole(now.tested.total()));
                figure("Mosquitos con Wolbachia", detail, &|t| percent(t.tested.prevalence()))
            })}
        {some(|t| t.incidents)
            .then(|| {
                let detail = match now.open_incidents {
                    0 => String::new(),
                    n => format!("{} sin resolver", whole(n)),
                };
                figure("Incidencias", detail, &|t| Some(whole(t.incidents)))
            })}
        {some(|t| t.fuel_milliliters)
            .then(|| figure("Gasolina", fuel(now.fuel_milliliters), &|t| Some(money(t.fuel_cents))))}
        {report
            .weather
            .map(|(weather, days)| {
                let all = (report.to - report.from + Duration::DAY).whole_days();
                let detail = format!(
                    "De {} a {} {}, {} {} de lluvia",
                    degrees(weather.lowest).round(),
                    degrees(weather.highest).round(),
                    degrees_unit(),
                    rain_written(weather.rain_mm),
                    rain_unit(),
                );
                let known = if days == all { String::new() } else { format!("Datos de {days} de {all} días") };
                tile("Temperatura promedio", format!("{} {}", short(degrees(weather.temperature)), degrees_unit()), detail, known)
            })}
    }
}

fn tile(label: &'static str, value: String, detail: String, below: String) -> impl IntoView {
    view! {
        <div class="figure">
            <dt>{label}</dt>
            <dd><strong>{value}</strong></dd>
            <dd class="soft">{detail}</dd>
            <dd class="soft">{below}</dd>
        </div>
    }
}

#[component]
fn Quadrants(lines: Vec<QuadrantLine>) -> impl IntoView {
    let none = || "–".to_owned();
    let rows = lines
        .into_iter()
        .map(|line| {
            let name = line.code.map_or_else(
                || view! { "Sin cuadrante" }.into_any(),
                |code| view! { <strong class="code">{code}</strong> }.into_any(),
            );
            view! {
                <tr>
                    <td data-label="Cuadrante">{name}</td>
                    <td data-label="Ovitrampas contadas" class="figures">{whole(line.counted.traps)}</td>
                    <td data-label="Con huevos" class="figures">{percent(line.counted.positivity()).unwrap_or_else(none)}</td>
                    <td data-label="Promedio de huevos" class="figures">{line.counted.density().map_or_else(none, short)}</td>
                    <td data-label="Cápsulas liberadas" class="figures">{whole(line.capsules)}</td>
                    <td data-label="Con Wolbachia" class="figures">{percent(line.tested.prevalence()).unwrap_or_else(none)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <section class="stack">
            <h2>"Por cuadrante"</h2>
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">"Cuadrante"</th>
                        <th scope="col" class="figures">"Ovitrampas contadas"</th>
                        <th scope="col" class="figures">"Con huevos"</th>
                        <th scope="col" class="figures">"Promedio de huevos"</th>
                        <th scope="col" class="figures">"Cápsulas liberadas"</th>
                        <th scope="col" class="figures">"Con Wolbachia"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </section>
    }
}

#[component]
fn People(lines: Vec<PersonLine>) -> impl IntoView {
    let rows = lines
        .into_iter()
        .map(|line| {
            view! {
                <tr>
                    <td data-label="Persona"><strong>{line.name}</strong></td>
                    <td data-label="Días trabajados" class="figures">{whole(line.days)}</td>
                    <td data-label="Visitas" class="figures">{whole(line.visits)}</td>
                    <td data-label="Liberaciones" class="figures">{whole(line.releases)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <section class="stack">
            <h2>"Por persona"</h2>
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">"Persona"</th>
                        <th scope="col" class="figures">"Días trabajados"</th>
                        <th scope="col" class="figures">"Visitas"</th>
                        <th scope="col" class="figures">"Liberaciones"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </section>
    }
}

#[component]
fn Supplies(lines: Vec<SupplyLine>) -> impl IntoView {
    let rows = lines
        .into_iter()
        .map(|line| {
            let of = |quantity: i64| if quantity == 0 { "–".to_owned() } else { amount(quantity, line.unit) };
            view! {
                <tr>
                    <td data-label="Insumo"><strong>{line.name.clone()}</strong></td>
                    <td data-label="Entró" class="figures">{of(line.received)}</td>
                    <td data-label="Se usó" class="figures">{of(line.used)}</td>
                    <td data-label="Se perdió" class="figures">{of(line.lost)}</td>
                    <td data-label="A otros centros" class="figures">{of(line.sent)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <section class="stack">
            <h2>"Insumos"</h2>
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">"Insumo"</th>
                        <th scope="col" class="figures">"Entró"</th>
                        <th scope="col" class="figures">"Se usó"</th>
                        <th scope="col" class="figures">"Se perdió"</th>
                        <th scope="col" class="figures">"A otros centros"</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </section>
    }
}

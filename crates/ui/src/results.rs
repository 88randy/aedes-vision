//! How a week went. Each number filters the visits below, which are the ones it counts.

use std::cmp::Ordering;

use aedes_domain::results::{Counted, Reading, ResultRow, TrendWeek, WeekResults};
use leptos::prelude::*;
use leptos_router::components::A;
use time::Date;

use crate::words::{language, t};
use crate::{
    dates,
    filters::{Few, Filter, FilterBar, Filters, InCenter, PersonFilter, QuadrantFilter, Search},
    map::{Mark, PointMap},
    measures::{count, decimals, number, short},
    organization::FirstSteps,
    parts::{CenterChoice, Nothing, Panel, Remote, Shape, WeekChoice, matches, remote, work},
    points::{More, SHOWN},
    region,
    visits::NextStep,
};

/// What a visit ended in, as people look for it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Only {
    WithEggs,
    WithoutEggs,
    Uncounted,
    Failed,
    Missed,
    Planned,
}

impl Only {
    const ALL: [Self; 6] =
        [Self::WithEggs, Self::WithoutEggs, Self::Uncounted, Self::Failed, Self::Missed, Self::Planned];

    fn as_str(self) -> &'static str {
        match self {
            Self::WithEggs => "eggs",
            Self::WithoutEggs => "none",
            Self::Uncounted => "uncounted",
            Self::Failed => "failed",
            Self::Missed => "missed",
            Self::Planned => "planned",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::WithEggs => t!("Con huevos"),
            Self::WithoutEggs => t!("Sin huevos"),
            Self::Uncounted => t!("Sin contar"),
            Self::Failed => t!("No se pudo"),
            Self::Missed => t!("Sin visitar"),
            Self::Planned => t!("Por visitar"),
        }
    }

    fn takes(self, reading: Reading) -> bool {
        match self {
            Self::WithEggs => matches!(reading, Reading::Counted { eggs } if eggs > 0),
            Self::WithoutEggs => reading == Reading::Counted { eggs: 0 },
            Self::Uncounted => reading == Reading::Uncounted,
            Self::Failed => matches!(reading, Reading::Closed | Reading::Damaged | Reading::Lost),
            Self::Missed => reading == Reading::Missed,
            Self::Planned => reading == Reading::Planned,
        }
    }
}

#[component]
pub fn Results() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(dates::this_week());
    let [quadrant, person, result, text] = ["quadrant", "person", "result", "text"].map(Filter::new);
    let part = Filters::new([quadrant, person]);
    let of = InCenter::new(&[quadrant, person]);
    let results: Remote<WeekResults> = remote(work.state, move || {
        work.center().map(|id| format!("/api/results?center_id={id}&on={}{}", start.get(), part.query()))
    });
    let downloading = RwSignal::new(false);
    view! {
        <header class="title">
            <h1>{t!("Resultados")}</h1>
            <div class="actions">
                <CenterChoice />
                <WeekChoice start />
                <button class="quiet" on:click=move |_| downloading.set(true)>{t!("Descargar")}</button>
            </div>
        </header>
        <FirstSteps />
        <Show when=move || work.center().is_some()>
            <FilterBar filters=part>
                <QuadrantFilter of filter=quadrant />
                <PersonFilter of filter=person />
            </FilterBar>
        </Show>
        {move || {
            if work.centers.value().is_some() && work.center().is_none() {
                // For an admin, the first steps already say it.
                return (!work.is_admin()).then(|| view! { <NextStep text=t!("Para empezar, agrega un centro.") href="/centros" link=t!("Ir a Centros") /> }).into_any();
            }
            results.show_after(Shape::Board, move |week| view! { <OneWeek week start result text /> }).into_any()
        }}
        <Show when=move || downloading.get()>
            <Download part close=Callback::new(move |()| downloading.set(false)) />
        </Show>
    }
}

#[component]
fn OneWeek(week: WeekResults, start: RwSignal<Date>, result: Filter, text: Filter) -> impl IntoView {
    let totals = Counted::of(&week.rows);
    let of = |which: Only| week.rows.iter().filter(|r| which.takes(r.reading)).count();
    let (missed, uncounted) = (of(Only::Missed), of(Only::Uncounted));
    let planned = week.rows.iter().filter(|r| r.reading == Reading::Planned).count();
    let made = count(week.rows.len() - planned - missed, t!("visita hecha"), t!("visitas hechas"));
    let is_empty = week.rows.is_empty();
    // The week before, only when both have something counted.
    let before = week.trend.iter().rev().nth(1).map(|w| w.totals);
    let change = move |read: fn(Counted) -> Option<f64>, unit: &'static str| {
        let (now, before) = (read(totals)?, read(before?)?);
        let (arrow, class) = match now.total_cmp(&before) {
            Ordering::Less => ("↓", "versus good"),
            Ordering::Greater => ("↑", "versus bad"),
            Ordering::Equal => ("=", "versus"),
        };
        let text = t!("antes {}", format!("{}{unit}", short(before)));
        Some(view! { <span class=class><span aria-hidden="true">{arrow}</span>{text}</span> })
    };
    let figure = move |which: Only, value: String, change: Option<AnyView>, label: &'static str, detail: String| {
        view! {
            <button
                class="figure"
                aria-pressed=move || (result.get() == which.as_str()).to_string()
                on:click=move |_| result.toggle(which.as_str())
            >
                <span>{label}</span>
                <strong>{value}{change}</strong>
                <span class="soft">{detail}</span>
            </button>
        }
    };
    let none = || t!("Sin datos").to_owned();
    let figures = view! {
        <div class="figures">
            {figure(
                Only::WithEggs,
                totals.positivity().map_or_else(none, |v| format!("{} %", short(v))),
                change(Counted::positivity, " %").map(IntoAny::into_any),
                t!("Ovitrampas con huevos"),
                t!("{} de {} contadas", number(totals.positive as usize), number(totals.traps as usize)),
            )}
            {figure(
                Only::WithEggs,
                totals.density().map_or_else(none, short),
                change(Counted::density, "").map(IntoAny::into_any),
                t!("Promedio de huevos"),
                match totals.positive {
                    0 => String::new(),
                    n => t!("{} en {}", count(totals.eggs as usize, t!("huevo"), t!("huevos")), count(n as usize, t!("ovitrampa"), t!("ovitrampas"))),
                },
            )}
            {figure(Only::Uncounted, number(uncounted), None, t!("Bolsas sin contar"), String::new())}
            {figure(
                Only::Missed,
                number(missed),
                None,
                t!("Puntos sin visitar"),
                if planned > 0 { t!("{made}, {} por hacer", number(planned)) } else { made },
            )}
        </div>
    };
    let marks = marks(&week.rows);
    let rows = StoredValue::new(week.rows);
    let shown = Memo::new(move |_| {
        let (result, search) = (result.get(), text.get());
        let only = Only::ALL.into_iter().find(|only| only.as_str() == result);
        rows.with_value(|rows| {
            rows.iter()
                .filter(|r| {
                    only.is_none_or(|only| only.takes(r.reading)) && matches(&search, &r.point_code, &r.point_name)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let navigate = leptos_router::hooks::use_navigate();
    let pick = Callback::new(move |code: String| navigate(&format!("/historial/{code}"), Default::default()));
    view! {
        {(!is_empty)
            .then(|| {
                view! {
                    <div class="board">
                    {figures}
                    <figure class="results-map">
                        <PointMap marks=Signal::stored(marks) pick />
                        <figcaption class="legend">
                            <span><i class="alert"></i>{t!("Con huevos")}</span>
                            <span><i></i>{t!("Sin huevos")}</span>
                            <span><i class="unknown"></i>{t!("Sin conteo")}</span>
                        </figcaption>
                    </figure>
                    </div>
                }
            })}
        {is_empty.then(|| view! { <Nothing text=t!("No hay visitas en esta semana.") /> })}
        <Trend weeks=week.trend start />
        {(!is_empty)
            .then(|| {
                view! {
                    <FilterBar filters=Filters::new([text, result])>
                        <Search filter=text label=t!("Buscar punto") placeholder=t!("Buscar por código o nombre") />
                        <Few label=t!("Resultado") filter=result options=Only::ALL.map(|only| (only.as_str(), only.name())) />
                    </FilterBar>
                    {move || {
                        let shown = shown.get();
                        let total = shown.len();
                        if total == 0 {
                            return view! { <Nothing text=t!("Ninguna visita coincide.") /> }.into_any();
                        }
                        let rows = shown.into_iter().take(SHOWN).map(|row| view! { <Row row /> }).collect_view();
                        view! { <ul class="rows">{rows}</ul><More total /> }.into_any()
                    }}
                }
            })}
    }
}

/// One mark for each point. If it had several visits, the one with eggs matters most.
fn marks(rows: &[ResultRow]) -> Vec<Mark> {
    let weight = |look| ["unknown", "free", "alert"].iter().position(|l| *l == look);
    let mut marks: Vec<Mark> = Vec::new();
    for row in rows {
        let look = match row.reading {
            Reading::Counted { eggs } if eggs > 0 => "alert",
            Reading::Counted { .. } => "free",
            _ => "unknown",
        };
        match marks.iter_mut().find(|m| m.id == row.point_code) {
            Some(mark) if weight(look) > weight(mark.look) => mark.look = look,
            Some(_) => {}
            None => marks.push(Mark {
                id: row.point_code.clone(),
                code: row.point_code.clone(),
                lat: row.latitude,
                lon: row.longitude,
                look,
            }),
        }
    }
    marks
}

#[component]
fn Row(row: ResultRow) -> impl IntoView {
    let reading = match row.reading {
        Reading::Planned => t!("Por visitar").to_owned(),
        Reading::Missed => t!("Sin visitar").to_owned(),
        Reading::Closed => t!("Casa cerrada").to_owned(),
        Reading::Damaged => t!("Ovitrampa dañada").to_owned(),
        Reading::Lost => t!("Ovitrampa perdida").to_owned(),
        Reading::Installed => t!("Ovitrampa instalada").to_owned(),
        Reading::Removed => t!("Ovitrampa retirada").to_owned(),
        Reading::Uncounted => t!("Sin contar").to_owned(),
        Reading::Counted { eggs: 0 } => t!("Sin huevos").to_owned(),
        Reading::Counted { eggs } => count(eggs as usize, t!("huevo"), t!("huevos")),
    };
    let code = row.bag_code.unwrap_or_else(|| row.point_code.clone());
    view! {
        <li>
            <A href=format!("/historial/{code}") attr:class="row">
                <span class="two"><span>{row.point_name}</span><span class="code soft">{row.point_code}</span></span>
                <span class="two end-text">
                    <span>{reading}</span>
                    <span class="soft">{format!("{}, {}", row.person_name, dates::made(row.on, row.at))}</span>
                </span>
            </A>
        </li>
    }
}

/// Two small charts, because the two numbers have different scales. A week without counts has no bar.
#[component]
fn Trend(weeks: Vec<TrendWeek>, start: RwSignal<Date>) -> impl IntoView {
    if weeks.iter().all(|w| w.totals.traps == 0) {
        return None;
    }
    let value =
        |value: Option<f64>, unit: &str| value.map_or(t!("Sin datos").to_owned(), |v| format!("{}{unit}", short(v)));
    let table = weeks
        .iter()
        .map(|w| {
            view! {
                <tr>
                    <th scope="row">{dates::week(w.start)}</th>
                    <td>{value(w.totals.positivity(), " %")}</td>
                    <td>{value(w.totals.density(), "")}</td>
                </tr>
            }
        })
        .collect_view();
    let chart = |title: &'static str, unit: &'static str, top: Option<f64>, read: fn(Counted) -> Option<f64>| {
        let values: Vec<_> = weeks.iter().map(|w| (w.start, read(w.totals))).collect();
        view! { <Bars title unit top values start /> }
    };
    Some(view! {
        <section class="stack" aria-label=t!("Últimas 12 semanas")>
            <div class="charts">
                {chart(t!("Ovitrampas con huevos"), " %", Some(100.0), Counted::positivity)}
                {chart(t!("Promedio de huevos en ellas"), "", None, Counted::density)}
            </div>
            <details>
                <summary>{t!("Ver las 12 semanas en una tabla")}</summary>
                <table>
                    <thead>
                        <tr>
                            <th scope="col">{t!("Semana")}</th>
                            <th scope="col">{t!("Ovitrampas con huevos")}</th>
                            <th scope="col">{t!("Promedio de huevos en ellas")}</th>
                        </tr>
                    </thead>
                    <tbody>{table}</tbody>
                </table>
            </details>
        </section>
    })
}

/// One bar for each week, or month. Touching one opens it.
#[component]
pub fn Bars(
    #[prop(into)] title: String,
    unit: &'static str,
    top: Option<f64>,
    values: Vec<(Date, Option<f64>)>,
    start: RwSignal<Date>,
    #[prop(optional)] by_month: bool,
    /// A line across the chart, with the name of what it marks.
    #[prop(optional)]
    mark: Option<(f64, &'static str)>,
    /// A second line under each value, such as how many were counted that week.
    #[prop(optional)]
    notes: Vec<(Date, String)>,
    /// From this week on, the bars are drawn apart: something began, such as the first release.
    #[prop(default = None)]
    since: Option<Date>,
    /// Weeks to draw with a hatched background, each with the one line that says why.
    #[prop(optional)]
    watched: Vec<(Date, String)>,
) -> impl IntoView {
    let highest = values.iter().filter_map(|v| v.1).fold(0.0, f64::max);
    let top = top.unwrap_or(if highest > 0.0 { highest } else { 1.0 });
    let current = start.get_untracked();
    let bars = values
        .into_iter()
        .map(|(week_start, value)| {
            let text = value.map_or(t!("Sin datos").to_owned(), |v| match unit {
                "" if v >= 1000.0 => number(v as usize),
                "" => short(v),
                _ => format!("{} {}", decimals(v, if v < 1.0 { 2 } else { 1 }), unit.trim()),
            });
            let note = notes.iter().find(|(week, _)| *week == week_start).map(|(_, note)| note.clone());
            let (name, whole) = if by_month {
                (dates::month(week_start).to_owned(), dates::whole_month(week_start))
            } else {
                (region::week_start().week(week_start).number.to_string(), dates::week(week_start))
            };
            let after = since.is_some_and(|since| week_start >= since);
            let watch = watched.iter().find(|(week, _)| *week == week_start).map(|(_, why)| why.clone());
            view! {
                <button
                    class=match (after, watch.is_some()) {
                        (true, true) => "bar-slot after watched",
                        (true, false) => "bar-slot after",
                        (false, true) => "bar-slot watched",
                        (false, false) => "bar-slot",
                    }
                    aria-label={
                        let said = note.as_ref().map_or_else(|| format!("{whole}: {text}"), |note| format!("{whole}: {text}, {note}"));
                        let said = if after { format!("{said}, {}", t!("después de la primera liberación")) } else { said };
                        match &watch { Some(why) => format!("{said}, {why}"), None => said }
                    }
                    aria-current=(week_start == current).then_some("true")
                    on:click=move |_| start.set(week_start)
                >
                    <span class="value" title=note.clone().unwrap_or_default()>{text.clone()}</span>
                    <span class="bar-area">
                        {value.map(|v| view! { <span class="bar-fill" style:height=format!("{}%", v * 100.0 / top)></span> })}
                    </span>
                    <span class="soft">{name}</span>
                </button>
            }
        })
        .collect_view();
    let line = mark.filter(|(at, _)| *at > 0.0 && *at <= top).map(|(at, name)| {
        view! {
            <span class="bar-mark" style:--at=format!("{}", at / top) aria-hidden="true">
                <span>{name}" "{short(at)}{unit}</span>
            </span>
        }
    });
    view! {
        <figure class="chart">
            <figcaption>{title}<span class="soft">{if by_month { t!(" por mes") } else { t!(" por semana") }}</span></figcaption>
            <div class="bars">{bars}{line}</div>
            {since.map(|since| view! {
                <p class="soft">{t!("Las barras marcadas son desde el {}, cuando empezaron las liberaciones.", dates::day(since))}</p>
            })}
        </figure>
    }
}

#[component]
fn Download(part: Filters, close: Callback<()>) -> impl IntoView {
    let work = work();
    let today = dates::today();
    let from =
        RwSignal::new(Date::from_calendar_date(today.year(), time::Month::January, 1).unwrap_or(today).to_string());
    let to = RwSignal::new(today.to_string());
    let link = move || {
        let (first, last) = (dates::parse(&from.get())?, dates::parse(&to.get())?);
        let is_valid = first <= last && last - first <= time::Duration::days(366);
        let center = work.center().filter(|_| is_valid)?;
        Some(format!(
            "/api/results.csv?center_id={center}&from={first}&to={last}{}&language={}",
            part.query(),
            language().as_str()
        ))
    };
    view! {
        <Panel title=t!("Descargar resultados") close>
            <div class="stack">
                <div class="pair">
                    <div class="field">
                        <label for="from">{t!("Desde")}</label>
                        <input id="from" type="date" bind:value=from />
                    </div>
                    <div class="field">
                        <label for="to">{t!("Hasta")}</label>
                        <input id="to" type="date" bind:value=to />
                    </div>
                </div>
                {move || match link() {
                    Some(link) => {
                        view! { <a class="primary" href=link download=t!("resultados.csv") rel="external">{t!("Descargar para Excel")}</a> }
                            .into_any()
                    }
                    None => view! { <p class="message">{t!("Elige un periodo de hasta un año.")}</p> }.into_any(),
                }}
            </div>
        </Panel>
    }
}

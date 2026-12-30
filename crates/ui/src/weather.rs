//! The weather of a week over the map, and whether eggs and releases changed with it.

use std::{collections::BTreeMap, time::Duration as Wait};

use aedes_domain::weather::{
    CORNERS, Comparison, Conditions, Factor, MAX_LAG, MIN_WEEKS, Outcome, Relation, Released, Trap, WeatherReport,
    compare, pairs,
};
use leptos::{leptos_dom::helpers::IntervalHandle, prelude::*};
use serde::Serialize;
use time::{Date, Duration};

use crate::words::t;
use crate::{
    dates,
    measures::{count, decimals, degrees, degrees_unit, rain, rain_unit, rain_written, short, wind, wind_unit},
    parts::{CenterChoice, Nothing, Remote, Shape, WeekChoice, remote, work},
    region::is_imperial,
    results::Bars,
    visits::NextStep,
};

/// How long each day stays while the week is playing.
const DAY_TURN: Wait = Wait::from_millis(1600);
const CHART_WEEKS: usize = 12;

struct Words {
    name: &'static str,
    unit: &'static str,
    /// `Con más calor`
    more: &'static str,
    layer: &'static str,
    /// The same colors for the same values in any week, so weeks and centers can be compared.
    stops: &'static [(f64, &'static str)],
}

const HEAT: &[(f64, &str)] = &[
    (-5.0, "#6a4fd0"),
    (0.0, "#4f6fe8"),
    (5.0, "#3f98f0"),
    (10.0, "#35bfd8"),
    (15.0, "#45c99a"),
    (20.0, "#a9d64f"),
    (25.0, "#ffd43a"),
    (30.0, "#ff9a2b"),
    (35.0, "#f2502e"),
    (40.0, "#a8163f"),
];
/// Where it did not rain, the map is seen as it is.
const RAIN: &[(f64, &str)] = &[
    (0.0, "#8fd0ff00"),
    (1.0, "#8fd0ff99"),
    (5.0, "#4ba8ff"),
    (15.0, "#1f6bff"),
    (30.0, "#5a3df0"),
    (60.0, "#b63ad8"),
    (100.0, "#ff4f9a"),
];
/// The lines of the wind are white, so there are no light colors.
const WIND: &[(f64, &str)] =
    &[(0.0, "#5fa8bd"), (10.0, "#3d92bf"), (20.0, "#3a6fd0"), (35.0, "#6a4fd6"), (50.0, "#a83cc4"), (75.0, "#d8347a")];

fn words(factor: Factor) -> Words {
    match factor {
        Factor::Temperature => Words {
            name: t!("Temperatura"),
            unit: degrees_unit(),
            more: t!("calor"),
            layer: "temperature",
            stops: HEAT,
        },
        Factor::Rain => Words { name: t!("Lluvia"), unit: rain_unit(), more: t!("lluvia"), layer: "rain", stops: RAIN },
        Factor::Wind => Words { name: t!("Viento"), unit: wind_unit(), more: t!("viento"), layer: "wind", stops: WIND },
    }
}

/// In the units of the organization.
fn local(factor: Factor, value: f64) -> f64 {
    match factor {
        Factor::Temperature => degrees(value),
        Factor::Rain => rain(value),
        Factor::Wind => wind(value),
    }
}

fn decimals_of(factor: Factor) -> usize {
    // Inches are large.
    usize::from(factor == Factor::Rain && is_imperial())
}

/// Its name, its unit and how to say that there is more of it.
fn outcome_words(outcome: Outcome) -> (&'static str, &'static str, &'static str) {
    match outcome {
        Outcome::Eggs => (t!("Huevos por ovitrampa"), "", t!("huevos")),
        Outcome::Releases => (t!("Liberaciones hechas"), " %", t!("liberaciones hechas")),
        Outcome::Wolbachia => (t!("Mosquitos con Wolbachia"), " %", "Wolbachia"),
    }
}

/// Eggs take days to appear after the weather that helped them, and Wolbachia takes weeks.
fn usual_lag(outcome: Outcome) -> usize {
    match outcome {
        Outcome::Eggs => 1,
        Outcome::Releases => 0,
        Outcome::Wolbachia => MAX_LAG,
    }
}

fn whole(value: f64) -> String {
    // Without this, a small negative number is written as -0.
    format!("{:.0}", value.round() + 0.0)
}

/// `del noreste`
fn compass(from: f64) -> &'static str {
    fn names() -> [&'static str; 8] {
        [
            t!("del norte"),
            t!("del noreste"),
            t!("del este"),
            t!("del sureste"),
            t!("del sur"),
            t!("del suroeste"),
            t!("del oeste"),
            t!("del noroeste"),
        ]
    }
    names()[(from / 45.0).round() as usize % 8]
}

#[component]
pub fn Weather() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(dates::this_week());
    let report: Remote<WeatherReport> =
        remote(work.state, move || work.center().map(|id| format!("/api/weather?center_id={id}&on={}", start.get())));
    let factor = RwSignal::new(Factor::Temperature);
    let outcome = RwSignal::new(Outcome::Eggs);
    let lag = RwSignal::new(usual_lag(Outcome::Eggs));
    view! {
        <header class="title">
            <h1>{t!("Clima")}</h1>
            <div class="actions">
                <CenterChoice />
                <WeekChoice start />
            </div>
        </header>
        {move || {
            report
                .show_after(Shape::Board, move |report| {
                    if !report.has_points {
                        return view! {
                            <NextStep text=t!("El clima se busca donde están los puntos. Todavía no hay.") href="/puntos" link=t!("Ir a Puntos") />
                        }
                            .into_any();
                    }
                    let is_known = !report.spots.is_empty() || report.weeks.iter().any(|w| w.weather.is_some());
                    if !is_known {
                        let text = if report.is_on {
                            t!("El clima llega solo. La primera vez tarda unos minutos.")
                        } else {
                            t!("El servicio de clima está apagado. Lo enciende quien administra el servidor.")
                        };
                        return view! { <p>{text}</p> }.into_any();
                    }
                    let report = StoredValue::new(report);
                    view! {
                        <OneWeek report factor />
                        <Effect report factor outcome lag start />
                        <p class="soft">
                            {t!("Datos del clima: ")}
                            <a href="https://open-meteo.com/" target="_blank" rel="noreferrer">"Open-Meteo.com"</a>
                            {t!(", CC BY 4.0. Son cálculos de modelos, no mediciones en cada punto.")}
                        </p>
                    }
                        .into_any()
                })
                .into_any()
        }}
    }
}

#[component]
fn OneWeek(report: StoredValue<WeatherReport>, factor: RwSignal<Factor>) -> impl IntoView {
    let chosen = RwSignal::new(None::<Date>);
    let first = report.with_value(|r| r.weeks.last().map_or_else(dates::today, |w| w.start));
    if report.with_value(|r| r.spots.is_empty()) {
        return view! { <Nothing text=t!("No hay clima guardado de esta semana.") /> }.into_any();
    }
    let is_mixed = report.with_value(|r| r.spots.iter().any(|s| s.is_forecast));
    let days = (0..7)
        .map(|n| first + Duration::days(n))
        .map(|on| {
            let day = report.with_value(|r| r.day(on));
            let released = report.with_value(|r| r.releases.iter().find(|(day, _)| *day == on).map(|r| r.1));
            view! { <Day on day released is_mixed chosen /> }
        })
        .collect_view();
    let layers = Factor::ALL
        .map(|which| {
            view! {
                <button
                    aria-pressed=move || (factor.get() == which).to_string()
                    on:click=move |_| factor.set(which)
                >
                    {words(which).name}
                </button>
            }
        })
        .collect_view();
    // The days that are known, after the whole week.
    let frames = StoredValue::new(
        std::iter::once(None)
            .chain(
                (0..7)
                    .map(|n| first + Duration::days(n))
                    .filter(|on| report.with_value(|r| r.day(*on).is_some()))
                    .map(Some),
            )
            .collect::<Vec<_>>(),
    );
    let scene = Memo::new(move |_| {
        let scene = report.with_value(|r| frames.with_value(|frames| scene(r, factor.get(), frames)));
        serde_json::to_string(&scene).unwrap_or_else(|_| "{}".to_owned())
    });
    let shown = move || frames.with_value(|frames| frames.iter().position(|on| *on == chosen.get()).unwrap_or(0));
    let caption = move || match factor.get() {
        Factor::Temperature => t!("Temperatura media"),
        Factor::Rain => t!("Lluvia total"),
        Factor::Wind => t!("Viento más fuerte del día"),
    };
    let has_traps = report.with_value(|r| !r.traps.is_empty());
    view! {
        <figure class="weather-box">
            <weather-map prop:scene=move || scene.get() prop:shown=move || shown() as f64></weather-map>
            <div class="segments glass" role="group" aria-label=t!("Qué muestra el mapa")>{layers}</div>
            <Scale factor />
            <Timeline report frames chosen caption=Signal::derive(caption) />
        </figure>
        {has_traps
            .then(|| {
                view! {
                    <p class="legend">
                        <span><i class="alert"></i>{t!("Con huevos")}</span>
                        <span><i></i>{t!("Sin huevos")}</span>
                        <span><i class="unknown"></i>{t!("Sin conteo")}</span>
                    </p>
                }
            })}
        <div class="sky" role="group" aria-label=t!("Días")>{days}</div>
    }
    .into_any()
}

/// The colors and their values, from the highest to the lowest.
#[component]
fn Scale(factor: RwSignal<Factor>) -> impl IntoView {
    move || {
        let factor = factor.get();
        let Words { stops, unit, .. } = words(factor);
        let written = |value| decimals(local(factor, value), decimals_of(factor));
        let steps = (stops.len() - 1) as f64;
        // Each color is as far from the next one, whatever their values.
        let colors: Vec<_> = stops
            .iter()
            .enumerate()
            .map(|(i, (_, color))| format!("{color} {:.1}%", i as f64 / steps * 100.0))
            .collect();
        let values = stops.iter().rev().map(|(value, _)| view! { <li>{written(*value)}</li> }).collect_view();
        view! {
            <div class="scale glass">
                <span>{unit}</span>
                <i style:background=format!("linear-gradient(to top, {})", colors.join(", "))></i>
                <ul>{values}</ul>
            </div>
        }
    }
}

/// Goes through the days of the week, by hand or by itself.
#[component]
fn Timeline(
    report: StoredValue<WeatherReport>,
    frames: StoredValue<Vec<Option<Date>>>,
    chosen: RwSignal<Option<Date>>,
    caption: Signal<&'static str>,
) -> impl IntoView {
    let timer = StoredValue::new(None::<IntervalHandle>);
    let is_playing = RwSignal::new(false);
    let stop = move || {
        if let Some(timer) = timer.try_update_value(Option::take).flatten() {
            timer.clear();
        }
        is_playing.try_set(false);
    };
    on_cleanup(stop);
    let last = frames.with_value(|f| f.len() - 1);
    let position = move || frames.with_value(|f| f.iter().position(|on| *on == chosen.get()).unwrap_or(0));
    let go = move |n: usize| chosen.set(frames.with_value(|f| f.get(n).copied().flatten()));
    let next = move || match position() {
        n if n < last => go(n + 1),
        _ => stop(),
    };
    let play = move |_| {
        if is_playing.get() {
            return stop();
        }
        if position() == last {
            go(1);
        } else {
            next();
        }
        is_playing.set(true);
        timer.set_value(set_interval_with_handle(next, DAY_TURN).ok());
    };
    let day = move || match chosen.get() {
        None => t!("toda la semana").to_owned(),
        Some(on) => {
            let is_forecast = report.with_value(|r| r.day(on).is_some_and(|(_, is_forecast)| is_forecast));
            format!("{}{}", dates::day(on), if is_forecast { t!(", pronóstico") } else { "" })
        }
    };
    view! {
        <figcaption class="timeline glass">
            <button
                class="play"
                aria-label=move || if is_playing.get() { t!("Pausar") } else { t!("Ver la semana día por día") }
                on:click=play
            >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                    <path d=move || if is_playing.get() { "M7 5h3.5v14H7zM13.5 5H17v14h-3.5z" } else { "M8 4.5v15l12-7.5z" }></path>
                </svg>
            </button>
            <span>{move || format!("{}, {}", caption.get(), day())}</span>
            <input
                type="range"
                aria-label=t!("Día en el mapa")
                aria-valuetext=day
                min="0"
                max=last.to_string()
                prop:value=move || position().to_string()
                on:input=move |e| {
                    stop();
                    go(event_target_value(&e).parse().unwrap_or(0));
                }
            />
        </figcaption>
    }
}

/// Touching a day shows it in the map. Touching it again returns to the week.
#[component]
fn Day(
    on: Date,
    day: Option<(Conditions, bool)>,
    released: Option<Released>,
    /// Whether the week has forecasts, so the days line up.
    is_mixed: bool,
    chosen: RwSignal<Option<Date>>,
) -> impl IntoView {
    let Some((conditions, is_forecast)) = day else {
        return view! { <div class="sky-day"><strong>{dates::day(on)}</strong><span class="soft">{t!("Sin datos")}</span></div> }
            .into_any();
    };
    let done = released.map(|r| {
        view! {
            <span class="soft">
                {t!("{} de {}", r.done, count(r.planned as usize, t!("liberación"), t!("liberaciones")))}
            </span>
        }
    });
    let stopped = released.filter(|r| r.stopped > 0).map(|r| {
        view! {
            <span class="badge warn">{count(r.stopped as usize, t!("detenida por clima"), t!("detenidas por clima"))}</span>
        }
    });
    let turn = format!("rotate({:.0}deg)", conditions.wind_from + 180.0);
    view! {
        <button
            class="sky-day"
            aria-pressed=move || (chosen.get() == Some(on)).to_string()
            on:click=move |_| chosen.update(|now| *now = if *now == Some(on) { None } else { Some(on) })
        >
            <strong>{dates::day(on)}</strong>
            {(is_forecast || is_mixed).then(|| view! { <span class="soft">{if is_forecast { t!("Pronóstico") } else { "\u{a0}" }}</span> })}
            <span class="range">
                {format!("{}°", whole(degrees(conditions.highest)))}
                <span class="soft">{format!(" {}°", whole(degrees(conditions.lowest)))}</span>
            </span>
            <span>{t!("Lluvia {} {}", rain_written(conditions.rain_mm), rain_unit())}</span>
            <span title=t!("Viento {}", compass(conditions.wind_from))>
                <svg class="toward" viewBox="0 0 24 24" aria-hidden="true" style:transform=turn>
                    <path d="M12 21V4M5 11l7-7 7 7"></path>
                </svg>
                <span class="hidden">{t!("Viento ")}</span>
                {format!(" {} {}", whole(wind(conditions.wind_kmh)), wind_unit())}
            </span>
            {done}
            {stopped}
        </button>
    }
    .into_any()
}

#[derive(Serialize)]
struct Point {
    code: String,
    lat: f64,
    lon: f64,
    look: &'static str,
}

/// The weather in each corner, on a day or in the whole week.
#[derive(Serialize)]
struct Frame {
    values: Vec<f64>,
    wind: Vec<f64>,
    from: Vec<f64>,
}

/// What the map paints.
#[derive(Serialize)]
struct Scene {
    layer: &'static str,
    unit: &'static str,
    /// From what is stored to what is read.
    scale: f64,
    offset: f64,
    decimals: usize,
    stops: &'static [(f64, &'static str)],
    step: i16,
    corners: Vec<(i32, i32)>,
    frames: Vec<Frame>,
    points: Vec<Point>,
}

fn scene(report: &WeatherReport, factor: Factor, frames: &[Option<Date>]) -> Scene {
    let place = |lat: f64, lon: f64| ((lat * CORNERS).round() as i32, (lon * CORNERS).round() as i32);
    let mut corners = Vec::new();
    let frames = frames
        .iter()
        .map(|on| {
            let found: BTreeMap<_, _> =
                report.corners(*on).into_iter().map(|(lat, lon, c)| (place(lat, lon), c)).collect();
            // The week has every corner that some day has.
            if corners.is_empty() {
                corners = found.keys().copied().collect();
            }
            let week = |read: &dyn Fn(&Conditions) -> f64| {
                corners.iter().map(|corner| found.get(corner).map_or(0.0, read)).collect()
            };
            Frame { values: week(&|c| factor.of(c)), wind: week(&|c| c.wind_kmh), from: week(&|c| c.wind_from) }
        })
        .collect();
    let point = |trap: &Trap| Point {
        code: trap.code.clone(),
        lat: trap.latitude,
        lon: trap.longitude,
        look: match trap.eggs {
            None => "unknown",
            Some(0) => "free",
            Some(_) => "alert",
        },
    };
    let offset = local(factor, 0.0);
    Scene {
        layer: words(factor).layer,
        scale: local(factor, 1.0) - offset,
        offset,
        decimals: decimals_of(factor),
        unit: if factor == Factor::Temperature { "°" } else { "" },
        stops: words(factor).stops,
        step: report.step,
        corners,
        frames,
        points: report.traps.iter().map(point).collect(),
    }
}

#[component]
fn Effect(
    report: StoredValue<WeatherReport>,
    factor: RwSignal<Factor>,
    outcome: RwSignal<Outcome>,
    lag: RwSignal<usize>,
    start: RwSignal<Date>,
) -> impl IntoView {
    let outcomes = Outcome::ALL
        .map(|which| {
            view! {
                <button
                    class="chip"
                    aria-pressed=move || (outcome.get() == which).to_string()
                    on:click=move |_| {
                        outcome.set(which);
                        lag.set(usual_lag(which));
                    }
                >
                    {outcome_words(which).0}
                </button>
            }
        })
        .collect_view();
    let lags = (0..=MAX_LAG)
        .map(|n| {
            let text = match n {
                0 => t!("de la misma semana").to_owned(),
                1 => t!("de una semana antes").to_owned(),
                n => t!("de {n} semanas antes"),
            };
            view! { <option value=n.to_string() prop:selected=move || lag.get() == n>{text}</option> }
        })
        .collect_view();
    let charts = move || {
        let (factor, outcome) = (factor.get(), outcome.get());
        let (weather, results): (Vec<_>, Vec<_>) = report.with_value(|r| {
            let last = r.weeks.iter().skip(r.weeks.len().saturating_sub(CHART_WEEKS));
            last.map(|w| ((w.start, w.weather.as_ref().map(|c| local(factor, factor.of(c)))), (w.start, outcome.of(w))))
                .unzip()
        });
        let (name, unit, _) = outcome_words(outcome);
        view! {
            <div class="charts">
                <Bars title=words(factor).name unit=words(factor).unit top=None values=weather start />
                <Bars title=name unit top=None values=results start />
            </div>
        }
    };
    let table = move || {
        let (outcome, lag) = (outcome.get(), lag.get());
        let found = Factor::ALL.map(|f| (f, report.with_value(|r| pairs(&r.weeks, f, outcome, lag))));
        let weeks = found[0].1.len();
        let mut unknown = t!("Fue casi igual todas las semanas");
        let mut note = t!("Compara {weeks} semanas. Que cambien juntos no prueba que el clima sea la causa.");
        if weeks < MIN_WEEKS {
            unknown = t!("Faltan semanas");
            note = t!(
                "Todavía no se puede comparar: hay {} con los dos datos y se necesitan {MIN_WEEKS}.",
                count(weeks, t!("semana"), t!("semanas"))
            );
        }
        let rows = found
            .map(|(factor, pairs)| {
                let found = (weeks >= MIN_WEEKS).then(|| compare(&pairs)).flatten();
                view! { <Compared factor outcome found unknown /> }
            })
            .collect_view();
        view! {
            <div class="table-box">
                <table class="ledger even">
                    <thead>
                        <tr>
                            <th scope="col">{t!("Clima")}</th>
                            <th scope="col">{t!("Semanas con más")}</th>
                            <th scope="col">{t!("Semanas con menos")}</th>
                            <th scope="col">{t!("Qué se ve")}</th>
                        </tr>
                    </thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <p class="soft">{note}</p>
        }
    };
    view! {
        <section class="stack">
            <h2>{t!("Cómo se relaciona con los resultados")}</h2>
            <div class="chips">
                <div class="chips" role="group" aria-label=t!("Resultado")>{outcomes}</div>
                <label class="lag">
                    {t!("Con el clima ")}
                    <select on:change=move |e| lag.set(event_target_value(&e).parse().unwrap_or(0))>{lags}</select>
                </label>
            </div>
            {table}
            {charts}
        </section>
    }
}

#[component]
fn Compared(
    factor: Factor,
    outcome: Outcome,
    found: Option<Comparison>,
    /// What to say when there is nothing to compare.
    unknown: &'static str,
) -> impl IntoView {
    let Words { name, unit, more, .. } = words(factor);
    let (_, of, what) = outcome_words(outcome);
    let Some(found) = found else {
        return view! {
            <tr>
                <td data-label=t!("Clima")>{name}</td>
                <td data-label=t!("Qué se ve") colspan="3" class="soft">{unknown}</td>
            </tr>
        }
        .into_any();
    };
    let most = if decimals_of(factor) > 0 { 2 } else { 1 };
    let limit = format!("{} {unit}", decimals(local(factor, found.limit), most));
    let side = |value: f64, text: String| {
        view! { <span class="two"><strong>{format!("{}{of}", short(value))}</strong><span class="soft">{text}</span></span> }
    };
    let seen = match found.relation {
        Relation::More => view! { <strong>{t!("Con más {more}, más {what}")}</strong> }.into_any(),
        Relation::Less => view! { <strong>{t!("Con más {more}, menos {what}")}</strong> }.into_any(),
        Relation::Unclear => view! { <span class="soft">{t!("Sin relación clara")}</span> }.into_any(),
    };
    view! {
        <tr>
            <td data-label=t!("Clima")>{name}</td>
            <td data-label=t!("Semanas con más")>{side(found.high, t!("Más de {limit}"))}</td>
            <td data-label=t!("Semanas con menos")>{side(found.low, t!("Hasta {limit}"))}</td>
            <td data-label=t!("Qué se ve")>{seen}</td>
        </tr>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_is_named_by_where_it_comes_from() {
        assert_eq!([0.0, 44.0, 180.0, 359.0].map(compass), ["del norte", "del noreste", "del sur", "del norte"]);
        assert_eq!(whole(-0.2), "0");
    }
}

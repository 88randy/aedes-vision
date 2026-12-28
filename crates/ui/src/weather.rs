//! The weather of a week over the map, and whether eggs and releases changed with it.

use aedes_domain::{
    weather::{
        Comparison, Conditions, Factor, MAX_LAG, MIN_WEEKS, Outcome, Relation, Released, Trap, WeatherReport, compare,
        pairs,
    },
    week,
};
use leptos::prelude::*;
use serde::Serialize;
use time::{Date, Duration};

use crate::{
    dates,
    parts::{CenterChoice, Remote, WeekChoice, count, remote, work},
    results::{Bars, short},
    visits::NextStep,
};

const CHART_WEEKS: usize = 12;

struct Words {
    name: &'static str,
    unit: &'static str,
    /// `Con más calor`
    more: &'static str,
    /// The map changes its colors only when the difference is larger than this.
    least_span: f64,
    layer: &'static str,
}

fn words(factor: Factor) -> Words {
    match factor {
        Factor::Temperature => {
            Words { name: "Temperatura", unit: " °C", more: "calor", least_span: 4.0, layer: "temperature" }
        }
        Factor::Rain => Words { name: "Lluvia", unit: " mm", more: "lluvia", least_span: 10.0, layer: "rain" },
        Factor::Wind => Words { name: "Viento", unit: " km/h", more: "viento", least_span: 10.0, layer: "wind" },
    }
}

/// Its name, its unit and how to say that there is more of it.
fn outcome_words(outcome: Outcome) -> (&'static str, &'static str, &'static str) {
    match outcome {
        Outcome::Eggs => ("Huevos por ovitrampa", "", "huevos"),
        Outcome::Releases => ("Liberaciones hechas", " %", "liberaciones hechas"),
        Outcome::Wolbachia => ("Mosquitos con Wolbachia", " %", "Wolbachia"),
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
    const NAMES: [&str; 8] =
        ["del norte", "del noreste", "del este", "del sureste", "del sur", "del suroeste", "del oeste", "del noroeste"];
    NAMES[(from / 45.0).round() as usize % 8]
}

#[component]
pub fn Weather() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(week::start(dates::today()));
    let report: Remote<WeatherReport> =
        remote(work.state, move || work.center().map(|id| format!("/api/weather?center_id={id}&on={}", start.get())));
    let factor = RwSignal::new(Factor::Temperature);
    let outcome = RwSignal::new(Outcome::Eggs);
    let lag = RwSignal::new(usual_lag(Outcome::Eggs));
    view! {
        <header class="title">
            <h1>"Clima"</h1>
            <div class="actions">
                <CenterChoice />
                <WeekChoice start />
            </div>
        </header>
        {move || {
            if work.centers.value().is_some() && work.center().is_none() {
                return view! { <NextStep text="Para empezar, agrega un centro." href="/centros" link="Ir a Centros" /> }.into_any();
            }
            report
                .show(move |report| {
                    if !report.has_points {
                        return view! {
                            <NextStep text="El clima se busca donde están los puntos. Todavía no hay." href="/puntos" link="Ir a Puntos" />
                        }
                            .into_any();
                    }
                    let is_known = !report.spots.is_empty() || report.weeks.iter().any(|w| w.weather.is_some());
                    if !is_known {
                        let text = if report.is_on {
                            "El clima llega solo. La primera vez tarda unos minutos."
                        } else {
                            "El servicio de clima está apagado. Lo enciende quien administra el servidor."
                        };
                        return view! { <p>{text}</p> }.into_any();
                    }
                    let report = StoredValue::new(report);
                    view! {
                        <OneWeek report factor />
                        <Effect report factor outcome lag start />
                        <p class="soft">
                            "Datos del clima: "
                            <a href="https://open-meteo.com/" target="_blank" rel="noreferrer">"Open-Meteo.com"</a>
                            ", CC BY 4.0. Son cálculos de modelos, no mediciones en cada punto."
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
        return view! { <p>"No hay clima guardado de esta semana."</p> }.into_any();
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
                    class="chip"
                    aria-pressed=move || (factor.get() == which).to_string()
                    on:click=move |_| factor.set(which)
                >
                    {words(which).name}
                </button>
            }
        })
        .collect_view();
    let scene = Memo::new(move |_| report.with_value(|r| scene(r, factor.get(), chosen.get())));
    let json = move || scene.with(|s| serde_json::to_string(s).unwrap_or_else(|_| "{}".to_owned()));
    let period = move || match chosen.get() {
        None => "toda la semana".to_owned(),
        Some(on) => dates::day(on),
    };
    let caption = move || match factor.get() {
        Factor::Temperature => "Temperatura media",
        Factor::Rain => "Lluvia total",
        Factor::Wind => "Viento más fuerte del día",
    };
    let has_traps = report.with_value(|r| !r.traps.is_empty());
    view! {
        <div class="sky" role="group" aria-label="Días">{days}</div>
        <figure class="weather-box">
            <div class="chips" role="group" aria-label="Qué muestra el mapa">{layers}</div>
            <weather-map prop:scene=json></weather-map>
            <figcaption class="legend">
                <span>{move || format!("{}, {}", caption(), period())}</span>
                <span class="scale">
                    {move || scene.with(|s| format!("{}{}", whole(s.low), words(factor.get()).unit))}
                    <i class=move || format!("ramp {}", words(factor.get()).layer)></i>
                    {move || scene.with(|s| format!("{}{}", whole(s.high), words(factor.get()).unit))}
                </span>
                {has_traps
                    .then(|| {
                        view! {
                            <span><i class="alert"></i>"Con huevos"</span>
                            <span><i></i>"Sin huevos"</span>
                            <span><i class="unknown"></i>"Sin conteo"</span>
                        }
                    })}
            </figcaption>
        </figure>
    }
    .into_any()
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
        return view! { <div class="sky-day"><strong>{dates::day(on)}</strong><span class="soft">"Sin datos"</span></div> }
            .into_any();
    };
    let done = released.map(|r| {
        view! {
            <span class="soft">
                {format!("{} de {}", r.done, count(r.planned as usize, "liberación", "liberaciones"))}
            </span>
        }
    });
    let stopped = released.filter(|r| r.stopped > 0).map(|r| {
        view! {
            <span class="badge warn">{count(r.stopped as usize, "detenida por clima", "detenidas por clima")}</span>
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
            {(is_forecast || is_mixed).then(|| view! { <span class="soft">{if is_forecast { "Pronóstico" } else { "\u{a0}" }}</span> })}
            <span class="range">
                {format!("{}°", whole(conditions.highest))}
                <span class="soft">{format!(" {}°", whole(conditions.lowest))}</span>
            </span>
            <span>{format!("Lluvia {} mm", short(conditions.rain_mm))}</span>
            <span title=format!("Viento {}", compass(conditions.wind_from))>
                <svg class="toward" viewBox="0 0 24 24" aria-hidden="true" style:transform=turn>
                    <path d="M12 21V4M5 11l7-7 7 7"></path>
                </svg>
                <span class="hidden">"Viento "</span>
                {format!(" {} km/h", whole(conditions.wind_kmh))}
            </span>
            {done}
            {stopped}
        </button>
    }
    .into_any()
}

#[derive(Serialize, Clone, PartialEq)]
struct Corner {
    lat: f64,
    lon: f64,
    value: f64,
    wind: f64,
    from: f64,
}

#[derive(Serialize, Clone, PartialEq)]
struct Point {
    code: String,
    lat: f64,
    lon: f64,
    look: &'static str,
}

/// What the map paints.
#[derive(Serialize, Clone, PartialEq)]
struct Scene {
    layer: &'static str,
    low: f64,
    high: f64,
    unit: &'static str,
    corners: Vec<Corner>,
    points: Vec<Point>,
}

fn scene(report: &WeatherReport, factor: Factor, on: Option<Date>) -> Scene {
    let corners: Vec<_> = report
        .corners(on)
        .into_iter()
        .map(|(lat, lon, c)| Corner { lat, lon, value: factor.of(&c), wind: c.wind_kmh, from: c.wind_from })
        .collect();
    let (low, high) = scale(corners.iter().map(|c| c.value), words(factor).least_span, factor == Factor::Temperature);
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
    Scene {
        layer: words(factor).layer,
        low,
        high,
        unit: if factor == Factor::Temperature { "°" } else { "" },
        corners,
        points: report.traps.iter().map(point).collect(),
    }
}

/// The values of the first and last color. Small differences stay small: a tenth of a degree is not another color.
fn scale(values: impl Iterator<Item = f64> + Clone, least: f64, can_be_negative: bool) -> (f64, f64) {
    let (low, high) = (values.clone().fold(f64::INFINITY, f64::min), values.fold(f64::NEG_INFINITY, f64::max));
    if !low.is_finite() {
        return (0.0, least);
    }
    let missing = (least - (high - low)).max(0.0) / 2.0;
    let low = (low - missing).floor();
    let low = if can_be_negative { low } else { low.max(0.0) };
    (low, (high + missing).ceil().max(low + least))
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
                0 => "de la misma semana".to_owned(),
                1 => "de una semana antes".to_owned(),
                n => format!("de {n} semanas antes"),
            };
            view! { <option value=n.to_string() selected=move || lag.get() == n>{text}</option> }
        })
        .collect_view();
    let charts = move || {
        let (factor, outcome) = (factor.get(), outcome.get());
        let (weather, results): (Vec<_>, Vec<_>) = report.with_value(|r| {
            let last = r.weeks.iter().skip(r.weeks.len().saturating_sub(CHART_WEEKS));
            last.map(|w| ((w.start, w.weather.as_ref().map(|c| factor.of(c))), (w.start, outcome.of(w)))).unzip()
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
        if weeks < MIN_WEEKS {
            return view! {
                <p>{format!("Todavía no se puede comparar: hay {} con los dos datos y se necesitan {MIN_WEEKS}.", count(weeks, "semana", "semanas"))}</p>
            }
            .into_any();
        }
        let rows =
            found.map(|(factor, pairs)| view! { <Compared factor outcome found=compare(&pairs) /> }).collect_view();
        view! {
            <div class="table-box">
                <table class="ledger">
                    <thead>
                        <tr>
                            <th scope="col">"Clima"</th>
                            <th scope="col">"Semanas con más"</th>
                            <th scope="col">"Semanas con menos"</th>
                            <th scope="col">"Qué se ve"</th>
                        </tr>
                    </thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <p class="soft">
                {format!("Compara {weeks} semanas. Que cambien juntos no prueba que el clima sea la causa.")}
            </p>
        }
        .into_any()
    };
    view! {
        <section class="stack">
            <h2>"Cómo se relaciona con los resultados"</h2>
            <div class="chips">
                <div class="chips" role="group" aria-label="Resultado">{outcomes}</div>
                <label class="lag">
                    "Con el clima "
                    <select on:change=move |e| lag.set(event_target_value(&e).parse().unwrap_or(0))>{lags}</select>
                </label>
            </div>
            {table}
            {charts}
        </section>
    }
}

#[component]
fn Compared(factor: Factor, outcome: Outcome, found: Option<Comparison>) -> impl IntoView {
    let Words { name, unit, more, .. } = words(factor);
    let (_, of, what) = outcome_words(outcome);
    let Some(found) = found else {
        return view! {
            <tr>
                <td data-label="Clima">{name}</td>
                <td data-label="Qué se ve" colspan="3" class="soft">"Fue casi igual todas las semanas"</td>
            </tr>
        }
        .into_any();
    };
    let limit = format!("{}{unit}", short(found.limit));
    let side = |value: f64, text: String| {
        view! { <span class="two"><strong>{format!("{}{of}", short(value))}</strong><span class="soft">{text}</span></span> }
    };
    let seen = match found.relation {
        Relation::More => view! { <strong>{format!("Con más {more}, más {what}")}</strong> }.into_any(),
        Relation::Less => view! { <strong>{format!("Con más {more}, menos {what}")}</strong> }.into_any(),
        Relation::Unclear => view! { <span class="soft">"Sin relación clara"</span> }.into_any(),
    };
    view! {
        <tr>
            <td data-label="Clima">{name}</td>
            <td data-label="Semanas con más">{side(found.high, format!("Más de {limit}"))}</td>
            <td data-label="Semanas con menos">{side(found.low, format!("Hasta {limit}"))}</td>
            <td data-label="Qué se ve">{seen}</td>
        </tr>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_differences_keep_similar_colors() {
        assert_eq!(scale([25.0, 25.2].into_iter(), 4.0, true), (23.0, 28.0));
        assert_eq!(scale([20.0, 30.0].into_iter(), 4.0, true), (20.0, 30.0));
        assert_eq!(scale([0.0, 1.0].into_iter(), 10.0, false), (0.0, 10.0));
        assert_eq!(scale([].into_iter(), 10.0, false), (0.0, 10.0));
    }

    #[test]
    fn wind_is_named_by_where_it_comes_from() {
        assert_eq!([0.0, 44.0, 180.0, 359.0].map(compass), ["del norte", "del noreste", "del sur", "del norte"]);
        assert_eq!(whole(-0.2), "0");
    }
}

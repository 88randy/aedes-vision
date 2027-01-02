//! How many mosquitoes carry Wolbachia, in the center and in each quadrant.

use aedes_domain::heat::watching;
use aedes_domain::wolbachia::{
    DengueSamples, Establishment, PERIODS, Prevalence, QuadrantPrevalence, Rule, Standing, Tested,
};
use leptos::prelude::*;
use time::Date;
use uuid::Uuid;

use super::method_name;
use crate::map::{AreaMap, AreaMark, center_map};
use crate::words::t;
use crate::{
    dates,
    measures::{count, decimals, number, short},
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

/// The colour a situation wears on the map: good, warn, bad, or the plain one.
fn standing_look(standing: Standing) -> &'static str {
    match standing {
        Standing::Ready | Standing::Above => "good",
        Standing::Below => "warn",
        Standing::Fallen => "bad",
        Standing::NotMeasured | Standing::TooFew => "far",
    }
}

/// What each situation is called, and the colour it wears.
fn standing_name(standing: Standing) -> (&'static str, &'static str) {
    match standing {
        Standing::NotMeasured => (t!("Sin medir"), ""),
        Standing::TooFew => (t!("Faltan mosquitos"), ""),
        Standing::Below => (t!("Debajo del objetivo"), "warn"),
        Standing::Above => (t!("Arriba del objetivo"), "good"),
        Standing::Ready => (t!("Se puede dejar de liberar"), "good"),
        Standing::Fallen => (t!("Se perdió"), "bad"),
    }
}

/// The dates behind the situation, in words: since when it is above, or when it was established and lost.
fn explain(found: &Establishment, rule: Rule) -> String {
    let day = |date: Option<Date>| date.map(dates::day).unwrap_or_default();
    match found.standing {
        Standing::Ready => {
            t!("Desde el {}, {} mediciones seguidas", day(found.started_on), number(whole(found.weeks_above.into())))
        }
        Standing::Above if found.weeks_above > 0 => t!(
            "Desde el {}. Faltan {} para llegar a {}",
            day(found.started_on),
            count(whole((rule.periods - found.weeks_above).into()), t!("medición"), t!("mediciones")),
            number(whole(rule.periods.into()))
        ),
        Standing::Fallen => t!(
            "Llegó el {} y la última medición, del {}, ya está abajo",
            day(found.established_on),
            day(found.last_measured)
        ),
        Standing::TooFew => t!("Menos de {} mosquitos en cada semana", number(whole(rule.sample_size.into()))),
        _ => String::new(),
    }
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
    let (rule, last_week) = (report.rule, report.last_week);
    let total = report.quadrants.iter().fold(Tested::default(), |sum, q| sum + q.tested);
    let pending: i64 = report.quadrants.iter().map(|q| q.pending).sum();
    let dengue = report.quadrants.iter().fold(DengueSamples::default(), |sum, q| sum + q.dengue);
    let looked = dengue.tested > 0;
    let measured = report.quadrants.iter().filter(|q| q.tested.total() > 0).count();
    let ready = report.quadrants.iter().filter(|q| q.establishment.standing == Standing::Ready).count();
    let old = report.quadrants.iter().filter(|q| q.establishment.is_stale(last_week, rule)).count();
    // A week that follows a heat spell is hatched: heat damages wMel, so a dip there may be temporary. The chart
    // says the two things happened close in time, never that one caused the other.
    let heat_rule = report.heat_rule;
    let spells = report.heat.clone();
    let watched: Vec<(Date, String)> = report
        .trend
        .iter()
        .filter_map(|(week, _)| {
            let spell = watching(&spells, *week + time::Duration::days(6), heat_rule)?;
            Some((
                *week,
                t!(
                    "después del calor del {} al {}, que llegó a {} °C",
                    dates::day(spell.started_on),
                    dates::day(spell.ended_on),
                    decimals(spell.highest, 1),
                ),
            ))
        })
        .collect();
    let hot_weeks = watched.len();
    let trend = report.trend.iter().any(|(_, t)| t.total() > 0).then(|| {
        let values = report.trend.iter().map(|(first, t)| (*first, t.prevalence())).collect();
        let notes =
            report.trend.iter().map(|(first, t)| (*first, t!("{} mosquitos", number(whole(t.total()))))).collect();
        let mark = (f64::from(rule.threshold), t!("Objetivo"));
        view! {
            <Bars title=t!("Mosquitos con Wolbachia") unit=" %" top=Some(100.0) values start mark notes watched />
            {(hot_weeks > 0)
                .then(|| {
                    view! {
                        <p class="soft">
                            {t!(
                                "Las semanas con fondo rayado vienen después de un día de calor. El calor daña a Wolbachia, así que una bajada ahí puede ser pasajera: conviene volver a muestrear. La app solo señala la coincidencia en el tiempo."
                            )}
                        </p>
                    }
                })}
        }
    });
    if report.quadrants.is_empty() {
        return view! {
            {trend}
            <Nothing text=t!("No hay muestras ni liberaciones en este periodo. Las muestras se registran en Laboratorio.") />
        }
        .into_any();
    }
    let shown: Vec<(Uuid, Standing, String)> = report
        .quadrants
        .iter()
        .map(|q| {
            let (name, _) = standing_name(q.establishment.standing);
            let share = q
                .tested
                .prevalence()
                .filter(|_| q.tested.total() >= i64::from(rule.sample_size))
                .map_or_else(|| name.to_owned(), percent);
            (q.id, q.establishment.standing, share)
        })
        .collect();
    let rows = report
        .quadrants
        .into_iter()
        .map(|q| view! { <Row quadrant=q looked rule last_week heat_rule spells=spells.clone() /> })
        .collect_view();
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
            <div class="figure">
                <dt>{t!("Cuadrantes listos")}</dt>
                <dd><strong>{number(ready)}</strong></dd>
                <dd class="soft">
                    {t!("{} % o más en {} mediciones seguidas", number(whole(rule.threshold.into())), number(whole(rule.periods.into())))}
                </dd>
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
        <OnMap quadrants=shown rule />
        {trend}
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Situación")}</th>
                        <th scope="col">{t!("Con Wolbachia, en el periodo")}</th>
                        <th scope="col" class="figures">{t!("Analizados")}</th>
                        <th scope="col" class="figures">{t!("Sin resultado")}</th>
                        <th scope="col" class="figures">{t!("Liberados")}</th>
                        {looked.then(|| view! { <th scope="col">{t!("Muestras con dengue")}</th> })}
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">
            {t!(
                "Un cuadrante está listo con {} % o más de mosquitos con Wolbachia en {} mediciones seguidas, y al menos {} mosquitos por semana. La app lo propone; la decisión de dejar de liberar es de la supervisión. Estos números se cambian en Ajustes.",
                number(whole(rule.threshold.into())),
                number(whole(rule.periods.into())),
                number(whole(rule.sample_size.into()))
            )}
        </p>
        {(old > 0)
            .then(|| {
                view! {
                    <p class="soft">
                        {t!("{} sin medir desde hace más de {} semanas. Sin medir no se sabe si Wolbachia sigue ahí.", count(old, t!("cuadrante"), t!("cuadrantes")), number(whole(rule.stale_weeks.into())))}
                    </p>
                }
            })}
        <p class="soft">{t!("Mientras más mosquitos se analizan, más angosto es el rango.")}</p>
    }
    .into_any()
}

#[component]
fn Row(
    quadrant: QuadrantPrevalence,
    looked: bool,
    rule: Rule,
    last_week: Date,
    heat_rule: aedes_domain::heat::HeatRule,
    spells: Vec<aedes_domain::heat::HeatSpell>,
) -> impl IntoView {
    let tested = quadrant.tested;
    let enough = tested.total() >= i64::from(rule.sample_size);
    let share = match tested.prevalence().filter(|_| enough) {
        Some(value) => view! {
            <span class="level">
                <span class="share"><i style:width=format!("{value}%")></i></span>
                <span>{percent(value)}</span>
            </span>
        }
        .into_any(),
        None if tested.total() > 0 => view! { <span class="soft">{t!("Faltan mosquitos")}</span> }.into_any(),
        None => view! { <span class="soft">{t!("Sin datos")}</span> }.into_any(),
    };
    let establishment = quadrant.establishment;
    let (name, tone) = standing_name(establishment.standing);
    let since = explain(&establishment, rule);
    let when = match establishment.weeks_since(last_week) {
        Some(0) => t!("Esta semana").to_owned(),
        Some(weeks) => t!("Hace {}", count(whole(weeks.into()), t!("semana"), t!("semanas"))),
        None => t!("Nunca").to_owned(),
    };
    // The share of the period is not the share of the last week, and the situation follows the weeks.
    let measured = match establishment.last.prevalence() {
        Some(share) => t!("{}, {} de {} mosquitos", when, percent(share), number(whole(establishment.last.total()))),
        None => when,
    };
    let old = establishment.is_stale(last_week, rule);
    // The last measurement may have been taken in the weeks after a heat spell, when a dip can be temporary.
    let after_heat = establishment
        .last_measured
        .and_then(|day| watching(&spells, day + time::Duration::days(6), heat_rule))
        .map(|spell| {
            t!(
                "Medida después del calor del {} al {}, que llegó a {} °C. Una bajada puede ser pasajera: conviene volver a muestrear.",
                dates::day(spell.started_on),
                dates::day(spell.ended_on),
                decimals(spell.highest, 1),
            )
        });
    let methods = quadrant
        .methods
        .iter()
        .map(|(method, mosquitoes)| t!("{}: {}", method_name(*method), number(whole(*mosquitoes))))
        .collect::<Vec<_>>()
        .join(" · ");
    let only_eggs = quadrant.only_reared_eggs();
    view! {
        <tr>
            <td data-label=t!("Cuadrante")><a class="code open" href=format!("/muestras?quadrant={}", quadrant.id)>{quadrant.code}</a></td>
            <td data-label=t!("Situación")>
                <span class=format!("badge {tone}")>{name}</span>
                <p class="soft">
                    <span class=if old { "badge warn" } else { "" }>{t!("Última medición: {}", measured)}</span>
                </p>
                {(!since.is_empty()).then(|| view! { <p class="soft">{since}</p> })}
                {after_heat
                    .map(|why| {
                        view! {
                            <p class="soft"><span class="badge warn">{t!("Después de calor")}</span>" "{why}</p>
                        }
                    })}
                {(!methods.is_empty())
                    .then(|| {
                        let warning = only_eggs
                            .then(|| format!(" {}", t!("Criados de una misma ovitrampa son hermanos: cuentan menos que mosquitos sueltos.")));
                        view! { <p class="soft">{methods.clone()}{warning}</p> }
                    })}
            </td>
            <td data-label=t!("Con Wolbachia, en el periodo")>
                {share}
                {(tested.total() > 0).then(|| view! { <p class="soft">{range(tested)}</p> })}
            </td>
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

/// Each quadrant of the center painted by its situation, so a glance says where Wolbachia took hold.
#[component]
fn OnMap(quadrants: Vec<(Uuid, Standing, String)>, rule: Rule) -> impl IntoView {
    let map = center_map(work(), || true);
    let quadrants = StoredValue::new(quadrants);
    let areas = Signal::derive(move || {
        let outlines = map.value().map(|map| map.quadrants).unwrap_or_default();
        quadrants.with_value(|quadrants| {
            outlines
                .iter()
                .filter_map(|outline| {
                    let (_, standing, note) = quadrants.iter().find(|(id, _, _)| *id == outline.id)?;
                    Some(AreaMark::new(outline, standing_look(*standing), note.clone()))
                })
                .collect::<Vec<_>>()
        })
    });
    let empty = move || areas.with(Vec::is_empty);
    view! {
        <Show when=move || !empty()>
            <figure class="chart">
                <figcaption>{t!("Cuadrantes en el mapa")}</figcaption>
                <AreaMap areas focus=Signal::stored(String::new()) />
                <figcaption class="legend">
                    <span><i class="above"></i>{t!("Arriba del objetivo")}</span>
                    <span><i class="under"></i>{t!("Debajo del objetivo")}</span>
                    <span><i class="lost"></i>{t!("Se perdió")}</span>
                    <span><i class="unknown"></i>{t!("Sin medir")}</span>
                </figcaption>
                <p class="soft">
                    {t!("El objetivo de esta organización es {} % de mosquitos con Wolbachia.", number(whole(rule.threshold.into())))}
                </p>
            </figure>
        </Show>
    }
}

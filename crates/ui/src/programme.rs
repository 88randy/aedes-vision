//! The programme on one page: every quadrant of a center with the figures of the other screens, ready to print
//! for a health authority and to download as a file.

use aedes_domain::programme::{Programme, QuadrantLine};
use leptos::prelude::*;

use crate::words::{language, t};
use crate::{
    dates,
    document::{Document, PrintButton},
    measures::{area_unit, count, number, per_surface, short, whole},
    monitoring::phase_name,
    parts::{CenterChoice, Nothing, Remote, Shape, remote, work},
    wolbachia::standing_name,
};

/// Periods the screen offers, in weeks.
const PERIODS: [i64; 3] = [12, 26, 52];

/// `73 %`
fn share(value: f64) -> String {
    format!("{} %", short(value * 100.0))
}

fn or_dash(value: Option<String>) -> String {
    value.unwrap_or_else(|| "—".to_owned())
}

/// What the table can be ordered by. Each one reads a figure of the line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Code,
    Ground,
    Adherence,
    Prevalence,
    Positivity,
    Reading,
    Dengue,
}

impl By {
    /// The value a line has for this order. `None` sinks to the bottom, whichever way the order goes.
    fn of(self, line: &QuadrantLine) -> Option<f64> {
        match self {
            Self::Code => None,
            Self::Ground => Some(line.area_km2()),
            Self::Adherence => line.adherence(),
            Self::Prevalence => line.tested.prevalence(),
            Self::Positivity => line.positivity(),
            Self::Reading => line.read_coverage(),
            Self::Dengue => line.dengue_cases.map(f64::from),
        }
    }
}

#[component]
pub fn ProgrammePage() -> impl IntoView {
    let work = work();
    let weeks = RwSignal::new(PERIODS[1]);
    let period = move || {
        let today = dates::today();
        (today - time::Duration::weeks(weeks.get()), today)
    };
    let report: Remote<Programme> = remote(work.state, move || {
        let (from, to) = period();
        work.center().map(|center| format!("/api/programme?center_id={center}&from={from}&to={to}"))
    });
    let file = move || {
        let (from, to) = period();
        work.center().map(|center| {
            format!("/api/programme.csv?center_id={center}&from={from}&to={to}&language={}", language().as_str())
        })
    };
    let span = move |value: i64| {
        view! {
            <button
                class="chip"
                aria-pressed=move || (weeks.get() == value).to_string()
                on:click=move |_| weeks.set(value)
            >
                {t!("{} semanas", whole(value))}
            </button>
        }
    };
    view! {
        <header class="title no-print">
            <h1>{t!("Panorama del programa")}</h1>
            <div class="actions">
                <CenterChoice />
                <div class="chips" role="group" aria-label=t!("Periodo")>
                    {PERIODS.map(span).into_iter().collect_view()}
                </div>
                {move || {
                    report
                        .value()
                        .zip(file())
                        .map(|(_, link)| {
                            view! {
                                <a class="secondary" href=link download=t!("programa.csv") rel="external">
                                    {t!("Descargar para Excel")}
                                </a>
                            }
                        })
                }}
                {move || report.value().map(|_| view! { <PrintButton text=t!("Imprimir o guardar PDF") class="primary" /> })}
            </div>
        </header>
        {move || report.show_after(Shape::Figures, move |found| view! { <Sheet report=found /> }).into_any()}
    }
}

#[component]
fn Sheet(report: Programme) -> impl IntoView {
    if report.lines.is_empty() {
        return view! {
            <Nothing text=t!("Todavía no hay cuadrantes en este centro. Los cuadrantes se dibujan en Territorio.") />
        }
        .into_any();
    }
    let period = t!("{} al {}", dates::full(report.from), dates::full(report.to));
    let figures = figures(&report);
    let lines = report.lines.clone();
    let (threshold, periods, sample_size) = (report.threshold, report.periods, report.sample_size);
    view! {
        <Document
            title=t!("Informe del programa")
            facts=vec![
                (t!("Centro"), report.center_name.clone()),
                (t!("Periodo"), period),
                (t!("Corte de datos"), dates::moment(report.cut_off)),
            ]
            note=t!(
                "Cada cifra es la del periodo consultado. Un conteo o un resultado que llega después cambia este panorama; por eso lleva la hora de corte."
            )
        >
            <dl class="figures">{figures}</dl>
            <Table lines />
            <Method threshold periods sample_size />
        </Document>
    }
    .into_any()
}

fn figures(report: &Programme) -> impl IntoView + use<> {
    let figure = |title: &str, value: String, note: String| {
        view! {
            <div class="figure">
                <dt>{title.to_owned()}</dt>
                <dd><strong>{value}</strong></dd>
                <dd class="soft">{note}</dd>
            </div>
        }
    };
    let quadrants = report.lines.len();
    let tested = report.tested();
    let prevalence =
        tested.prevalence().map(|value| format!("{} %", short(value))).unwrap_or_else(|| t!("Sin medir").to_owned());
    let interval = tested
        .interval()
        .map(|(low, high)| t!("Entre {} % y {} %, con {} mosquitos", short(low), short(high), whole(tested.total())))
        .unwrap_or_else(|| t!("Sin mosquitos analizados").to_owned());
    let dengue = report.dengue_cases().map(whole).unwrap_or_else(|| t!("Sin captura").to_owned());
    view! {
        <>
            {figure(
                t!("Superficie del centro"),
                t!("{} {}", per_surface(report.total_km2()), area_unit()),
                t!(
                    "{}, {} sin trabajo en el periodo",
                    count(quadrants, t!("cuadrante"), t!("cuadrantes")),
                    number(report.quiet()),
                ),
            )}
            {figure(t!("Wolbachia en el centro"), prevalence, interval)}
            {figure(
                t!("Cuadrantes establecidos"),
                t!("{} de {}", number(report.established()), number(quadrants)),
                t!("Se puede dejar de liberar en ellos").to_owned(),
            )}
            {figure(
                t!("Apego al plan"),
                report.adherence().map(share).unwrap_or_else(|| t!("Sin plan").to_owned()),
                t!(
                    "{} planeadas, {} hechas",
                    whole(report.planned()),
                    whole(report.released()),
                ),
            )}
            {figure(
                t!("Ovitrampas con huevos"),
                report.positivity().map(share).unwrap_or_else(|| t!("Sin lecturas").to_owned()),
                t!("De las ovitrampas revisadas en el periodo").to_owned(),
            )}
            {figure(t!("Casos de dengue"), dengue, t!("De los cuadrantes que los capturan").to_owned())}
        </>
    }
}

/// One row for each quadrant, ordered by the column the reader chooses.
#[component]
fn Table(lines: Vec<QuadrantLine>) -> impl IntoView {
    let by = RwSignal::new(By::Code);
    let descending = RwSignal::new(false);
    let ordered = move || {
        let mut lines = lines.clone();
        let (by, descending) = (by.get(), descending.get());
        let code = |line: &QuadrantLine| (line.code.len(), line.code.clone());
        lines.sort_by(|one, other| {
            if by == By::Code {
                let order = code(one).cmp(&code(other));
                return if descending { order.reverse() } else { order };
            }
            // A quadrant without the figure stays at the bottom, whichever way the order goes.
            let (mine, theirs) = (by.of(one), by.of(other));
            match (mine, theirs) {
                (None, None) => code(one).cmp(&code(other)),
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(mine), Some(theirs)) => {
                    let order = mine.partial_cmp(&theirs).unwrap_or(std::cmp::Ordering::Equal);
                    let order = if descending { order.reverse() } else { order };
                    order.then_with(|| code(one).cmp(&code(other)))
                }
            }
        });
        lines
    };
    let head = move |column: By, name: String, figures: bool| {
        let is_on = move || by.get() == column;
        let order = move || {
            if !is_on() {
                "none".to_owned()
            } else if descending.get() {
                "descending".to_owned()
            } else {
                "ascending".to_owned()
            }
        };
        view! {
            <th scope="col" class=if figures { "figures" } else { "" } aria-sort=order>
                <button
                    class="link"
                    on:click=move |_| {
                        if is_on() { descending.update(|one| *one = !*one) } else { batch(|| { by.set(column); descending.set(false) }) }
                    }
                >
                    {name}
                </button>
            </th>
        }
    };
    view! {
        <div class="table-box">
            <table class="ledger">
                <caption>{t!("Cada cuadrante del centro")}</caption>
                <thead>
                    <tr>
                        {head(By::Code, t!("Cuadrante").to_owned(), false)}
                        {head(By::Ground, t!("Superficie ({})", area_unit()), true)}
                        {head(By::Adherence, t!("Apego").to_owned(), true)}
                        {head(By::Prevalence, t!("Wolbachia").to_owned(), true)}
                        <th scope="col">{t!("Situación")}</th>
                        {head(By::Positivity, t!("Ovitrampas").to_owned(), true)}
                        {head(By::Reading, t!("Lectura").to_owned(), true)}
                        {head(By::Dengue, t!("Dengue").to_owned(), true)}
                    </tr>
                </thead>
                <tbody>{move || ordered().into_iter().map(|line| view! { <Row line /> }).collect_view()}</tbody>
            </table>
        </div>
    }
}

#[component]
fn Row(line: QuadrantLine) -> impl IntoView {
    let (standing, look) = standing_name(line.standing);
    let prevalence = line.tested.prevalence().map(|value| t!("{} % de {}", short(value), whole(line.tested.total())));
    let quiet = !line.has_work();
    view! {
        <tr>
            <th scope="row">
                <div class="two">
                    <span>
                        {line.code.clone()}
                        {line.is_control.then(|| view! { " " <span class="badge">{t!("Control")}</span> })}
                        {quiet.then(|| view! { " " <span class="badge warn">{t!("Sin datos")}</span> })}
                    </span>
                    <span class="soft">{phase_name(line.phase)}</span>
                </div>
            </th>
            <td class="figures">{per_surface(line.area_km2())}</td>
            <td class="figures">{or_dash(line.adherence().map(share))}</td>
            <td class="figures">{or_dash(prevalence)}</td>
            <td><span class=format!("state {look}")>{standing}</span></td>
            <td class="figures">{or_dash(line.positivity().map(share))}</td>
            <td class="figures">{or_dash(line.read_coverage().map(share))}</td>
            <td class="figures">{or_dash(line.dengue_cases.map(whole))}</td>
        </tr>
    }
}

/// Where each figure comes from, so whoever reads the sheet can check it.
#[component]
fn Method(threshold: i32, periods: i32, sample_size: i32) -> impl IntoView {
    let line = |name: &str, how: String| {
        view! { <div><dt>{name.to_owned()}</dt><dd>{how}</dd></div> }
    };
    view! {
        <section class="stack">
            <h2>{t!("Cómo se calcula cada indicador")}</h2>
            <dl class="about">
                {line(
                    t!("Superficie"),
                    t!("La del cuadrante como se dibujó en Territorio, en su versión vigente.").to_owned(),
                )}
                {line(
                    t!("Apego al plan"),
                    t!("Liberaciones hechas entre liberaciones planeadas en el periodo. Sin plan no hay apego que medir.").to_owned(),
                )}
                {line(
                    t!("Wolbachia"),
                    t!(
                        "Mosquitos con Wolbachia entre mosquitos analizados por PCR, con intervalo de Wilson al 95 %. Sin resultados no hay cifra: eso no es cero."
                    )
                    .to_owned(),
                )}
                {line(
                    t!("Situación"),
                    t!(
                        "Se considera establecido con {} % o más durante {} semanas seguidas, con al menos {} mosquitos por semana. Esos valores los fija la organización en Ajustes.",
                        whole(threshold),
                        whole(periods),
                        whole(sample_size),
                    ),
                )}
                {line(
                    t!("Ovitrampas con huevos"),
                    t!("Ovitrampas con al menos un huevo entre ovitrampas revisadas. Cada ovitrampa cuenta una vez por semana.").to_owned(),
                )}
                {line(
                    t!("Puntos leídos"),
                    t!("Puntos de muestreo visitados al menos una vez en el periodo, entre los puntos activos del cuadrante.").to_owned(),
                )}
                {line(
                    t!("Dengue"),
                    t!("Casos capturados para ese cuadrante en el periodo. Un cuadrante sin captura aparece sin dato, no en cero.").to_owned(),
                )}
            </dl>
        </section>
    }
}

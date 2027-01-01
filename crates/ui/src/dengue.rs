//! Dengue in people: the zone that receives releases beside the zone that does not, week by week.
//!
//! The screen puts the two series side by side and says how each one changed. It never says that Wolbachia caused
//! the change: that takes a study with a statistician, not a screen.

use aedes_domain::dengue::{CaseKind, Change, MunicipalityName, NewWeek, Place, Report, Series, Study, StudyArea};
use leptos::{ev, prelude::*, task::spawn_local};
use time::Date;
use uuid::Uuid;
use web_sys::wasm_bindgen::JsCast;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    measures::{area_unit, number, per_surface, short},
    parts::{CenterChoice, Form, Nothing, Panel, Remote, Sending, Shape, TextField, remote, work},
    results::Bars,
};

fn whole(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

/// `32.4 por 100 000`
fn rate(value: f64) -> String {
    t!("{} por 100 000", short(value))
}

/// `-80 %`, `+12 %`
fn moved(percent: f64) -> String {
    format!("{}{} %", if percent > 0.0 { "+" } else { "" }, short(percent))
}

/// What the cases of a series are called: probable, confirmed, or both.
fn kind_name(kind: CaseKind) -> &'static str {
    match kind {
        CaseKind::Probable => t!("Casos probables"),
        CaseKind::Confirmed => t!("Casos confirmados"),
        CaseKind::ProbableOrConfirmed => t!("Casos probables y confirmados"),
    }
}

/// Where a number comes from, in one line, so it is never read as something it is not.
fn told_by(series: &Series) -> String {
    let source = match series.place {
        Place::Area(_) => t!("Lo comparte la autoridad de salud"),
        Place::Municipality(_) => t!("Datos abiertos nacionales, por municipio, no por cuadrante"),
    };
    t!("{}. {}. Al {}", source, kind_name(series.case_kind), dates::day(series.as_of))
}

#[component]
pub fn Dengue() -> impl IntoView {
    let work = work();
    let zone = RwSignal::new(None::<Uuid>);
    let control = RwSignal::new(None::<Uuid>);
    let open = RwSignal::new(None::<Open>);
    let report: Remote<Report> = remote(work.state, move || {
        let center = work.center()?;
        let chosen = |id: Option<Uuid>, name: &str| id.map(|id| format!("&{name}={id}")).unwrap_or_default();
        Some(format!(
            "/api/dengue?center_id={center}{}{}",
            chosen(zone.get(), "area_id"),
            chosen(control.get(), "control_id")
        ))
    });
    let is_admin = work.is_admin();
    let start = RwSignal::new(dates::this_week());
    view! {
        <header class="title">
            <h1>{t!("Dengue en personas")}</h1>
            <div class="actions">
                <CenterChoice />
                {is_admin
                    .then(|| {
                        view! {
                            <button class="ghost" on:click=move |_| open.set(Some(Open::Week))>
                                {t!("Agregar casos")}
                            </button>
                            <button class="ghost" on:click=move |_| open.set(Some(Open::Import))>
                                {t!("Importar archivo nacional")}
                            </button>
                        }
                    })}
            </div>
        </header>
        {move || {
            report
                .show_after(
                    Shape::Figures,
                    move |found| view! { <Found report=found zone control start is_admin open /> },
                )
                .into_any()
        }}
        {move || {
            open.get()
                .map(|which| {
                    let close = Callback::new(move |()| open.set(None));
                    let done = Callback::new(move |()| report.reload());
                    match which {
                        Open::Week => {
                            let places = report.value().map(|found| found.places).unwrap_or_default();
                            view! { <WeekForm places done close /> }.into_any()
                        }
                        Open::Import => view! { <ImportForm done close /> }.into_any(),
                        Open::Study(area) => view! { <StudyForm area done close /> }.into_any(),
                    }
                })
        }}
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Open {
    Week,
    Import,
    Study(Uuid),
}

#[component]
fn Found(
    report: Report,
    zone: RwSignal<Option<Uuid>>,
    control: RwSignal<Option<Uuid>>,
    start: RwSignal<Date>,
    is_admin: bool,
    open: RwSignal<Option<Open>>,
) -> impl IntoView {
    let Report { zone: shown, control: against, municipality, places, municipality_name, effort } = report;
    if places.is_empty() {
        return view! {
            <Nothing text=t!(
                "Todavía no hay cuadrantes en este centro. Los cuadrantes se dibujan en Territorio."
            ) />
        }
        .into_any();
    }
    let has_cases = shown.is_some() || municipality.is_some();
    // What the server answered with, so the control says which zone is on screen, not only its name.
    let area_of = |series: &Option<Series>| {
        series.as_ref().and_then(|series| match series.place {
            Place::Area(id) => Some(id),
            Place::Municipality(_) => None,
        })
    };
    let on_screen = (area_of(&shown), area_of(&against));
    let choices = |chosen: RwSignal<Option<Uuid>>, only_control: bool, none: &'static str| {
        let current = chosen.get_untracked().or(if only_control { on_screen.1 } else { on_screen.0 });
        let options = places
            .iter()
            .filter(|area| area.is_control == only_control)
            .map(|area| {
                let text = area.code.clone();
                view! {
                    <option value=area.id.to_string() selected=current == Some(area.id)>
                        {text}
                    </option>
                }
            })
            .collect_view();
        view! {
            <select
                aria-label=none
                on:change=move |e| chosen.set(Uuid::parse_str(&event_target_value(&e)).ok())
            >
                <option value="">{none}</option>
                {options}
            </select>
        }
    };
    let names = (shown.as_ref().map(|s| s.name.clone()), against.as_ref().map(|s| s.name.clone()));
    view! {
        <div class="actions">
            {choices(zone, false, t!("Zona con liberaciones"))}
            {choices(control, true, t!("Zona de comparación"))}
        </div>
        {effort
            .unfair_gap()
            .map(|gap| {
                let (one, other) = (
                    effort.zone_per_km2.map(per_surface).unwrap_or_default(),
                    effort.control_per_km2.map(per_surface).unwrap_or_default(),
                );
                view! {
                    <p class="notice">
                        {t!(
                            "Las dos zonas no se vigilan igual: {} trampas por {} contra {}, una diferencia de {} %. Compara las curvas con cuidado; la diferencia de casos puede venir del esfuerzo de monitoreo.",
                            one,
                            area_unit(),
                            other,
                            short(gap * 100.0),
                        )}
                    </p>
                }
            })}
        {shown
            .as_ref()
            .map(|series| view! { <Summary series=series.clone() other=against.clone() /> })}
        {shown.map(|series| view! { <Weeks series start /> })}
        {against.map(|series| view! { <Weeks series start /> })}
        {municipality
            .map(|series| {
                view! {
                    <Weeks series start />
                    <p class="soft">
                        {t!(
                            "El municipio es la geografía más fina que publican los datos abiertos nacionales. Sirve de contexto y de línea base; no mide un cuadrante."
                        )}
                    </p>
                }
            })}
        {(!has_cases)
            .then(|| {
                view! {
                    <Nothing text=t!(
                        "Todavía no hay casos guardados. Se capturan por semana, o se importan del archivo nacional."
                    ) />
                }
            })}
        <Places places is_admin open names municipality_name />
    }
    .into_any()
}

/// Before and after the first release, in each zone, and how much each one moved.
#[component]
fn Summary(series: Series, other: Option<Series>) -> impl IntoView {
    let Some(started) = series.releases_start_on else {
        return view! {
            <p class="soft">
                {t!(
                    "Para comparar antes y después hace falta la fecha de la primera liberación de la zona. Se pone en la tabla de abajo."
                )}
            </p>
        }
        .into_any();
    };
    let Some(change) = series.around(started) else {
        return view! {
            <p class="soft">
                {t!(
                    "Todavía no hay semanas antes y después de la primera liberación, del {}, para comparar.",
                    dates::day(started)
                )}
            </p>
        }
        .into_any();
    };
    let against = other.as_ref().and_then(|other| other.around(started));
    let figure = |title: String, change: Change, note: String| {
        let (before, after) = (change.before.rate(), change.after.rate());
        let value = match (before, after) {
            (Some(before), Some(after)) => t!("{} → {}", rate(before), rate(after)),
            _ => {
                t!("{} → {} casos", number(whole(change.before.cases.into())), number(whole(change.after.cases.into())))
            }
        };
        let percent = change.percent().or_else(|| change.percent_of_cases());
        view! {
            <div class="figure">
                <dt>{title}</dt>
                <dd><strong>{percent.map(moved).unwrap_or_else(|| t!("Sin datos").to_owned())}</strong></dd>
                <dd class="soft">{value}</dd>
                <dd class="soft">{note}</dd>
            </div>
        }
    };
    let weeks = t!(
        "{} semanas antes y {} después",
        number(whole(change.before.weeks.into())),
        number(whole(change.after.weeks.into()))
    );
    view! {
        <dl class="figures">
            {figure(t!("Cambio en {}", series.name.clone()), change, weeks.clone())}
            {against
                .zip(other.as_ref().map(|other| other.name.clone()))
                .map(|(change, name)| figure(t!("Cambio en {}", name), change, weeks.clone()))}
            <div class="figure">
                <dt>{t!("Primera liberación")}</dt>
                <dd><strong>{dates::day(started)}</strong></dd>
                <dd class="soft">{told_by(&series)}</dd>
            </div>
        </dl>
        <p class="soft">
            {t!(
                "Las dos zonas se muestran lado a lado. La app no calcula cuánto de la diferencia se debe a Wolbachia: eso necesita un estudio."
            )}
        </p>
    }
    .into_any()
}

/// One series, week by week: cases per 100,000 where the people are known, and cases where they are not.
#[component]
fn Weeks(series: Series, start: RwSignal<Date>) -> impl IntoView {
    let has_people = series.weeks.iter().any(|week| week.rate().is_some());
    let values = series
        .weeks
        .iter()
        .map(|week| (week.week_start, if has_people { week.rate() } else { Some(f64::from(week.cases)) }))
        .collect();
    let notes = series
        .weeks
        .iter()
        .map(|week| {
            let cases = t!("{} casos", number(whole(week.cases.into())));
            let more = match (week.hospitalised, week.deaths) {
                (Some(beds), Some(deaths)) if beds + deaths > 0 => {
                    t!(", {} en hospital, {} defunciones", number(whole(beds.into())), number(whole(deaths.into())))
                }
                _ => String::new(),
            };
            (week.week_start, format!("{cases}{more}"))
        })
        .collect();
    let title = if has_people {
        t!("{}: casos por 100 000", series.name.clone())
    } else {
        t!("{}: casos", series.name.clone())
    };
    view! {
        <section class="stack">
            <Bars title unit="" top=None values start notes since=series.releases_start_on />
            <p class="soft">{told_by(&series)}</p>
        </section>
    }
}

/// The quadrants of the study, with what each one is and what it needs.
#[component]
fn Places(
    places: Vec<StudyArea>,
    is_admin: bool,
    open: RwSignal<Option<Open>>,
    names: (Option<String>, Option<String>),
    municipality_name: Option<String>,
) -> impl IntoView {
    let rows = places
        .into_iter()
        .map(|area| {
            let role = match (area.is_control, area.releases_start_on.is_some()) {
                (true, _) => t!("Comparación"),
                (false, true) => t!("Liberaciones"),
                (false, false) => t!("Sin definir"),
            };
            let started = area.releases_start_on.map(dates::day).unwrap_or_else(|| t!("—").to_owned());
            let people = area.residents.map_or_else(|| t!("Falta").to_owned(), |people| number(whole(people.into())));
            let id = area.id;
            view! {
                <tr>
                    <th scope="row">{area.code}</th>
                    <td>{role}</td>
                    <td>{started}</td>
                    <td class="figures">{people}</td>
                    <td class="figures">{number(whole(area.weeks_with_cases))}</td>
                    {is_admin
                        .then(|| {
                            view! {
                                <td>
                                    <button class="ghost" on:click=move |_| open.set(Some(Open::Study(id)))>
                                        {t!("Cambiar")}
                                    </button>
                                </td>
                            }
                        })}
                </tr>
            }
        })
        .collect_view();
    let (zone, control) = names;
    view! {
        <div class="table-box">
            <table class="ledger">
                <thead>
                    <tr>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Papel en el estudio")}</th>
                        <th scope="col">{t!("Primera liberación")}</th>
                        <th scope="col" class="figures">{t!("Habitantes")}</th>
                        <th scope="col" class="figures">{t!("Semanas con casos")}</th>
                        {is_admin.then(|| view! { <th scope="col"><span class="hidden">{t!("Cambiar")}</span></th> })}
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        <p class="soft">
            {t!(
                "La zona de comparación no recibe liberaciones y se elige antes de empezar. Sin habitantes no hay casos por 100 000, solo el conteo."
            )}
        </p>
        {municipality_name
            .map(|name| {
                view! {
                    <p class="soft">
                        {t!("Municipio del centro: {}. Se cambia en Organización, Centros.", name)}
                    </p>
                }
            })}
        {zone.zip(control).map(|(zone, control)| view! { <p class="hidden">{t!("{} y {}", zone, control)}</p> })}
    }
}

/// What an admin sets on one quadrant.
#[component]
fn StudyForm(area: Uuid, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let is_control = RwSignal::new(false);
    let started = RwSignal::new(String::new());
    let submit = move || {
        let study = Study {
            is_control: is_control.get_untracked(),
            releases_start_on: Date::parse(
                &started.get_untracked(),
                &time::format_description::well_known::Iso8601::DATE,
            )
            .ok(),
        };
        if !study.is_valid() {
            return sending.message.set(t!("Una zona de comparación no recibe liberaciones."));
        }
        let path = format!("/api/dengue/areas/{area}");
        sending.run(async move { api::put::<()>(&path, &study).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Cuadrante guardado"));
        });
    };
    view! {
        <Panel title=t!("Papel en el estudio") close>
            <Form sending action=t!("Guardar") submit>
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || is_control.get()
                        on:change=move |e| is_control.set(event_target_checked(&e))
                    />
                    <span>{t!("Es la zona de comparación, sin liberaciones")}</span>
                </label>
                <TextField label=t!("Primera liberación") value=started kind="date" optional=true />
                <p class="soft">{t!("Los habitantes de la zona se capturan en Resultados, Cobertura, con su fuente y su año.")}</p>
            </Form>
        </Panel>
    }
}

/// One week of cases, as a health authority shares them.
#[component]
fn WeekForm(places: Vec<StudyArea>, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let area = RwSignal::new(places.first().map(|first| first.id));
    let day = RwSignal::new(dates::this_week().to_string());
    let cases = RwSignal::new(String::new());
    let local = RwSignal::new(String::new());
    let hospitalised = RwSignal::new(String::new());
    let deaths = RwSignal::new(String::new());
    let fogging = RwSignal::new(String::new());
    let residents = RwSignal::new(String::new());
    let kind = RwSignal::new(CaseKind::ProbableOrConfirmed.as_str().to_owned());
    let options = places
        .into_iter()
        .map(|place| view! { <option value=place.id.to_string()>{place.code}</option> })
        .collect_view();
    let kinds = CaseKind::ALL
        .map(|one| {
            let is_default = one == CaseKind::ProbableOrConfirmed;
            view! { <option value=one.as_str() selected=is_default>{kind_name(one)}</option> }
        })
        .collect_view();
    let submit = move || {
        let date = |value: String| Date::parse(&value, &time::format_description::well_known::Iso8601::DATE).ok();
        let (Some(area), Some(day)) = (area.get_untracked(), date(day.get_untracked())) else {
            return sending.message.set(t!("Elige el cuadrante y la semana."));
        };
        let Ok(count) = cases.get_untracked().parse() else {
            return sending.message.set(t!("Escribe cuántos casos hubo."));
        };
        let week = NewWeek {
            place: Place::Area(area),
            day,
            cases: count,
            local_cases: local.get_untracked().parse().ok(),
            imported_cases: None,
            hospitalised: hospitalised.get_untracked().parse().ok(),
            deaths: deaths.get_untracked().parse().ok(),
            fogging: fogging.get_untracked().parse().ok(),
            residents: residents.get_untracked().parse().ok(),
            case_kind: CaseKind::parse(&kind.get_untracked()).unwrap_or(CaseKind::ProbableOrConfirmed),
            as_of: dates::today(),
            note: None,
        };
        if !week.is_valid(dates::today()) {
            return sending.message.set(t!("Los números no cuadran: revisa los casos y sus partes."));
        }
        sending.run(async move { api::post::<()>("/api/dengue/weeks", &week).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Semana guardada"));
        });
    };
    view! {
        <Panel title=t!("Agregar casos de una semana") close>
            <Form sending action=t!("Guardar") submit>
                <div class="field">
                    <label for="field-cuadrante">{t!("Cuadrante")}</label>
                    <select
                        id="field-cuadrante"
                        on:change=move |e| area.set(Uuid::parse_str(&event_target_value(&e)).ok())
                    >
                        {options}
                    </select>
                </div>
                <TextField label=t!("Cualquier día de la semana") value=day kind="date" />
                <TextField label=t!("Casos") value=cases kind="number" />
                <div class="field">
                    <label for="field-que-cuenta">{t!("Qué cuenta la fuente")}</label>
                    <select id="field-que-cuenta" on:change=move |e| kind.set(event_target_value(&e))>
                        {kinds}
                    </select>
                </div>
                <TextField label=t!("De ellos, adquiridos en la zona") value=local kind="number" optional=true />
                <TextField label=t!("En hospital") value=hospitalised kind="number" optional=true />
                <TextField label=t!("Defunciones") value=deaths kind="number" optional=true />
                <TextField label=t!("Nebulizaciones esa semana") value=fogging kind="number" optional=true />
                <TextField label=t!("Habitantes de la zona") value=residents kind="number" optional=true />
            </Form>
        </Panel>
    }
}

/// The national file, as the health ministry publishes it.
#[component]
fn ImportForm(done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let file = StoredValue::new_local(None::<web_sys::File>);
    let chosen = RwSignal::new(None::<String>);
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement =
            event.target().and_then(|target| target.dyn_into().ok()).expect("the change of a file field");
        file.set_value(input.files().and_then(|files| files.get(0)));
        chosen.set(file.with_value(|file| file.as_ref().map(web_sys::File::name)));
        sending.message.set("");
    };
    let submit = move || {
        let Some(file) = file.get_value() else {
            return sending.message.set(t!("Elige el archivo."));
        };
        let request = async move { api::upload::<aedes_domain::dengue::Imported>("/api/dengue/import", file).await };
        sending.run(request, move |read| {
            done.run(());
            close.run(());
            tell(t!("Semanas guardadas: {}. Al {}", number(whole(read.weeks_saved)), dates::day(read.as_of)));
        });
    };
    view! {
        <Panel title=t!("Importar archivo nacional") close>
            <Form sending action=t!("Importar") submit>
                <p>
                    {t!(
                        "Es el archivo de datos abiertos de dengue de la Secretaría de Salud, como se descarga, con o sin comprimir. Se guardan solo los municipios de los centros."
                    )}
                </p>
                <div class="field">
                    <label class="file">
                        <input type="file" aria-label=t!("Archivo de datos abiertos") accept=".zip,.csv,text/csv" on:change=choose />
                        <span>{move || chosen.get().unwrap_or_else(|| t!("Elegir archivo").to_owned())}</span>
                    </label>
                </div>
            </Form>
        </Panel>
    }
}

/// The municipality of the national statistics, found by writing its name.
#[component]
pub fn MunicipalityField(value: RwSignal<String>) -> impl IntoView {
    let found = RwSignal::new(Vec::<MunicipalityName>::new());
    let search = RwSignal::new(String::new());
    // What was saved is a key; its name comes from the same list, so the field opens with it written.
    let saved = value.get_untracked();
    if !saved.is_empty() {
        spawn_local(async move {
            if let Ok(names) = api::get::<Vec<MunicipalityName>>(&format!("/api/municipalities?q={saved}")).await {
                found.set(names);
            }
        });
    }
    let name_of = move |key: &str| {
        found.with(|found| found.iter().find(|one| one.key == key).map(|one| format!("{}, {}", one.name, one.state)))
    };
    let look = move |event: ev::Event| {
        let written: String = event_target_value(&event);
        search.set(written.clone());
        // A municipality is chosen when what is written is exactly one of the names offered.
        if let Some(one) = found
            .with_untracked(|found| found.iter().find(|one| written == format!("{}, {}", one.name, one.state)).cloned())
        {
            value.set(one.key);
            return;
        }
        value.set(String::new());
        if written.chars().count() < 3 {
            return found.set(Vec::new());
        }
        spawn_local(async move {
            let path = format!("/api/municipalities?q={}", js_sys::encode_uri_component(&written));
            if let Ok(names) = api::get::<Vec<MunicipalityName>>(&path).await {
                found.set(names);
            }
        });
    };
    let options = move || {
        found
            .get()
            .into_iter()
            .map(|one| view! { <option value=format!("{}, {}", one.name, one.state)></option> })
            .collect_view()
    };
    let chosen = move || value.with(|key| (!key.is_empty()).then(|| name_of(key)).flatten());
    view! {
        <div class="field">
            <label for="field-municipio">{t!("Municipio de las estadísticas nacionales")}</label>
            <input
                id="field-municipio"
                list="municipalities"
                prop:value=move || chosen().unwrap_or_else(|| search.get())
                on:input=look
            />
            <datalist id="municipalities">{options}</datalist>
            <span class="soft">
                {t!("Sirve para leer los casos de dengue de los datos abiertos nacionales. Opcional.")}
            </span>
        </div>
    }
}

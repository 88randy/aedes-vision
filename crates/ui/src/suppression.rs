//! Suppression: how many eggs hatch, what the adult traps catch, how many males were released, and how each
//! figure compares with the control zone.

use aedes_domain::suppression::{AdultTrap, Catch, NewCatch, Quadrant, Report, Species, ZoneWeek, reduction};
use leptos::{ev, prelude::*};
use time::{Date, Duration};
use uuid::Uuid;

use crate::words::t;
use crate::{
    api, dates,
    document::{Document, PrintButton},
    feedback::tell,
    map::{Mark, PointMap},
    measures::{area_unit, count, number, per_surface, short, whole},
    parts::{CenterChoice, Form, Nothing, Panel, Remote, Sending, Shape, TextField, remote, work},
    results::Bars,
};

fn share(value: Option<f64>) -> Option<String> {
    value.map(|value| format!("{} %", short(value * 100.0)))
}

fn species_name(species: Species) -> &'static str {
    match species {
        Species::AedesAegypti => t!("Aedes aegypti"),
        Species::AedesAlbopictus => t!("Aedes albopictus"),
        Species::Other => t!("Otra especie"),
        Species::Unknown => t!("Sin separar"),
    }
}

#[component]
pub fn Suppression() -> impl IntoView {
    let work = work();
    let report: Remote<Report> =
        remote(work.state, move || work.center().map(|id| format!("/api/suppression?center_id={id}")));
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| open.set(None));
    let done = Callback::new(move |()| report.reload());
    view! {
        <header class="title no-print">
            <h1>{t!("Supresión")}</h1>
            <div class="actions">
                <CenterChoice />
                {move || {
                    report
                        .value()
                        .map(|report| {
                            let has_traps = !report.traps.is_empty();
                            let has_areas = !report.areas.is_empty();
                            view! {
                                <button type="button" on:click=move |_| open.set(Some(Open::Trap))>
                                    {t!("Nueva trampa")}
                                </button>
                                {has_traps
                                    .then(|| {
                                        view! {
                                            <button type="button" on:click=move |_| open.set(Some(Open::Catch))>
                                                {t!("Nueva colecta")}
                                            </button>
                                        }
                                    })}
                                {has_areas
                                    .then(|| {
                                        view! {
                                            <button type="button" on:click=move |_| open.set(Some(Open::Release))>
                                                {t!("Nueva liberación")}
                                            </button>
                                        }
                                    })}
                                <PrintButton text=t!("Imprimir o guardar PDF") class="primary" />
                            }
                        })
                }}
            </div>
        </header>
        {move || report.show_after(Shape::Figures, move |report| view! { <Sheet report done /> }).into_any()}
        {move || {
            let report = report.value();
            open.get()
                .zip(report)
                .map(|(which, report)| match which {
                    Open::Trap => view! { <TrapForm areas=report.areas.clone() done close /> }.into_any(),
                    Open::Catch => view! { <CatchForm traps=report.traps.clone() done close /> }.into_any(),
                    Open::Release => view! { <ReleaseForm areas=report.areas.clone() done close /> }.into_any(),
                })
        }}
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Open {
    Trap,
    Catch,
    Release,
}

#[component]
fn Sheet(report: Report, done: Callback<()>) -> impl IntoView {
    let zone = report.zone_total();
    let control = report.control_total();
    let (has_control, strategy) = (report.has_control(), report.strategy);
    let (zone_km2, missing) = (report.zone_km2, report.counts_without_hatching);
    // Releases are read by week, so a period is divided by the weeks that had one, never by all of them.
    let weeks_released = report.zone.iter().filter(|week| week.had_releases()).count() as i64;
    view! {
        <Document
            title=t!("Supresión: eclosión, adultos y liberación de machos")
            facts=vec![
                (t!("Centro"), report.center_name.clone()),
                (t!("Semanas"), number(report.zone.len())),
                (t!("Zona tratada"), t!("{} {}", per_surface(zone_km2), area_unit())),
                (t!("Consultado"), dates::moment(dates::now())),
            ]
            note=t!(
                "Los huevos solo entran en la eclosión cuando el laboratorio anotó cuántos eclosionaron. Las colectas se leen por trampa y por noche. La zona de comparación es la que no recibe liberaciones; se marca en Dengue, en el papel de cada cuadrante."
            )
        >
            {(!strategy.has_suppression())
                .then(|| {
                    view! {
                        <p class="notice">
                            {t!(
                                "Este centro trabaja por reemplazo. Estos indicadores son de supresión: cámbialo en Organización, Centros, si el centro libera machos."
                            )}
                        </p>
                    }
                })}
            <dl class="figures"><Figures zone control has_control zone_km2 weeks_released /></dl>
            {(!has_control)
                .then(|| {
                    view! {
                        <p class="soft">
                            {t!(
                                "Este centro no tiene una zona de comparación. Sin ella, las cifras se leen solas: no hay contra qué compararlas."
                            )}
                        </p>
                    }
                })}
            {(missing > 0)
                .then(|| {
                    view! {
                        <p class="soft">
                            {t!(
                                "{} conteos de estas semanas no dicen cuántos huevos eclosionaron, así que no entran en la tasa. Se anota al guardar el conteo en Laboratorio.",
                                whole(missing),
                            )}
                        </p>
                    }
                })}
            <Weeks zone=report.zone.clone() control=report.control.clone() has_control />
            {(!report.traps.is_empty()).then(|| view! { <Traps traps=report.traps.clone() /> })}
            {(!report.catches.is_empty()).then(|| view! { <Catches catches=report.catches.clone() done /> })}
            {report
                .traps
                .is_empty()
                .then(|| {
                    view! {
                        <Nothing text=t!(
                            "Este centro todavía no tiene trampas de adultos. Agrega una para empezar a contar hembras por trampa y noche."
                        ) />
                    }
                })}
        </Document>
    }
}

/// What the zone did and what its control did, one beside the other.
#[component]
fn Figures(zone: ZoneWeek, control: ZoneWeek, has_control: bool, zone_km2: f64, weeks_released: i64) -> impl IntoView {
    let none = || t!("Sin dato").to_owned();
    let tile = move |label: String, value: Option<String>, detail: String| {
        view! {
            <div class="figure">
                <dt>{label}</dt>
                <dd><strong>{value.unwrap_or_else(none)}</strong></dd>
                <dd class="soft">{detail}</dd>
            </div>
        }
    };
    let against = move |treated: Option<f64>, control: Option<f64>, what: &'static str| match (
        has_control,
        reduction(treated, control),
    ) {
        (false, _) => t!("Sin zona de comparación").to_owned(),
        (true, Some(less)) if less >= 0.0 => t!("{} menos que la comparación", share(Some(less)).unwrap_or_default()),
        (true, Some(more)) => t!("{} más que la comparación", share(Some(-more)).unwrap_or_default()),
        (true, None) => t!("Falta {} de la comparación", what),
    };
    view! {
        {tile(
            t!("Huevos que eclosionan").to_owned(),
            share(zone.hatch_rate()),
            against(zone.hatch_rate(), control.hatch_rate(), t!("la eclosión")),
        )}
        {tile(
            t!("Huevos observados").to_owned(),
            (zone.eggs_watched > 0).then(|| whole(zone.eggs_watched)),
            t!("{} eclosionaron", whole(zone.hatched)),
        )}
        {tile(
            t!("Hembras por trampa y noche").to_owned(),
            zone.females_per_trap_night().map(short),
            against(zone.females_per_trap_night(), control.females_per_trap_night(), t!("la colecta")),
        )}
        {tile(
            t!("Noches de trampa").to_owned(),
            (zone.trap_hours > 0.0).then(|| short(zone.trap_nights())),
            t!(
                "{}, {}",
                count(usize::try_from(zone.traps).unwrap_or(0), t!("trampa"), t!("trampas")),
                count(usize::try_from(zone.females).unwrap_or(0), t!("hembra"), t!("hembras")),
            ),
        )}
        {tile(
            t!("Machos liberados por {} a la semana", area_unit()),
            zone.released_per_km2(zone_km2, weeks_released).map(per_surface),
            t!(
                "{} en {}",
                count(usize::try_from(zone.released_males).unwrap_or(0), t!("macho"), t!("machos")),
                count(usize::try_from(weeks_released).unwrap_or(0), t!("semana"), t!("semanas")),
            ),
        )}
        {tile(
            t!("Machos silvestres por trampa y noche").to_owned(),
            zone.males_per_trap_night().map(short),
            against(zone.males_per_trap_night(), control.males_per_trap_night(), t!("la colecta")),
        )}
    }
}

/// The weeks of the treated zone beside the weeks of its control.
#[component]
fn Weeks(zone: Vec<ZoneWeek>, control: Vec<ZoneWeek>, has_control: bool) -> impl IntoView {
    let start = RwSignal::new(zone.last().map(|week| week.week_start).unwrap_or_else(dates::today));
    let hatching = |weeks: &[ZoneWeek]| -> Vec<(Date, Option<f64>)> {
        weeks.iter().map(|week| (week.week_start, week.hatch_rate().map(|rate| rate * 100.0))).collect()
    };
    let females = |weeks: &[ZoneWeek]| -> Vec<(Date, Option<f64>)> {
        weeks.iter().map(|week| (week.week_start, week.females_per_trap_night())).collect()
    };
    let notes: Vec<(Date, String)> =
        zone.iter().map(|week| (week.week_start, t!("{} huevos observados", whole(week.eggs_watched)))).collect();
    view! {
        <section class="stack">
            <Bars
                title=t!("Huevos que eclosionan en la zona tratada")
                unit="%"
                top=Some(100.0)
                values=hatching(&zone)
                start
                notes=notes.clone()
            />
            {has_control
                .then(|| {
                    view! {
                        <Bars
                            title=t!("Huevos que eclosionan en la zona de comparación")
                            unit="%"
                            top=Some(100.0)
                            values=hatching(&control)
                            start
                            notes=vec![]
                        />
                    }
                })}
            <Bars
                title=t!("Hembras por trampa y noche en la zona tratada")
                unit=""
                top=None
                values=females(&zone)
                start
                notes=vec![]
            />
            {has_control
                .then(|| {
                    view! {
                        <Bars
                            title=t!("Hembras por trampa y noche en la zona de comparación")
                            unit=""
                            top=None
                            values=females(&control)
                            start
                            notes=vec![]
                        />
                    }
                })}
        </section>
    }
}

#[component]
fn Traps(traps: Vec<AdultTrap>) -> impl IntoView {
    let rows = traps
        .into_iter()
        .map(|trap| {
            let last = trap.last_collected_on.map(dates::day).unwrap_or_else(|| t!("Nunca").to_owned());
            view! {
                <tr>
                    <th scope="row">{trap.code}</th>
                    <td data-label=t!("Nombre")>{trap.name}</td>
                    <td data-label=t!("Cuadrante")>{trap.area_code.unwrap_or_else(|| t!("Sin cuadrante").to_owned())}</td>
                    <td data-label=t!("Última colecta")>{last}</td>
                    <td data-label=t!("Estado")>
                        {if trap.is_active { t!("Activa") } else { t!("Retirada") }}
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <caption>{t!("Trampas de adultos")}</caption>
                <thead>
                    <tr>
                        <th scope="col">{t!("Trampa")}</th>
                        <th scope="col">{t!("Nombre")}</th>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Última colecta")}</th>
                        <th scope="col">{t!("Estado")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

#[component]
fn Catches(catches: Vec<Catch>, done: Callback<()>) -> impl IntoView {
    let voiding = RwSignal::new(None::<Uuid>);
    let rows = catches
        .into_iter()
        .map(|one| {
            let id = one.id;
            let hours = short(one.hours());
            let reason = one.void_reason.clone();
            let is_voided = reason.is_some();
            view! {
                <tr class:voided=is_voided>
                    <th scope="row">{one.trap_code}</th>
                    <td data-label=t!("Cuadrante")>{one.area_code.unwrap_or_else(|| t!("Sin cuadrante").to_owned())}</td>
                    <td data-label=t!("Recogida")>{dates::moment(one.collected_at)}</td>
                    <td class="figures" data-label=t!("Horas")>{hours}</td>
                    <td data-label=t!("Especie")>{species_name(one.species)}</td>
                    <td class="figures" data-label=t!("Hembras")>{whole(i64::from(one.females))}</td>
                    <td class="figures" data-label=t!("Machos")>{whole(i64::from(one.males))}</td>
                    <td data-label=t!("Quién")>{one.recorded_by}</td>
                    <td class="no-print">
                        {match reason {
                            Some(reason) => view! { <span class="tag">{t!("Anulada: {}", reason)}</span> }.into_any(),
                            None => {
                                view! {
                                    <button type="button" class="quiet" on:click=move |_| voiding.set(Some(id))>
                                        {t!("Anular")}
                                    </button>
                                }
                                    .into_any()
                            }
                        }}
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger">
                <caption>{t!("Últimas colectas")}</caption>
                <thead>
                    <tr>
                        <th scope="col">{t!("Trampa")}</th>
                        <th scope="col">{t!("Cuadrante")}</th>
                        <th scope="col">{t!("Recogida")}</th>
                        <th scope="col" class="figures">{t!("Horas")}</th>
                        <th scope="col">{t!("Especie")}</th>
                        <th scope="col" class="figures">{t!("Hembras")}</th>
                        <th scope="col" class="figures">{t!("Machos")}</th>
                        <th scope="col">{t!("Quién")}</th>
                        <th scope="col" class="no-print"><span class="hidden">{t!("Anular")}</span></th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        {move || {
            voiding
                .get()
                .map(|id| {
                    view! {
                        <VoidForm id done close=Callback::new(move |()| voiding.set(None)) />
                    }
                })
        }}
    }
}

#[component]
fn VoidForm(id: Uuid, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let reason = RwSignal::new(String::new());
    let submit = move || {
        let said = reason.get_untracked().trim().to_owned();
        if said.chars().count() < 3 {
            return sending.message.set(t!("Escribe por qué no cuenta."));
        }
        let path = format!("/api/suppression/catches/{id}/void");
        let body = serde_json::json!({ "reason": said });
        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Colecta anulada"));
        });
    };
    view! {
        <Panel title=t!("Anular la colecta") close>
            <Form sending action=t!("Anular") submit>
                <TextField label=t!("Por qué no cuenta") value=reason />
                <p class="soft">{t!("Nada se borra: la colecta se queda con tu nombre y el motivo.")}</p>
            </Form>
        </Panel>
    }
}

#[component]
fn TrapForm(areas: Vec<Quadrant>, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let area = RwSignal::new(areas.first().map(|first| first.id));
    let code = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let latitude = RwSignal::new(String::new());
    let longitude = RwSignal::new(String::new());
    let options =
        areas.into_iter().map(|one| view! { <option value=one.id.to_string()>{one.code}</option> }).collect_view();
    // Where the trap stands is pointed at on the map; the two numbers stay for whoever has them on paper.
    let mark = move || {
        let (lat, lon) = (latitude.get().trim().parse().ok()?, longitude.get().trim().parse().ok()?);
        Some(Mark { id: "here".to_owned(), code: String::new(), lat, lon, look: "selected" })
    };
    let pick = Callback::new(move |place: String| {
        if let Some((lat, lon)) = place.split_once(',') {
            latitude.set(lat.to_owned());
            longitude.set(lon.to_owned());
        }
    });
    let submit = move || {
        let Some(center) = work().center() else {
            return sending.message.set(t!("Elige el centro."));
        };
        let (Ok(latitude), Ok(longitude)) =
            (latitude.get_untracked().parse::<f64>(), longitude.get_untracked().parse::<f64>())
        else {
            return sending.message.set(t!("Escribe dónde está la trampa."));
        };
        let body = serde_json::json!({
            "center_id": center,
            "code": code.get_untracked().trim().to_uppercase(),
            "name": name.get_untracked().trim(),
            "area_id": area.get_untracked(),
            "latitude": latitude,
            "longitude": longitude,
        });
        sending.run(async move { api::post::<serde_json::Value>("/api/suppression/traps", &body).await }, move |_| {
            done.run(());
            close.run(());
            tell(t!("Trampa guardada"));
        });
    };
    view! {
        <Panel title=t!("Agregar trampa de adultos") close>
            <Form sending action=t!("Guardar") submit>
                <TextField label=t!("Código") value=code />
                <TextField label=t!("Nombre") value=name />
                <div class="field">
                    <label for="field-cuadrante-trampa">{t!("Cuadrante")}</label>
                    <select
                        id="field-cuadrante-trampa"
                        on:change=move |e: ev::Event| area.set(Uuid::parse_str(&event_target_value(&e)).ok())
                    >
                        {options}
                    </select>
                </div>
                <p class="soft">{t!("Toca el mapa donde está la trampa, o escribe sus coordenadas.")}</p>
                <PointMap marks=Signal::derive(move || mark().into_iter().collect::<Vec<_>>()) pick place=true />
                <div class="pair">
                    <TextField label=t!("Latitud") value=latitude />
                    <TextField label=t!("Longitud") value=longitude />
                </div>
            </Form>
        </Panel>
    }
}

#[component]
fn CatchForm(traps: Vec<AdultTrap>, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let trap = RwSignal::new(traps.first().map(|first| first.id));
    let collected_on = RwSignal::new(dates::today().to_string());
    let hours = RwSignal::new("24".to_owned());
    let species = RwSignal::new(Species::AedesAegypti.as_str().to_owned());
    let females = RwSignal::new(String::new());
    let males = RwSignal::new(String::new());
    let options = traps
        .into_iter()
        .filter(|trap| trap.is_active)
        .map(|one| view! { <option value=one.id.to_string()>{format!("{} · {}", one.code, one.name)}</option> })
        .collect_view();
    let kinds = Species::ALL
        .map(|one| {
            let is_default = one == Species::AedesAegypti;
            view! { <option value=one.as_str() selected=is_default>{species_name(one)}</option> }
        })
        .collect_view();
    let submit = move || {
        let day = |value: String| Date::parse(&value, &time::format_description::well_known::Iso8601::DATE).ok();
        let (Some(trap_id), Some(collected)) = (trap.get_untracked(), day(collected_on.get_untracked())) else {
            return sending.message.set(t!("Elige la trampa y el día."));
        };
        let Ok(hours) = hours.get_untracked().parse::<f64>() else {
            return sending.message.set(t!("Escribe cuántas horas estuvo puesta la trampa."));
        };
        let (Ok(females), Ok(males)) = (females.get_untracked().parse(), males.get_untracked().parse()) else {
            return sending.message.set(t!("Escribe cuántas hembras y cuántos machos se contaron."));
        };
        let collected_at = collected.with_hms(8, 0, 0).unwrap_or(collected.midnight()).assume_utc();
        let new = NewCatch {
            trap_id,
            set_at: collected_at - Duration::seconds_f64(hours * 3600.0),
            collected_at,
            species: Species::parse(&species.get_untracked()).unwrap_or(Species::Unknown),
            females,
            males,
            note: None,
        };
        if !new.is_valid(dates::now()) {
            return sending.message.set(t!("Revisa las horas y los conteos: una colecta no viene del futuro."));
        }
        sending.run(async move { api::post::<serde_json::Value>("/api/suppression/catches", &new).await }, move |_| {
            done.run(());
            close.run(());
            tell(t!("Colecta guardada"));
        });
    };
    view! {
        <Panel title=t!("Registrar colecta de adultos") close>
            <Form sending action=t!("Guardar") submit>
                <div class="field">
                    <label for="field-trampa">{t!("Trampa")}</label>
                    <select
                        id="field-trampa"
                        on:change=move |e: ev::Event| trap.set(Uuid::parse_str(&event_target_value(&e)).ok())
                    >
                        {options}
                    </select>
                </div>
                <TextField label=t!("Día en que se recogió") value=collected_on kind="date" />
                <TextField label=t!("Horas que estuvo puesta") value=hours kind="number" />
                <div class="field">
                    <label for="field-especie">{t!("Especie")}</label>
                    <select id="field-especie" on:change=move |e: ev::Event| species.set(event_target_value(&e))>
                        {kinds}
                    </select>
                </div>
                <TextField label=t!("Hembras") value=females kind="number" />
                <TextField label=t!("Machos") value=males kind="number" />
                <p class="soft">{t!("Las hembras por trampa y noche salen de estas horas: una noche son 24 horas.")}</p>
            </Form>
        </Panel>
    }
}

#[component]
fn ReleaseForm(areas: Vec<Quadrant>, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let open: Vec<Quadrant> = areas.into_iter().filter(|one| !one.is_control).collect();
    let area = RwSignal::new(open.first().map(|first| first.id));
    let day = RwSignal::new(dates::today().to_string());
    let males = RwSignal::new(String::new());
    let options =
        open.into_iter().map(|one| view! { <option value=one.id.to_string()>{one.code}</option> }).collect_view();
    let submit = move || {
        let date = |value: String| Date::parse(&value, &time::format_description::well_known::Iso8601::DATE).ok();
        let (Some(area), Some(released_on)) = (area.get_untracked(), date(day.get_untracked())) else {
            return sending.message.set(t!("Elige el cuadrante y el día."));
        };
        let Ok(males) = males.get_untracked().parse::<i64>() else {
            return sending.message.set(t!("Escribe cuántos machos se liberaron."));
        };
        if males < 1 {
            return sending.message.set(t!("Escribe cuántos machos se liberaron."));
        }
        let body = serde_json::json!({ "area_id": area, "released_on": released_on, "males": males });
        sending.run(
            async move { api::post::<serde_json::Value>("/api/suppression/releases", &body).await },
            move |_| {
                done.run(());
                close.run(());
                tell(t!("Liberación guardada"));
            },
        );
    };
    view! {
        <Panel title=t!("Registrar liberación de machos") close>
            <Form sending action=t!("Guardar") submit>
                <div class="field">
                    <label for="field-cuadrante-liberacion">{t!("Cuadrante")}</label>
                    <select
                        id="field-cuadrante-liberacion"
                        on:change=move |e: ev::Event| area.set(Uuid::parse_str(&event_target_value(&e)).ok())
                    >
                        {options}
                    </select>
                </div>
                <TextField label=t!("Día") value=day kind="date" />
                <TextField label=t!("Machos liberados") value=males kind="number" />
                <p class="soft">{t!("La zona de comparación no aparece aquí: mientras recibe machos, deja de ser comparación.")}</p>
            </Form>
        </Panel>
    }
}

//! Releases of capsules: how the week goes, the plan, and the lots they come from.

use std::collections::{HashMap, HashSet};

use aedes_domain::releases::{
    CapsuleLot, EggsPerCapsule, NewCapsuleLot, ReleasePlace, ReleaseRow, ReleaseState, ReleaseTotals, ReleaseWeek, Skip,
};
use leptos::prelude::*;
use time::Date;
use uuid::Uuid;

use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    map::{Mark, PointMap},
    measures::{count, distance, number},
    parts::{
        CenterChoice, Check, Form, Nothing, Panel, Remote, Sending, Shape, TextField, WeekChoice, WithReason, matches,
        remote, work,
    },
    points::{More, SHOWN},
    results::Bars,
    visits::{Assign, NextStep},
};

pub fn skip_name(skip: Skip) -> &'static str {
    match skip {
        Skip::NoAccess => t!("Sin acceso al punto"),
        Skip::Weather => t!("Lluvia o viento"),
        Skip::Damaged => t!("Cápsulas dañadas"),
        Skip::Unsafe => t!("Zona insegura"),
    }
}

fn load(start: RwSignal<Date>) -> Remote<ReleaseWeek> {
    let work = work();
    remote(work.state, move || work.center().map(|id| format!("/api/releases?center_id={id}&on={}", start.get())))
}

/// What is missing before anything can be released.
fn missing(week: &ReleaseWeek) -> Option<impl IntoView + use<>> {
    (week.places.is_empty() && week.rows.is_empty()).then(|| {
        view! { <p>{t!("Este centro todavía no tiene puntos de liberación. ")}<a href="/mapa">{t!("Dibújalos en el mapa")}</a></p> }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Only {
    All,
    Made,
    Waiting,
    Failed,
}

impl Only {
    fn takes(self, row: &ReleaseRow) -> bool {
        let counts = row.void_reason.is_none();
        match (self, &row.state) {
            (Self::All, _) => true,
            (Self::Made, ReleaseState::Released { .. })
            | (Self::Waiting, ReleaseState::Planned)
            | (Self::Failed, ReleaseState::Missed | ReleaseState::Skipped { .. }) => counts,
            _ => false,
        }
    }
}

#[component]
pub fn Releases() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(dates::this_week());
    let releases = load(start);
    let voiding = RwSignal::new(None::<Uuid>);
    let reload = Callback::new(move |()| releases.reload());
    view! {
        <header class="title">
            <h1>{t!("Liberaciones")}</h1>
            <div class="actions"><CenterChoice /><WeekChoice start /></div>
        </header>
        {move || {
            if work.centers.value().is_some() && work.center().is_none() {
                return view! { <NextStep text=t!("Para empezar, agrega un centro.") href="/centros" link=t!("Ir a Centros") /> }.into_any();
            }
            releases
                .show_after(Shape::Figures, move |week| match missing(&week) {
                    Some(text) => text.into_any(),
                    None => view! { <OneWeek week start voiding /> }.into_any(),
                })
                .into_any()
        }}
        {move || {
            voiding
                .get()
                .map(|id| {
                    view! {
                        <WithReason
                            title=t!("Anular liberación")
                            told=t!("Liberación anulada")
                            text=t!("Deja de contar, las cápsulas regresan al lote y el registro se queda a la vista con el motivo.")
                            path=format!("/api/releases/{id}/void")
                            done=reload
                            close=Callback::new(move |()| voiding.set(None))
                        />
                    }
                })
        }}
    }
}

#[component]
fn OneWeek(week: ReleaseWeek, start: RwSignal<Date>, voiding: RwSignal<Option<Uuid>>) -> impl IntoView {
    let only = RwSignal::new(Only::All);
    let search = RwSignal::new(String::new());
    let totals = ReleaseTotals::of(&week.rows);
    let figure = move |which: Only, value: usize, label: &'static str, detail: String| {
        view! {
            <button
                class="figure"
                aria-pressed=move || (only.get() == which).to_string()
                on:click=move |_| only.update(|now| *now = if *now == which { Only::All } else { which })
            >
                <span>{label}</span>
                <strong>{number(value)}</strong>
                <span class="soft">{detail}</span>
            </button>
        }
    };
    let failed = match (totals.missed, totals.skipped) {
        (0, 0) => String::new(),
        (missed, 0) => t!("{} sin registro", number(missed)),
        (0, skipped) => t!("{} no se pudo", number(skipped)),
        (missed, skipped) => t!("{} sin registro, {} no se pudo", number(missed), number(skipped)),
    };
    let made = count(totals.made, t!("liberación"), t!("liberaciones"));
    let made = match totals.eggs.and_then(|eggs| usize::try_from(eggs).ok()).filter(|eggs| *eggs > 0) {
        Some(eggs) => format!("{made}, {}", count(eggs, t!("huevo"), t!("huevos"))),
        None => made,
    };
    let figures = view! {
        <div class="figures">
            {figure(
                Only::Made,
                usize::try_from(totals.capsules).unwrap_or(0),
                t!("Cápsulas liberadas"),
                made,
            )}
            {figure(Only::Waiting, totals.waiting, t!("Por hacer"), String::new())}
            {figure(Only::Failed, totals.missed + totals.skipped, t!("No se hicieron"), failed)}
        </div>
    };
    let marks = marks(&week);
    let quadrants = quadrants(&week);
    let has_rows = !week.rows.is_empty();
    let places: HashMap<Uuid, ReleasePlace> = week.places.into_iter().map(|p| (p.id, p)).collect();
    let rows = StoredValue::new(week.rows);
    let places = StoredValue::new(places);
    let limit = f64::from(week.max_distance_m);
    let trend = week.trend.iter().any(|(_, total)| *total > 0).then(|| {
        let values = week.trend.iter().map(|(first, total)| (*first, Some(*total as f64))).collect();
        view! { <Bars title=t!("Cápsulas liberadas") unit="" top=None values start /> }
    });
    let pick = Callback::new(move |code: String| search.set(code));
    let table = move || {
        let (only, search) = (only.get(), search.get());
        let shown: Vec<_> = rows.with_value(|rows| {
            rows.iter()
                .filter_map(|row| Some((row.clone(), places.with_value(|p| p.get(&row.point_id).cloned())?)))
                .filter(|(row, place)| {
                    only.takes(row)
                        && (matches(&search, &place.code, &place.quadrant_code)
                            || matches(&search, "", &row.person_name))
                })
                .collect()
        });
        let total = shown.len();
        if total == 0 {
            return view! { <p class="soft">{t!("Ninguna liberación coincide.")}</p> }.into_any();
        }
        let rows =
            shown.into_iter().take(SHOWN).map(|(row, place)| view! { <Row row place limit voiding /> }).collect_view();
        view! {
            <div class="table-box">
                <table class="ledger">
                    <thead>
                        <tr>
                            <th scope="col">{t!("Día")}</th>
                            <th scope="col">{t!("Punto")}</th>
                            <th scope="col">{t!("Persona")}</th>
                            <th scope="col">{t!("Estado")}</th>
                            <th scope="col" class="figures">{t!("Planeadas")}</th>
                            <th scope="col" class="figures">{t!("Liberadas")}</th>
                            <th scope="col"><span class="unseen">{t!("Acciones")}</span></th>
                        </tr>
                    </thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
            <More total />
        }
        .into_any()
    };
    view! {
        {has_rows.then_some(figures)}
        <figure class="results-map">
            <PointMap marks=Signal::stored(marks) pick />
            <figcaption class="legend">
                <span><i class="released"></i>{t!("Liberado")}</span>
                <span><i class="alert"></i>{t!("No se hizo")}</span>
                <span><i class="unknown"></i>{t!("Sin liberación o por hacer")}</span>
            </figcaption>
        </figure>
        {if has_rows {
            view! {
                <div class="charts">{trend} {quadrants}</div>
                <div class="filters">
                    <input
                        type="search"
                        aria-label=t!("Buscar liberación")
                        placeholder=t!("Buscar por punto, cuadrante o persona")
                        bind:value=search
                    />
                </div>
                {table}
            }
                .into_any()
        } else {
            view! { {trend}<p>{t!("No hay liberaciones en esta semana. ")}<a href="/plan-liberaciones">{t!("Planear")}</a></p> }.into_any()
        }}
    }
}

/// Capsules in each quadrant, from more to less.
fn quadrants(week: &ReleaseWeek) -> Option<impl IntoView + use<>> {
    let of: HashMap<Uuid, &str> = week.places.iter().map(|p| (p.id, p.quadrant_code.as_str())).collect();
    let mut totals = HashMap::<&str, i64>::new();
    for row in week.rows.iter().filter(|r| r.void_reason.is_none()) {
        if let (ReleaseState::Released { quantity, .. }, Some(code)) = (&row.state, of.get(&row.point_id)) {
            *totals.entry(code).or_default() += i64::from(*quantity);
        }
    }
    let mut totals: Vec<_> = totals.into_iter().map(|(code, total)| (code.to_owned(), total)).collect();
    totals.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top = totals.first()?.1.max(1);
    let rows = totals
        .into_iter()
        .take(8)
        .map(|(code, total)| {
            view! {
                <li>
                    <span class="code">{code}</span>
                    <span class="share"><i style:width=format!("{}%", total * 100 / top)></i></span>
                    <span>{number(usize::try_from(total).unwrap_or(0))}</span>
                </li>
            }
        })
        .collect_view();
    Some(view! {
        <figure class="chart">
            <figcaption>{t!("Cápsulas por cuadrante")}<span class="soft">{t!(" en la semana")}</span></figcaption>
            <ul class="shares">{rows}</ul>
        </figure>
    })
}

/// If something was released, that is what the point shows.
fn marks(week: &ReleaseWeek) -> Vec<Mark> {
    let look = |id: Uuid| {
        let mut look = "unknown";
        for row in week.rows.iter().filter(|r| r.point_id == id && r.void_reason.is_none()) {
            match row.state {
                ReleaseState::Released { .. } => return "selected",
                ReleaseState::Missed | ReleaseState::Skipped { .. } => look = "alert",
                ReleaseState::Planned => {}
            }
        }
        look
    };
    week.places.iter().map(|p| mark(p, look(p.id), p.code.clone())).collect()
}

fn mark(place: &ReleasePlace, look: &'static str, id: String) -> Mark {
    Mark { id, code: place.code.clone(), lat: place.latitude, lon: place.longitude, look }
}

#[component]
fn Row(row: ReleaseRow, place: ReleasePlace, limit: f64, voiding: RwSignal<Option<Uuid>>) -> impl IntoView {
    let id = row.id;
    let is_void = row.void_reason.is_some();
    let is_record = !matches!(row.state, ReleaseState::Planned | ReleaseState::Missed);
    let (tone, state) = match &row.state {
        _ if is_void => ("badge", t!("Anulada")),
        ReleaseState::Planned => ("", t!("Por hacer")),
        ReleaseState::Missed => ("badge bad", t!("Sin registro")),
        ReleaseState::Released { .. } => ("", t!("Liberado")),
        ReleaseState::Skipped { .. } => ("badge warn", t!("No se pudo")),
    };
    let detail = match (&row.state, row.void_reason) {
        (_, Some(reason)) => t!("Motivo: {reason}"),
        (ReleaseState::Skipped { reason }, _) => skip_name(*reason).to_owned(),
        (ReleaseState::Released { lot_code, .. }, _) => t!("Lote {lot_code}"),
        _ => String::new(),
    };
    let far = row.meters.filter(|m| *m > limit && is_record).map(|m| {
        view! { <span class="badge warn">{t!("A {} del punto", distance(m))}</span> }
    });
    let quantity =
        |value: Option<i32>| value.map_or_else(|| "–".to_owned(), |v| number(usize::try_from(v).unwrap_or(0)));
    let released = match row.state {
        ReleaseState::Released { quantity, .. } => Some(quantity),
        _ => None,
    };
    view! {
        <tr class:undone=is_void>
            <td data-label=t!("Día")>{dates::day(row.on)}</td>
            <td data-label=t!("Punto")>
                <span class="two">
                    <span class="code">{place.code}</span>
                    <span class="soft">{t!("Cuadrante {}", place.quadrant_code)}</span>
                </span>
            </td>
            <td data-label=t!("Persona")>{row.person_name}</td>
            <td data-label=t!("Estado")>
                <span class="two"><span><span class=tone>{state}</span>" "{far}</span><span class="soft">{detail}</span></span>
            </td>
            <td data-label=t!("Planeadas") class="figures">{quantity(row.planned)}</td>
            <td data-label=t!("Liberadas") class="figures">{quantity(released)}</td>
            <td>
                {(is_record && !is_void)
                    .then(|| view! { <button class="quiet" on:click=move |_| voiding.set(Some(id))>{t!("Anular")}</button> })}
            </td>
        </tr>
    }
}

/// Which points have a release this week, whose, and how many capsules.
#[component]
pub fn PlanReleases() -> impl IntoView {
    let work = work();
    let start = RwSignal::new(dates::this_week());
    let week = load(start);
    let selected = RwSignal::new(HashSet::<Uuid>::new());
    Effect::new(move |_| {
        work.center();
        selected.set(HashSet::new());
    });
    let search = RwSignal::new(String::new());
    let shown = Memo::new(move |_| {
        let search = search.get();
        let mut places = week.value().map(|w| w.places).unwrap_or_default();
        places.retain(|p| matches(&search, &p.code, &p.quadrant_code));
        places
    });
    let plans = Memo::new(move |_| {
        let mut plans = HashMap::<Uuid, Vec<ReleaseRow>>::new();
        let rows = week.value().map(|w| w.rows).unwrap_or_default();
        for row in rows.into_iter().filter(|r| r.planned.is_some() && r.void_reason.is_none()) {
            plans.entry(row.point_id).or_default().push(row);
        }
        plans
    });
    let toggle = Callback::new(move |id: Uuid| {
        selected.update(|set| {
            if !set.remove(&id) {
                set.insert(id);
            }
        });
    });
    let marks = Memo::new(move |_| {
        let (selected, plans) = (selected.get(), plans.get());
        let look = |id| match (selected.contains(id), plans.contains_key(id)) {
            (true, _) => "selected",
            (_, true) => "assigned",
            _ => "free",
        };
        shown.get().iter().map(|p| mark(p, look(&p.id), p.id.to_string())).collect::<Vec<_>>()
    });
    let pick = Callback::new(move |id: String| {
        if let Ok(id) = id.parse() {
            toggle.run(id);
        }
    });
    let all = Signal::derive(move || {
        let (shown, selected) = (shown.get(), selected.get());
        !shown.is_empty() && shown.iter().all(|p| selected.contains(&p.id))
    });
    let toggle_all = Callback::new(move |on| {
        selected.set(if on { shown.get_untracked().iter().map(|p| p.id).collect() } else { HashSet::new() });
    });
    let saved = Callback::new(move |()| week.reload());
    // The data changes after planning, and the page must not start again.
    let is_ready = Memo::new(move |_| week.value().is_some_and(|w| missing(&w).is_none()));
    view! {
        <header class="title">
            <h1>{t!("Plan de liberaciones")}</h1>
            <div class="actions"><CenterChoice /><WeekChoice start /></div>
        </header>
        <Show when=move || is_ready.get() fallback=move || week.show(|week| missing(&week))>
            <PointMap marks pick />
            <div class="filters">
                <input type="search" aria-label=t!("Buscar punto") placeholder=t!("Buscar por punto o cuadrante") bind:value=search />
            </div>
            <div class="rows">
                <div class="row"><Check label=t!("Elegir todos") checked=all change=toggle_all /></div>
                <ul>
                    <For each=move || shown.get().into_iter().take(SHOWN) key=|p| p.id let:place>
                        <PlanRow place selected toggle plans saved />
                    </For>
                </ul>
            </div>
            {move || view! { <More total=shown.get().len() /> }}
            <Show when=move || !selected.get().is_empty()>
                <Assign selected start saved releases=true />
            </Show>
        </Show>
    }
}

#[component]
fn PlanRow(
    place: ReleasePlace,
    selected: RwSignal<HashSet<Uuid>>,
    toggle: Callback<Uuid>,
    plans: Memo<HashMap<Uuid, Vec<ReleaseRow>>>,
    saved: Callback<()>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let id = place.id;
    let cancel = move |plan: Uuid| {
        let request = async move { api::post::<()>(&format!("/api/release-plans/{plan}/cancel"), &()).await };
        sending.run(request, move |()| {
            saved.run(());
            tell(t!("Liberación cancelada"));
        });
    };
    let planned = move || {
        let list = plans.get().get(&id).cloned().unwrap_or_default();
        if list.is_empty() {
            return view! { <span class="soft">{t!("Sin liberación")}</span> }.into_any();
        }
        list.into_iter()
            .map(|row| {
                let capsules = number(usize::try_from(row.planned.unwrap_or(0)).unwrap_or(0));
                let text = format!("{capsules}, {}, {}", row.person_name, dates::day(row.on));
                let label = t!("Quitar liberación de {text}");
                let is_open = matches!(row.state, ReleaseState::Planned | ReleaseState::Missed);
                view! {
                    <span class="visit">
                        {text}
                        {is_open
                            .then(|| {
                                view! {
                                    <button
                                        class="quiet"
                                        aria-label=label
                                        disabled=sending.busy
                                        on:click=move |_| cancel(row.id)
                                    >
                                        {t!("Quitar")}
                                    </button>
                                }
                            })}
                    </span>
                }
            })
            .collect_view()
            .into_any()
    };
    view! {
        <li class="row pick">
            <label class="check">
                <input type="checkbox" prop:checked=move || selected.get().contains(&id) on:change=move |_| toggle.run(id) />
                <span class="two">
                    <span class="code">{place.code}</span>
                    <span class="soft">{t!("Cuadrante {}", place.quadrant_code)}</span>
                </span>
            </label>
            <span class="end">{planned}<span class="problem" role="alert">{sending.message}</span></span>
        </li>
    }
}

#[component]
pub fn Lots() -> impl IntoView {
    let work = work();
    let lots: Remote<Vec<CapsuleLot>> =
        remote(work.state, move || work.center().map(|id| format!("/api/capsule-lots?center_id={id}")));
    let adding = RwSignal::new(false);
    let closing = RwSignal::new(None::<Uuid>);
    let counting = RwSignal::new(None::<CapsuleLot>);
    let reload = Callback::new(move |()| lots.reload());
    view! {
        <header class="title">
            <h1>{t!("Lotes de cápsulas")}</h1>
            <div class="actions">
                <CenterChoice />
                <button class="primary" on:click=move |_| adding.set(true)>{t!("Agregar lote")}</button>
            </div>
        </header>
        {lots.show_after(Shape::Table, move |lots| {
            if lots.is_empty() {
                return view! { <Nothing text=t!("Agrega el primer lote y las personas de campo podrán elegirlo al liberar.") /> }.into_any();
            }
            let rows = lots.into_iter().map(|lot| view! { <LotRow lot closing counting /> }).collect_view();
            view! {
                <div class="table-box">
                    <table class="ledger">
                        <thead>
                            <tr>
                                <th scope="col">{t!("Lote")}</th>
                                <th scope="col">{t!("Elaborado")}</th>
                                <th scope="col">{t!("Estado")}</th>
                                <th scope="col" class="figures">{t!("Huevos por cápsula")}</th>
                                <th scope="col" class="figures">{t!("Recibidas")}</th>
                                <th scope="col" class="figures">{t!("Liberadas")}</th>
                                <th scope="col" class="figures">{t!("Quedan")}</th>
                                <th scope="col"><span class="unseen">{t!("Acciones")}</span></th>
                            </tr>
                        </thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
            }
                .into_any()
        })}
        {move || counting.get().map(|lot| view! { <EggsOf lot saved=reload close=Callback::new(move |()| counting.set(None)) /> })}
        <Show when=move || adding.get()>
            <NewLot saved=reload close=Callback::new(move |()| adding.set(false)) />
        </Show>
        {move || {
            closing
                .get()
                .map(|id| {
                    view! {
                        <WithReason
                            title=t!("Cerrar lote")
                            told=t!("Lote cerrado")
                            text=t!("Ya no aparece en los teléfonos. Escribe qué pasó con las cápsulas que quedaban.")
                            path=format!("/api/capsule-lots/{id}/close")
                            done=reload
                            close=Callback::new(move |()| closing.set(None))
                        />
                    }
                })
        }}
    }
}

#[component]
fn LotRow(lot: CapsuleLot, closing: RwSignal<Option<Uuid>>, counting: RwSignal<Option<CapsuleLot>>) -> impl IntoView {
    let id = lot.id;
    let known = lot.eggs_per_capsule.and_then(|eggs| usize::try_from(eggs).ok());
    let itself = StoredValue::new(lot.clone());
    let left = lot.left();
    let whole = |value: i64| number(usize::try_from(value).unwrap_or(0));
    let is_closed = lot.closed.is_some();
    let state = match lot.closed {
        Some(closed) => view! {
            <span class="two">
                <span><span class="badge">{t!("Cerrado")}</span></span>
                <span class="soft">{format!("{}, {}: {}", closed.person_name, dates::moment(closed.at), closed.reason)}</span>
            </span>
        }
        .into_any(),
        None if left < 0 => view! {
            <span class="two">
                <span><span class="badge bad">{t!("No cuadra")}</span></span>
                <span class="soft">{t!("Se liberaron más de las que se recibieron")}</span>
            </span>
        }
        .into_any(),
        None if left == 0 => t!("Terminado").into_any(),
        None => t!("Abierto").into_any(),
    };
    view! {
        <tr>
            <td data-label=t!("Lote")><span class="two"><span class="code">{lot.code}</span><span class="soft">{lot.strain}</span></span></td>
            <td data-label=t!("Elaborado")>{dates::full(lot.made_on)}</td>
            <td data-label=t!("Estado")>{state}</td>
            <td data-label=t!("Huevos por cápsula") class="figures">
                <button class="quiet" on:click=move |_| counting.set(Some(itself.get_value()))>
                    {known.map_or_else(|| t!("Agregar").to_owned(), number)}
                </button>
            </td>
            <td data-label=t!("Recibidas") class="figures">{whole(lot.quantity)}</td>
            <td data-label=t!("Liberadas") class="figures">{whole(lot.released)}</td>
            <td data-label=t!("Quedan") class="figures what">
                {if left < 0 { format!("−{}", whole(-left)) } else { whole(left) }}
            </td>
            <td>
                {(!is_closed)
                    .then(|| view! { <button class="quiet" on:click=move |_| closing.set(Some(id))>{t!("Cerrar")}</button> })}
            </td>
        </tr>
    }
}

#[component]
fn NewLot(saved: Callback<()>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let quantity = RwSignal::new(String::new());
    let strain = RwSignal::new(String::new());
    let eggs = RwSignal::new(String::new());
    let made = RwSignal::new(dates::today().to_string());
    let submit = move || {
        let (Some(center_id), Some(made_on)) = (work.center(), dates::parse(&made.get_untracked())) else {
            return;
        };
        let body = NewCapsuleLot {
            center_id,
            eggs_per_capsule: read_eggs(eggs),
            strain: strain.get_untracked(),
            made_on,
            quantity: quantity.get_untracked().trim().parse().unwrap_or(0),
        };
        sending.run(async move { api::post::<String>("/api/capsule-lots", &body).await }, move |_| {
            saved.run(());
            close.run(());
            tell(t!("Lote agregado"));
        });
    };
    view! {
        <Panel title=t!("Agregar lote") close>
            <Form sending action=t!("Agregar lote") submit>
                <TextField label=t!("Cuántas cápsulas") value=quantity kind="number" />
                <TextField label=t!("Huevos por cápsula") value=eggs kind="number" />
                <TextField label=t!("Fecha de elaboración") value=made kind="date" />
                <TextField label=t!("Cepa (opcional)") value=strain optional=true />
            </Form>
        </Panel>
    }
}

/// Nothing when empty. Anything else that is not a number is zero, which the server refuses.
fn read_eggs(value: RwSignal<String>) -> Option<i32> {
    let value = value.get_untracked();
    let value = value.trim();
    (!value.is_empty()).then(|| value.parse().unwrap_or(0))
}

#[component]
fn EggsOf(lot: CapsuleLot, saved: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let eggs = RwSignal::new(lot.eggs_per_capsule.map(|eggs| eggs.to_string()).unwrap_or_default());
    let path = format!("/api/capsule-lots/{}/eggs", lot.id);
    let submit = move || {
        let (path, body) = (path.clone(), EggsPerCapsule { eggs_per_capsule: read_eggs(eggs) });
        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
            saved.run(());
            close.run(());
            tell(t!("Huevos por cápsula guardados"));
        });
    };
    view! {
        <Panel title=t!("Huevos por cápsula, {}", lot.code) close>
            <Form sending action=t!("Guardar") submit>
                <p>{t!("Con este dato se calculan los huevos liberados. Si no lo tienes, déjalo vacío.")}</p>
                <TextField label=t!("Huevos por cápsula") value=eggs kind="number" optional=true />
            </Form>
        </Panel>
    }
}

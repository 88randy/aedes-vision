//! Releases of capsules: how the week goes, the plan, and the lots they come from.

use std::collections::{HashMap, HashSet};

use aedes_domain::releases::{
    CapsuleLot, EggsPerCapsule, NewCapsuleLot, ReleasePlace, ReleaseRow, ReleaseState, ReleaseTotals, ReleaseWeek, Skip,
};
use leptos::prelude::*;
use time::Date;
use uuid::Uuid;

use crate::visits::NextStep;
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, InCenter, Period, PersonFilter, QuadrantFilter, Search},
    map::{Mark, PointMap},
    measures::{count, distance, number},
    parts::{
        CenterChoice, Check, Form, Nothing, Panel, Remote, Sending, Shape, TextField, WeekChoice, WithReason, matches,
        remote, work,
    },
    points::{More, SHOWN},
    results::Bars,
    visits::{Assign, fits},
};

pub fn skip_name(skip: Skip) -> &'static str {
    match skip {
        Skip::NoAccess => t!("Sin acceso al punto"),
        Skip::Weather => t!("Lluvia o viento"),
        Skip::Damaged => t!("Cápsulas dañadas"),
        Skip::Unsafe => t!("Zona insegura"),
    }
}

fn load(start: RwSignal<Date>, part: Filters) -> Remote<ReleaseWeek> {
    let work = work();
    remote(work.state, move || {
        work.center().map(|id| format!("/api/releases?center_id={id}&on={}{}", start.get(), part.query()))
    })
}

/// What is missing before anything can be released.
fn missing(week: &ReleaseWeek) -> Option<impl IntoView + use<>> {
    (week.places.is_empty() && week.rows.is_empty()).then(|| {
        view! { <NextStep text=t!("Este centro todavía no tiene puntos de liberación.") href="/mapa" link=t!("Dibujar en el mapa") /> }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Only {
    Made,
    Waiting,
    Failed,
    Void,
}

impl Only {
    const ALL: [Self; 4] = [Self::Made, Self::Waiting, Self::Failed, Self::Void];

    fn as_str(self) -> &'static str {
        match self {
            Self::Made => "made",
            Self::Waiting => "waiting",
            Self::Failed => "failed",
            Self::Void => "void",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Made => t!("Hechas"),
            Self::Waiting => t!("Por hacer"),
            Self::Failed => t!("No se hicieron"),
            Self::Void => t!("Anuladas"),
        }
    }

    fn takes(self, row: &ReleaseRow) -> bool {
        let counts = row.void_reason.is_none();
        match (self, &row.state) {
            (Self::Void, _) => !counts,
            (Self::Made, ReleaseState::Released { .. })
            | (Self::Waiting, ReleaseState::Planned)
            | (Self::Failed, ReleaseState::Missed | ReleaseState::Skipped { .. }) => counts,
            _ => false,
        }
    }
}

#[component]
pub fn Releases() -> impl IntoView {
    let start = RwSignal::new(dates::this_week());
    let [quadrant, person, state, text] = ["quadrant", "person", "state", "text"].map(Filter::new);
    let part = Filters::new([quadrant, person]);
    let of = InCenter::new(&[quadrant, person]);
    let releases = load(start, part);
    let voiding = RwSignal::new(None::<Uuid>);
    let reload = Callback::new(move |()| releases.reload());
    view! {
        <header class="title">
            <h1>{t!("Liberaciones")}</h1>
            <div class="actions"><CenterChoice /><WeekChoice start /></div>
        </header>
        <FilterBar filters=part>
            <QuadrantFilter of filter=quadrant always=true />
            <PersonFilter of filter=person />
        </FilterBar>
        {move || {
            releases
                .show_after(Shape::Figures, move |week| match missing(&week).filter(|_| !part.any()) {
                    Some(text) => text.into_any(),
                    None => view! { <OneWeek week start voiding state text /> }.into_any(),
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
fn OneWeek(
    week: ReleaseWeek,
    start: RwSignal<Date>,
    voiding: RwSignal<Option<Uuid>>,
    state: Filter,
    text: Filter,
) -> impl IntoView {
    let totals = ReleaseTotals::of(&week.rows);
    let figure = move |which: Only, value: usize, label: &'static str, detail: String| {
        view! {
            <button
                class="figure"
                aria-pressed=move || (state.get() == which.as_str()).to_string()
                on:click=move |_| state.toggle(which.as_str())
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
    let pick = Callback::new(move |code: String| text.set(code));
    let table = move || {
        let (state, search) = (state.get(), text.get());
        let only = Only::ALL.into_iter().find(|only| only.as_str() == state);
        let shown: Vec<_> = rows.with_value(|rows| {
            rows.iter()
                .filter_map(|row| Some((row.clone(), places.with_value(|p| p.get(&row.point_id).cloned())?)))
                .filter(|(row, place)| {
                    only.is_none_or(|only| only.takes(row))
                        && (matches(&search, &place.code, &place.quadrant_code)
                            || matches(&search, "", &row.person_name))
                })
                .collect()
        });
        let total = shown.len();
        if total == 0 {
            return view! { <Nothing text=t!("Ninguna liberación coincide.") /> }.into_any();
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
                <FilterBar filters=Filters::new([text, state])>
                    <Search filter=text label=t!("Buscar liberación") placeholder=t!("Buscar por punto, cuadrante o persona") />
                    <Few label=t!("Estado") filter=state any=t!("Todas") options=Only::ALL.map(|only| (only.as_str(), only.name())) />
                </FilterBar>
                {table}
            }
                .into_any()
        } else {
            view! { {trend}<NextStep text=t!("No hay liberaciones en esta semana.") href="/plan-liberaciones" link=t!("Planear liberaciones") /> }.into_any()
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
            <td data-label=t!("Fecha")>{dates::made(row.on, row.at)}</td>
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
    let [text, quadrant, person, state] = ["text", "quadrant", "person", "state"].map(Filter::new);
    let filters = Filters::new([text, quadrant, person, state]);
    let of = InCenter::new(&[quadrant, person]);
    // Whose it is and what is missing are told apart here: a point of someone else is not a free one.
    let week = load(start, Filters::new([quadrant]));
    let selected = RwSignal::new(HashSet::<Uuid>::new());
    Effect::new(move |_| {
        work.center();
        selected.set(HashSet::new());
    });
    let plans = Memo::new(move |_| {
        let mut plans = HashMap::<Uuid, Vec<ReleaseRow>>::new();
        let rows = week.value().map(|w| w.rows).unwrap_or_default();
        for row in rows.into_iter().filter(|r| r.planned.is_some() && r.void_reason.is_none()) {
            plans.entry(row.point_id).or_default().push(row);
        }
        plans
    });
    let shown = Memo::new(move |_| {
        let (search, plans) = (text.get(), plans.get());
        let mut places = week.value().map(|w| w.places).unwrap_or_default();
        places.retain(|p| {
            let people: Vec<_> = plans.get(&p.id).into_iter().flatten().map(|row| row.person_id).collect();
            matches(&search, &p.code, &p.quadrant_code) && fits(state, person, &people)
        });
        places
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
        // The ones chosen with another filter stay.
        let ids: Vec<Uuid> = shown.with_untracked(|shown| shown.iter().map(|p| p.id).collect());
        selected.update(|set| if on { set.extend(ids) } else { set.retain(|id| !ids.contains(id)) });
    });
    let saved = Callback::new(move |()| week.reload());
    // The data changes after planning, and the page must not start again.
    let is_ready =
        Memo::new(move |_| week.value().is_some_and(|w| !quadrant.get().is_empty() || missing(&w).is_none()));
    view! {
        <header class="title">
            <h1>{t!("Plan de liberaciones")}</h1>
            <div class="actions"><CenterChoice /><WeekChoice start /></div>
        </header>
        <Show when=move || is_ready.get() fallback=move || week.show(|week| missing(&week))>
            <PointMap marks pick />
            <FilterBar filters>
                <Search filter=text label=t!("Buscar punto") placeholder=t!("Buscar por punto o cuadrante") />
                <QuadrantFilter of filter=quadrant always=true />
                <PersonFilter of filter=person label=t!("Asignado a") />
                <Few label=t!("Estado") filter=state options=[("free", t!("Sin liberación")), ("planned", t!("Con liberación"))] />
            </FilterBar>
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
    let [text, state, from, to] = ["text", "state", "from", "to"].map(Filter::new);
    let filters = Filters::new([text, state, from, to]);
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
            let lots = StoredValue::new(lots);
            let table = move || {
                let (search, state) = (text.get(), state.get());
                let (first, last) = (dates::parse(&from.get()), dates::parse(&to.get()));
                let takes = |lot: &&CapsuleLot| {
                    let is_there = match state.as_str() {
                        "open" => lot.closed.is_none() && lot.left() > 0,
                        "empty" => lot.closed.is_none() && lot.left() <= 0,
                        "closed" => lot.closed.is_some(),
                        _ => true,
                    };
                    is_there
                        && matches(&search, &lot.code, lot.strain.as_deref().unwrap_or_default())
                        && first.is_none_or(|first| lot.made_on >= first)
                        && last.is_none_or(|last| lot.made_on <= last)
                };
                let shown: Vec<_> = lots.with_value(|lots| lots.iter().filter(takes).cloned().collect());
                if shown.is_empty() {
                    return view! { <Nothing text=t!("Ningún lote coincide.") /> }.into_any();
                }
                let rows = shown.into_iter().map(|lot| view! { <LotRow lot closing counting /> }).collect_view();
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
            };
            view! {
                <FilterBar filters>
                    <Search filter=text label=t!("Buscar lote") placeholder=t!("Lote o cepa") />
                    <Few label=t!("Estado") filter=state options=[("open", t!("Con cápsulas")), ("empty", t!("Terminados")), ("closed", t!("Cerrados"))] />
                    <Period from to />
                </FilterBar>
                {table}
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

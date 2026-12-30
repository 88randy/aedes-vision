//! The quadrants as a list, and the history of each one.

use std::collections::HashMap;

use aedes_domain::territory::{Area, AreaHistory, Kind, SpotEvent, StateChange, Territory};
use leptos::prelude::*;
use uuid::Uuid;

use super::load;
use crate::words::t;
use crate::{
    api, dates,
    feedback::tell,
    filters::{Filter, Search},
    measures::{count, surface},
    parts::{CenterChoice, Form, Nothing, Panel, Remote, Sending, remote, work},
    points::{Cut, SHOWN},
};

#[component]
pub fn Quadrants() -> impl IntoView {
    let work = work();
    let territory = load();
    let saved = Memo::new(move |_| territory.value().unwrap_or_default());
    let search = Filter::new("text");
    let open = RwSignal::new(None::<Uuid>);
    let actions = work.is_admin().then(|| {
        view! {
            <a class="button" href="/cuadrantes/importar">{t!("Importar cuadrantes")}</a>
            <a class="primary" href="/mapa?dibujar=si">{t!("Dibujar cuadrante")}</a>
        }
    });
    view! {
        <header class="title">
            <h1>{t!("Cuadrantes")}</h1>
            <div class="actions"><CenterChoice />{actions}</div>
        </header>
        <div class="finders"><Search filter=search label=t!("Buscar cuadrante") placeholder=t!("Buscar por nombre") /></div>
        {territory
            .show(move |territory| {
                let contents = Contents::of(&territory);
                let list = move || {
                    let wanted = search.get().trim().to_uppercase();
                    let center = work.center();
                    let quadrants = territory.areas.iter().filter(|area| {
                        area.kind == Kind::Quadrant && Some(area.center_id) == center && area.code.contains(&wanted)
                    });
                    let found: Vec<_> = quadrants.collect();
                    let total = found.len();
                    if total == 0 {
                        return if wanted.is_empty() {
                            view! { <Nothing text=t!("Todavía no hay cuadrantes en este centro.") /> }.into_any()
                        } else {
                            view! { <Nothing text=t!("Ningún cuadrante coincide.") /> }.into_any()
                        };
                    }
                    let rows: Vec<_> = found.into_iter().take(SHOWN).map(|area| row(&contents, area, open)).collect();
                    view! { <ul class="rows">{rows}</ul><Cut total /> }.into_any()
                };
                view! { <div>{list}</div> }
            })}
        {move || {
            open.get()
                .map(|id| {
                    let done = Callback::new(move |()| territory.reload());
                    view! { <Record id saved done close=Callback::new(move |()| open.set(None)) /> }
                })
        }}
    }
}

/// How many blocks, sampling points and release points in use each area has.
struct Contents(HashMap<Uuid, [usize; 3]>);

impl Contents {
    fn of(territory: &Territory) -> Self {
        let mut all = HashMap::<Uuid, [usize; 3]>::new();
        let quadrants: HashMap<Uuid, Uuid> =
            territory.areas.iter().filter_map(|area| Some((area.id, area.quadrant_id?))).collect();
        for area in territory.areas.iter().filter(|area| area.is_active) {
            if let Some(quadrant) = area.quadrant_id {
                all.entry(quadrant).or_default()[0] += 1;
            }
        }
        for spot in territory.spots.iter().filter(|spot| spot.is_active) {
            let Some(area) = spot.area_id else { continue };
            let place = if spot.kind == Kind::Sampling { 1 } else { 2 };
            // What a block has, its quadrant has too.
            for area in [Some(area), quadrants.get(&area).copied()].into_iter().flatten() {
                all.entry(area).or_default()[place] += 1;
            }
        }
        Self(all)
    }

    fn text(&self, area: &Area) -> String {
        let [blocks, sampling, release] = self.0.get(&area.id).copied().unwrap_or_default();
        let sampling = count(sampling, t!("punto de muestreo"), t!("puntos de muestreo"));
        if area.kind != Kind::Quadrant {
            return sampling;
        }
        let blocks = count(blocks, t!("manzana"), t!("manzanas"));
        [blocks, sampling, count(release, t!("de liberación"), t!("de liberación"))].join(" · ")
    }
}

fn row(contents: &Contents, area: &Area, open: RwSignal<Option<Uuid>>) -> impl IntoView + use<> {
    let id = area.id;
    view! {
        <li>
            <button class="row" on:click=move |_| open.set(Some(id))>
                <span>
                    <strong class="code">{area.code.clone()}</strong>
                    <br />
                    <span class="soft">{contents.text(area)}</span>
                </span>
                <span class="end">
                    {(!area.is_active).then(|| view! { <span class="badge">{t!("Retirado")}</span> })}
                    <span>{surface(area.shape.size().area_m2)}</span>
                </span>
            </button>
        </li>
    }
}

fn event_text(event: SpotEvent) -> &'static str {
    match event {
        SpotEvent::Created => t!("se agregó"),
        SpotEvent::Moved => t!("se movió"),
        SpotEvent::Kept => t!("se dejó fuera de la nueva forma"),
        SpotEvent::Retired => t!("se retiró"),
        SpotEvent::Restored => t!("se reactivó"),
    }
}

/// Anything saved: what it has, what happened to it, and how to retire it.
#[component]
pub fn Record(id: Uuid, saved: Memo<Territory>, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let shown = RwSignal::new(id);
    let state = work().state;
    let history: Remote<AreaHistory> = remote(state, move || {
        let id = shown.get();
        saved.with(|saved| saved.area(id).is_some()).then(|| format!("/api/areas/{id}/history"))
    });
    let done = Callback::new(move |()| {
        done.run(());
        history.reload();
    });
    move || {
        let id = shown.get();
        saved.with(|saved| {
            if let Some(spot) = saved.spot(id) {
                let title = if spot.kind == Kind::Sampling { t!("Punto de muestreo") } else { t!("Punto de liberación") };
                let (title, is_active) = (format!("{title} {}", spot.code), spot.is_active);
                return view! {
                    <Panel title close>
                        <Change id path="spots" is_active inside=String::new() done close />
                    </Panel>
                }
                .into_any();
            }
            let Some(area) = saved.area(id) else { return ().into_any() };
            let is_quadrant = area.kind == Kind::Quadrant;
            let quadrant = area.quadrant_id.and_then(|id| saved.area(id));
            let back = quadrant.map(|quadrant| {
                let id = quadrant.id;
                let text = t!("Cuadrante {}", quadrant.code);
                view! { <button class="button" on:click=move |_| shown.set(id)>{text}</button> }
            });
            let blocks = saved
                .areas
                .iter()
                .filter(|block| block.quadrant_id == Some(id))
                .map(|block| {
                    let id = block.id;
                    view! {
                        <li>
                            <button class="row" on:click=move |_| shown.set(id)>
                                <span class="code">{block.code.clone()}</span>
                                <span class="end">
                                    {(!block.is_active).then(|| view! { <span class="badge">{t!("Retirada")}</span> })}
                                    <span>{surface(block.shape.size().area_m2)}</span>
                                </span>
                            </button>
                        </li>
                    }
                })
                .collect::<Vec<_>>();
            let map = quadrant.unwrap_or(area);
            let link = map.is_active.then(|| {
                let href = format!("/mapa?cuadrante={}", map.code);
                view! { <a class="button" href=href on:click=move |_| close.run(())>{t!("Ver en el mapa")}</a> }
            });
            let kind = if is_quadrant { t!("Cuadrante") } else { t!("Manzana") };
            let inside = Contents::of(saved).text(area);
            let (title, size) = (format!("{kind} {}", area.code), surface(area.shape.size().area_m2));
            let is_active = area.is_active;
            view! {
                <Panel title close>
                    <div class="stack">
                        <p>{size} " · " {inside.clone()}</p>
                        <div class="offers">{link}{back}</div>
                        {(!blocks.is_empty()).then(|| view! { <h3>{t!("Manzanas")}</h3><ul class="rows">{blocks}</ul> })}
                        <h3>{t!("Historial")}</h3>
                        {history.show(|history| view! { <Past history /> })}
                        <Change id path="areas" is_active inside done close />
                    </div>
                </Panel>
            }
            .into_any()
        })
    }
}

/// Newest first, shapes and points together.
#[component]
fn Past(history: AreaHistory) -> impl IntoView {
    let mut past = vec![];
    for (i, version) in history.versions.iter().enumerate() {
        let previous = history.versions.get(i + 1);
        let what = match previous {
            None => t!("Se creó"),
            Some(previous) if previous.is_active && !version.is_active => t!("Se retiró"),
            Some(previous) if !previous.is_active && version.is_active => t!("Se reactivó"),
            Some(_) => t!("Cambió su forma"),
        };
        let size = surface(version.shape.size().area_m2);
        past.push((version.at, format!("{what} · {size}"), version.reason.clone(), version.person_name.clone()));
    }
    for change in history.changes {
        let what = format!("{} {}", change.code, event_text(change.event));
        past.push((change.at, what, change.reason, change.person_name));
    }
    past.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    let rows = past
        .into_iter()
        .map(|(at, what, reason, person)| {
            view! {
                <li>
                    <strong>{what}</strong>
                    {reason.map(|reason| view! { <span>{reason}</span> })}
                    <span class="soft">{person} " · " {dates::moment(at)}</span>
                </li>
            }
        })
        .collect_view();
    view! { <ol class="past">{rows}</ol> }
}

/// Retires something or brings it back, always with a reason.
#[component]
fn Change(
    id: Uuid,
    path: &'static str,
    is_active: bool,
    inside: String,
    done: Callback<()>,
    close: Callback<()>,
) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let reason = RwSignal::new(String::new());
    let submit = move || {
        let change = StateChange { is_active: !is_active, reason: reason.get_untracked() };
        let request = async move { api::put::<()>(&format!("/api/{path}/{id}/state"), &change).await };
        sending.run(request, move |()| {
            close.run(());
            done.run(());
            tell(if is_active { t!("Se retiró") } else { t!("Se reactivó") });
        });
    };
    let (title, action, note) = match (is_active, inside.is_empty()) {
        (true, true) => {
            (t!("Retirar"), t!("Retirar"), t!("Ya no se podrá usar. Lo registrado se conserva.").to_owned())
        }
        (true, false) => (
            t!("Retirar"),
            t!("Retirar"),
            t!("También se retira lo que tiene dentro: {inside}. Lo registrado se conserva."),
        ),
        (false, _) => (t!("Reactivar"), t!("Reactivar"), t!("Vuelve a usarse como estaba.").to_owned()),
    };
    work.is_admin().then(|| {
        view! {
            <details class="change" open=path == "spots">
                <summary>{title}</summary>
                <p>{note}</p>
                <Form sending action submit>
                    <div class="field">
                        <label for="state-reason">{t!("Motivo")}</label>
                        <textarea id="state-reason" rows=2 required maxlength=1000 bind:value=reason></textarea>
                    </div>
                </Form>
            </details>
        }
    })
}

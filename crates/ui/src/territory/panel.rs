//! What is being changed, beside the map.

use crate::measures::number;
use aedes_domain::{
    shapes::Shape,
    territory::{Decision, Issue, Item, Kind, Outside, Place},
};
use leptos::prelude::*;
use uuid::Uuid;

use super::{
    Editor, Tool, draft, editor, order,
    quadrants::Record,
    toolbar::{LOCATE, REMOVE, UNDO, kind_icon},
};
use crate::parts::Icon;

/// `850 m²`, `12.24 ha`
pub fn surface(m2: f64) -> String {
    if m2 < 10_000.0 {
        // An area of the ground is never negative nor that large.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let whole = m2.round() as usize;
        return format!("{} m²", number(whole));
    }
    format!("{} ha", (m2 / 100.0).round() / 100.0)
}

/// What is wrong with something drawn, and how to fix it.
fn explain(issue: &Issue, kind: Kind) -> String {
    let other = issue.other.as_deref().unwrap_or_default();
    match issue.code.as_str() {
        "invalid_code_format" => "Escribe un nombre con letras, números y guiones, de hasta 20.".to_owned(),
        "code_taken" => "Ya existe otro con ese nombre. Usa uno distinto.".to_owned(),
        "center_required" => "Elige el centro.".to_owned(),
        "crossing_lines" => "Las líneas se cruzan. Mueve una esquina.".to_owned(),
        "invalid_shape" | "too_many_corners" => "La forma no es válida. Dibújala otra vez.".to_owned(),
        "outside_block" => "El punto debe quedar dentro de una manzana. Muévelo a otro lugar.".to_owned(),
        "outside_quadrant" if kind == Kind::Block => {
            "La manzana debe quedar dentro de un cuadrante. Muévela o dibújala otra vez.".to_owned()
        }
        "outside_quadrant" => "El punto debe quedar dentro de un cuadrante. Muévelo a otro lugar.".to_owned(),
        "outside_its_quadrant" => format!("La manzana se sale del cuadrante {other}."),
        "block_left_out" => format!("La manzana {other} queda fuera. Corrígela también o agranda el cuadrante."),
        "other_center" => "El punto no puede pasar a otro centro. Déjalo en un cuadrante del suyo.".to_owned(),
        "changed_meanwhile" => "Alguien más lo cambió. Deshaz tu cambio para ver cómo quedó.".to_owned(),
        "overlap" => format!("Se encima con el cuadrante {other}."),
        "too_close" => format!("Está muy cerca de {other}. Lo recomendable son 50 m o más."),
        _ => "Revisa este elemento.".to_owned(),
    }
}

#[component]
pub fn Side() -> impl IntoView {
    let editor = editor();
    let is_admin = editor.work.is_admin();
    view! {
        <aside class="side" aria-label="Cambios">
            <Pick />
            {is_admin.then(|| view! { <Pending /> })}
            <Selected />
            <Legend />
        </aside>
    }
}

#[component]
fn Pick() -> impl IntoView {
    let editor = editor();
    let choose = move |event: web_sys::Event| {
        if let Ok(id) = event_target_value(&event).parse() {
            editor.load(id);
            request_animation_frame(move || {
                order("fit", Some(id));
            });
        }
    };
    let options = move || {
        editor.saved.with(|saved| {
            let quadrants = saved.areas.iter().filter(|area| area.kind == Kind::Quadrant && area.is_active);
            quadrants
                .map(|area| {
                    let id = area.id;
                    let is_chosen = move || editor.selected.get() == Some(id);
                    view! { <option value=id.to_string() selected=is_chosen>{area.code.clone()}</option> }
                })
                .collect_view()
        })
    };
    let label = if editor.work.is_admin() { "Cuadrante a corregir" } else { "Cuadrante" };
    view! {
        <div class="card field">
            <label for="pick">{label}</label>
            <select id="pick" on:change=choose>
                <option value="" disabled selected>"Elige un cuadrante"</option>
                {options}
            </select>
        </div>
    }
}

#[component]
fn Pending() -> impl IntoView {
    let editor = editor();
    let drafting = editor.drafting;
    let ids = move || drafting.draft.with(|draft| draft.items.iter().map(|item| item.id).collect::<Vec<_>>());
    let total = move || drafting.draft.with(|draft| draft.items.len());
    let has_changes = move || total() != 0;
    let blocked = move || drafting.draft.with(|draft| drafting.plan.with(|plan| plan.blocked(draft)));
    let fix = move || match blocked() {
        Some("undecided_points") => "Decide qué pasa con los puntos que quedan fuera.",
        Some("invalid_reason") => "Escribe el motivo del cambio.",
        Some(_) => "Revisa los elementos marcados para poder guardar.",
        None => "",
    };
    let is_busy = editor.sending.busy;
    view! {
        <section class="card pending" aria-labelledby="pending-title">
            <header>
                <h2 id="pending-title">"Cambios sin guardar"</h2>
                <Show when=has_changes>
                    <span class="total-changes">{total}</span>
                </Show>
            </header>
            <Show
                when=has_changes
                fallback=|| {
                    view! {
                        <p class="soft">
                            "Todavía no hay cambios. Dibuja un cuadrante o coloca un punto en el mapa; lo que hagas se queda aquí hasta que lo guardes."
                        </p>
                    }
                }
            >
                <ul class="drawn" inert=move || is_busy.get()>
                    <For each=ids key=|id| *id let:id>
                        <Row id />
                    </For>
                </ul>
                <LeftOut />
                <p class="message" role="alert">
                    {move || if fix().is_empty() { editor.sending.message.get() } else { fix() }}
                </p>
                <button
                    class="primary"
                    disabled=move || is_busy.get() || blocked().is_some()
                    on:click=move |_| editor.save()
                >
                    {move || if is_busy.get() { "Guardando…" } else { "Guardar cambios" }}
                </button>
                <button class="quiet" disabled=is_busy on:click=move |_| editor.discard()>"Descartar todo"</button>
            </Show>
        </section>
    }
}

fn row_title(item: &Item) -> String {
    match (item.kind, item.before.is_none()) {
        (Kind::Quadrant, true) => "Cuadrante nuevo".to_owned(),
        (Kind::Block, true) => "Manzana nueva".to_owned(),
        (Kind::Sampling, true) => "Punto de muestreo nuevo".to_owned(),
        (Kind::Release, true) => "Punto de liberación nuevo".to_owned(),
        (Kind::Quadrant, false) => format!("Forma cambiada: {}", item.code),
        (Kind::Block, false) => format!("Forma cambiada de la manzana: {}", item.code),
        (_, false) => format!("Punto movido: {}", item.code),
    }
}

/// Where something ends up, or its size.
fn row_place(editor: Editor, id: Uuid) -> Option<String> {
    editor.drafting.plan.with(|plan| {
        if let Some(planned) = plan.areas.iter().find(|planned| planned.area.id == id) {
            return Some(format!("Área: {}", surface(planned.area.shape.size().area_m2)));
        }
        let area = plan.spots.iter().find(|planned| planned.spot.id == id)?.spot.area_id?;
        let planned = plan.areas.iter().find(|planned| planned.area.id == area);
        editor.saved.with(|saved| {
            let area = planned.map(|planned| &planned.area).or_else(|| saved.area(area))?;
            let Some(quadrant) = area.quadrant_id else { return Some(format!("Cuadrante {}", area.code)) };
            let drawn = plan.areas.iter().find(|planned| planned.area.id == quadrant);
            let quadrant = drawn.map(|planned| &planned.area).or_else(|| saved.area(quadrant))?;
            // Not drawn by anyone, so it is worth saying.
            let is_added = editor.drafting.history.with(|history| history.item(area.id).is_none());
            let is_added = is_added && planned.is_some_and(|planned| planned.is_new);
            let note = if is_added { ", que se creará con la forma del cuadrante" } else { "" };
            Some(format!("Manzana {}{note} · Cuadrante {}", area.code, quadrant.code))
        })
    })
}

#[component]
fn Row(id: Uuid) -> impl IntoView {
    let editor = editor();
    let history = editor.drafting.history;
    let item = Memo::new(move |_| history.with(|history| history.item(id).cloned()));
    let Some(first) = item.get_untracked() else { return ().into_any() };
    let is_new = first.before.is_none();
    let kind = first.kind;
    let edit = move |change: &dyn Fn(&mut Item)| {
        history.update(|history| {
            history.amend(|items| items.iter_mut().filter(|item| item.id == id).for_each(change));
        });
    };
    let name = is_new.then(|| {
        let field = format!("name-{id}");
        let label = match kind {
            Kind::Quadrant => "Nombre del cuadrante",
            Kind::Block => "Nombre de la manzana",
            _ => "Nombre del punto",
        };
        view! {
            <div class="field">
                <label for=field.clone()>{label}</label>
                <input
                    id=field
                    class="code"
                    maxlength=20
                    autocomplete="off"
                    prop:value=move || item.get().map(|item| item.code).unwrap_or_default()
                    on:input=move |event| {
                        let value = event_target_value(&event).to_uppercase();
                        edit(&|item: &mut Item| item.code.clone_from(&value));
                    }
                />
            </div>
        }
    });
    let centers = editor.work.active_centers();
    let center = (is_new && kind == Kind::Quadrant && centers.len() > 1).then(|| {
        let field = format!("center-{id}");
        let options = centers
            .into_iter()
            .map(|center| {
                let is_chosen = move || item.with(|item| item.as_ref().and_then(|i| i.center_id) == Some(center.id));
                view! { <option value=center.id.to_string() selected=is_chosen>{center.name}</option> }
            })
            .collect_view();
        view! {
            <div class="field">
                <label for=field.clone()>"Centro"</label>
                <select
                    id=field
                    on:change=move |event| {
                        let value = event_target_value(&event).parse().ok();
                        edit(&|item: &mut Item| item.center_id = value);
                    }
                >
                    {options}
                </select>
            </div>
        }
    });
    let issue = move || editor.drafting.plan.with(|plan| plan.issue(id).map(|issue| explain(issue, kind)));
    let notices = move || {
        editor.drafting.plan.with(|plan| {
            let own = plan.notices.iter().filter(|notice| notice.item == id);
            own.map(|notice| view! { <p class="soft">{explain(notice, kind)}</p> }).collect_view()
        })
    };
    let see = move |_| {
        editor.load(id);
        order("fit", Some(id));
    };
    let (drop_text, drop_icon) = if is_new { ("Quitar", REMOVE) } else { ("Deshacer el cambio", UNDO) };
    view! {
        <li class:chosen=move || editor.selected.get() == Some(id)>
            <header>
                <Icon path=kind_icon(kind) />
                <strong>{move || item.get().map(|item| row_title(&item))}</strong>
                <button class="quiet" data-tip="Ver en el mapa" aria-label="Ver en el mapa" on:click=see>
                    <Icon path=LOCATE />
                </button>
                <button class="quiet" data-tip=drop_text aria-label=drop_text on:click=move |_| editor.drop(id)>
                    <Icon path=drop_icon />
                </button>
            </header>
            {name}
            {center}
            {move || row_place(editor, id).map(|text| view! { <p class="soft">{text}</p> })}
            {notices}
            {move || issue().map(|text| view! { <p class="problem" role="alert">{text}</p> })}
        </li>
    }
    .into_any()
}

/// Points that a new shape leaves out: each one needs an answer.
#[component]
fn LeftOut() -> impl IntoView {
    let editor = editor();
    let drafting = editor.drafting;
    let outside = Memo::new(move |_| drafting.plan.with(|plan| plan.outside.clone()));
    let row = move |spot: Outside| {
        let id = spot.id;
        let choice = move |decision: Decision, text: &'static str| {
            let is_chosen = move || drafting.decisions.with(|all| all.get(&id) == Some(&decision));
            view! {
                <label class="check">
                    <input
                        type="radio"
                        name=format!("outside-{id}")
                        prop:checked=is_chosen
                        on:change=move |_| {
                            drafting.decisions.update(|all| {
                                all.insert(id, decision);
                            });
                        }
                    />
                    <span>{text}</span>
                </label>
            }
        };
        view! {
            <fieldset>
                <legend><span class="code">{spot.code}</span>" queda fuera de " <span class="code">{spot.area}</span></legend>
                {choice(Decision::Keep, "Dejarlo donde está")}
                {choice(Decision::Retire, "Retirar el punto")}
            </fieldset>
        }
    };
    view! {
        <Show when=move || outside.with(|spots| !spots.is_empty())>
            <div class="outside">
                <p>"Decide qué pasa con cada punto, o muévelo adentro en el mapa."</p>
                <For each=move || outside.get() key=|spot| (spot.id, spot.area.clone()) let:spot>
                    {row(spot)}
                </For>
                <div class="field">
                    <label for="reason">"Motivo del cambio"</label>
                    <textarea id="reason" rows=2 maxlength=1000 bind:value=drafting.reason></textarea>
                </div>
            </div>
        </Show>
    }
}

/// What can be done with the thing chosen on the map.
#[component]
fn Selected() -> impl IntoView {
    let editor = editor();
    let is_admin = editor.work.is_admin();
    let record = RwSignal::new(None::<Uuid>);
    let chosen = Memo::new(move |_| {
        let id = editor.selected.get()?;
        let drawn = editor.drafting.history.with(|history| history.item(id).cloned());
        drawn.or_else(|| editor.saved.with(|saved| draft::saved_item(saved, id)))
    });
    // Drawn in the draft, so they are reviewed like anything else.
    let propose = move |item: &Item| {
        let Place::Area(shape) = &item.place else { return };
        let taken = blocks_of(editor, item);
        let places: Vec<(Kind, Place)> = if item.kind == Kind::Quadrant {
            shape.free(&taken).into_iter().map(|shape| (Kind::Block, Place::Area(shape))).collect()
        } else {
            shape.four_points().into_iter().map(|position| (Kind::Sampling, Place::Spot(position))).collect()
        };
        if places.is_empty() {
            return editor.tell("No queda espacio libre en este cuadrante.", false);
        }
        editor.saved.with_untracked(|saved| {
            editor.drafting.history.update(|history| {
                history.commit(|items| {
                    for (kind, place) in places {
                        let item = draft::new_item(saved, items, Uuid::now_v7(), kind, place, None);
                        items.push(item);
                    }
                });
            });
        });
    };
    view! {
        {move || {
            chosen
                .get()
                .map(|item| {
                    let is_saved = item.before.is_some();
                    let id = item.id;
                    let offer = match item.kind {
                        Kind::Quadrant => Some("Proponer manzanas"),
                        Kind::Block => Some("Proponer 4 puntos"),
                        _ => None,
                    };
                    let code = item.code.clone();
                    let offer = offer
                        .filter(|_| is_admin)
                        .map(|text| view! { <button class="button" on:click=move |_| propose(&item)>{text}</button> });
                    let open = is_saved
                        .then(|| {
                            let text = if is_admin { "Historial y retiro" } else { "Historial" };
                            view! { <button class="button" on:click=move |_| record.set(Some(id))>{text}</button> }
                        });
                    view! {
                        <section class="card">
                            <h2>"Elegido: " <span class="code">{code}</span></h2>
                            <div class="offers">{offer} {open}</div>
                        </section>
                    }
                })
        }}
        {move || {
            record
                .get()
                .map(|id| {
                    let done = Callback::new(move |()| {
                        editor.drafting.history.update(|history| {
                            history.amend(|items| items.retain(|item| item.id != id));
                        });
                        editor.selected.set(None);
                        editor.remote.reload();
                    });
                    let close = Callback::new(move |()| record.set(None));
                    view! { <Record id saved=editor.saved done close /> }
                })
        }}
    }
}

/// The blocks inside a quadrant, saved and drawn.
fn blocks_of(editor: Editor, quadrant: &Item) -> Vec<Shape> {
    editor.saved.with_untracked(|saved| {
        editor.drafting.history.with_untracked(|history| {
            let drawn = history.items.iter().filter(|item| item.kind == Kind::Block);
            let drawn = drawn.filter_map(|item| match &item.place {
                Place::Area(shape) => Some(shape.clone()),
                Place::Spot(_) => None,
            });
            let still = saved.areas.iter().filter(|area| {
                area.is_active && area.quadrant_id == Some(quadrant.id) && history.item(area.id).is_none()
            });
            still.map(|area| area.shape.clone()).chain(drawn).collect()
        })
    })
}

#[component]
fn Legend() -> impl IntoView {
    let editor = editor();
    let centers = move || {
        let centers = editor.work.active_centers();
        let rows = centers.into_iter().enumerate().map(|(i, center)| {
            let look = if i == 0 { "line first" } else { "line second" };
            view! { <li><i class=look></i>"Cuadrante de " {center.name}</li> }
        });
        rows.collect_view()
    };
    let is_measuring = move || editor.tool.get() == Tool::Measure;
    view! {
        <section class="card" aria-labelledby="legend-title">
            <h2 id="legend-title">"Qué ves en el mapa"</h2>
            <ul class="looks">
                {centers}
                <li><i class="line block"></i>"Manzana"</li>
                <li><i class="spot sampling"></i>"Punto de muestreo"</li>
                <li><i class="spot release"></i>"Punto de liberación"</li>
                <Show when=is_measuring>
                    <li><i class="line ruler"></i>"Regla"</li>
                </Show>
            </ul>
        </section>
    }
}

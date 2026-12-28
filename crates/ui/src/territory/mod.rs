//! The map editor: tools above, what is being changed at the side, and one button that saves it all.

mod draft;
mod import;
mod panel;
mod quadrants;
pub mod toolbar;

use std::time::Duration;

use aedes_domain::{
    shapes::Position,
    territory::{Item, Kind, Place, SaveReport, Territory},
};
use leptos::{ev, prelude::*};
use leptos_router::hooks::use_query_map;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CustomEvent, KeyboardEvent};

use crate::{
    api,
    leave::LeaveGuard,
    parts::{Remote, Sending, Work, count, remote, work},
};
use draft::{Drafting, new_item, saved_item};
use panel::Side;
use toolbar::{Shortcuts, Status, Toolbar};

pub use import::ImportQuadrants;
pub use quadrants::Quadrants;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Draw(Kind),
    Measure,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Draw(kind) => kind_name(kind),
            Self::Measure => "measure",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Select => "V",
            Self::Draw(Kind::Quadrant) => "P",
            Self::Draw(Kind::Block) => "B",
            Self::Draw(Kind::Sampling) => "M",
            Self::Draw(Kind::Release) => "R",
            Self::Measure => "L",
        }
    }

    const ALL: [Self; 6] = [
        Self::Select,
        Self::Draw(Kind::Quadrant),
        Self::Draw(Kind::Block),
        Self::Draw(Kind::Sampling),
        Self::Draw(Kind::Release),
        Self::Measure,
    ];
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Quadrant => "quadrant",
        Kind::Block => "block",
        Kind::Sampling => "sampling",
        Kind::Release => "release",
    }
}

/// What the map says.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Said {
    Drawn { id: Uuid, kind: Kind, place: Place },
    Changed { id: Uuid, place: Place },
    Selected(Option<Uuid>),
    Touched(Uuid),
    Corners(usize),
}

/// What the map draws.
#[derive(Serialize, Clone, PartialEq)]
struct Thing {
    id: Uuid,
    kind: Kind,
    code: String,
    place: Place,
    dashed: bool,
    label: Position,
}

impl Thing {
    fn new(id: Uuid, kind: Kind, code: String, place: Place, dashed: bool) -> Self {
        let label = match &place {
            Place::Area(shape) => shape.middle(),
            Place::Spot(position) => *position,
        };
        Self { id, kind, code, place, dashed, label }
    }
}

fn json<T: Serialize>(things: &T) -> String {
    serde_json::to_string(things).unwrap_or_else(|_| "[]".to_owned())
}

/// Tells the map to do something once.
fn order(action: &str, argument: Option<Uuid>) -> Option<JsValue> {
    let map = document().query_selector("territory-map").ok()??;
    let action: js_sys::Function = js_sys::Reflect::get(&map, &action.into()).ok()?.dyn_into().ok()?;
    match argument {
        Some(id) => action.call1(&map, &id.to_string().into()),
        None => action.call0(&map),
    }
    .ok()
}

pub fn load() -> Remote<Territory> {
    remote(work().state, || Some("/api/territory".to_owned()))
}

#[derive(Clone, Copy)]
struct Editor {
    work: Work,
    remote: Remote<Territory>,
    saved: Memo<Territory>,
    drafting: Drafting,
    tool: RwSignal<Tool>,
    selected: RwSignal<Option<Uuid>>,
    corners: RwSignal<usize>,
    sending: Sending,
    /// A short answer to what was just done, and whether it can be undone.
    told: RwSignal<Option<(String, bool)>>,
    help: RwSignal<bool>,
}

fn editor() -> Editor {
    expect_context()
}

impl Editor {
    fn can_use(self, tool: Tool) -> bool {
        self.work.is_admin() || !matches!(tool, Tool::Draw(_))
    }

    fn tell(self, text: impl Into<String>, undo: bool) {
        self.told.set(Some((text.into(), undo)));
        let shown = self.told;
        set_timeout(
            move || {
                shown.try_set(None);
            },
            Duration::from_secs(8),
        );
    }

    fn heard(self, said: Said) {
        let history = self.drafting.history;
        match said {
            Said::Drawn { id, kind, place } => {
                let center = self.work.active_centers().first().map(|center| center.id);
                let item = self.saved.with_untracked(|saved| {
                    history.with_untracked(|now| new_item(saved, &now.items, id, kind, place, center))
                });
                history.update(|history| history.commit(|items| items.push(item)));
                if kind.is_area() {
                    // Stays selected, so its corners can be adjusted right away.
                    self.selected.set(Some(id));
                    self.tool.set(Tool::Select);
                }
            }
            Said::Changed { id, place } => {
                let is_same = |item: &Item| item.id == id && item.place == place;
                if history.with_untracked(|history| history.items.iter().any(is_same)) {
                    return;
                }
                history.update(|history| {
                    history.commit(|items| {
                        if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                            item.place = place;
                        }
                    });
                });
            }
            Said::Selected(id) => self.selected.set(id),
            Said::Touched(id) => self.load(id),
            Said::Corners(count) => self.corners.set(count),
        }
    }

    /// Selects something saved, ready to be changed.
    fn load(self, id: Uuid) {
        self.tool.set(Tool::Select);
        let history = self.drafting.history;
        if self.work.is_admin() && history.with_untracked(|history| history.item(id).is_none()) {
            let Some(item) = self.saved.with_untracked(|saved| saved_item(saved, id)) else { return };
            // Only what changed, or is being looked at, stays in the draft.
            let changed: Vec<Uuid> =
                self.drafting.draft.with_untracked(|draft| draft.items.iter().map(|item| item.id).collect());
            history.update(|history| {
                history.amend(|items| {
                    items.retain(|item| changed.contains(&item.id));
                    items.push(item);
                });
            });
        }
        self.selected.set(Some(id));
    }

    fn back(self) {
        if self.corners.get_untracked() > 0 {
            order("back", None);
        } else {
            self.drafting.history.update(History::undo);
        }
    }

    fn forward(self) {
        if self.corners.get_untracked() > 0 {
            order("forward", None);
        } else {
            self.drafting.history.update(History::redo);
        }
    }

    /// Takes something new off the map, or puts something saved back as it was.
    fn drop(self, id: Uuid) {
        let is_new = self.drafting.history.with_untracked(|h| h.item(id).is_some_and(|item| item.before.is_none()));
        self.drafting.history.update(|history| history.commit(|items| items.retain(|item| item.id != id)));
        if self.selected.get_untracked() == Some(id) {
            self.selected.set(None);
        }
        self.tell(if is_new { "Se quitó del mapa." } else { "Quedó como estaba guardado." }, true);
    }

    fn drop_selected(self) {
        let Some(id) = self.selected.get_untracked() else { return };
        let is_new = self.drafting.history.with_untracked(|h| h.item(id).is_some_and(|item| item.before.is_none()));
        if is_new {
            self.drop(id);
        } else {
            self.tell("Lo guardado no se borra: se retira con un motivo.", false);
        }
    }

    fn discard(self) {
        self.selected.set(None);
        self.drafting.history.update(|history| history.commit(Vec::clear));
        self.tell("Se descartaron los cambios.", true);
    }

    fn save(self) {
        let draft = self.drafting.draft.get_untracked();
        if draft.items.is_empty() || self.drafting.plan.with_untracked(|plan| plan.blocked(&draft)).is_some() {
            return;
        }
        let total = draft.items.len();
        let request = async move { api::post::<SaveReport>("/api/territory/save", &draft).await };
        self.sending.run(request, move |report| {
            self.remote.reload();
            if report.saved {
                self.tool.set(Tool::Select);
                self.selected.set(None);
                self.drafting.clear();
                self.tell(count(total, "cambio guardado.", "cambios guardados."), false);
            } else {
                // The new data explains the problem in each row.
                self.sending.message.set("El mapa cambió mientras dibujabas. Revisa lo que está marcado.");
            }
        });
    }

    fn key(self, event: &KeyboardEvent) {
        let key = event.key().to_lowercase();
        let has_control = event.ctrl_key() || event.meta_key();
        if has_control && key == "s" {
            event.prevent_default();
            self.save();
            return;
        }
        let target: Option<web_sys::Element> = event.target().and_then(|target| target.dyn_into().ok());
        let own_keys = "input, textarea, select, dialog, [contenteditable]";
        if target.is_some_and(|target| target.closest(own_keys).is_ok_and(|found| found.is_some())) || event.alt_key() {
            return;
        }
        let is_view = !has_control && ["l", "f", "?"].contains(&key.as_str());
        if self.sending.busy.get_untracked() && !is_view {
            return;
        }
        if has_control {
            match key.as_str() {
                "z" if !event.shift_key() => self.back(),
                "z" | "y" => self.forward(),
                _ => return,
            }
            event.prevent_default();
            return;
        }
        if let Some(tool) = Tool::ALL.into_iter().find(|tool| tool.key().eq_ignore_ascii_case(&key)) {
            if self.can_use(tool) {
                self.tool.set(tool);
            }
            return;
        }
        match key.as_str() {
            "f" => {
                order("fit", None);
            }
            "?" => self.help.set(true),
            "delete" | "backspace" => self.drop_selected(),
            "enter" => {
                order("finish", None);
            }
            "escape" => self.cancel(),
            _ => {}
        }
    }

    fn cancel(self) {
        let had_something = if self.tool.get_untracked() == Tool::Measure {
            order("cancel", None).is_some_and(|had| had.is_truthy())
        } else {
            let is_drawing = self.corners.get_untracked() > 0;
            if is_drawing {
                order("cancel", None);
            }
            is_drawing
        };
        if !had_something {
            self.tool.set(Tool::Select);
        }
    }
}

use draft::History;

#[component]
pub fn MapEditor() -> impl IntoView {
    let work = work();
    let remote = load();
    let saved = Memo::new(move |_| remote.value().unwrap_or_default());
    let editor = Editor {
        work,
        remote,
        saved,
        drafting: Drafting::new(saved),
        tool: RwSignal::new(Tool::Select),
        selected: RwSignal::new(None),
        corners: RwSignal::new(0),
        sending: Sending::new(work.state),
        told: RwSignal::new(None),
        help: RwSignal::new(false),
    };
    provide_context(editor);
    let keys = window_event_listener(ev::keydown, move |event| editor.key(&event));
    on_cleanup(move || keys.remove());

    // Links from other pages open the editor with something selected or ready to draw.
    let query = use_query_map().get_untracked();
    let wanted = StoredValue::new(query.get("cuadrante"));
    if query.get("dibujar").is_some() && work.is_admin() {
        editor.tool.set(Tool::Draw(Kind::Quadrant));
    }
    Effect::new(move |_| {
        let Some(territory) = remote.value() else { return };
        let Some(code) = wanted.try_update_value(Option::take).flatten() else { return };
        if let Some(area) = territory.areas.iter().find(|area| area.kind == Kind::Quadrant && area.code == code) {
            let id = area.id;
            editor.load(id);
            // After the map receives it.
            request_animation_frame(move || {
                order("fit", Some(id));
            });
        }
    });
    let description = if work.is_admin() {
        "Dibuja cuadrantes, coloca puntos de muestreo y de liberación, y corrige su lugar en el mapa."
    } else {
        "Mira los cuadrantes y los puntos, y mide distancias."
    };
    view! {
        <header class="title">
            <div>
                <h1>"Editor de mapa"</h1>
                <p class="soft">{description}</p>
            </div>
            <div class="actions">
                <button class="quiet" on:click=move |_| editor.help.set(true)>"¿Cómo se usa?"</button>
                <a class="button" href="/cuadrantes">"Ver lista"</a>
            </div>
        </header>
        {move || remote.problem().map(|text| view! { <p class="message" role="alert">{text}</p> })}
        <div class="editor">
            <Side />
            <section class="stage" aria-label="Mapa del editor">
                <Toolbar />
                <Status />
                <Canvas />
            </section>
        </div>
        <Told />
        <Shortcuts />
        <LeaveGuard
            dirty=Signal::derive(move || editor.drafting.is_dirty())
            note="Lo que dibujaste y no has guardado se pierde."
        />
    }
}

#[component]
fn Canvas() -> impl IntoView {
    let editor = editor();
    let first = Memo::new(move |_| editor.work.active_centers().first().map(|center| center.id));
    let saved = Memo::new(move |_| {
        editor.saved.with(|saved| {
            let areas = saved.areas.iter().filter(|area| area.is_active).map(|area| {
                let place = Place::Area(area.shape.clone());
                Thing::new(area.id, area.kind, area.code.clone(), place, Some(area.center_id) != first.get())
            });
            let spots = saved.spots.iter().filter(|spot| spot.is_active);
            let spots = spots.map(|s| Thing::new(s.id, s.kind, s.code.clone(), Place::Spot(s.position), false));
            json(&areas.chain(spots).collect::<Vec<_>>())
        })
    });
    let draft = Memo::new(move |_| {
        editor.drafting.history.with(|history| {
            let items = history.items.iter();
            let things = items.map(|item| Thing::new(item.id, item.kind, item.code.clone(), item.place.clone(), false));
            json(&things.collect::<Vec<_>>())
        })
    });
    let heard = move |event: web_sys::Event| {
        let event: CustomEvent = event.unchecked_into();
        let said = event.detail().as_string().and_then(|text| serde_json::from_str(&text).ok());
        if let Some(said) = said {
            editor.heard(said);
        }
    };
    let unavailable = RwSignal::new(false);
    view! {
        <territory-map
            inert=move || editor.sending.busy.get()
            prop:saved=move || saved.get()
            prop:draft=move || draft.get()
            prop:tool=move || editor.tool.get().name()
            prop:selected=move || editor.selected.get().map(|id| id.to_string()).unwrap_or_default()
            on:territory=heard
            on:unavailable=move |_: web_sys::Event| unavailable.set(true)
        ></territory-map>
        <Show when=move || unavailable.get()>
            <p>"Este equipo no puede mostrar el mapa. Usa la lista de cuadrantes y la de puntos."</p>
        </Show>
    }
}

/// Appears after an action and leaves on its own.
#[component]
fn Told() -> impl IntoView {
    let editor = editor();
    view! {
        <div class="told" role="status">
            {move || {
                editor
                    .told
                    .get()
                    .map(|(text, undo)| {
                        let undo = undo
                            .then(|| {
                                view! {
                                    <button
                                        class="quiet"
                                        on:click=move |_| {
                                            editor.told.set(None);
                                            editor.back();
                                        }
                                    >
                                        "Deshacer"
                                    </button>
                                }
                            });
                        view! { <p>{text} {undo}</p> }
                    })
            }}
        </div>
    }
}

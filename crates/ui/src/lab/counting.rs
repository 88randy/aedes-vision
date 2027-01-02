//! One bag: its photo, its marks and its history.

use aedes_domain::lab::{Bag, Correction, EggCount, MAX_MARKS, Mark, NewCount, Photo};
use leptos::{ev, prelude::*};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use super::{
    desk::{Desk, DeskCanvas, Loading, Look, Tool, Wish},
    help::{Guide, Keys, Settings, percent},
    marks::Steps,
    upload::AddPhoto,
};
use crate::words::t;
use crate::{
    State, api, dates,
    leave::{LeaveGuard, Way},
    measures::count,
    parts::{Ask, Check, Icon, Sending, work},
    territory::toolbar::{FIT, REDO, UNDO},
};

fn eggs(marks: usize) -> String {
    if marks == 0 { t!("sin huevos").to_owned() } else { count(marks, t!("huevo"), t!("huevos")) }
}

fn stored<T: DeserializeOwned>(key: &str) -> Option<T> {
    let text = window().local_storage().ok()??.get_item(key).ok()??;
    serde_json::from_str(&text).ok()
}

/// Answers whether the browser had room.
fn store<T: Serialize>(key: &str, value: &T) -> bool {
    let (Ok(Some(storage)), Ok(text)) = (window().local_storage(), serde_json::to_string(value)) else { return false };
    storage.set_item(key, &text).is_ok()
}

fn forget(key: &str) {
    if let Ok(Some(storage)) = window().local_storage() {
        let _ = storage.remove_item(key);
    }
}

/// Marks not saved yet, kept in this browser in case the page closes.
#[derive(Serialize, Deserialize)]
struct Draft {
    at: f64,
    marks: Vec<Mark>,
}

const DRAFT_LASTS_MS: f64 = 72.0 * 3_600_000.0;

/// The marks of a new count are not those of its correction.
fn draft_key(photo: Uuid, corrects: Option<Uuid>) -> String {
    format!("draft:{photo}:{}", corrects.map(|id| id.to_string()).unwrap_or_default())
}

fn read_draft(key: &str) -> Option<Vec<Mark>> {
    let draft: Draft = stored(key)?;
    if js_sys::Date::now() - draft.at > DRAFT_LASTS_MS {
        forget(key);
        return None;
    }
    Some(draft.marks)
}

/// The preferences of the person who is signed in.
fn preferences() -> RwSignal<Look> {
    let user = work().state.with_untracked(|state| match state {
        State::In(me) => me.id.to_string(),
        _ => String::new(),
    });
    let key = format!("counting:{user}");
    let look = RwSignal::new(stored(&key).unwrap_or_default());
    Effect::new(move |_| {
        look.with(|look| store(&key, look));
    });
    look
}

/// Seconds of work. A minute without touching anything is a pause.
fn watch_work() -> impl Fn() -> i32 + Copy + Send {
    let (total, last) = (StoredValue::new(0.0), StoredValue::new(js_sys::Date::now()));
    let touched = move || {
        let now = js_sys::Date::now();
        let passed = now - last.get_value();
        last.set_value(now);
        if (0.0..60_000.0).contains(&passed) {
            total.update_value(|total| *total += passed);
        }
    };
    let listeners = (
        window_event_listener(ev::pointermove, move |_| touched()),
        window_event_listener(ev::keydown, move |_| touched()),
        window_event_listener(ev::wheel, move |_| touched()),
    );
    on_cleanup(move || {
        listeners.0.remove();
        listeners.1.remove();
        listeners.2.remove();
    });
    move || {
        touched();
        #[allow(clippy::cast_possible_truncation)]
        let seconds = (total.get_value() / 1000.0) as i32;
        seconds
    }
}

/// Barcode readers type a whole code at once. Here that would change the bag on screen.
fn watch_scanner(found: impl Fn() + 'static) {
    let (last, typed) = (StoredValue::new(0.0), StoredValue::new(0));
    let listen =
        wasm_bindgen::closure::Closure::<dyn FnMut(ev::KeyboardEvent)>::new(move |event: ev::KeyboardEvent| {
            let is_fast = event.time_stamp() - last.get_value() < 40.0;
            last.set_value(event.time_stamp());
            if event.key().chars().count() == 1 {
                typed.set_value(if is_fast { typed.get_value() + 1 } else { 1 });
            } else if event.key() == "Enter" {
                if is_fast && typed.get_value() >= 5 {
                    event.prevent_default();
                    event.stop_propagation();
                    found();
                }
                typed.set_value(0);
            }
        });
    // Before the photo, where Enter adds a mark.
    let function = listen.as_ref().clone();
    let _ = window().add_event_listener_with_callback_and_bool("keydown", function.unchecked_ref(), true);
    let kept = StoredValue::new_local(Some(listen));
    on_cleanup(move || {
        let _ = window().remove_event_listener_with_callback_and_bool("keydown", function.unchecked_ref(), true);
        kept.try_update_value(Option::take);
    });
}

#[component]
pub fn Counting(bag: Bag, done: Callback<String>) -> impl IntoView {
    let valid = bag.counts.iter().find(|c| c.void_reason.is_none()).cloned();
    let first_photo = bag.photo.as_ref().map(|p| p.id);
    let photo = RwSignal::new(bag.photo.clone());
    let correcting = RwSignal::new(false);
    let scanned = RwSignal::new(false);
    watch_scanner(move || scanned.set(true));
    let look = preferences();
    let field = if bag.has_eggs { t!("con huevos") } else { t!("sin huevos") };
    let about = t!("Recolectada {} por {}. En campo: {field}.", dates::moment(bag.collected_at), bag.collected_by);
    let counts = bag.counts.clone();
    let history = move || {
        let is_reading = !correcting.get() && !counts.is_empty();
        is_reading.then(|| view! { <History counts=counts.clone() /> })
    };
    let visit = bag.visit_id;
    let code = bag.code.clone();
    let saw_eggs = bag.has_eggs;
    let main = move || {
        let code = code.clone();
        match (photo.get(), valid.clone()) {
            (None, _) => view! { <AddPhoto visit photo /><NotThisBag visit code done /> }.into_any(),
            (Some(taken), Some(valid)) if !correcting.get() => {
                let desk = Desk::new(taken, valid.marks, look, false);
                view! { <Stage desk code done correct=Callback::new(move |()| correcting.set(true)) /> }.into_any()
            }
            (Some(taken), corrects) => {
                // The marks of one photo mean nothing on another.
                let before = corrects.as_ref().filter(|_| Some(taken.id) == first_photo);
                let before = before.map(|c| c.marks.clone()).unwrap_or_default();
                let corrects = corrects.map(|c| c.id);
                view! { <Marking visit code photo=taken change_photo=photo before corrects saw_eggs look done /> }
                    .into_any()
            }
        }
    };
    view! {
        <header class="title count-title">
            <div>
                <h1>{t!("Contar en foto · ")} <span class="code">{bag.code.clone()}</span></h1>
                <p class="soft">{format!("{} ({}). {about}", bag.point_name, bag.point_code)}</p>
            </div>
            <Show when=move || photo.with(Option::is_none)>
                <button class="quiet" on:click=move |_| done.run(String::new())>{t!("Volver")}</button>
            </Show>
        </header>
        <Show when=move || scanned.get()>
            <p class="problem" role="alert">{t!("Guarda este conteo o vuelve antes de escanear otra bolsa.")}</p>
        </Show>
        {main}
        {history}
    }
}

/// A mistyped code receives a bag that is somewhere else.
#[component]
fn NotThisBag(visit: Uuid, code: String, done: Callback<String>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let undo = move |_| {
        let text = t!("{code} sigue como no recibida.");
        let path = format!("/api/lab/visits/{visit}/return");
        sending.run(async move { api::post::<()>(&path, &()).await }, move |()| done.run(text));
    };
    view! {
        <div>
            <button class="quiet" disabled=sending.busy on:click=undo>{t!("No es esta bolsa")}</button>
            <p class="problem" role="alert">{sending.message}</p>
        </div>
    }
}

#[component]
fn History(counts: Vec<EggCount>) -> impl IntoView {
    let rows = counts
        .into_iter()
        .map(|c| {
            let minutes = match c.active_s {
                None => String::new(),
                Some(0..60) => t!(", en menos de 1 min").to_owned(),
                Some(seconds) => t!(", en {} min", (seconds + 30) / 60),
            };
            let about = format!("{}, {}{minutes}", c.counted_by, dates::moment(c.counted_at));
            let is_void = c.void_reason.is_some();
            view! {
                <li class="row">
                    <span class="two">
                        <strong class:void=is_void>{eggs(c.marks.len())}</strong>
                        {c.void_reason.map(|reason| view! { <span>{t!("Se corrigió: {reason}")}</span> })}
                    </span>
                    <span class="end soft">{about}</span>
                </li>
            }
        })
        .collect_view();
    view! { <section class="stack"><h2>{t!("Conteos")}</h2><ul class="rows">{rows}</ul></section> }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Guide,
    Keys,
    Settings,
    Summary,
    Recover,
}

const BACK: &str = "M19 12H5M11 6l-6 6 6 6";
const SELECT: &str = "M5 3l6 17 2.5-7L20 10.5z";
const FRAME: &str = "M4 7h16v10H4z";
const POINT: &str = "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16ZM12 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2Z";
const HAND: &str = "M8 12V6a1.5 1.5 0 0 1 3 0v5M11 11V4.500a1.5 1.5 0 0 1 3 0V11M14 11V6a1.5 1.5 0 0 1 3 0v8a6 6 0 0 1-6 6h-1a5 5 0 0 1-4-2l-3-4.500a1.5 1.5 0 0 1 2.5-1.500L8 14";
const NEARER: &str = "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM15.5 15.5 20 20M7.5 10.500h6M10.5 7.500v6";
const FARTHER: &str = "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM15.5 15.5 20 20M7.5 10.500h6";
const GRID: &str = "M4 4h16v16H4zM4 12h16M12 4v16";
const SLIDERS: &str =
    "M4 8h8M18 8h2M15 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6ZM4 16h2M12 16h8M9 13a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z";
const MORE: &str =
    "M5 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2ZM12 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2ZM19 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2Z";
const DONE: &str = "M5 12.5 10 17 19 7";

/// The photo with its tools over it. Without `finish` it is only to look.
#[component]
fn Stage(
    desk: Desk,
    code: String,
    done: Callback<String>,
    #[prop(optional, into)] leave: Option<Callback<()>>,
    #[prop(optional, into)] finish: Option<Callback<()>>,
    #[prop(optional, into)] correct: Option<Callback<()>>,
    #[prop(optional, into)] other_photo: Option<Callback<()>>,
    #[prop(default = RwSignal::new(None))] open: RwSignal<Option<Open>>,
    #[prop(default = Signal::stored(""))] kept: Signal<&'static str>,
) -> impl IntoView {
    let close = Callback::new(move |()| {
        open.set(None);
        request_animation_frame(move || desk.focus());
    });
    let show = move |what| Callback::new(move |()| open.set(Some(what)));
    let wish = Callback::new(move |wish| {
        open.set(Some(match wish {
            Wish::Settings => Open::Settings,
            Wish::Help => Open::Keys,
        }));
    });
    let back = move |_| match leave {
        Some(leave) => leave.run(()),
        None => done.run(String::new()),
    };
    let tool = move |tool: Tool, path: &'static str, key: &'static str| {
        let name = format!("{} ({key})", tool.name());
        view! {
            <button
                data-tip=name.clone()
                aria-label=tool.name()
                aria-pressed=move || (desk.tool.get() == tool).to_string()
                on:click=move |_| {
                    desk.tool.set(tool);
                    desk.focus();
                }
            >
                <Icon path />
            </button>
        }
    };
    let action = move |name: &'static str, path: &'static str, run: fn(Desk)| {
        view! {
            <button
                data-tip=name
                aria-label=name
                on:click=move |_| {
                    run(desk);
                    desk.focus();
                }
            >
                <Icon path />
            </button>
        }
    };
    let tools = desk.can_change.then(|| {
        view! {
            {tool(Tool::Select, SELECT, "V")}
            {tool(Tool::Frame, FRAME, "B")}
            {tool(Tool::Point, POINT, "D")}
            {tool(Tool::Hand, HAND, "H")}
        }
    });
    let changes = desk.can_change.then(|| {
        view! {
            <button
                data-tip=t!("Deshacer (Ctrl+Z)")
                aria-label=t!("Deshacer")
                disabled=move || !desk.steps.with(Steps::can_undo)
                on:click=move |_| {
                    desk.undo();
                    desk.focus();
                }
            >
                <Icon path=UNDO />
            </button>
            <button
                data-tip=t!("Rehacer (Ctrl+Mayús+Z)")
                aria-label=t!("Rehacer")
                disabled=move || !desk.steps.with(Steps::can_redo)
                on:click=move |_| {
                    desk.redo();
                    desk.focus();
                }
            >
                <Icon path=REDO />
            </button>
        }
    });
    let main = match (finish, correct) {
        (Some(finish), _) => Some((finish, t!("Terminar"), DONE)),
        (None, Some(correct)) => Some((correct, t!("Corregir conteo"), FRAME)),
        _ => None,
    };
    let main = main.map(|(run, text, path)| {
        view! {
            <button class="primary" disabled=move || desk.loading.get() != Loading::Ready on:click=move |_| run.run(())>
                <Icon path />
                <span>{text}</span>
            </button>
        }
    });
    let total = Memo::new(move |_| desk.steps.with(|steps| steps.marks.len()));
    let status = move || {
        let chosen = desk.selected.get().and_then(|i| Some((i, desk.steps.with(|steps| steps.marks.get(i).copied())?)));
        let mark = match chosen {
            Some((i, mark)) => {
                let kind = if mark.size.is_some() { t!("Caja") } else { t!("Punto") };
                t!("Marca {} de {}: {kind}", i + 1, total.get())
            }
            None if total.get() >= MAX_MARKS => t!("Llegaste al límite de 5,000 marcas por foto.").to_owned(),
            None => t!("No hay marcas seleccionadas.").to_owned(),
        };
        if desk.can_change {
            format!("{} · {mark}", desk.tool.get().name())
        } else {
            t!("Conteo guardado. Solo lectura.").to_owned()
        }
    };
    let label = t!("Foto de {code}");
    view! {
        <section class="desk" aria-label=label>
            <DeskCanvas desk wish />
            <div class="pill" role="toolbar" aria-label=t!("Herramientas de marcado")>
                <button data-tip=t!("Volver") aria-label=t!("Volver") on:click=back><Icon path=BACK /></button>
                <hr />
                {tools}
                <output class="sum" aria-live="polite">{move || count(total.get(), t!("huevo"), t!("huevos"))}</output>
                <hr />
                {action(t!("Alejar"), FARTHER, |desk| desk.zoom(0.8))}
                <span class="percent">{move || percent(desk)}</span>
                {action(t!("Acercar"), NEARER, |desk| desk.zoom(1.25))}
                {action(t!("Ajustar foto"), FIT, Desk::fit)}
                <hr />
                <button
                    data-tip=t!("Cuadrícula (G)")
                    aria-label=t!("Cuadrícula")
                    aria-pressed=move || desk.look.get().has_grid.to_string()
                    on:click=move |_| {
                        desk.toggle_grid();
                        desk.focus();
                    }
                >
                    <Icon path=GRID />
                </button>
                {changes}
                <button data-tip=t!("Panel (S)") aria-label=t!("Panel") on:click=move |_| open.set(Some(Open::Settings))>
                    <Icon path=SLIDERS />
                </button>
                <More desk code open other_photo />
                {main}
            </div>
            <p class="note" role="status">{status}</p>
            <p class="note kept" role="status">{kept}</p>
        </section>
        {move || match open.get()? {
            Open::Guide => Some(view! { <Guide close keys=show(Open::Keys) /> }.into_any()),
            Open::Keys => Some(view! { <Keys close /> }.into_any()),
            Open::Settings => Some(view! { <Settings desk close guide=show(Open::Guide) /> }.into_any()),
            Open::Summary | Open::Recover => None,
        }}
    }
}

/// Gives the browser a file to keep.
fn download(address: &str, name: &str) {
    if let Some(link) =
        document().create_element("a").ok().and_then(|link| link.dyn_into::<web_sys::HtmlAnchorElement>().ok())
    {
        link.set_href(address);
        link.set_download(name);
        link.click();
    }
}

fn download_marks(desk: Desk, code: &str) {
    let marks = desk.steps.with_untracked(|steps| serde_json::to_string_pretty(&steps.marks).unwrap_or_default());
    let parts = js_sys::Array::of1(&marks.into());
    let kind = web_sys::BlobPropertyBag::new();
    kind.set_type("application/json");
    let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &kind) else { return };
    if let Ok(address) = web_sys::Url::create_object_url_with_blob(&blob) {
        download(&address, &format!("{code}-marcas.json"));
        let _ = web_sys::Url::revoke_object_url(&address);
    }
}

#[component]
fn More(desk: Desk, code: String, open: RwSignal<Option<Open>>, other_photo: Option<Callback<()>>) -> impl IntoView {
    let details = NodeRef::<leptos::html::Details>::new();
    let shut = move || {
        if let Some(details) = details.get_untracked() {
            details.set_open(false);
        }
    };
    let marks_name = code.clone();
    let photo_name = format!("{code}.jpg");
    let address = desk.photo.with_value(|photo| format!("/api/lab/photos/{}", photo.id));
    let left = move |event: ev::FocusEvent| {
        let to: Option<web_sys::Node> = event.related_target().and_then(|to| to.dyn_into().ok());
        if !details.get_untracked().is_some_and(|details| details.contains(to.as_ref())) {
            shut();
        }
    };
    view! {
        <details
            node_ref=details
            class="more"
            on:focusout=left
            on:click=move |event| {
                let target: web_sys::Element = event_target(&event);
                if target.closest("ul").is_ok_and(|list| list.is_some()) {
                    shut();
                }
            }
            on:keydown=move |event| {
                if event.key() == "Escape" {
                    shut();
                    desk.focus();
                }
            }
        >
            <summary title=t!("Más acciones") aria-label=t!("Más acciones")><Icon path=MORE /></summary>
            <ul>
                <li><button on:click=move |_| desk.real_size()>{t!("Tamaño real (1)")}</button></li>
                <li><button on:click=move |_| open.set(Some(Open::Keys))>{t!("Atajos (?)")}</button></li>
                <li><button on:click=move |_| open.set(Some(Open::Guide))>{t!("Consejos para contar")}</button></li>
                <li><button on:click=move |_| download_marks(desk, &marks_name)>{t!("Descargar marcas (JSON)")}</button></li>
                <li><button on:click=move |_| download(&address, &photo_name)>{t!("Descargar foto")}</button></li>
                {other_photo.map(|other| view! { <li><button on:click=move |_| other.run(())>{t!("Usar otra foto")}</button></li> })}
            </ul>
        </details>
    }
}

/// `11 marcas: 6 cajas y 5 puntos`
fn described(steps: &Steps) -> String {
    let (total, boxes) = (steps.marks.len(), steps.boxes());
    let (boxes, points) = (count(boxes, t!("caja"), t!("cajas")), count(total - boxes, t!("punto"), t!("puntos")));
    match total {
        0 => t!("No marcaste huevos").to_owned(),
        _ => t!("{}: {boxes} y {points}", count(total, t!("marca"), t!("marcas"))),
    }
}

#[component]
fn Marking(
    visit: Uuid,
    code: String,
    photo: Photo,
    change_photo: RwSignal<Option<Photo>>,
    before: Vec<Mark>,
    corrects: Option<Uuid>,
    saw_eggs: bool,
    look: RwSignal<Look>,
    done: Callback<String>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let worked = watch_work();
    let photo_id = photo.id;
    let key = StoredValue::new(draft_key(photo_id, corrects));
    let found = key.with_value(|key| read_draft(key)).filter(|marks| *marks != before);
    let open = RwSignal::new(match (&found, look.with_untracked(|look| look.knows_guide)) {
        (Some(_), _) => Some(Open::Recover),
        (None, false) => Some(Open::Guide),
        _ => None,
    });
    // Seen once, the guide stays in the menu.
    Effect::new(move |was: Option<Option<Open>>| {
        let now = open.get();
        if was == Some(Some(Open::Guide)) && now != was.flatten() {
            look.update(|look| look.knows_guide = true);
        }
        now
    });
    let desk = Desk::new(photo, before.clone(), look, true);
    let first = StoredValue::new(before);
    let is_dirty = Memo::new(move |_| desk.steps.with(|steps| first.with_value(|first| *first != steps.marks)));
    let kept = RwSignal::new("");
    Effect::new(move |started: Option<()>| {
        desk.steps.track();
        // Before an answer, the recovered marks are still the draft.
        if started.is_none() || open.get_untracked() == Some(Open::Recover) {
            return;
        }
        let marks = desk.steps.with_untracked(|steps| steps.marks.clone());
        let is_kept = key.with_value(|key| store(key, &Draft { at: js_sys::Date::now(), marks }));
        kept.set(if is_kept {
            t!("Borrador guardado en este navegador.")
        } else {
            t!("No se pudo guardar el borrador. No cierres esta página.")
        });
    });
    let found = StoredValue::new(found.unwrap_or_default());
    let recover = move |()| {
        open.set(None);
        desk.steps.set(Steps::new(found.get_value()));
        desk.focus();
    };
    let discard = move |()| {
        key.with_value(|key| forget(key));
        open.set(None);
        desk.focus();
    };
    let asked = RwSignal::new(None::<Way>);
    let is_saved = RwSignal::new(false);
    let close = Callback::new(move |()| done.run(String::new()));
    let leave =
        Callback::new(
            move |()| {
                if is_dirty.get_untracked() { asked.set(Some(Way::Close(close))) } else { close.run(()) }
            },
        );
    let changing = RwSignal::new(false);
    let reason = RwSignal::new(String::new());
    let hatched = RwSignal::new(String::new());
    let sure = RwSignal::new(false);
    let is_empty = move || desk.steps.with(|steps| steps.marks.is_empty());
    let ask_again = move || saw_eggs && is_empty();
    let title = StoredValue::new(t!("Guardar el conteo de {code}"));
    let name = StoredValue::new(code.clone());
    let save = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let marks = desk.steps.with_untracked(|steps| steps.marks.clone());
        let code = name.get_value();
        let text = match marks.len() {
            0 => t!("{code}: guardada sin huevos."),
            1 => t!("{code}: 1 huevo guardado."),
            total => t!("{code}: {} guardados.", eggs(total)),
        };
        let corrects = corrects.map(|count_id| Correction { count_id, reason: reason.get_untracked() });
        let hatched = hatched.get_untracked().trim().parse().ok();
        let body = NewCount { visit_id: visit, photo_id, marks, active_s: Some(worked()), hatched, corrects };
        sending.run(async move { api::post::<()>("/api/lab/counts", &body).await }, move |()| {
            is_saved.set(true);
            key.with_value(|key| forget(key));
            done.run(t!("{text} Escanea la siguiente."));
        });
    };
    let shut = Callback::new(move |()| {
        open.set(None);
        sending.message.set("");
        request_animation_frame(move || desk.focus());
    });
    view! {
        <Show
            when=move || !changing.get()
            fallback=move || {
                view! {
                    <AddPhoto visit photo=change_photo />
                    <div><button class="quiet" on:click=move |_| changing.set(false)>{t!("Seguir con la misma foto")}</button></div>
                }
            }
        >
            <Stage
                desk
                code=name.get_value()
                done
                leave
                finish=Callback::new(move |()| open.set(Some(Open::Summary)))
                other_photo=Callback::new(move |()| changing.set(true))
                open
                kept=Signal::from(kept)
            />
        </Show>
        <Show when=move || open.get() == Some(Open::Recover)>
            <Ask title=t!("Hay marcas sin guardar de esta bolsa") close=Callback::new(move |()| recover(()))>
                <p>{move || t!("{}. Quedaron en este navegador.", described(&Steps::new(found.get_value())))}</p>
                <div class="actions">
                    <button class="quiet" on:click=move |_| discard(())>{t!("Descartarlas")}</button>
                    <button class="primary" autofocus on:click=move |_| recover(())>{t!("Recuperar marcas")}</button>
                </div>
            </Ask>
        </Show>
        <Show when=move || open.get() == Some(Open::Summary)>
            <Ask title=title.get_value() close=shut>
                <form class="stack" on:submit=save>
                    <p>{move || t!("{}. Este será el conteo oficial de la bolsa.", desk.steps.with(described))}</p>
                    {corrects
                        .map(|_| {
                            view! {
                                <div class="field">
                                    <label for="count-reason">{t!("Motivo de la corrección")}</label>
                                    <input id="count-reason" required minlength=3 maxlength=300 bind:value=reason />
                                </div>
                            }
                        })}
                    <Show when=move || !is_empty()>
                        <details class="more">
                            <summary>{t!("¿Cuántos eclosionaron? (programas de supresión)")}</summary>
                            <div class="field">
                                <label for="count-hatched">{t!("Huevos que eclosionaron")}</label>
                                <input id="count-hatched" type="number" min=0 bind:value=hatched />
                                <p class="soft">
                                    {t!("Déjalo vacío si no se observó la eclosión: un conteo sin este dato no entra en la tasa.")}
                                </p>
                            </div>
                        </details>
                    </Show>
                    <Show when=ask_again>
                        <Check
                            label=t!("En campo vieron huevos, pero revisé la papeleta y no tiene")
                            checked=sure
                            change=Callback::new(move |on| sure.set(on))
                        />
                    </Show>
                    <p class="message" role="alert">{sending.message}</p>
                    <div class="actions">
                        <button type="button" class="quiet" on:click=move |_| shut.run(())>{t!("Seguir marcando")}</button>
                        <button class="primary" autofocus disabled=move || sending.busy.get() || (ask_again() && !sure.get())>
                            {move || if is_empty() { t!("Guardar sin huevos") } else { t!("Guardar conteo y siguiente") }}
                        </button>
                    </div>
                </form>
            </Ask>
        </Show>
        <LeaveGuard
            dirty=Signal::derive(move || is_dirty.get() && !is_saved.get())
            note=t!("El conteo no se ha guardado. Las marcas quedan como borrador en este navegador por tres días.")
            asked
        />
    }
}

//! One bag: its photo, its marks and its history.

use aedes_domain::lab::{Bag, Correction, EggCount, Mark, NewCount, Photo};
use leptos::{ev, prelude::*};
use uuid::Uuid;

use super::marks::{Loading, Marks, PhotoMarks};
use crate::{
    api, dates,
    parts::{Check, Sending, TextField, count, work},
};

fn eggs(marks: usize) -> String {
    if marks == 0 { "sin huevos".to_owned() } else { count(marks, "huevo", "huevos") }
}

/// Marks not saved yet, kept in this browser in case the page closes.
#[derive(Clone)]
struct Draft(String);

impl Draft {
    /// The marks of a new count are not those of its correction.
    fn new(photo: Uuid, corrects: Option<Uuid>) -> Self {
        Self(format!("marks:{photo}:{}", corrects.map(|id| id.to_string()).unwrap_or_default()))
    }

    fn read(&self) -> Option<Vec<Mark>> {
        let text = window().local_storage().ok()??.get_item(&self.0).ok()??;
        serde_json::from_str(&text).ok()
    }

    fn write(&self, marks: &[Mark]) {
        if let (Ok(Some(storage)), Ok(text)) = (window().local_storage(), serde_json::to_string(marks)) {
            let _ = storage.set_item(&self.0, &text);
        }
    }

    fn forget(&self) {
        if let Ok(Some(storage)) = window().local_storage() {
            let _ = storage.remove_item(&self.0);
        }
    }
}

/// Barcode readers type a whole code at once. Here that would change the bag on screen.
fn watch_scanner(found: impl Fn() + 'static) {
    let (last, typed) = (StoredValue::new(0.0), StoredValue::new(0));
    let listener = window_event_listener(ev::keydown, move |event| {
        let is_fast = event.time_stamp() - last.get_value() < 40.0;
        last.set_value(event.time_stamp());
        if event.key().chars().count() == 1 {
            typed.set_value(if is_fast { typed.get_value() + 1 } else { 1 });
        } else if event.key() == "Enter" {
            if is_fast && typed.get_value() >= 5 {
                event.prevent_default();
                found();
            }
            typed.set_value(0);
        }
    });
    on_cleanup(move || listener.remove());
}

#[component]
pub fn Counting(bag: Bag, done: Callback<String>) -> impl IntoView {
    let valid = bag.counts.iter().find(|c| c.void_reason.is_none()).cloned();
    let first_photo = bag.photo.as_ref().map(|p| p.id);
    let photo = RwSignal::new(bag.photo.clone());
    let correcting = RwSignal::new(false);
    let scanned = RwSignal::new(false);
    watch_scanner(move || scanned.set(true));
    let field = if bag.has_eggs { "con huevos" } else { "sin huevos" };
    let about = format!("Recolectada {} por {}. En campo: {field}.", dates::moment(bag.collected_at), bag.collected_by);
    let history = (!bag.counts.is_empty()).then(|| view! { <History counts=bag.counts.clone() /> });
    let visit = bag.visit_id;
    let code = bag.code.clone();
    let saw_eggs = bag.has_eggs;
    let main = move || {
        let code = code.clone();
        match (photo.get(), valid.clone()) {
            (None, _) => view! { <AddPhoto visit photo /><NotThisBag visit code done /> }.into_any(),
            (Some(photo), Some(valid)) if !correcting.get() => {
                let marks = Marks::new(valid.marks);
                view! {
                    <PhotoMarks photo marks can_change=false />
                    <div><button class="quiet" on:click=move |_| correcting.set(true)>"Corregir conteo"</button></div>
                }
                .into_any()
            }
            (Some(taken), corrects) => {
                // The marks of one photo mean nothing on another.
                let before = corrects.as_ref().filter(|_| Some(taken.id) == first_photo);
                let before = before.map(|c| c.marks.clone()).unwrap_or_default();
                let corrects = corrects.map(|c| c.id);
                view! { <Marking visit code photo=taken change_photo=photo before corrects saw_eggs done /> }.into_any()
            }
        }
    };
    view! {
        <header class="title">
            <div class="two">
                <h1 class="code">{bag.code.clone()}</h1>
                <span>{format!("{} ({})", bag.point_name, bag.point_code)}</span>
                <span class="soft">{about}</span>
            </div>
            <button class="quiet" on:click=move |_| done.run(String::new())>"Volver"</button>
        </header>
        <Show when=move || scanned.get()>
            <p class="problem" role="alert">"Guarda este conteo o vuelve antes de escanear otra bolsa."</p>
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
        let text = format!("{code} sigue como no recibida.");
        let path = format!("/api/lab/visits/{visit}/return");
        sending.run(async move { api::post::<()>(&path, &()).await }, move |()| done.run(text));
    };
    view! {
        <div>
            <button class="quiet" disabled=sending.busy on:click=undo>"No es esta bolsa"</button>
            <p class="problem" role="alert">{sending.message}</p>
        </div>
    }
}

#[component]
fn History(counts: Vec<EggCount>) -> impl IntoView {
    let rows = counts
        .into_iter()
        .map(|c| {
            let about = format!("{}, {}", c.counted_by, dates::moment(c.counted_at));
            let is_void = c.void_reason.is_some();
            view! {
                <li class="row">
                    <span class="two">
                        <strong class:void=is_void>{eggs(c.marks.len())}</strong>
                        {c.void_reason.map(|reason| view! { <span>{format!("Se corrigió: {reason}")}</span> })}
                    </span>
                    <span class="end soft">{about}</span>
                </li>
            }
        })
        .collect_view();
    view! { <section class="stack"><h2>"Conteos"</h2><ul class="rows">{rows}</ul></section> }
}

#[component]
fn AddPhoto(
    visit: Uuid,
    photo: RwSignal<Option<Photo>>,
    /// Marks that would be lost.
    #[prop(optional)]
    marks: Option<Marks>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let again = marks.is_some();
    let ask = move |event: ev::MouseEvent| {
        let lost = marks.map_or(0, |marks| marks.list.with_untracked(Vec::len));
        let question = format!("Se perderán {}. ¿Usar otra foto?", count(lost, "marca", "marcas"));
        if lost > 0 && !window().confirm_with_message(&question).unwrap_or(false) {
            event.prevent_default();
        }
    };
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let Some(file) = input.files().and_then(|files| files.get(0)) else { return };
        // The same file can be chosen again after a problem.
        input.set_value("");
        let path = format!("/api/lab/visits/{visit}/photos");
        sending.run(async move { api::upload::<Photo>(&path, file).await }, move |new| photo.set(Some(new)));
    };
    let text = move || match (sending.busy.get(), again) {
        (true, _) => "Guardando foto",
        (false, true) => "Usar otra foto",
        (false, false) => "Agregar foto de la papeleta",
    };
    view! {
        <div>
            <label class="file" class:small=again>
                <input
                    type="file"
                    accept="image/jpeg,image/png,image/webp"
                    disabled=sending.busy
                    on:click=ask
                    on:change=choose
                />
                <span>{text}</span>
            </label>
            <p class="message" role="alert">{sending.message}</p>
        </div>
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
    done: Callback<String>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let draft = Draft::new(photo.id, corrects);
    let reason = RwSignal::new(String::new());
    let loading = RwSignal::new(Loading::Waiting);
    let sure = RwSignal::new(false);
    let recovered = draft.read().filter(|marks| *marks != before);
    let was_recovered = RwSignal::new(recovered.is_some());
    let marks = Marks::new(recovered.unwrap_or_else(|| before.clone()));
    let list = marks.list;
    let keep = draft.clone();
    Effect::new(move |started: Option<()>| {
        list.track();
        if started.is_some() {
            list.with_untracked(|marks| keep.write(marks));
        }
    });
    let undo = window_event_listener(ev::keydown, move |event| {
        // In a text field it undoes the text.
        let typing = event_target::<web_sys::Element>(&event).tag_name() == "INPUT";
        if (event.ctrl_key() || event.meta_key()) && event.key() == "z" && !typing {
            event.prevent_default();
            marks.undo();
        }
    });
    on_cleanup(move || undo.remove());
    let discard = move |_| {
        marks.replace(before.clone());
        was_recovered.set(false);
    };
    let photo_id = photo.id;
    let save = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let marks = list.get_untracked();
        let text = format!("{code}: {} guardados.", eggs(marks.len()));
        let text = match marks.len() {
            0 => format!("{code}: guardada sin huevos."),
            1 => format!("{code}: 1 huevo guardado."),
            _ => text,
        };
        let corrects = corrects.map(|count_id| Correction { count_id, reason: reason.get_untracked() });
        let body = NewCount { visit_id: visit, photo_id, marks, corrects };
        let draft = draft.clone();
        sending.run(async move { api::post::<()>("/api/lab/counts", &body).await }, move |()| {
            draft.forget();
            done.run(format!("{text} Escanea la siguiente."));
        });
    };
    let is_empty = move || list.with(Vec::is_empty);
    let ask_again = move || saw_eggs && is_empty();
    view! {
        <Show when=move || was_recovered.get()>
            <p role="status">
                "Recuperamos tus marcas sin guardar. "
                <button class="quiet" on:click=discard.clone()>"Descartarlas"</button>
            </p>
        </Show>
        <PhotoMarks photo marks can_change=true loading />
        <form class="stack" on:submit=save>
            {corrects.map(|_| view! { <TextField label="Motivo de la corrección" value=reason /> })}
            <Show when=ask_again>
                <Check
                    label="En campo vieron huevos, pero revisé la papeleta y no tiene"
                    checked=sure
                    change=Callback::new(move |on| sure.set(on))
                />
            </Show>
            <p class="message" role="alert">{sending.message}</p>
            <div class="total">
                <output aria-live="polite">
                    <strong>{move || list.with(Vec::len)}</strong>
                    {move || if list.with(Vec::len) == 1 { " huevo" } else { " huevos" }}
                </output>
                <button type="button" class="quiet" disabled=move || !marks.can_undo() on:click=move |_| marks.undo()>
                    "Deshacer"
                </button>
                <button
                    class="primary"
                    disabled=move || sending.busy.get() || loading.get() != Loading::Ready || (ask_again() && !sure.get())
                >
                    {move || if is_empty() { "Guardar sin huevos" } else { "Guardar conteo" }}
                </button>
            </div>
        </form>
        <AddPhoto visit photo=change_photo marks />
    }
}

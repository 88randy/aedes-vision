//! One bag: its photo, its marks and its history.

use aedes_domain::lab::{Bag, Correction, EggCount, Mark, NewCount, Photo};
use leptos::{ev, prelude::*};
use uuid::Uuid;

use super::marks::{Marks, PhotoMarks};
use crate::{
    api, dates,
    parts::{Sending, TextField, count, work},
};

fn eggs(marks: usize) -> String {
    if marks == 0 { "sin huevos".to_owned() } else { count(marks, "huevo", "huevos") }
}

/// Marks not saved yet, kept in this browser in case the page closes.
#[derive(Clone, Copy)]
struct Draft(Uuid);

impl Draft {
    fn key(self) -> String {
        format!("marks:{}", self.0)
    }

    fn read(self) -> Option<Vec<Mark>> {
        let text = window().local_storage().ok()??.get_item(&self.key()).ok()??;
        serde_json::from_str(&text).ok()
    }

    fn write(self, marks: &[Mark]) {
        if let (Ok(Some(storage)), Ok(text)) = (window().local_storage(), serde_json::to_string(marks)) {
            let _ = storage.set_item(&self.key(), &text);
        }
    }

    fn forget(self) {
        if let Ok(Some(storage)) = window().local_storage() {
            let _ = storage.remove_item(&self.key());
        }
    }
}

#[component]
pub fn Counting(bag: Bag, done: Callback<String>) -> impl IntoView {
    let valid = bag.counts.iter().find(|c| c.void_reason.is_none()).cloned();
    let photo = RwSignal::new(bag.photo.clone());
    let correcting = RwSignal::new(false);
    let field = if bag.has_eggs { "con huevos" } else { "sin huevos" };
    let about = format!("Recolectada {} por {}. En campo: {field}.", dates::moment(bag.collected_at), bag.collected_by);
    let history = (!bag.counts.is_empty()).then(|| view! { <History counts=bag.counts.clone() /> });
    let visit = bag.visit_id;
    let code = bag.code.clone();
    let main = move || {
        let code = code.clone();
        match (photo.get(), valid.clone()) {
            (None, _) => view! { <AddPhoto visit photo /> }.into_any(),
            (Some(photo), Some(valid)) if !correcting.get() => {
                let marks = Marks { list: RwSignal::new(valid.marks), changed: Callback::new(|()| {}) };
                view! {
                    <PhotoMarks photo marks can_change=false />
                    <div><button class="quiet" on:click=move |_| correcting.set(true)>"Corregir conteo"</button></div>
                }
                .into_any()
            }
            (Some(taken), corrects) => view! {
                <Marking visit code photo=taken corrects done />
                {(!correcting.get()).then(|| view! { <AddPhoto visit photo again=true /> })}
            }
            .into_any(),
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
        {main}
        {history}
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
fn AddPhoto(visit: Uuid, photo: RwSignal<Option<Photo>>, #[prop(optional)] again: bool) -> impl IntoView {
    let sending = Sending::new(work().state);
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
    corrects: Option<EggCount>,
    done: Callback<String>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let draft = Draft(photo.id);
    let reason = RwSignal::new(String::new());
    let before = corrects.as_ref().map(|c| c.marks.clone()).unwrap_or_default();
    let list = RwSignal::new(draft.read().unwrap_or(before));
    let marks = Marks { list, changed: Callback::new(move |()| list.with_untracked(|marks| draft.write(marks))) };
    let undo = window_event_listener(ev::keydown, move |event| {
        // In a text field it undoes the text.
        let typing = event_target::<web_sys::Element>(&event).tag_name() == "INPUT";
        if (event.ctrl_key() || event.meta_key()) && event.key() == "z" && !typing {
            event.prevent_default();
            marks.undo();
        }
    });
    on_cleanup(move || undo.remove());
    let photo_id = photo.id;
    let count_id = corrects.map(|c| c.id);
    let save = move |event: ev::SubmitEvent| {
        event.prevent_default();
        let marks = list.get_untracked();
        let text = format!("{code}: {} guardados.", eggs(marks.len()));
        let text = if marks.is_empty() { format!("{code}: guardada sin huevos.") } else { text };
        let corrects = count_id.map(|count_id| Correction { count_id, reason: reason.get_untracked() });
        let body = NewCount { visit_id: visit, photo_id, marks, corrects };
        sending.run(async move { api::post::<()>("/api/lab/counts", &body).await }, move |()| {
            draft.forget();
            done.run(format!("{text} Escanea la siguiente."));
        });
    };
    view! {
        <PhotoMarks photo marks can_change=true />
        <form class="stack" on:submit=save>
            {count_id.map(|_| view! { <TextField label="Motivo de la corrección" value=reason /> })}
            <p class="message" role="alert">{sending.message}</p>
            <div class="total">
                <output aria-live="polite">
                    <strong>{move || list.with(Vec::len)}</strong>
                    {move || if list.with(Vec::len) == 1 { " huevo" } else { " huevos" }}
                </output>
                <button type="button" class="quiet" disabled=move || list.with(Vec::is_empty) on:click=move |_| marks.undo()>
                    "Quitar la última marca"
                </button>
                <button class="primary" disabled=sending.busy>
                    {move || if list.with(Vec::is_empty) { "Guardar sin huevos" } else { "Guardar conteo" }}
                </button>
            </div>
        </form>
    }
}

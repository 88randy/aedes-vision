//! The photo of the paddle: dropped, chosen or taken.

use aedes_domain::lab::{MAX_PHOTO_BYTES, Photo};
use leptos::{ev, prelude::*};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::words::t;
use crate::{
    api,
    parts::{Icon, Sending, work},
};

const FORMATS: &str = "image/jpeg,image/png,image/webp";

#[component]
pub fn AddPhoto(visit: Uuid, photo: RwSignal<Option<Photo>>) -> impl IntoView {
    let sending = Sending::new(work().state);
    // Kept to try again without choosing it again.
    let last = StoredValue::new_local(None::<web_sys::File>);
    let can_retry = RwSignal::new(false);
    let is_over = RwSignal::new(false);
    let send = move |file: web_sys::File| {
        last.set_value(Some(file.clone()));
        can_retry.set(true);
        let path = format!("/api/lab/visits/{visit}/photos");
        sending.run(async move { api::upload::<Photo>(&path, file).await }, move |new| photo.set(Some(new)));
    };
    let check = move |file: Option<web_sys::File>| {
        can_retry.set(false);
        let Some(file) = file else {
            return sending.message.set(t!("Suelta un archivo de tu computadora, no una imagen de otra página."));
        };
        if !FORMATS.split(',').any(|format| format == file.type_()) {
            return sending.message.set(t!("Elige una foto JPG, PNG o WebP."));
        }
        if file.size() > MAX_PHOTO_BYTES as f64 {
            return sending.message.set(t!("La foto pesa más de 25 MB. Redúcela y elígela otra vez."));
        }
        send(file);
    };
    let choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let Some(file) = input.files().and_then(|files| files.get(0)) else { return };
        // The same file can be chosen again after a problem.
        input.set_value("");
        check(Some(file));
    };
    // The whole page receives it, so nobody has to aim.
    let over = window_event_listener(ev::dragover, move |event| {
        event.prevent_default();
        is_over.set(true);
    });
    let leave = window_event_listener(ev::dragleave, move |event| {
        // Only when it leaves the window.
        if event.related_target().is_none() {
            is_over.set(false);
        }
    });
    let drop = window_event_listener(ev::drop, move |event| {
        event.prevent_default();
        is_over.set(false);
        if !sending.busy.get_untracked() {
            let files = event.unchecked_ref::<web_sys::DragEvent>().data_transfer().and_then(|data| data.files());
            check(files.and_then(|files| files.get(0)));
        }
    });
    on_cleanup(move || {
        over.remove();
        leave.remove();
        drop.remove();
    });
    let retry = move |_| {
        if let Some(file) = last.get_value() {
            send(file);
        }
    };
    let is_busy = sending.busy;
    view! {
        <div class="drop" class:over=move || is_over.get()>
            <Icon path="M4 7h3l2-3h6l2 3h3v12H4zM12 9.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7Z" />
            <strong>
                {move || match (is_busy.get(), is_over.get()) {
                    (true, _) => t!("Subiendo foto…"),
                    (_, true) => t!("Suelta la foto aquí"),
                    _ => t!("Arrastra la foto aquí"),
                }}
            </strong>
            <p class="soft">{t!("JPG, PNG o WebP. Hasta 25 MB.")}</p>
            <div class="offers" inert=move || is_busy.get()>
                <label class="offer">
                    <input type="file" accept=FORMATS on:change=choose />
                    <span>{t!("Elegir archivo")}</span>
                </label>
                <label class="offer camera">
                    <input type="file" accept=FORMATS capture="environment" on:change=choose />
                    <span>{t!("Tomar foto")}</span>
                </label>
            </div>
            <p class="message" role="alert">{sending.message}</p>
            <Show when=move || can_retry.get() && !is_busy.get() && !sending.message.get().is_empty()>
                <button class="button" on:click=retry>{t!("Reintentar con la misma foto")}</button>
            </Show>
        </div>
    }
}

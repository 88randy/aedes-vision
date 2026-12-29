//! What the application answers after an action, and the names of the buttons that only have an icon.

use crate::words::t;
use std::{cell::Cell, sync::Arc, time::Duration};

use leptos::{ev, html, leptos_dom::helpers::TimeoutHandle, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

#[derive(Clone)]
struct Told {
    text: String,
    undo: Option<Arc<dyn Fn() + Send + Sync>>,
}

thread_local! {
    // Forms close as they save, so the answer cannot belong to any of them.
    static TOLD: ArcRwSignal<Option<Told>> = ArcRwSignal::new(None);
    static LEAVING: Cell<Option<TimeoutHandle>> = const { Cell::new(None) };
}

fn show(told: Told) {
    let seconds = if told.undo.is_some() { 8 } else { 5 };
    let signal = TOLD.with(Clone::clone);
    signal.set(Some(told));
    let leave = set_timeout_with_handle(move || signal.set(None), Duration::from_secs(seconds)).ok();
    if let Some(previous) = LEAVING.replace(leave) {
        previous.clear();
    }
}

/// Says what was done. It leaves on its own.
pub fn tell(text: impl Into<String>) {
    show(Told { text: text.into(), undo: None });
}

/// The same, with a button to take it back.
pub fn tell_with_undo(text: impl Into<String>, undo: impl Fn() + Send + Sync + 'static) {
    show(Told { text: text.into(), undo: Some(Arc::new(undo)) });
}

/// Takes away what is still being told.
pub fn quiet() {
    TOLD.with(Clone::clone).set(None);
}

const DONE: &str = "M5 12.5l4.5 4.5L19 7.5";

/// Once for the whole application.
#[component]
pub fn Feedback() -> impl IntoView {
    let told = TOLD.with(Clone::clone);
    let place = NodeRef::<html::Div>::new();
    {
        let told = told.clone();
        Effect::new(move |_| {
            let is_shown = told.with(Option::is_some);
            let Some(place) = place.get() else { return };
            // Shown again each time, to be above a form that opened later.
            let _ = place.hide_popover();
            if is_shown {
                let _ = place.show_popover();
            }
        });
    }
    view! {
        <div node_ref=place class="told no-print" role="status" popover="manual">
            {move || {
                told.get()
                    .map(|Told { text, undo }| {
                        let undo = undo
                            .map(|undo| {
                                let press = move |_| {
                                    quiet();
                                    undo();
                                };
                                view! { <button class="quiet" on:click=press>{t!("Deshacer")}</button> }
                            });
                        view! { <p><crate::parts::Icon path=DONE /><span>{text}</span>{undo}</p> }
                    })
            }}
        </div>
        <Tip />
    }
}

/// The name of what is under the pointer, when it shows only an icon.
fn named(target: Option<web_sys::EventTarget>) -> Option<(Element, String)> {
    let found = target?.dyn_into::<Element>().ok()?.closest("[data-tip], button[aria-label], a[aria-label]").ok()??;
    let text = found.get_attribute("data-tip").or_else(|| {
        let has_text = found.text_content().is_some_and(|text| !text.trim().is_empty());
        found.get_attribute("aria-label").filter(|_| !has_text)
    })?;
    Some((found, text))
}

/// One for all of them. Screen readers already have the name, so it is only for the eyes.
#[component]
fn Tip() -> impl IntoView {
    let tip = NodeRef::<html::Div>::new();
    let coming = StoredValue::new(None::<TimeoutHandle>);
    let hide = move || {
        coming.update_value(|coming| {
            if let Some(coming) = coming.take() {
                coming.clear();
            }
        });
        if let Some(tip) = tip.get_untracked() {
            let _ = tip.hide_popover();
        }
    };
    let show = move |(element, text): (Element, String), wait: u64| {
        hide();
        let open = move || {
            // It may have left the page in the meantime.
            if let Some(tip) = tip.get_untracked().filter(|_| element.is_connected()) {
                tip.set_text_content(Some(&text));
                let _ = tip.show_popover();
                put_beside(&tip, &element);
            }
        };
        coming.set_value(set_timeout_with_handle(open, Duration::from_millis(wait)).ok());
    };
    let over = window_event_listener(ev::pointerover, move |event| {
        if event.pointer_type() == "mouse" {
            match named(event.target()) {
                Some(found) => show(found, 350),
                None => hide(),
            }
        }
    });
    let focus = window_event_listener(ev::focusin, move |event| {
        let found = named(event.target());
        if let Some(found) = found.filter(|(element, _)| element.matches(":focus-visible").unwrap_or(false)) {
            show(found, 0);
        }
    });
    let blur = window_event_listener(ev::focusout, move |_| hide());
    let press = window_event_listener(ev::pointerdown, move |_| hide());
    let key = window_event_listener(ev::keydown, move |event| {
        if event.key() == "Escape" {
            hide();
        }
    });
    on_cleanup(move || {
        over.remove();
        focus.remove();
        blur.remove();
        press.remove();
        key.remove();
    });
    view! { <div node_ref=tip class="tip no-print" aria-hidden="true" popover="manual"></div> }
}

/// Below it, or above when there is no room, and never outside the window.
fn put_beside(tip: &HtmlElement, element: &Element) {
    let size = |value: Result<wasm_bindgen::JsValue, _>| value.ok().and_then(|v| v.as_f64()).unwrap_or_default();
    let (width, height) = (size(window().inner_width()), size(window().inner_height()));
    let (it, own) = (element.get_bounding_client_rect(), tip.get_bounding_client_rect());
    let left = (it.left() + (it.width() - own.width()) / 2.0).min(width - own.width() - 8.0).max(8.0);
    let below = it.bottom() + 8.0;
    let top = if below + own.height() > height { it.top() - own.height() - 8.0 } else { below };
    let style = web_sys::HtmlElement::style(tip);
    let _ = style.set_property("left", &format!("{left}px"));
    let _ = style.set_property("top", &format!("{top}px"));
}

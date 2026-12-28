//! Asks before losing what was not saved.

use std::cell::Cell;

use leptos::{ev, html, prelude::*};
use leptos_router::hooks::{use_location, use_navigate};
use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{Element, MouseEvent};

type Hold = Box<dyn Fn() -> bool>;

thread_local! {
    /// Stays on the page and answers true when something would be lost.
    static HOLD: Cell<Option<Hold>> = const { Cell::new(None) };
}

/// Hears the back button. Starts before the router, which otherwise leaves the page first.
pub fn watch_back() {
    let handle = window_event_listener(ev::popstate, |event| {
        let hold = HOLD.take();
        if hold.as_ref().is_some_and(|hold| hold()) {
            event.stop_immediate_propagation();
        }
        HOLD.set(hold);
    });
    on_cleanup(move || handle.remove());
}

/// Where the person was going.
#[derive(Clone)]
enum Way {
    Link(String),
    Back,
}

/// Covers links, the back button, and closing the tab.
#[component]
pub fn LeaveGuard(#[prop(into)] dirty: Signal<bool>) -> impl IntoView {
    let asked = RwSignal::new(None::<Way>);
    let leaving = StoredValue::new(false);
    let is_held = move || dirty.get_untracked() && !leaving.get_value();

    let closing = window_event_listener(ev::beforeunload, move |event| {
        if is_held() {
            event.prevent_default();
        }
    });
    on_cleanup(move || closing.remove());

    let location = use_location();
    let here = format!("{}{}", location.pathname.get_untracked(), location.search.get_untracked());
    // Listens on the way down, before the router does.
    let click = Closure::<dyn FnMut(MouseEvent)>::new(move |event: MouseEvent| {
        let target: Option<Element> = event.target().and_then(|target| target.dyn_into().ok());
        let link = target.and_then(|target| target.closest("a[href^='/']").ok().flatten());
        let has_new_tab = event.ctrl_key() || event.meta_key() || event.shift_key();
        if let Some(href) = link.and_then(|link| link.get_attribute("href")).filter(|_| is_held() && !has_new_tab) {
            event.prevent_default();
            event.stop_propagation();
            asked.set(Some(Way::Link(href)));
        }
    });
    let on_click = click.as_ref().clone();
    let _ = window().add_event_listener_with_callback_and_bool("click", on_click.unchecked_ref(), true);
    let held = StoredValue::new_local(Some(click));
    HOLD.set(Some(Box::new(move || {
        if !is_held() {
            return false;
        }
        if let Ok(history) = window().history() {
            let _ = history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&here));
        }
        asked.set(Some(Way::Back));
        true
    })));
    on_cleanup(move || {
        let _ = window().remove_event_listener_with_callback_and_bool("click", on_click.unchecked_ref(), true);
        held.try_update_value(Option::take);
        HOLD.set(None);
    });

    let navigate = use_navigate();
    let go = move || {
        let Some(way) = asked.get_untracked() else { return };
        leaving.set_value(true);
        match way {
            Way::Link(href) => navigate(&href, Default::default()),
            Way::Back => {
                let _ = window().history().and_then(|history| history.back());
            }
        }
    };
    let go = StoredValue::new_local(go);
    let dialog = NodeRef::<html::Dialog>::new();
    Effect::new(move |_| {
        if let Some(dialog) = dialog.get() {
            let _ = dialog.show_modal();
        }
    });
    view! {
        <Show when=move || asked.with(Option::is_some)>
            <dialog node_ref=dialog class="ask" aria-labelledby="leave-title" on:close=move |_| asked.set(None)>
                <h2 id="leave-title">"¿Salir sin guardar?"</h2>
                <p>"Lo que dibujaste y no has guardado se pierde."</p>
                <div class="actions">
                    <button class="quiet" on:click=move |_| go.with_value(|go| go())>"Salir sin guardar"</button>
                    <button class="primary" autofocus on:click=move |_| asked.set(None)>"Seguir editando"</button>
                </div>
            </dialog>
        </Show>
    }
}

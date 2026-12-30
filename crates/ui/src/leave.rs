//! Asks before losing what was not saved.

use std::cell::Cell;

use leptos::{ev, prelude::*};
use leptos_router::hooks::{use_location, use_navigate};
use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{Element, MouseEvent};

use crate::parts::Ask;
use crate::words::t;

/// Hears the link that would be followed, or nothing for the back button.
type Hold = Box<dyn Fn(Option<&str>) -> bool>;

thread_local! {
    /// Stays on the page and answers true when something would be lost.
    static HOLD: Cell<Option<Hold>> = const { Cell::new(None) };
}

/// Whether the page asks before leaving. For who navigates without a link.
pub fn is_kept(href: Option<&str>) -> bool {
    let hold = HOLD.take();
    let is_kept = hold.as_ref().is_some_and(|hold| hold(href));
    HOLD.set(hold);
    is_kept
}

/// Hears the back button. Starts before the router, which otherwise leaves the page first.
pub fn watch_back() {
    let handle = window_event_listener(ev::popstate, |event| {
        if is_kept(None) {
            event.stop_immediate_propagation();
        }
    });
    on_cleanup(move || handle.remove());
}

/// Where the person was going.
#[derive(Clone)]
pub enum Way {
    Link(String),
    Back,
    /// A button of the page itself.
    Close(Callback<()>),
}

/// Covers links, the back button, and closing the tab.
#[component]
pub fn LeaveGuard(
    #[prop(into)] dirty: Signal<bool>,
    /// What happens with the work.
    note: &'static str,
    #[prop(default = RwSignal::new(None))] asked: RwSignal<Option<Way>>,
) -> impl IntoView {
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
    HOLD.set(Some(Box::new(move |href| {
        if !is_held() {
            return false;
        }
        if let Some(href) = href {
            asked.set(Some(Way::Link(href.to_owned())));
            return true;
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
        // A link can end in this same page, which then stays and keeps asking.
        leaving.set_value(!matches!(way, Way::Link(_)));
        match way {
            Way::Link(href) => {
                asked.set(None);
                navigate(&href, Default::default());
            }
            Way::Close(close) => close.run(()),
            Way::Back => {
                let _ = window().history().and_then(|history| history.back());
            }
        }
    };
    let go = StoredValue::new_local(go);
    view! {
        <Show when=move || asked.with(Option::is_some)>
            <Ask title=t!("¿Salir sin guardar?") close=Callback::new(move |()| asked.set(None))>
                <p>{note}</p>
                <div class="actions">
                    <button class="quiet" on:click=move |_| go.with_value(|go| go())>{t!("Salir sin guardar")}</button>
                    <button class="primary" autofocus on:click=move |_| asked.set(None)>{t!("Seguir aquí")}</button>
                </div>
            </Ask>
        </Show>
    }
}

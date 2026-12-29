//! A list to choose from that can be searched. For short lists that never grow, a `select` is enough.

use std::sync::atomic::{AtomicU32, Ordering};

use leptos::{ev, html, prelude::*};
use wasm_bindgen::JsValue;

use crate::{
    parts::{Icon, matches},
    words::t,
};

/// How many are drawn. Writing finds the others.
const SHOWN: usize = 100;
/// The height that the list may take, as in the styles.
const TALLEST: f64 = 340.0;
const CHECK: &str = "M5 12.5 10 17 19 7";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub text: String,
    /// Said below, and also searched.
    pub detail: String,
}

impl Choice {
    pub fn new(value: impl ToString, text: impl Into<String>) -> Self {
        Self { value: value.to_string(), text: text.into(), detail: String::new() }
    }
}

#[component]
pub fn Picker(
    label: &'static str,
    #[prop(into)] choices: Signal<Vec<Choice>>,
    #[prop(into)] value: Signal<String>,
    pick: Callback<String>,
    /// What it says while nothing is chosen.
    #[prop(default = t!("Elige").to_owned(), into)]
    empty: String,
    /// Whether it can go back to nothing.
    #[prop(optional)]
    clears: bool,
    /// Whether the form waits for it.
    #[prop(optional)]
    required: bool,
    #[prop(optional, into)] disabled: Signal<bool>,
    /// The label is only heard.
    #[prop(optional)]
    bare: bool,
) -> impl IntoView {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let id = StoredValue::new(format!("picker-{}", COUNT.fetch_add(1, Ordering::Relaxed)));
    let part = move |name: &str| id.with_value(|id| format!("{id}-{name}"));
    let empty = StoredValue::new(empty);
    let button = NodeRef::<html::Button>::new();
    let list = NodeRef::<html::Div>::new();
    let is_open = RwSignal::new(false);
    let search = RwSignal::new(String::new());
    let at = RwSignal::new(0_usize);
    let found = Memo::new(move |_| {
        if !is_open.get() {
            return Vec::new();
        }
        let search = search.get();
        let none = (clears && search.is_empty()).then(|| Choice::new("", empty.get_value()));
        let choices = choices.get();
        none.into_iter().chain(choices.into_iter().filter(|c| matches(&search, &c.text, &c.detail))).collect::<Vec<_>>()
    });
    let chosen = Memo::new(move |_| {
        let value = value.get();
        choices.with(|choices| choices.iter().find(|c| c.value == value).map(|c| c.text.clone()))
    });
    let open = move || {
        let (Some(button), Some(list)) = (button.get_untracked(), list.get_untracked()) else { return };
        search.set(String::new());
        is_open.set(true);
        let current = value.get_untracked();
        at.set(found.with_untracked(|found| found.iter().position(|c| c.value == current)).unwrap_or(0));
        put_under(&list, &button);
        let _ = list.show_popover();
        request_animation_frame(show_current);
    };
    let close = move || {
        if let Some(list) = list.get_untracked() {
            let _ = list.hide_popover();
        }
    };
    let owner = StoredValue::new(Owner::current().unwrap_or_default());
    let choose = move |n: usize| {
        if let Some(choice) = found.with_untracked(|found| found.get(n).cloned()) {
            close();
            // What it creates outlives the row that was pressed.
            owner.with_value(|owner| owner.with(|| pick.run(choice.value)));
        }
    };
    let press = move |event: ev::KeyboardEvent| {
        let last = found.with_untracked(|found| found.len().min(SHOWN)).saturating_sub(1);
        match event.key().as_str() {
            "ArrowDown" => at.update(|at| *at = if *at >= last { 0 } else { *at + 1 }),
            "ArrowUp" => at.update(|at| *at = if *at == 0 { last } else { *at - 1 }),
            "Enter" => choose(at.get_untracked()),
            "Tab" => return close(),
            _ => return,
        }
        event.prevent_default();
        request_animation_frame(show_current);
    };
    // The list does not move with the page.
    let scrolled = window_event_listener(ev::scroll, move |_| close());
    let resized = window_event_listener(ev::resize, move |_| {
        if let (true, Some(button), Some(list)) =
            (is_open.get_untracked(), button.get_untracked(), list.get_untracked())
        {
            put_under(&list, &button);
        }
    });
    on_cleanup(move || {
        scrolled.remove();
        resized.remove();
    });
    let options = move || {
        let found = found.get();
        if found.is_empty() {
            return view! { <p class="soft">{t!("Nada coincide.")}</p> }.into_any();
        }
        let hidden = found.len() > SHOWN;
        let rows = found
            .into_iter()
            .take(SHOWN)
            .enumerate()
            .map(|(n, choice)| {
                let is_chosen = choice.value == value.get_untracked();
                view! {
                    <li
                        id=part(&n.to_string())
                        role="option"
                        aria-selected=is_chosen.to_string()
                        class:at=move || at.get() == n
                        on:pointermove=move |_| at.set(n)
                        on:click=move |_| choose(n)
                    >
                        <span class="two">
                            <span>{choice.text}</span>
                            {(!choice.detail.is_empty()).then(|| view! { <span class="soft">{choice.detail}</span> })}
                        </span>
                        {is_chosen.then(|| view! { <Icon path=CHECK /> })}
                    </li>
                }
            })
            .collect_view();
        view! {
            <ul id=part("list") role="listbox" aria-label=label>{rows}</ul>
            {hidden.then(|| view! { <p class="soft">{t!("Escribe para encontrar más.")}</p> })}
        }
        .into_any()
    };
    view! {
        <div class="field">
            <label for=part("button") id=part("label") class:hidden=bare>{label}</label>
            {required
                .then(|| {
                    view! {
                        // A button is never missing for the browser, so this says that something was not chosen.
                        <input
                            class="needed"
                            required
                            tabindex="-1"
                            aria-label=label
                            prop:value=value
                            on:input=move |event| {
                                event_target::<web_sys::HtmlInputElement>(&event).set_value(&value.get_untracked());
                                open();
                            }
                        />
                    }
                })}
            <button
                type="button"
                node_ref=button
                id=part("button")
                class="picked"
                disabled=disabled
                class:empty=move || chosen.get().is_none()
                aria-haspopup="listbox"
                aria-expanded=move || is_open.get().to_string()
                aria-labelledby=format!("{} {}", part("label"), part("button"))
                on:click=move |_| open()
            >
                {move || chosen.get().unwrap_or_else(|| empty.get_value())}
            </button>
            <div
                node_ref=list
                class="picker"
                popover="auto"
                on:toggle=move |_| {
                    let still = list.get_untracked().is_some_and(|l| l.matches(":popover-open").unwrap_or(false));
                    is_open.set(still);
                }
            >
                <input
                    type="search"
                    role="combobox"
                    autofocus
                    aria-label=t!("Buscar")
                    aria-expanded="true"
                    aria-controls=part("list")
                    aria-activedescendant=move || part(&at.get().to_string())
                    placeholder=t!("Buscar")
                    prop:value=search
                    on:input=move |event| {
                        search.set(event_target_value(&event));
                        at.set(0);
                    }
                    on:keydown=press
                />
                {options}
            </div>
        </div>
    }
}

fn show_current() {
    if let Some(current) = document().query_selector(".picker:popover-open .at").ok().flatten() {
        let place = web_sys::ScrollIntoViewOptions::new();
        place.set_block(web_sys::ScrollLogicalPosition::Nearest);
        current.scroll_into_view_with_scroll_into_view_options(&place);
    }
}

/// Below its button, or above when it does not fit.
fn put_under(list: &web_sys::HtmlElement, button: &web_sys::HtmlElement) {
    let size = |value: Result<JsValue, _>| value.ok().and_then(|v| v.as_f64()).unwrap_or_default();
    let (width, height) = (size(window().inner_width()), size(window().inner_height()));
    let it = button.get_bounding_client_rect();
    let own = it.width().max(260.0).min(width - 16.0);
    let left = it.left().min(width - own - 8.0).max(8.0);
    let is_above = height - it.bottom() < TALLEST && it.top() > height - it.bottom();
    let style = web_sys::HtmlElement::style(list);
    let (near, far, at) =
        if is_above { ("bottom", "top", height - it.top() + 4.0) } else { ("top", "bottom", it.bottom() + 4.0) };
    for (name, value) in [
        ("left", format!("{left}px")),
        ("width", format!("{own}px")),
        (near, format!("{at}px")),
        (far, "auto".to_owned()),
        ("max-height", format!("{}px", TALLEST.min(height - at - 8.0))),
    ] {
        let _ = style.set_property(name, &value);
    }
}

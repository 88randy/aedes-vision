//! The language on screen. Every text goes through `t!`, which has it in all of them.

use std::cell::Cell;

use aedes_domain::region::Language;
pub use aedes_words::t;
use leptos::prelude::*;
use wasm_bindgen::JsValue;

const CHOSEN: &str = "language";

thread_local! {
    static LANGUAGE: Cell<Language> = const { Cell::new(Language::Es) };
}

pub fn language() -> Language {
    LANGUAGE.get()
}

/// What is already on screen keeps its language, so this goes before drawing.
pub fn speak(language: Language) {
    LANGUAGE.set(language);
}

/// Before knowing who is there: the one chosen in this browser, or the one of the device.
pub fn begin() {
    speak(chosen().or_else(device).unwrap_or(Language::Es));
    if let Some(page) = document().document_element() {
        let _ = page.set_attribute("lang", language().as_str());
    }
}

/// The first language of the device that the application has.
pub fn device() -> Option<Language> {
    let languages = window().navigator().languages();
    languages.iter().filter_map(|tag| tag.as_string()).find_map(|tag| Language::of_tag(&tag))
}

/// The one a person chose in this browser, over the one of the organization.
pub fn chosen() -> Option<Language> {
    Language::parse(&window().local_storage().ok()??.get_item(CHOSEN).ok()??)
}

/// Starts again, because every text on screen changes.
fn choose(language: Option<Language>) {
    if let Ok(Some(storage)) = window().local_storage() {
        let _: Result<(), JsValue> = match language {
            Some(language) => storage.set_item(CHOSEN, language.as_str()),
            None => storage.remove_item(CHOSEN),
        };
    }
    let _ = window().location().reload();
}

/// Each language in its own words, so whoever needs it can find it.
pub fn languages() -> Vec<(String, String)> {
    let name = |language| match language {
        Language::Es => "Español",
        Language::En => "English",
    };
    Language::ALL.map(|language| (language.as_str().to_owned(), name(language).to_owned())).to_vec()
}

#[component]
pub fn ChooseLanguage(
    /// What it means to choose none, when that is possible.
    #[prop(optional)]
    nothing: Option<&'static str>,
    /// When a label of its own names it.
    #[prop(optional)]
    id: Option<&'static str>,
) -> impl IntoView {
    let now = if nothing.is_some() { chosen() } else { Some(language()) };
    let options = languages()
        .into_iter()
        .map(|(code, name)| {
            let selected = now.is_some_and(|language| language.as_str() == code);
            view! { <option value=code.clone() lang=code selected=selected>{name}</option> }
        })
        .collect_view();
    view! {
        <select id=id aria-label=id.is_none().then(|| t!("Idioma")) on:change=move |e| choose(Language::parse(&event_target_value(&e)))>
            {nothing.map(|text| view! { <option value="" selected=now.is_none()>{text}</option> })}
            {options}
        </select>
    }
}

//! What every form of the phone uses.

use crate::words::t;
use aedes_domain::field::Location;
use leptos::{prelude::*, task::spawn_local};

use super::bridge;

/// A position older than this may be from another place.
const RECENT_MS: f64 = 60_000.0;

#[component]
pub fn Choice(#[prop(into)] text: String, chosen: Signal<bool>, choose: Callback<()>) -> impl IntoView {
    view! {
        <button type="button" class="choice" aria-pressed=move || chosen.get().to_string() on:click=move |_| choose.run(())>
            {text}
        </button>
    }
}

/// Where the person is. Looking for it starts with the form, so saving rarely has to wait.
#[derive(Clone, Copy)]
pub struct Place {
    found: RwSignal<Option<(Location, f64)>>,
    looking: RwSignal<bool>,
    is_needed: bool,
}

impl Place {
    pub fn look(is_needed: bool) -> Self {
        let place = Self { found: RwSignal::new(None), looking: RwSignal::new(false), is_needed };
        if is_needed {
            spawn_local(async move {
                let found = bridge::locate().await;
                place.found.try_set(found.map(|found| (found, js_sys::Date::now())));
            });
        }
        place
    }

    /// The form may have been opened before walking to the point.
    pub async fn now(self) -> Option<Location> {
        let recent = self.found.try_get_untracked().flatten().filter(|(_, at)| js_sys::Date::now() - at < RECENT_MS);
        match recent {
            Some((location, _)) => Some(location),
            None if !self.is_needed => None,
            None => {
                self.looking.try_set(true);
                let found = bridge::locate().await;
                self.looking.try_set(false);
                found
            }
        }
    }

    pub fn message(self) -> Option<&'static str> {
        self.looking.get().then_some(t!("Buscando tu ubicación"))
    }
}

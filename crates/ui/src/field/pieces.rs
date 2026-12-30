//! What every form of the phone uses.

use crate::words::t;
use aedes_domain::field::Location;
use leptos::{prelude::*, task::spawn_local};

use super::bridge;
use crate::parts::Icon;

pub const PIN: &str =
    "M12 21s7-6.2 7-11.5a7 7 0 0 0-14 0C5 14.8 12 21 12 21ZM12 7a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Z";
pub const MOSQUITO: &str = "M12 9v10M12 9a2 2 0 1 0 0-4 2 2 0 0 0 0 4ZM12 11C9 7 5 6 3 8c0 3 4 5 9 4M12 11c3-4 7-5 9-3 0 3-4 5-9 4M9 21l3-4 3 4";
pub const DONE: &str = "M5 12.5l4.5 4.5L19 7.5";
pub const ALERT: &str = "M12 4 3 20h18L12 4ZM12 10v4M12 17v.1";
pub const CODE: &str = "M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3M8 8h3v3H8zM13 13h3v3h-3zM13 8h3M8 13v3";
pub const MAP: &str = "M9 4 3 6v14l6-2 6 2 6-2V4l-6 2-6-2ZM9 4v14M15 6v14";
pub const LIST: &str = "M9 6h11M9 12h11M9 18h11M4.5 6v.1M4.5 12v.1M4.5 18v.1";
pub const WAY: &str = "M20 4 4 11l7 2 2 7 7-16Z";
pub const FUEL: &str =
    "M5 20V5a1 1 0 0 1 1-1h7a1 1 0 0 1 1 1v15M3 20h13M5 11h9M14 13h2a1 1 0 0 1 1 1v3a1.5 1.5 0 0 0 3 0V9l-3-3";
pub const SENT: &str = "M7 18a4.5 4.5 0 0 1-.6-9 6 6 0 0 1 11.4 1.3A3.9 3.9 0 0 1 17.5 18H7ZM9 13l2.2 2.2L15 11.5";
pub const SENDING: &str = "M7 18a4.5 4.5 0 0 1-.6-9 6 6 0 0 1 11.4 1.3A3.9 3.9 0 0 1 17.5 18M12 20v-7M9 15.5l3-3 3 3";
pub const HOUSE: &str = "M4 11l8-7 8 7M6 9.5V20h12V9.5M10 20v-6h4v6";
pub const TRAP: &str = "M6 6h12l-1.5 13a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1L6 6ZM4 6h16M8 12h8";
pub const BROKEN: &str = "M6 6h12l-1.5 13a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1L6 6ZM4 6h16M13 6l-3 5 4 2-3 5";
pub const MISSING: &str = "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14ZM16 16l5 5M9 9l4 4M13 9l-4 4";
pub const ADD: &str = "M12 5v14M5 12h14";
pub const TAKE: &str = "M12 15V4M8 8l4-4 4 4M5 14v5a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-5";
pub const PADDLE: &str = "M9 3h6v18H9ZM12 7v.1M12 11v.1M12 15v.1";
pub const PEOPLE: &str =
    "M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM2 21a7 7 0 0 1 14 0M16 3.5a4 4 0 0 1 0 7M18 14.5a7 7 0 0 1 4 6.5";
pub const SHIELD: &str = "M12 3l8 3v5.5c0 4.7-3.3 8-8 9.5-4.7-1.5-8-4.8-8-9.5V6l8-3ZM12 8.5v4M12 15.5v.1";
pub const CROSS: &str = "M9 4h6v5h5v6h-5v5H9v-5H4V9h5V4Z";
pub const BIKE: &str =
    "M6 13a4 4 0 1 0 0 8 4 4 0 0 0 0-8ZM18 13a4 4 0 1 0 0 8 4 4 0 0 0 0-8ZM6 17h6l4-7h-6l-3 3M16 10l-2-4h3M16 10l2 3";
pub const PHONE: &str = "M8 3h8a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM11 18h2";
pub const BOX: &str = "M12 3 4 7v10l8 4 8-4V7l-8-4ZM4 7l8 4 8-4M12 11v10";
pub const END: &str = "M10 4H6a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h4M15 8l4 4-4 4M19 12H9";
pub const CHAT: &str = "M4 5h16v11H9l-5 4V5ZM8 9h8M8 12.5h5";
pub const MORE: &str = "M6 12v.1M12 12v.1M18 12v.1";

/// What was already saved, instead of a form.
#[component]
pub fn Saved(#[prop(into)] text: String) -> impl IntoView {
    view! { <div class="saved"><span class="mark made" aria-hidden="true"><Icon path=DONE /></span><p>{text}</p></div> }
}

/// A position older than this may be from another place.
pub const RECENT_MS: f64 = 60_000.0;

#[component]
pub fn Choice(
    #[prop(into)] text: String,
    chosen: Signal<bool>,
    choose: Callback<()>,
    #[prop(optional)] icon: &'static str,
) -> impl IntoView {
    view! {
        <button type="button" class="choice" aria-pressed=move || chosen.get().to_string() on:click=move |_| choose.run(())>
            {(!icon.is_empty()).then(|| view! { <Icon path=icon /> })}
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

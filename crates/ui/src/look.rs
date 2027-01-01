//! Light, dark, or the one of the system. It is a choice of this browser, not of the account.
//!
//! The colours themselves are in the stylesheet, with `light-dark()` over `color-scheme`. Here we
//! only say which of the two the page follows, by writing `data-theme` on the page.

use leptos::prelude::*;

use crate::parts::Icon;
use crate::words::t;

const CHOSEN: &str = "theme";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// What is written on the page and kept in the browser. The system leaves nothing written.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(value: &str) -> Self {
        Self::ALL.into_iter().find(|theme| theme.as_str() == value).unwrap_or(Self::System)
    }

    /// Drawn instead of the name: a screen, a sun, a moon.
    fn icon(self) -> &'static str {
        match self {
            Self::System => "M4 5h16a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1ZM9 20h6M12 16v4",
            Self::Light => {
                "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"
            }
            Self::Dark => "M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5Z",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::System => t!("Sistema"),
            Self::Light => t!("Claro"),
            Self::Dark => t!("Oscuro"),
        }
    }
}

/// The one chosen in this browser. Nothing chosen means the one of the system.
pub fn chosen() -> Theme {
    let stored = window().local_storage().ok().flatten().and_then(|store| store.get_item(CHOSEN).ok().flatten());
    stored.map_or(Theme::System, |value| Theme::parse(&value))
}

/// Writes it on the page, which changes every colour at once, and remembers it for the next visit.
pub fn choose(theme: Theme) {
    if let Some(page) = document().document_element() {
        let _ = match theme {
            Theme::System => page.remove_attribute("data-theme"),
            theme => page.set_attribute("data-theme", theme.as_str()),
        };
    }
    if let Ok(Some(store)) = window().local_storage() {
        let _ = match theme {
            Theme::System => store.remove_item(CHOSEN),
            theme => store.set_item(CHOSEN, theme.as_str()),
        };
    }
}

/// Three choices, always showing which one is on. The page already has it before this is drawn,
/// written by the small script of the document, so nobody sees the other theme first.
#[component]
pub fn ChooseTheme() -> impl IntoView {
    let now = RwSignal::new(chosen());
    let option = move |theme: Theme| {
        let pick = move |_| {
            choose(theme);
            now.set(theme);
        };
        view! {
            <button
                role="radio"
                aria-checked=move || (now.get() == theme).to_string()
                aria-label=theme.name()
                title=theme.name()
                on:click=pick
            >
                <Icon path=theme.icon() />
            </button>
        }
    };
    view! {
        <div class="modes" role="radiogroup" aria-label=t!("Tema")>{Theme::ALL.map(option)}</div>
    }
}

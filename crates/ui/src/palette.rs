//! Going anywhere by typing: pages, people, points, or a code that was read somewhere.

use aedes_domain::{access::Role, people::People as Everyone, points::Point};
use leptos::{ev, html, prelude::*};
use leptos_router::hooks::use_navigate;

use crate::leave::is_kept;
use crate::parts::{Icon, Remote, initials, remote, work};
use crate::shell::places;
use crate::words::t;

pub const LENS: &str = "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14ZM16 16l4.5 4.5";
const PIN: &str = "M12 21s7-6.2 7-11.5a7 7 0 0 0-14 0C5 14.8 12 21 12 21ZM12 7a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Z";
const TIME: &str = "M4 5v5h5M4.6 14a8 8 0 1 0 1-7.6L4 10M12 8v4l3 2";

/// Of people and of points. More than these are not read, and typing another letter is faster.
const MOST: usize = 5;

#[derive(Clone, PartialEq)]
enum Look {
    Icon(&'static str),
    Person(String),
}

#[derive(Clone, PartialEq)]
struct Found {
    look: Look,
    name: String,
    /// Where it is, or what it is.
    about: String,
    href: String,
}

/// Without accents or capitals, because nobody writes them when searching.
fn plain(text: &str) -> String {
    let bare = |c: char| match c {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' | 'ü' => 'u',
        'ñ' => 'n',
        c => c,
    };
    text.trim().to_lowercase().chars().map(bare).collect()
}

/// Every word has to be there, in any order. What begins with the text goes first.
fn ranked<T>(all: impl Iterator<Item = T>, typed: &str, text: impl Fn(&T) -> String) -> Vec<T> {
    let typed = plain(typed);
    let mut found: Vec<_> = all
        .map(|one| (plain(&text(&one)), one))
        .filter(|(text, _)| typed.split_whitespace().all(|word| text.contains(word)))
        .collect();
    found.sort_by_key(|(text, _)| !text.starts_with(&typed));
    found.into_iter().map(|(_, one)| one).collect()
}

/// Every label and every record has a number.
fn is_code(typed: &str) -> bool {
    typed.chars().any(|c| c.is_ascii_digit()) && !typed.contains(char::is_whitespace)
}

#[component]
pub fn Palette() -> impl IntoView {
    let is_open = RwSignal::new(false);
    let keys = window_event_listener(ev::keydown, move |event| {
        if (event.ctrl_key() || event.meta_key()) && event.key().eq_ignore_ascii_case("k") {
            event.prevent_default();
            // Never over a form, which would be left half written.
            if document().query_selector("dialog[open]").ok().flatten().is_none() {
                is_open.set(true);
            }
        }
    });
    on_cleanup(move || keys.remove());
    view! {
        <button class="finder" aria-label=t!("Buscar en todo") on:click=move |_| is_open.set(true)>
            <Icon path=LENS />
            <span>{t!("Buscar")}</span>
            <kbd aria-hidden="true">"Ctrl K"</kbd>
        </button>
        <Show when=move || is_open.get()>
            <Search close=Callback::new(move |()| is_open.set(false)) />
        </Show>
    }
}

#[component]
fn Search(close: Callback<()>) -> impl IntoView {
    let work = work();
    let plans = matches!(work.role, Role::Supervisor | Role::Admin);
    let people: Remote<Everyone> = remote(work.state, move || plans.then(|| "/api/people".to_owned()));
    let points: Remote<Vec<Point>> =
        remote(work.state, move || work.center().filter(|_| plans).map(|id| format!("/api/points?center_id={id}")));
    let typed = RwSignal::new(String::new());
    let at = RwSignal::new(0_usize);
    let dialog = NodeRef::<html::Dialog>::new();
    Effect::new(move |_| {
        if let Some(dialog) = dialog.get() {
            let _ = dialog.show_modal();
        }
    });
    let found = Memo::new(move |_| {
        let typed = typed.get();
        let pages = ranked(places(work.role).into_iter(), &typed, |(_, name, about, _)| format!("{name} {about}"));
        let mut found: Vec<_> = pages
            .into_iter()
            .map(|(icon, name, about, href)| Found {
                look: Look::Icon(icon),
                name: name.to_owned(),
                about: if about == name { String::new() } else { about.to_owned() },
                href: href.to_owned(),
            })
            .collect();
        if typed.trim().is_empty() {
            return found;
        }
        let everyone = people.value().map(|e| e.members).unwrap_or_default();
        let everyone = ranked(everyone.into_iter(), &typed, |p| format!("{} {}", p.display_name, p.email));
        found.extend(everyone.into_iter().take(MOST).map(|p| Found {
            look: Look::Person(initials(&p.display_name)),
            name: p.display_name,
            about: p.email,
            href: format!("/personas/{}", p.id),
        }));
        let history = |code: &str| format!("/historial/{}", String::from(js_sys::encode_uri_component(code)));
        let points =
            ranked(points.value().unwrap_or_default().into_iter(), &typed, |p| format!("{} {}", p.code, p.name));
        let is_point = points.iter().any(|p| p.code.eq_ignore_ascii_case(typed.trim()));
        found.extend(points.into_iter().take(MOST).map(|p| Found {
            look: Look::Icon(PIN),
            href: history(&p.code),
            name: p.name,
            about: p.code,
        }));
        if plans && !is_point && is_code(typed.trim()) {
            let code = typed.trim().to_uppercase();
            let name = t!("Historial de {code}");
            found.insert(0, Found { look: Look::Icon(TIME), href: history(&code), name, about: String::new() });
        }
        found
    });
    let navigate = use_navigate();
    let go = StoredValue::new_local(move |href: &str| {
        close.run(());
        if !is_kept(Some(href)) {
            navigate(href, Default::default());
        }
    });
    let press = move |event: ev::KeyboardEvent| {
        let last = found.with(Vec::len).saturating_sub(1);
        match event.key().as_str() {
            "ArrowDown" => at.update(|at| *at = if *at >= last { 0 } else { *at + 1 }),
            "ArrowUp" => at.update(|at| *at = if *at == 0 { last } else { *at - 1 }),
            "Enter" => {
                if let Some(chosen) = found.with(|found| found.get(at.get()).cloned()) {
                    go.with_value(|go| go(&chosen.href));
                }
            }
            _ => return,
        }
        event.prevent_default();
        request_animation_frame(|| {
            if let Some(chosen) = document().query_selector(".found [aria-selected='true']").ok().flatten() {
                chosen.scroll_into_view_with_bool(false);
            }
        });
    };
    let rows = move || {
        let found = found.get();
        if found.is_empty() {
            return view! { <p class="soft">{t!("Nada coincide. Prueba con otro nombre o código.")}</p> }.into_any();
        }
        let rows = found
            .into_iter()
            .enumerate()
            .map(|(n, one)| {
                let look = match one.look {
                    Look::Icon(path) => view! { <Icon path /> }.into_any(),
                    Look::Person(letters) => {
                        view! { <span class="avatar" aria-hidden="true">{letters}</span> }.into_any()
                    }
                };
                view! {
                    <li
                        id=format!("found-{n}")
                        role="option"
                        aria-selected=move || (at.get() == n).to_string()
                        on:pointermove=move |_| at.set(n)
                        on:click=move |_| go.with_value(|go| go(&one.href))
                    >
                        {look}
                        <span>{one.name}</span>
                        <span class="soft">{one.about}</span>
                    </li>
                }
            })
            .collect_view();
        view! { <ul class="found" id="found" role="listbox" aria-label=t!("Resultados de la búsqueda")>{rows}</ul> }
            .into_any()
    };
    view! {
        // Pressing outside of it closes it, as in every search of this kind.
        <dialog
            node_ref=dialog
            class="palette"
            aria-label=t!("Buscar")
            on:close=move |_| close.run(())
            on:click=move |event| {
                if event.target() == dialog.get_untracked().map(Into::into) {
                    close.run(());
                }
            }
        >
            <div>
                <label>
                    <Icon path=LENS />
                    <input
                        type="text"
                        role="combobox"
                        aria-expanded="true"
                        aria-controls="found"
                        aria-activedescendant=move || format!("found-{}", at.get())
                        aria-label=t!("Buscar una pantalla, persona, punto o código")
                        placeholder=t!("Pantalla, persona, punto o código")
                        autocomplete="off"
                        autofocus
                        bind:value=typed
                        on:input=move |_| at.set(0)
                        on:keydown=press
                    />
                </label>
                {rows}
            </div>
        </dialog>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searching_forgives_accents_capitals_and_order() {
        let all = ["Inventario Existencias", "Existencias", "Almacén norte"];
        let find = |typed| ranked(all.into_iter(), typed, |text| (*text).to_owned());
        assert_eq!(find("exis"), ["Existencias", "Inventario Existencias"]);
        assert_eq!(find("existencias INV"), ["Inventario Existencias"]);
        assert_eq!(find("almacen"), ["Almacén norte"]);
        assert_eq!(find("  "), all);
    }

    #[test]
    fn a_code_has_a_number_and_no_spaces() {
        assert!(is_code("b-000001"));
        assert!(!is_code("casa 5"));
        assert!(!is_code("ana"));
    }
}

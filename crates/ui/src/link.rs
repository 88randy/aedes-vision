//! What a person sees after opening an invitation or recovery link.

use aedes_domain::{
    access::{MIN_PASSWORD, Me},
    people::{LinkDetails, LinkKind, LinkRequest},
};
use leptos::{prelude::*, task::spawn_local};

use crate::words::{language, t};
use crate::{
    State, api,
    entry::{Entry, SignIn},
    parts::{Form, Sending, TextField},
};

/// The token of the address, which the browser never sends to the server by itself.
pub fn token() -> Option<String> {
    let location = window().location();
    let hash = location.hash().ok()?;
    (location.pathname().ok()? == "/enlace").then(|| hash.trim_start_matches('#').to_owned())
}

/// What the link does, in the words of each moment.
fn title(details: &LinkDetails, is_out: bool) -> String {
    let place = &details.organization;
    match (details.kind, details.has_account) {
        (LinkKind::Recovery | LinkKind::Password, _) => t!("Elige una contraseña nueva").to_owned(),
        (LinkKind::Developer, false) => t!("Te damos la bienvenida al equipo de desarrollo").to_owned(),
        (LinkKind::Developer, true) if is_out => t!("Entra para unirte al equipo de desarrollo").to_owned(),
        (LinkKind::Developer, true) => t!("Únete al equipo de desarrollo").to_owned(),
        (LinkKind::Invitation, false) => t!("Te damos la bienvenida a {}", place),
        (LinkKind::Invitation, true) if is_out => t!("Entra para unirte a {}", place),
        (LinkKind::Invitation, true) => t!("Únete a {}", place),
    }
}

#[component]
pub fn OpenLink(state: RwSignal<State>, link: RwSignal<Option<String>>, token: String) -> impl IntoView {
    let details = RwSignal::new(None::<Result<LinkDetails, &'static str>>);
    let sending = Sending::new(state);
    let request = LinkRequest { token, password: None, language: language() };
    let ask = request.clone();
    spawn_local(async move {
        let result = api::post("/api/links/inspect", &ask).await;
        details.set(Some(result.map_err(|failure| failure.text())));
    });
    // Leaves the address clean, so that reloading does not show a used link.
    let leave = move || {
        if let Ok(history) = window().history() {
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some("/"));
        }
        link.set(None);
    };
    let password = RwSignal::new(String::new());
    let accept = StoredValue::new(move |password: Option<String>| {
        let request = LinkRequest { password, ..request.clone() };
        sending.run(async move { api::post::<Me>("/api/links/accept", &request).await }, move |me| {
            state.set(State::In(me));
            leave();
        });
    });
    let run = move |password| accept.with_value(|accept| accept(password));

    move || match details.get() {
        None => ().into_any(),
        Some(Err(text)) => view! {
            <Entry>
                <h1>{text}</h1>
                <button class="primary" on:click=move |_| leave()>{t!("Ir al inicio")}</button>
            </Entry>
        }
        .into_any(),
        Some(Ok(d)) if d.has_account && !matches!(state.get(), State::In(_)) => {
            let title = title(&d, true);
            view! { <SignIn state title /> }.into_any()
        }
        Some(Ok(d)) if d.has_account => view! {
            <Entry>
                <h1>{title(&d, false)}</h1>
                <Form sending action=t!("Unirme") submit=move || run(None)><p>{d.email}</p></Form>
            </Entry>
        }
        .into_any(),
        Some(Ok(d)) => {
            let title = title(&d, false);
            view! {
                <Entry>
                    <h1>{title}</h1>
                    <Form sending action=t!("Guardar contraseña") submit=move || run(Some(password.get_untracked()))>
                        // An email field so that password managers save the right account.
                        <input type="email" autocomplete="username" readonly aria-label=t!("Correo") value=d.email />
                        <TextField label=t!("Contraseña nueva") value=password kind="password" complete="new-password" />
                        <p class="soft">{t!("Al menos {MIN_PASSWORD} caracteres. Una frase es fácil de recordar.")}</p>
                    </Form>
                </Entry>
            }
            .into_any()
        }
    }
}

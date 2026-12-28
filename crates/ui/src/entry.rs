//! Everything a person sees before working: sign in, second factor and organization.

use aedes_domain::access::{CodeRequest, Enrollment, LoginRequest, Me, SecondFactor, SelectOrganization};
use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use qrcode::{Color, QrCode};
use serde::Serialize;

use crate::{State, api, parts::Sending};

/// Every form here answers with who the person is now.
fn send(sending: Sending, state: RwSignal<State>, path: &'static str, body: impl Serialize + 'static) {
    sending.run(async move { api::post::<Me>(path, &body).await }, move |me| state.set(State::In(me)));
}

#[component]
pub fn Entry(children: Children) -> impl IntoView {
    view! {
        <main class="entry">
            <div class="band" aria-hidden="true"></div>
            <div class="stack">{children()}</div>
        </main>
    }
}

#[component]
pub fn SignIn(state: RwSignal<State>, #[prop(default = "Aedes Vision".to_owned())] title: String) -> impl IntoView {
    let form = Sending::new(state);
    let email = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        send(
            form,
            state,
            "/api/auth/login",
            LoginRequest { email: email.get_untracked(), password: password.get_untracked() },
        );
    };
    view! {
        <Entry>
            <h1>{title}</h1>
            <form class="stack" on:submit=submit>
                <div class="field">
                    <label for="email">"Correo"</label>
                    <input id="email" type="email" autocomplete="username" required bind:value=email />
                </div>
                <div class="field">
                    <label for="password">"Contraseña"</label>
                    <input
                        id="password"
                        type="password"
                        autocomplete="current-password"
                        required
                        bind:value=password
                    />
                </div>
                <p class="message" role="alert">{form.message}</p>
                <button class="primary" disabled=form.busy>"Entrar"</button>
            </form>
        </Entry>
    }
}

#[component]
pub fn SecondStep(state: RwSignal<State>, step: SecondFactor) -> impl IntoView {
    let form = Sending::new(state);
    let code = RwSignal::new(String::new());
    let enrollment = RwSignal::new(None::<Enrollment>);
    let enrolling = step == SecondFactor::Enroll;
    if enrolling {
        spawn_local(async move {
            match api::post("/api/auth/totp/enroll", &()).await {
                Ok(received) => enrollment.set(Some(received)),
                Err(failure) => form.message.set(failure.text()),
            }
        });
    }
    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        send(form, state, "/api/auth/totp", CodeRequest { code: code.get_untracked() });
    };
    view! {
        <Entry>
            <h1>{if enrolling { "Protege tu cuenta" } else { "Escribe tu código" }}</h1>
            <Show when=move || enrolling>
                <p>"Escanea esta imagen con una app de códigos, como Google Authenticator."</p>
                <div class="qr">
                    {move || enrollment.get().map(|e| view! { <Qr text=e.url label="Código para tu app" /> })}
                </div>
                <div class="field">
                    <span class="soft">"Si no puedes escanear, escribe esta clave en la app:"</span>
                    <span class="code secret">{move || enrollment.get().map(|e| e.secret)}</span>
                </div>
            </Show>
            <form class="stack" on:submit=submit>
                <div class="field">
                    <label for="code">"Código de 6 dígitos de tu app"</label>
                    <input
                        id="code"
                        inputmode="numeric"
                        autocomplete="one-time-code"
                        maxlength="6"
                        pattern="[0-9]{6}"
                        required
                        bind:value=code
                    />
                </div>
                <p class="message" role="alert">{form.message}</p>
                <button class="primary" disabled=form.busy>"Confirmar código"</button>
            </form>
        </Entry>
    }
}

/// A QR code as one SVG path, with the quiet margin given by its container.
#[component]
fn Qr(text: String, label: &'static str) -> impl IntoView {
    let code = QrCode::new(text.as_bytes()).ok()?;
    let width = code.width();
    let path: String = code
        .to_colors()
        .iter()
        .enumerate()
        .filter(|(_, color)| **color == Color::Dark)
        .map(|(i, _)| format!("M{} {}h1v1h-1z", i % width, i / width))
        .collect();
    Some(view! {
        <svg viewBox=format!("0 0 {width} {width}") role="img" aria-label=label shape-rendering="crispEdges">
            <path d=path></path>
        </svg>
    })
}

#[component]
pub fn ChooseOrganization(state: RwSignal<State>, me: Me) -> impl IntoView {
    let form = Sending::new(state);
    let none = me.organizations.is_empty();
    let rows = me
        .organizations
        .into_iter()
        .map(|organization| {
            let choose = move |_| {
                send(form, state, "/api/me/organization", SelectOrganization { organization_id: organization.id });
            };
            view! {
                <li>
                    <button class="row" on:click=choose>{organization.name}</button>
                </li>
            }
        })
        .collect_view();
    view! {
        <Entry>
            <h1>{if none { "Todavía no tienes una organización" } else { "¿En cuál organización vas a trabajar?" }}</h1>
            <Show when=move || none>
                <p>"Pide acceso a quien administra la tuya."</p>
            </Show>
            <ul class="rows">{rows}</ul>
            <p class="message" role="alert">{form.message}</p>
        </Entry>
    }
}

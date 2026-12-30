//! Everything a person sees before working: sign in, second factor and organization.

use aedes_domain::access::{
    CodeRequest, Enrollment, LoginRequest, Me, Recovery, RecoveryRequest, SecondFactor, SelectOrganization,
};
use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use serde::Serialize;

use crate::words::{ChooseLanguage, language, t};
use crate::{
    State, api,
    brand::Brand,
    parts::{Form, Sending, TextField},
    qr::Qr,
    shell::leave,
};

/// Every form here answers with who the person is now.
fn send(sending: Sending, state: RwSignal<State>, path: &'static str, body: impl Serialize + 'static) {
    sending.run(async move { api::post::<Me>(path, &body).await }, move |me| state.set(State::In(me)));
}

#[component]
pub fn Entry(children: Children) -> impl IntoView {
    view! {
        <main class="entry">
            <Brand />
            <div class="stack">{children()}</div>
            <p class="maker soft">
                {t!("Desarrollado por")}" "
                <a href="https://pyrobyte.com.mx" target="_blank" rel="noopener">"Pyrobyte"</a>
            </p>
        </main>
    }
}

#[component]
pub fn SignIn(
    state: RwSignal<State>,
    #[prop(default = t!("Entra a tu cuenta").to_owned())] title: String,
) -> impl IntoView {
    let form = Sending::new(state);
    let email = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let forgot = RwSignal::new(false);
    let title = StoredValue::new(title);
    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        send(
            form,
            state,
            "/api/auth/login",
            LoginRequest { email: email.get_untracked(), password: password.get_untracked() },
        );
    };
    let sign_in = move || {
        view! {
            <Entry>
                <h1>{title.get_value()}</h1>
                <form class="stack" on:submit=submit>
                    <div class="field">
                        <label for="email">{t!("Correo")}</label>
                        <input id="email" type="email" autocomplete="username" required bind:value=email />
                    </div>
                    <div class="field">
                        <label for="password">{t!("Contraseña")}</label>
                        <input
                            id="password"
                            type="password"
                            autocomplete="current-password"
                            required
                            bind:value=password
                        />
                    </div>
                    <p class="message" role="alert">{form.message}</p>
                    <button class="primary" disabled=form.busy>{t!("Entrar")}</button>
                </form>
                <button class="quiet" on:click=move |_| forgot.set(true)>{t!("¿Olvidaste tu contraseña?")}</button>
                <div class="language"><ChooseLanguage /></div>
            </Entry>
        }
    };
    move || {
        if forgot.get() {
            let back = Callback::new(move |()| forgot.set(false));
            view! { <Forgot state email back /> }.into_any()
        } else {
            sign_in().into_any()
        }
    }
}

/// Asks for a link. The answer never says whether the account exists.
#[component]
fn Forgot(state: RwSignal<State>, email: RwSignal<String>, back: Callback<()>) -> impl IntoView {
    let sending = Sending::new(state);
    let by_email = RwSignal::new(None::<bool>);
    let is_sent = RwSignal::new(false);
    spawn_local(async move {
        let answer = api::get::<Recovery>("/api/auth/recovery").await;
        by_email.set(Some(answer.is_ok_and(|recovery| recovery.by_email)));
    });
    let submit = move || {
        let body = RecoveryRequest { email: email.get_untracked(), language: language() };
        sending.run(async move { api::post::<()>("/api/auth/recovery", &body).await }, move |()| is_sent.set(true));
    };
    view! {
        <Entry>
            <h1>{t!("Recupera tu contraseña")}</h1>
            {move || match (by_email.get(), is_sent.get()) {
                (None, _) => ().into_any(),
                (Some(false), _) => view! {
                    <p>{t!("Pide un enlace a quien administra tu organización. Con él eliges una contraseña nueva.")}</p>
                }
                .into_any(),
                (_, true) => view! {
                    <div class="stack" role="status">
                        <p>{t!("Si hay una cuenta con {}, en unos minutos recibirá un enlace. Vence en 30 minutos.", email.get_untracked())}</p>
                        <p class="soft">{t!("¿No llega? Busca en el correo no deseado.")}</p>
                    </div>
                }
                .into_any(),
                (Some(true), false) => view! {
                    <Form sending action=t!("Enviarme un enlace") submit>
                        <TextField label=t!("Correo") value=email kind="email" complete="username" />
                    </Form>
                }
                .into_any(),
            }}
            <button class="quiet" on:click=move |_| back.run(())>{t!("Volver")}</button>
        </Entry>
    }
}

#[component]
pub fn SecondStep(
    state: RwSignal<State>,
    step: SecondFactor,
    /// Where to go back when nothing forces this step.
    back: Option<Me>,
) -> impl IntoView {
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
            <h1>{if enrolling { t!("Protege tu cuenta") } else { t!("Escribe tu código") }}</h1>
            <Show when=move || enrolling>
                <p>{t!("Escanea esta imagen con una app de códigos, como Google Authenticator.")}</p>
                <div class="qr">
                    {move || enrollment.get().map(|e| view! { <Qr text=e.url label=t!("Código para tu app") /> })}
                </div>
                <div class="field">
                    <span class="soft">{t!("Si no puedes escanear, escribe esta clave en la app:")}</span>
                    <span class="code secret">{move || enrollment.get().map(|e| e.secret)}</span>
                </div>
            </Show>
            <form class="stack" on:submit=submit>
                <div class="field">
                    <label for="code">{t!("Código de 6 dígitos de tu app")}</label>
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
                <button class="primary" disabled=form.busy>{t!("Confirmar código")}</button>
            </form>
            {back.map(|me| view! { <button class="quiet" on:click=move |_| state.set(State::In(me.clone()))>{t!("Ahora no")}</button> })}
        </Entry>
    }
}

#[component]
pub fn ChooseOrganization(state: RwSignal<State>, me: Me) -> impl IntoView {
    let form = Sending::new(state);
    let none = me.organizations.is_empty();
    let paused = me.suspended_organizations.join(", ");
    let is_paused = none && !paused.is_empty();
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
            <h1>{if is_paused { t!("En pausa") } else if none { t!("Todavía no tienes una organización") } else { t!("¿En cuál organización vas a trabajar?") }}</h1>
            {is_paused.then(|| view! { <p>{t!("Por ahora nadie puede entrar a {paused}. Todo sigue guardado.")}</p> })}
            <Show when=move || none && !is_paused>
                <p>{t!("Pide acceso a quien administra la tuya.")}</p>
            </Show>
            <ul class="rows">{rows}</ul>
            <p class="message" role="alert">{form.message}</p>
            {none.then(|| view! { <button class="secondary" on:click=move |_| leave(state)>{t!("Salir")}</button> })}
        </Entry>
    }
}

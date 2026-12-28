mod api;
mod entry;
mod home;

use aedes_domain::access::{Me, SecondFactor};
use leptos::{prelude::*, task::spawn_local};

use entry::{ChooseOrganization, SecondStep, SignIn};
use home::Home;

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Loading,
    Unreachable(&'static str),
    Out,
    In(Me),
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(Root);
}

#[component]
fn Root() -> impl IntoView {
    let state = RwSignal::new(State::Loading);
    let load = move || {
        spawn_local(async move {
            state.set(match api::get("/api/me").await {
                Ok(me) => State::In(me),
                Err(failure) if failure.is("unauthenticated") => State::Out,
                Err(failure) => State::Unreachable(failure.text()),
            });
        });
    };
    load();
    move || match state.get() {
        State::Loading => ().into_any(),
        State::Unreachable(text) => view! {
            <main class="page">
                <h1>{text}</h1>
                <div><button class="primary" on:click=move |_| load()>"Reintentar"</button></div>
            </main>
        }
        .into_any(),
        State::Out => view! { <SignIn state /> }.into_any(),
        State::In(me) if me.second_factor != SecondFactor::Done => {
            view! { <SecondStep state step=me.second_factor /> }.into_any()
        }
        State::In(me) if me.active_organization.is_none() => view! { <ChooseOrganization state me /> }.into_any(),
        State::In(me) => view! { <Home state me /> }.into_any(),
    }
}

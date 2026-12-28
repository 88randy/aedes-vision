//! The frame around every screen, and the first one.

use aedes_domain::access::{Center, Me};
use leptos::{prelude::*, task::spawn_local};

use crate::{State, api};

#[component]
pub fn Home(state: RwSignal<State>, me: Me) -> impl IntoView {
    let active = me.organizations.iter().find(|o| Some(o.id) == me.active_organization);
    let name = active.map(|o| o.name.clone()).unwrap_or_default();
    let several = me.organizations.len() > 1;
    let switch = move |_| {
        let me = Me { active_organization: None, ..me.clone() };
        state.set(State::In(me));
    };
    let leave = move |_| {
        spawn_local(async move {
            // Staying signed in after pressing the button would be worse than an extra try.
            if api::post::<()>("/api/auth/logout", &()).await.is_ok() {
                state.set(State::Out);
            }
        });
    };

    let centers = RwSignal::new(None::<Result<Vec<Center>, &'static str>>);
    spawn_local(async move {
        match api::get("/api/centers").await {
            Err(failure) if failure.is("unauthenticated") => state.set(State::Out),
            result => centers.set(Some(result.map_err(|failure| failure.text()))),
        }
    });

    view! {
        <header class="bar">
            <div>
                <strong>{name}</strong>
                <div class="actions">
                    {several.then(|| view! { <button class="quiet" on:click=switch>"Cambiar organización"</button> })}
                    <button class="quiet" on:click=leave>"Salir"</button>
                </div>
            </div>
        </header>
        <main class="page">
            <h1>"Centros"</h1>
            <div class="rows">
                {move || match centers.get() {
                    None => view! { <div class="row" aria-label="Cargando"><div class="waiting"></div></div> }.into_any(),
                    Some(Err(text)) => view! { <p class="empty" role="alert">{text}</p> }.into_any(),
                    Some(Ok(list)) if list.is_empty() => {
                        view! { <p class="empty">"Todavía no hay centros."</p> }.into_any()
                    }
                    Some(Ok(list)) => {
                        let rows = list
                            .into_iter()
                            .map(|center| {
                                view! {
                                    <li class="row">
                                        <span>{center.name}</span>
                                        <span class="code soft">{center.code}</span>
                                    </li>
                                }
                            })
                            .collect_view();
                        view! { <ul>{rows}</ul> }.into_any()
                    }
                }}
            </div>
        </main>
    }
}

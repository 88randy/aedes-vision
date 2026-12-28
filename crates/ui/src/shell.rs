//! The frame around every screen of an organization.

use aedes_domain::access::{Me, Role};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::{
    components::{A, Redirect, Route, Router, Routes},
    path,
};

use crate::{
    State, api,
    centers::Centers,
    lab::Lab,
    labels::Labels,
    parts::{Work, work},
    people::People,
    phones::Phones,
    points::Points,
    visits::Visits,
};

#[component]
pub fn Shell(state: RwSignal<State>, me: Me) -> impl IntoView {
    let shared = Work::new(state, &me);
    provide_context(shared);
    let active = me.organizations.iter().find(|o| Some(o.id) == me.active_organization);
    let name = active.map(|o| o.name.clone()).unwrap_or_default();
    let several = me.organizations.len() > 1;
    let switch = move |_| state.set(State::In(Me { active_organization: None, ..me.clone() }));
    let leave = move |_| {
        spawn_local(async move {
            // Staying signed in after pressing the button would be worse than an extra try.
            if api::post::<()>("/api/auth/logout", &()).await.is_ok() {
                state.set(State::Out);
            }
        });
    };
    view! {
        <Router>
            <header class="bar">
                <div>
                    <strong>{name}</strong>
                    <Sections />
                    <div class="actions">
                        {several.then(|| view! { <button class="quiet" on:click=switch>"Cambiar organización"</button> })}
                        <button class="quiet" on:click=leave>"Salir"</button>
                    </div>
                </div>
            </header>
            <main class="page">
                <Routes fallback=|| view! { <Redirect path="/" /> }>
                    <Route path=path!("/") view=Start />
                    <Route path=path!("/visitas") view=|| view! { <Only roles=PLANNERS><Visits /></Only> } />
                    <Route path=path!("/puntos") view=|| view! { <Only roles=PLANNERS><Points /></Only> } />
                    <Route path=path!("/laboratorio") view=|| view! { <Only roles=COUNTERS><Lab /></Only> } />
                    <Route path=path!("/etiquetas") view=|| view! { <Only roles=PLANNERS><Labels /></Only> } />
                    <Route path=path!("/telefonos") view=|| view! { <Only roles=ADMINS><Phones /></Only> } />
                    <Route path=path!("/personas") view=|| view! { <Only roles=ADMINS><People /></Only> } />
                    <Route path=path!("/centros") view=|| view! { <Only roles=ADMINS><Centers /></Only> } />
                </Routes>
            </main>
        </Router>
    }
}

#[component]
fn Sections() -> impl IntoView {
    let pages: &[(&str, &str)] = match work().role {
        Role::Admin => &[
            ("/visitas", "Visitas"),
            ("/laboratorio", "Laboratorio"),
            ("/puntos", "Puntos"),
            ("/etiquetas", "Etiquetas"),
            ("/personas", "Personas"),
            ("/telefonos", "Teléfonos"),
            ("/centros", "Centros"),
        ],
        Role::Supervisor => &[("/visitas", "Visitas"), ("/puntos", "Puntos"), ("/etiquetas", "Etiquetas")],
        Role::Field | Role::Lab => &[],
    };
    let links = pages.iter().map(|(href, text)| view! { <A href=*href>{*text}</A> }).collect_view();
    view! { <nav aria-label="Secciones">{links}</nav> }
}

const PLANNERS: &[Role] = &[Role::Supervisor, Role::Admin];
const COUNTERS: &[Role] = &[Role::Lab, Role::Admin];
const ADMINS: &[Role] = &[Role::Admin];

/// Sends people without the role to their first screen. The server checks it as well.
#[component]
fn Only(roles: &'static [Role], children: ChildrenFn) -> impl IntoView {
    if roles.contains(&work().role) { children().into_any() } else { view! { <Redirect path="/" /> }.into_any() }
}

#[component]
fn Start() -> impl IntoView {
    match work().role {
        Role::Supervisor | Role::Admin => view! { <Redirect path="/visitas" /> }.into_any(),
        Role::Field => view! { <h1>"Tus visitas están en la app del teléfono"</h1> }.into_any(),
        Role::Lab => view! { <Redirect path="/laboratorio" /> }.into_any(),
    }
}

//! The frame around every screen of an organization.

use aedes_domain::access::{Me, Role};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::{
    components::{Redirect, Route, Router, Routes},
    hooks::use_location,
    path,
};

use crate::{
    State, api,
    centers::Centers,
    history::History,
    lab::Lab,
    labels::Labels,
    leave::watch_back,
    parts::{Work, number, work},
    people::People,
    phones::Phones,
    points::Points,
    results::Results,
    reviews::{Reviews, Rules},
    territory::{ImportQuadrants, MapEditor, Quadrants},
    visits::Visits,
    workdays::Workdays,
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
    watch_back();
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
                <Pages />
                <Routes fallback=|| view! { <Redirect path="/" /> }>
                    <Route path=path!("/") view=Start />
                    <Route path=path!("/resultados") view=|| view! { <Only roles=PLANNERS><Results /></Only> } />
                    <Route path=path!("/revisar") view=|| view! { <Only roles=PLANNERS><Reviews /></Only> } />
                    <Route path=path!("/historial/:code?") view=|| view! { <Only roles=PLANNERS><History /></Only> } />
                    <Route path=path!("/recorridos") view=|| view! { <Only roles=PLANNERS><Workdays /></Only> } />
                    <Route path=path!("/ajustes") view=|| view! { <Only roles=ADMINS><Rules /></Only> } />
                    <Route path=path!("/visitas") view=|| view! { <Only roles=PLANNERS><Visits /></Only> } />
                    <Route path=path!("/puntos") view=|| view! { <Only roles=PLANNERS><Points /></Only> } />
                    <Route path=path!("/mapa") view=|| view! { <Only roles=PLANNERS><MapEditor /></Only> } />
                    <Route path=path!("/cuadrantes") view=|| view! { <Only roles=PLANNERS><Quadrants /></Only> } />
                    <Route
                        path=path!("/cuadrantes/importar")
                        view=|| view! { <Only roles=ADMINS><ImportQuadrants /></Only> }
                    />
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

type Page = (&'static str, &'static str);

/// Each section with its pages. The first page opens with the section.
const SECTIONS: &[(&str, &[Role], &[Page])] = &[
    ("Resultados", PLANNERS, &[("/resultados", "Resultados")]),
    ("Por revisar", PLANNERS, &[("/revisar", "Por revisar")]),
    ("Historial", PLANNERS, &[("/historial", "Historial")]),
    ("Visitas", PLANNERS, &[("/visitas", "Plan"), ("/recorridos", "Recorridos")]),
    ("Laboratorio", ADMINS, &[("/laboratorio", "Laboratorio")]),
    (
        "Territorio",
        PLANNERS,
        &[("/mapa", "Mapa"), ("/cuadrantes", "Cuadrantes"), ("/puntos", "Puntos"), ("/etiquetas", "Etiquetas")],
    ),
    (
        "Organización",
        ADMINS,
        &[("/personas", "Personas"), ("/telefonos", "Teléfonos"), ("/centros", "Centros"), ("/ajustes", "Ajustes")],
    ),
];

fn is_open(path: &str, page: &str) -> bool {
    path == page || path.strip_prefix(page).is_some_and(|rest| rest.starts_with('/'))
}

#[component]
fn Sections() -> impl IntoView {
    let work = work();
    let path = use_location().pathname;
    let links = SECTIONS
        .iter()
        .filter(|(_, roles, _)| roles.contains(&work.role))
        .map(|(title, _, pages)| {
            let current = move || pages.iter().any(|(href, _)| is_open(&path.get(), href)).then_some("page");
            let waiting = move || {
                let count = work.problems.value().map_or(0, |problems| problems.total as usize);
                (*title == "Por revisar" && count > 0).then(|| view! { <span class="count">{number(count)}</span> })
            };
            view! { <a href=pages[0].0 aria-current=current>{*title} {waiting}</a> }
        })
        .collect_view();
    view! { <nav aria-label="Secciones">{links}</nav> }
}

/// The pages of the section on screen, when it has several.
#[component]
fn Pages() -> impl IntoView {
    let path = use_location().pathname;
    move || {
        let path = path.get();
        let (_, _, pages) = SECTIONS.iter().find(|(_, _, pages)| pages.iter().any(|(href, _)| is_open(&path, href)))?;
        let links = pages
            .iter()
            .map(|(href, text)| view! { <a href=*href aria-current=is_open(&path, href).then_some("page")>{*text}</a> })
            .collect_view();
        (pages.len() > 1).then(|| view! { <nav class="pages no-print" aria-label="Páginas">{links}</nav> })
    }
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
        Role::Supervisor | Role::Admin => view! { <Redirect path="/resultados" /> }.into_any(),
        Role::Field => view! { <h1>"Tus visitas están en la app del teléfono"</h1> }.into_any(),
        Role::Lab => view! { <Redirect path="/laboratorio" /> }.into_any(),
    }
}

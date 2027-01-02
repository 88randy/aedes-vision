//! The frame around every screen of an organization.

use aedes_domain::access::{Me, Role};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::{
    components::{Redirect, Route, Router, Routes},
    hooks::{use_location, use_navigate},
    path,
};

use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::feedback::tell;
use crate::look::ChooseTheme;
use crate::words::{ChooseLanguage, t};
use crate::{
    State, api,
    blocks::Blocks,
    board::Assignments,
    brand::Brand,
    centers::Centers,
    coverage::Coverage,
    deeds::Deeds,
    dengue::Dengue,
    developer,
    help::{self, Help, HowTo},
    history::History,
    incidents::{IncidentDetail, Incidents},
    inventory::{Carried, LotPage, Move, Movements, QrCodes, StockPage, Supplies, SupplyPage, VoucherPage, Warehouses},
    lab::Lab,
    labels::Labels,
    leave::watch_back,
    live::Live,
    measures::number,
    messages::{MessageDetail, Messages},
    monitoring::Monitoring,
    motorcycles::{FuelReport, LoanPaper, MotorcycleDetail, Motorcycles},
    notices::Bell,
    organization::{Logo, OrganizationPage},
    palette::Palette,
    parts::{Icon, MAP, Shape, Skeleton, Work, initials, work},
    people::{People, role_name},
    person::{AccountPage, PersonPage},
    phones::Phones,
    points::Points,
    programme::ProgrammePage,
    releases::{Lots, PlanReleases, Releases},
    report::ReportPage,
    results::Results,
    reviews::{ReviewPage, Reviews, Rules},
    suppression::Suppression,
    territory::{ImportQuadrants, MapEditor, Quadrants},
    trail::{Step, Trail, watch_names},
    traps::{PaddlesPage, TrapsPage},
    visits::{NextStep, Visits},
    weather::Weather,
    wolbachia::{SamplePage, SamplesPage, ShipmentPage, ShipmentPaper, ShipmentsPage, Wolbachia},
};

#[component]
pub fn Shell(state: RwSignal<State>, me: Me) -> impl IntoView {
    let shared = Work::new(state, &me);
    provide_context(shared);
    provide_context(me.clone());
    // The menu is already in the language of the organization.
    untrack(|| shared.settle());
    let active = me.organizations.iter().find(|o| Some(o.id) == me.active_organization);
    let name = active.map(|o| o.name.clone()).unwrap_or_default();
    let other = me.is_developer.then(|| (developer::HOME, t!("Panel de desarrollo")));
    watch_back();
    // The first page already needs to know what day it is there.
    let is_ready = Memo::new(move |_| shared.centers.is_known());
    Effect::new(move |_| shared.settle());
    view! {
        <Router>
            <header class="bar">
                <div>
                    <button class="square menu" popovertarget="sections" aria-label=t!("Menú")><Icon path="M4 7h16M4 12h16M4 17h16" /></button>
                    <strong class="brand"><Logo />{name}</strong>
                    <Palette />
                    <Bell />
                    <Sections />
                    <Account state me role=role_name(shared.role) other />
                </div>
            </header>
            <main class="page">
                {move || {
                    if !is_ready.get() {
                        return view! { <Skeleton shape=Shape::Board /> }.into_any();
                    }
                    untrack(|| shared.settle());
                    view! { <Screens /> }.into_any()
                }}
            </main>
        </Router>
    }
}

pub fn leave(state: RwSignal<State>) {
    spawn_local(async move {
        // Staying signed in after pressing the button would be worse than an extra try.
        match api::post::<()>("/api/auth/logout", &()).await {
            Err(failure) if !failure.is("unauthenticated") => tell(failure.text()),
            _ => state.set(State::Out),
        }
    });
}

/// The name of the person, with what belongs to them behind it.
#[component]
pub fn Account(
    state: RwSignal<State>,
    me: Me,
    role: &'static str,
    /// The way to the other place where the person works. It starts again there.
    other: Option<(&'static str, &'static str)>,
) -> impl IntoView {
    let (person, email) = (me.display_name.clone(), me.email.clone());
    let several = me.organizations.len() > 1;
    let has_page = !me.organizations.is_empty();
    let switch = move |_| state.set(State::In(Me { active_organization: None, ..me.clone() }));
    let is_away = is_open(&window().location().pathname().unwrap_or_default(), developer::HOME);
    view! {
        <button class="account" popovertarget="account">
            <span class="avatar" aria-hidden="true">{initials(&person)}</span>
            <span class="two"><span>{person}</span><span class="soft">{role}</span></span>
        </button>
        <div class="account-menu" id="account" popover="auto" on:click=|_| close_menus()>
            <p class="soft">{email}</p>
            {has_page
                .then(|| {
                    let rel = is_away.then_some("external");
                    view! { <a href="/cuenta" rel=rel><Icon path=PERSON />{t!("Mi cuenta")}</a> <a href=help::HOME rel=rel><Icon path=help::ICON />{t!("Ayuda")}</a> }
                })}
            {other.map(|(href, name)| view! { <a href=href rel="external"><Icon path=CHANGE />{name}</a> })}
            {(several && !is_away)
                .then(|| view! { <button on:click=switch><Icon path=CHANGE />{t!("Cambiar organización")}</button> })}
            <button on:click=move |_| leave(state)><Icon path=LEAVE />{t!("Salir")}</button>
            // Choosing here must not close the menu, to see the change while choosing.
            <div class="looks" on:click=|event| event.stop_propagation()>
                <ChooseTheme />
                <ChooseLanguage nothing=t!("De la organización") />
            </div>
            // The development panel already has it at the top.
            {(!is_away).then(|| view! { <Brand wide=true /> })}
        </div>
    }
}

/// The menu works before the first page does. The router only writes the address of a link when it
/// replaces a page, so without this one the back button and reloading would go somewhere else.
fn catch_up() {
    let location = use_location();
    let (path, search) = (location.pathname.get_untracked(), location.search.get_untracked());
    if window().location().pathname().is_ok_and(|shown| shown != path) {
        let search = if search.is_empty() { search } else { format!("?{search}") };
        use_navigate()(&format!("{path}{search}"), Default::default());
    }
}

#[component]
fn Screens() -> impl IntoView {
    catch_up();
    watch_names();
    let role = work().role;
    view! {
                <div class="where no-print"><Trail home="/" steps=move |path| steps(role, path) /><HowTo /></div>
                <Pages />
                <Routes fallback=|| ()>
                    <Route path=path!("/") view=Start />
                    <Route path=path!("/programa") view=|| view! { <Only roles=PLANNERS><ProgrammePage /></Only> } />
                    <Route path=path!("/resultados") view=|| view! { <Only roles=PLANNERS><Results /></Only> } />
                    <Route path=path!("/wolbachia") view=|| view! { <Only roles=PLANNERS><Wolbachia /></Only> } />
                    <Route path=path!("/dengue") view=|| view! { <Only roles=PLANNERS><Dengue /></Only> } />
                    <Route path=path!("/cobertura") view=|| view! { <Only roles=PLANNERS><Coverage /></Only> } />
                    <Route path=path!("/manzanas") view=|| view! { <Only roles=PLANNERS><Blocks /></Only> } />
                    <Route path=path!("/supresion") view=|| view! { <Only roles=PLANNERS><Suppression /></Only> } />
                    <Route path=path!("/monitoreo") view=|| view! { <Only roles=PLANNERS><Monitoring /></Only> } />
                    <Route path=path!("/clima") view=|| view! { <Only roles=PLANNERS><Weather /></Only> } />
                    <Route path=path!("/reporte") view=|| view! { <Only roles=PLANNERS><ReportPage /></Only> } />
                    <Route path=path!("/revisar") view=|| view! { <Only roles=PLANNERS><Reviews /></Only> } />
                    <Route path=path!("/revisar/:visit") view=|| view! { <Only roles=PLANNERS><ReviewPage /></Only> } />
                    <Route path=path!("/incidencias") view=|| view! { <Only roles=PLANNERS><Incidents /></Only> } />
                    <Route
                        path=path!("/incidencias/:code")
                        view=|| view! { <Only roles=PLANNERS><IncidentDetail /></Only> }
                    />
                    <Route path=path!("/mensajes") view=|| view! { <Only roles=PLANNERS><Messages /></Only> } />
                    <Route path=path!("/mensajes/:id") view=|| view! { <Only roles=PLANNERS><MessageDetail /></Only> } />
                    <Route path=path!("/historial/:code?") view=|| view! { <Only roles=PLANNERS><History /></Only> } />
                    <Route path=path!("/historial/visita/:visit") view=|| view! { <Only roles=PLANNERS><ReviewPage /></Only> } />
                    <Route path=path!("/recorridos") view=|| view! { <Only roles=PLANNERS><Live /></Only> } />
                    <Route path=path!("/actividad") view=|| view! { <Only roles=ADMINS><Deeds /></Only> } />
                    <Route path=path!("/ajustes") view=|| view! { <Only roles=ADMINS><Rules /></Only> } />
                    <Route path=path!("/asignacion") view=|| view! { <Only roles=PLANNERS><Assignments /></Only> } />
                    <Route path=path!("/visitas") view=|| view! { <Only roles=PLANNERS><Visits /></Only> } />
                    <Route path=path!("/liberaciones") view=|| view! { <Only roles=PLANNERS><Releases /></Only> } />
                    <Route path=path!("/plan-liberaciones") view=|| view! { <Only roles=PLANNERS><PlanReleases /></Only> } />
                    <Route path=path!("/capsulas") view=|| view! { <Only roles=PLANNERS><Lots /></Only> } />
                    <Route path=path!("/puntos") view=|| view! { <Only roles=PLANNERS><Points /></Only> } />
                    <Route path=path!("/ovitrampas") view=|| view! { <Only roles=PLANNERS><TrapsPage /></Only> } />
                    <Route path=path!("/papeletas") view=|| view! { <Only roles=PLANNERS><PaddlesPage /></Only> } />
                    <Route path=path!("/mapa") view=|| view! { <Only roles=PLANNERS><MapEditor /></Only> } />
                    <Route path=path!("/cuadrantes") view=|| view! { <Only roles=PLANNERS><Quadrants /></Only> } />
                    <Route
                        path=path!("/cuadrantes/importar")
                        view=|| view! { <Only roles=ADMINS><ImportQuadrants /></Only> }
                    />
                    <Route path=path!("/existencias") view=|| view! { <Only roles=PLANNERS><StockPage /></Only> } />
                    <Route path=path!("/existencias/:code") view=|| view! { <Only roles=PLANNERS><LotPage /></Only> } />
                    <Route
                        path=path!("/existencias/registrar/:what")
                        view=|| view! { <Only roles=PLANNERS><Move /></Only> }
                    />
                    <Route
                        path=path!("/existencias/insumo/:id")
                        view=|| view! { <Only roles=PLANNERS><SupplyPage /></Only> }
                    />
                    <Route path=path!("/movimientos/:folio") view=|| view! { <Only roles=PLANNERS><VoucherPage /></Only> } />
                    <Route path=path!("/entregas") view=|| view! { <Only roles=PLANNERS><Carried /></Only> } />
                    <Route path=path!("/movimientos") view=|| view! { <Only roles=PLANNERS><Movements /></Only> } />
                    <Route path=path!("/insumos") view=|| view! { <Only roles=PLANNERS><Supplies /></Only> } />
                    <Route path=path!("/almacenes") view=|| view! { <Only roles=PLANNERS><Warehouses /></Only> } />
                    <Route path=path!("/codigos") view=|| view! { <Only roles=PLANNERS><QrCodes /></Only> } />
                    <Route path=path!("/motos") view=|| view! { <Only roles=PLANNERS><Motorcycles /></Only> } />
                    <Route path=path!("/motos/:id") view=|| view! { <Only roles=PLANNERS><MotorcycleDetail /></Only> } />
                    <Route path=path!("/motos/carta/:folio") view=|| view! { <Only roles=PLANNERS><LoanPaper /></Only> } />
                    <Route path=path!("/gasolina") view=|| view! { <Only roles=PLANNERS><FuelReport /></Only> } />
                    <Route path=path!("/laboratorio") view=|| view! { <Only roles=COUNTERS><Lab /></Only> } />
                    <Route path=path!("/muestras") view=|| view! { <Only roles=TESTS><SamplesPage /></Only> } />
                    <Route path=path!("/muestras/:id") view=|| view! { <Only roles=TESTS><SamplePage /></Only> } />
                    <Route path=path!("/envios") view=|| view! { <Only roles=TESTS><ShipmentsPage /></Only> } />
                    <Route path=path!("/envios/:id") view=|| view! { <Only roles=TESTS><ShipmentPage /></Only> } />
                    <Route path=path!("/envios/:id/lista") view=|| view! { <Only roles=TESTS><ShipmentPaper /></Only> } />
                    <Route path=path!("/etiquetas") view=|| view! { <Only roles=PLANNERS><Labels /></Only> } />
                    <Route path=path!("/telefonos") view=|| view! { <Only roles=ADMINS><Phones /></Only> } />
                    <Route path=path!("/personas") view=|| view! { <Only roles=PLANNERS><People /></Only> } />
                    <Route path=path!("/personas/:id") view=|| view! { <Only roles=PLANNERS><PersonPage /></Only> } />
                    <Route path=path!("/cuenta") view=AccountPage />
                    <Route path=path!("/ayuda") view=Help />
                    <Route path=path!("/organizacion") view=|| view! { <Only roles=ADMINS><OrganizationPage /></Only> } />
                    <Route path=path!("/centros") view=|| view! { <Only roles=ADMINS><Centers /></Only> } />
                    // Not in the fallback, where the router is still reading what this changes.
                    <Route path=path!("/*any") view=|| view! { <Redirect path="/" /> } />
                </Routes>
    }
}

const PERSON: &str = "M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM4.5 20.5a7.5 7.5 0 0 1 15 0";
const CHANGE: &str = "M7 4 3.5 7.5 7 11M4 7.5h13M17 13l3.5 3.5L17 20M20 16.5H7";
const LEAVE: &str = "M10 4H6a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h4M15 8l4 4-4 4M19 12H9";

type Page = (&'static str, &'static str);
type Section = (&'static str, &'static str, &'static [Role], Vec<Page>);

/// Each section with its icon and its pages. The first page opens with the section.
fn sections() -> Vec<Section> {
    vec![
        (
            t!("Resultados"),
            "M4 20V10M10 20V4M16 20v-7M21 20H3",
            PLANNERS,
            vec![
                ("/resultados", t!("Huevos")),
                ("/wolbachia", "Wolbachia"),
                ("/dengue", t!("Dengue")),
                ("/cobertura", t!("Cobertura")),
                ("/manzanas", t!("Manzanas")),
                ("/supresion", t!("Supresión")),
                ("/monitoreo", t!("Monitoreo")),
                ("/clima", t!("Clima")),
                ("/programa", t!("Panorama")),
                ("/reporte", t!("Reporte")),
            ],
        ),
        (
            t!("Por revisar"),
            "M12 4 3 20h18L12 4ZM12 10v4M12 17v.1",
            PLANNERS,
            vec![("/revisar", t!("Visitas")), ("/incidencias", t!("Incidencias"))],
        ),
        (
            t!("Historial"),
            "M4 5v5h5M4.6 14a8 8 0 1 0 1-7.6L4 10M12 8v4l3 2",
            PLANNERS,
            vec![("/historial", t!("Historial"))],
        ),
        (t!("Asignación"), "M4 5h4v14H4ZM10 5h4v9h-4ZM16 5h4v6h-4Z", PLANNERS, vec![("/asignacion", t!("Asignación"))]),
        (
            t!("Visitas"),
            "M12 21s7-6.2 7-11.5a7 7 0 0 0-14 0C5 14.8 12 21 12 21ZM12 7a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Z",
            PLANNERS,
            vec![("/visitas", t!("Plan")), ("/recorridos", t!("Recorridos"))],
        ),
        (
            t!("Liberaciones"),
            "M12 9v10M12 9a2 2 0 1 0 0-4 2 2 0 0 0 0 4ZM12 11C9 7 5 6 3 8c0 3 4 5 9 4M12 11c3-4 7-5 9-3 0 3-4 5-9 4M9 21l3-4 3 4",
            PLANNERS,
            vec![("/liberaciones", t!("Semana")), ("/plan-liberaciones", t!("Plan"))],
        ),
        (t!("Mensajes"), "M4 5h16v11H9l-5 4V5ZM8 9h8M8 12.5h5", PLANNERS, vec![("/mensajes", t!("Mensajes"))]),
        (
            t!("Laboratorio"),
            "M9 3h6M10 3v6l-5 9a2 2 0 0 0 1.8 3h10.4A2 2 0 0 0 19 18l-5-9V3M7.5 15h9",
            COUNTERS,
            vec![
                ("/laboratorio", t!("Conteo de huevos")),
                ("/muestras", t!("Muestras de mosquitos")),
                ("/envios", t!("Envíos")),
            ],
        ),
        (
            t!("Laboratorio"),
            "M9 3h6M10 3v6l-5 9a2 2 0 0 0 1.8 3h10.4A2 2 0 0 0 19 18l-5-9V3M7.5 15h9",
            &[Role::Supervisor],
            vec![("/muestras", t!("Muestras de mosquitos")), ("/envios", t!("Envíos"))],
        ),
        (
            t!("Inventario"),
            "M12 3 4 7v10l8 4 8-4V7l-8-4ZM4 7l8 4 8-4M12 11v10M8 5l8 4",
            PLANNERS,
            vec![
                ("/existencias", t!("Existencias")),
                ("/capsulas", t!("Cápsulas")),
                ("/entregas", t!("Entregas")),
                ("/movimientos", t!("Movimientos")),
                ("/insumos", t!("Insumos")),
                ("/almacenes", t!("Almacenes")),
                ("/codigos", t!("Códigos QR")),
            ],
        ),
        (
            t!("Motos"),
            "M6 13a4 4 0 1 0 0 8 4 4 0 0 0 0-8ZM18 13a4 4 0 1 0 0 8 4 4 0 0 0 0-8ZM6 17h6l4-7h-6l-3 3M16 10l-2-4h3M16 10l2 3",
            PLANNERS,
            vec![("/motos", t!("Motos")), ("/gasolina", t!("Gasolina"))],
        ),
        (
            t!("Territorio"),
            MAP,
            PLANNERS,
            vec![
                ("/mapa", t!("Mapa")),
                ("/cuadrantes", t!("Cuadrantes")),
                ("/puntos", t!("Puntos")),
                ("/ovitrampas", t!("Ovitrampas")),
                ("/papeletas", t!("Papeletas")),
                ("/etiquetas", t!("Etiquetas")),
            ],
        ),
        (
            t!("Organización"),
            "M4 20V6l8-3v17M12 9h8v11M2 20h20M7 9v.1M7 13v.1M16 13v.1",
            ADMINS,
            vec![
                ("/personas", t!("Personas")),
                ("/telefonos", t!("Teléfonos")),
                ("/centros", t!("Centros")),
                ("/organizacion", t!("Datos generales")),
                ("/ajustes", t!("Ajustes")),
                ("/actividad", t!("Actividad")),
            ],
        ),
        (
            t!("Personas"),
            "M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM2 21a7 7 0 0 1 14 0M16 3.5a4 4 0 0 1 0 7M18 14.5a7 7 0 0 1 4 6.5",
            &[Role::Supervisor],
            vec![("/personas", t!("Personas"))],
        ),
    ]
}

/// The sections go from what is looked at, to what is done in the week, to what is needed for it.
fn group(first: &str) -> Option<&'static str> {
    match first {
        "/asignacion" => Some(t!("Semana")),
        "/existencias" => Some(t!("Recursos")),
        _ => None,
    }
}

/// Every page this role can open: its icon, its name, its section and its address.
pub fn places(role: Role) -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let mut all: Vec<_> = sections()
        .into_iter()
        .filter(|(_, _, roles, _)| roles.contains(&role))
        .flat_map(|(title, icon, _, pages)| pages.into_iter().map(move |(href, name)| (icon, name, title, href)))
        .collect();
    all.push((PERSON, t!("Mi cuenta"), t!("Mi cuenta"), "/cuenta"));
    all.push((help::ICON, t!("Ayuda"), t!("Ayuda"), help::HOME));
    all
}

/// The section and the page of an address. One is enough when both say the same.
fn steps(role: Role, path: &str) -> Vec<Step> {
    match path {
        "/cuenta" => return vec![(t!("Mi cuenta").to_owned(), "/cuenta")],
        help::HOME => return vec![(t!("Ayuda").to_owned(), help::HOME)],
        _ => {}
    }
    let mut open = sections().into_iter().filter(|(_, _, roles, _)| roles.contains(&role));
    let found = open.find_map(|(title, _, _, pages)| {
        let page = pages.iter().copied().find(|(href, _)| is_open(path, href))?;
        Some((title, pages[0].0, page))
    });
    let Some((title, first, (href, name))) = found else { return Vec::new() };
    let mut steps = vec![(title.to_owned(), first)];
    if title == name {
        steps[0].1 = href;
    } else {
        steps.push((name.to_owned(), href));
    }
    steps
}

pub fn is_open(path: &str, page: &str) -> bool {
    path == page || path.strip_prefix(page).is_some_and(|rest| rest.starts_with('/'))
}

#[component]
fn Sections() -> impl IntoView {
    let work = work();
    let path = use_location().pathname;
    keep_in_sight(path);
    let links = sections()
        .into_iter()
        .filter(|(_, _, roles, _)| roles.contains(&work.role))
        .map(|(title, icon, _, pages)| {
            let first = pages[0].0;
            let current = move || pages.iter().any(|(href, _)| is_open(&path.get(), href)).then_some("page");
            let waiting = move || {
                let count = work.problems.value().unwrap_or(0) + work.incidents.value().map_or(0, |open| open.total);
                (first == "/revisar" && count > 0)
                    .then(|| view! { <span class="count">{number(count as usize)}</span> })
            };
            view! {
                {group(first).map(|name| view! { <span class="group" aria-hidden="true">{name}</span> })}
                <a href=first aria-current=current><Icon path=icon />{title} {waiting}</a>
            }
        })
        .collect_view();
    view! { <nav id="sections" popover="auto" aria-label=t!("Secciones") on:click=|_| close_menus()>{links}</nav> }
}

/// A menu that opens over the page is done once something in it was chosen.
pub fn close_menus() {
    for menu in ["#sections:popover-open", "#account:popover-open", "#notices:popover-open"] {
        let menu = document().query_selector(menu).ok().flatten();
        if let Some(menu) = menu.and_then(|menu| menu.dyn_into::<HtmlElement>().ok()) {
            let _ = menu.hide_popover();
        }
    }
}

/// On a phone the pages of a section are wider than the screen, so they move to where the person is.
fn keep_in_sight(path: Memo<String>) {
    Effect::new(move |_| {
        path.track();
        request_animation_frame(|| {
            let find = |what: &str| document().query_selector(what).ok().flatten();
            if let (Some(menu), Some(link)) = (find(".pages"), find(".pages [aria-current]")) {
                let ahead = link.get_bounding_client_rect().left() - menu.get_bounding_client_rect().left();
                menu.set_scroll_left(menu.scroll_left() + ahead as i32 - 24);
            }
        });
    });
}

/// The pages of the section on screen, when it has several.
#[component]
fn Pages() -> impl IntoView {
    let role = work().role;
    let path = use_location().pathname;
    move || {
        let path = path.get();
        let (_, _, _, pages) = sections()
            .into_iter()
            .find(|(_, _, roles, pages)| roles.contains(&role) && pages.iter().any(|(href, _)| is_open(&path, href)))?;
        let links = pages
            .iter()
            .map(|&(href, text)| view! { <a href=href aria-current=is_open(&path, href).then_some("page")>{text}</a> })
            .collect_view();
        (pages.len() > 1).then(|| view! { <nav class="pages no-print" aria-label=t!("Páginas")>{links}</nav> })
    }
}

const PLANNERS: &[Role] = &[Role::Supervisor, Role::Admin];
const COUNTERS: &[Role] = &[Role::Lab, Role::Admin];
const TESTS: &[Role] = &[Role::Lab, Role::Supervisor, Role::Admin];
const ADMINS: &[Role] = &[Role::Admin];

/// Everything else belongs to a center, and has nothing to show until there is one.
const WITHOUT_CENTER: &[&str] =
    &["/resultados", "/historial", "/personas", "/telefonos", "/centros", "/organizacion", "/ajustes", "/actividad"];

/// Sends people without the role to their first screen. The server checks it as well.
#[component]
fn Only(roles: &'static [Role], children: ChildrenFn) -> impl IntoView {
    let work = work();
    if !roles.contains(&work.role) {
        return view! { <Redirect path="/" /> }.into_any();
    }
    let path = use_location().pathname.get_untracked();
    let needs_center = !WITHOUT_CENTER.iter().any(|page| path.starts_with(page));
    let is_missing = Memo::new(move |_| needs_center && work.centers.value().is_some() && work.center().is_none());
    let title = sections().into_iter().find(|(.., pages)| pages.iter().any(|(page, _)| is_open(&path, page)));
    let title = title.map(|(title, ..)| title);
    view! {
        {move || if is_missing.get() {
            view! {
                <header class="title"><h1>{title}</h1></header>
                <NextStep text=t!("Para empezar, agrega un centro.") href="/centros" link=t!("Ir a Centros") />
            }
            .into_any()
        } else {
            children().into_any()
        }}
    }
    .into_any()
}

#[component]
fn Start() -> impl IntoView {
    match work().role {
        Role::Supervisor | Role::Admin => view! { <Redirect path="/resultados" /> }.into_any(),
        Role::Field => view! { <h1>{t!("Tus visitas están en la app del teléfono")}</h1> }.into_any(),
        Role::Lab => view! { <Redirect path="/laboratorio" /> }.into_any(),
    }
}

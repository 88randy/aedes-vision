//! The panel of the development team: the organizations, who enters them first, and the team itself.

mod announcements;
mod versions;

use aedes_domain::{
    access::Me,
    developer::{Client, ClientDetail, Contact, CreatedClient, Developer, Joining, NewClient, Team},
    people::{Invitation, NewLink, Person},
    region::Region,
};
use leptos::prelude::*;
use leptos_router::{
    components::{Redirect, Route, Router, Routes},
    hooks::{use_location, use_navigate, use_params_map},
    path,
};

use crate::words::{self, t};
use crate::{
    State, api,
    brand::Brand,
    dates,
    dates::{day_of, full, moment},
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, Search},
    measures::{count, number},
    organization::{Fields, RegionFields},
    parts::{Form, Icon, Nothing, Panel, Remote, Sending, TextField, initials, matches, remote},
    people::Link,
    region,
    shell::{Account, close_menus, is_open},
    trail::{Step, Trail, name_page, watch_names},
};

pub const HOME: &str = "/desarrollo";
const COMPANIES: &str = "/desarrollo/empresas";
const VERSIONS: &str = "/desarrollo/versiones";
const NOTICES: &str = "/desarrollo/avisos";
const TEAM: &str = "/desarrollo/equipo";

/// Whoever also works in an organization goes from one place to the other from the menu of the account.
pub fn is_here(me: &Me) -> bool {
    let path = window().location().pathname().unwrap_or_default();
    me.is_developer && (me.organizations.is_empty() || is_open(&path, HOME))
}

#[derive(Clone, Copy)]
struct Shared(RwSignal<State>);

fn state() -> RwSignal<State> {
    expect_context::<Shared>().0
}

#[component]
pub fn DeveloperPanel(state: RwSignal<State>, me: Me) -> impl IntoView {
    provide_context(Shared(state));
    watch_names();
    provide_context(me.clone());
    // There is no organization to take the country and the clock from.
    region::enter(&Region { language: words::language(), ..Region::default() }, None, None);
    let back = (!me.organizations.is_empty()).then(|| ("/", t!("Volver a mi organización")));
    view! {
        <Router>
            <header class="bar">
                <div>
                    <button class="square menu" popovertarget="sections" aria-label=t!("Menú")><Icon path="M4 7h16M4 12h16M4 17h16" /></button>
                    <Brand wide=true />
                    <strong class="brand">{t!("Desarrollo")}</strong>
                    <Sections />
                    <Account state me role=t!("Equipo de desarrollo") other=back />
                </div>
            </header>
            <main class="page">
                <Trail home=COMPANIES steps />
                <Routes fallback=|| ()>
                    <Route path=path!("/desarrollo/empresas") view=Companies />
                    <Route path=path!("/desarrollo/empresas/:id") view=Company />
                    <Route path=path!("/desarrollo/versiones") view=versions::Versions />
                    <Route path=path!("/desarrollo/versiones/:id") view=versions::Version />
                    <Route path=path!("/desarrollo/avisos") view=announcements::Announcements />
                    <Route path=path!("/desarrollo/equipo") view=TeamPage />
                    <Route path=path!("/*any") view=|| view! { <Redirect path=COMPANIES /> } />
                </Routes>
            </main>
        </Router>
    }
}

fn steps(path: &str) -> Vec<Step> {
    let pages =
        [(t!("Empresas"), COMPANIES), (t!("Versiones"), VERSIONS), (t!("Avisos"), NOTICES), (t!("Equipo"), TEAM)];
    pages.into_iter().filter(|(_, href)| is_open(path, href)).map(|(name, href)| (name.to_owned(), href)).collect()
}

#[component]
fn Sections() -> impl IntoView {
    let path = use_location().pathname;
    let links = [
        (COMPANIES, t!("Empresas"), "M4 20V6l8-3v17M12 9h8v11M2 20h20M7 9v.1M7 13v.1M16 13v.1"),
        (VERSIONS, t!("Versiones"), "M8 3h8a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM12 15V9M9.5 11.5 12 9l2.5 2.5"),
        (NOTICES, t!("Avisos"), "M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15L6 16ZM10 21h4"),
        (
            TEAM,
            t!("Equipo"),
            "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7ZM3 20a6 6 0 0 1 12 0M16 4.5a3.5 3.5 0 0 1 0 6.3M17.5 14.4A6 6 0 0 1 21 20",
        ),
    ]
    .map(|(href, title, icon)| {
        let current = move || is_open(&path.get(), href).then_some("page");
        view! { <a href=href aria-current=current><Icon path=icon />{title}</a> }
    });
    view! {
        <nav id="sections" popover="auto" aria-label=t!("Secciones") on:click=|_| close_menus()>{links.collect_view()}</nav>
    }
}

#[component]
fn Companies() -> impl IntoView {
    let companies: Remote<Vec<Client>> = remote(state(), || Some("/api/developer/organizations".to_owned()));
    let [text, state] = ["text", "state"].map(Filter::new);
    let filters = Filters::new([text, state]);
    let adding = RwSignal::new(false);
    view! {
           <header class="title">
               <h1>{t!("Empresas")}</h1>
               <button class="primary" on:click=move |_| adding.set(true)>{t!("Crear empresa")}</button>
           </header>
           {companies
               .show(move |companies| {
                   if companies.is_empty() {
                       return view! { <Nothing text=t!("Crea la primera empresa e invita a quien la va a administrar.") /> }.into_any();
                   }
                   let companies = StoredValue::new(companies);
                   let rows = move || {
                       let (search, state) = (text.get(), state.get());
                       let takes = |company: &&Client| {
                           let is_there = match state.as_str() {
                               "active" => company.suspended_at.is_none(),
                               "suspended" => company.suspended_at.is_some(),
                               "alone" => company.admins == 0,
                               _ => true,
                           };
                           is_there && matches(&search, &company.name, "")
                       };
                       let shown: Vec<_> = companies.with_value(|all| all.iter().filter(takes).cloned().collect());
                       if shown.is_empty() {
                           return view! { <Nothing text=t!("Ninguna empresa coincide.") /> }.into_any();
                       }
                       let rows = shown
                       .into_iter()
                       .map(|company| {
                           let size = format!(
                               "{}, {}",
                               count(company.people as usize, t!("persona"), t!("personas")),
                               count(company.phones as usize, t!("teléfono"), t!("teléfonos")),
                           );
                           view! {
                               <li>
                                   <a class="row" href=format!("{COMPANIES}/{}", company.id)>
                                       <span class="two"><span>{company.name.clone()}</span><span class="soft">{size}</span></span>
                                       <span class="end">
                                           {status(&company)}
                                           <span class="soft">{match company.last_seen_at {
    Some(at) => t!("Última conexión: {}", dates::moment(at)),
    None => t!("Creada el {}", dates::full(dates::day_of(company.created_at))),
    }}</span>
                                       </span>
                                   </a>
                               </li>
                           }
                       })
                       .collect_view();
                       view! { <ul class="rows">{rows}</ul> }.into_any()
                   };
                   view! {
                       <FilterBar filters>
                           <Search filter=text label=t!("Buscar empresa") placeholder=t!("Nombre de la empresa") />
                           <Few label=t!("Estado") filter=state any=t!("Todas") options=[("active", t!("Activas")), ("suspended", t!("En pausa")), ("alone", t!("Sin administrador"))] />
                       </FilterBar>
                       {rows}
                   }
                       .into_any()
               })}
           <Show when=move || adding.get()>
               <Create close=Callback::new(move |()| adding.set(false)) />
           </Show>
       }
}

/// Only what is out of the ordinary.
fn status(company: &Client) -> impl IntoView + use<> {
    let text = match company {
        Client { suspended_at: Some(_), .. } => Some(t!("En pausa")),
        Client { admins: 0, .. } => Some(t!("Sin administrador")),
        _ => None,
    };
    text.map(|text| view! { <span class="badge">{text}</span> })
}

#[component]
fn Create(close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(state());
    let fields = Fields::of_this_device();
    let (name, email) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let created = RwSignal::new(None::<CreatedClient>);
    let navigate = use_navigate();
    // Closing after creating goes to the new one, where the invitation waits.
    let leave = Callback::new(move |()| {
        close.run(());
        if let Some(new) = created.get_untracked() {
            navigate(&format!("{COMPANIES}/{}", new.id), Default::default());
        }
    });
    let submit = move || {
        let admin = Contact { email: email.get_untracked(), display_name: name.get_untracked() };
        let body = NewClient { organization: fields.read(), admin };
        sending.run(async move { api::post("/api/developer/organizations", &body).await }, move |new| {
            created.set(Some(new));
            tell(t!("Empresa creada"));
        });
    };
    view! {
        <Panel title=t!("Crear empresa") close=leave>
            {move || match created.get() {
                Some(new) => view! { <Invited token=new.token name=name.get_untracked() /> }.into_any(),
                None => view! {
                    <Form sending action=t!("Crear empresa") submit>
                        <RegionFields fields is_brief=true />
                        <section class="stack" aria-label=t!("Quién la administra")>
                            <h3>{t!("Quién la administra")}</h3>
                            <TextField label=t!("Nombre de la persona") value=name />
                            <TextField label=t!("Correo") value=email kind="email" />
                        </section>
                    </Form>
                }
                .into_any(),
            }}
        </Panel>
    }
}

#[component]
fn Invited(token: String, name: String) -> impl IntoView {
    let days = t!("El enlace sirve una vez y vence en 7 días.");
    view! { <Link token text=t!("Envía este enlace a {}. {days}", name) /> }
}

#[derive(Clone)]
enum Open {
    Invite,
    Admin(Person),
    Invitation(Invitation),
    Pause,
}

#[component]
fn Company() -> impl IntoView {
    let params = use_params_map();
    let path =
        Signal::derive(move || format!("/api/developer/organizations/{}", params.read().get("id").unwrap_or_default()));
    let company: Remote<ClientDetail> = remote(state(), move || Some(path.get()));
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| open.set(None));
    let sending = Sending::new(state());
    let resume = move |_| {
        let path = format!("{}/resume", path.get_untracked());
        sending.run(async move { api::post::<()>(&path, &()).await }, move |()| {
            company.reload();
            tell(t!("Empresa reactivada"));
        });
    };
    view! {
        {company
            .show(move |detail| {
                let ClientDetail { client, admin_list, invitations } = detail;
                let is_paused = client.suspended_at.is_some();
                let paused = client.suspended_at.map(|at| {
                    let day = full(day_of(at));
                    let text = t!("En pausa desde el {day}. Nadie puede entrar ni enviar visitas. Todo sigue guardado.");
                    view! { <p class="card">{text}</p> }
                });
                let state = status(&client);
                name_page(client.name.clone());
                view! {
                    <header class="title">
                        <div class="two">
                            <h1>{client.name.clone()}</h1>
                            <span class="chips">
                                <span class="soft">{t!("Creada el {}", full(day_of(client.created_at)))}</span>
                                {state}
                            </span>
                        </div>
                        {if is_paused {
                            view! { <button class="primary" disabled=sending.busy on:click=resume>{t!("Reactivar empresa")}</button> }
                                .into_any()
                        } else {
                            view! {
                                <span class="actions">
                                    <button class="quiet" on:click=move |_| open.set(Some(Open::Pause))>{t!("Pausar empresa")}</button>
                                    <button class="primary" on:click=move |_| open.set(Some(Open::Invite))>{t!("Invitar administrador")}</button>
                                </span>
                            }
                                .into_any()
                        }}
                    </header>
                    {paused}
                    <Show when=move || !sending.message.get().is_empty()>
                        <p class="message" role="alert">{sending.message}</p>
                    </Show>
                    <dl class="figures">
                        <div class="figure"><dt class="soft">{t!("Personas con acceso")}</dt><dd><strong>{number(client.people as usize)}</strong></dd></div>
                        <div class="figure"><dt class="soft">{t!("Teléfonos conectados")}</dt><dd><strong>{number(client.phones as usize)}</strong></dd></div>
                        <div class="figure">
                            <dt class="soft">{t!("Última señal de un teléfono")}</dt>
                            <dd><strong>{client.last_seen_at.map_or(t!("Ninguna").to_owned(), moment)}</strong></dd>
                        </div>
                    </dl>
                    <section class="stack">
                        <h2>{t!("Quién la administra")}</h2>
                        {if admin_list.is_empty() && invitations.is_empty() {
                            view! { <Nothing text=t!("Nadie puede entrar todavía. Invita a quien la va a administrar.") /> }.into_any()
                        } else {
                            let waiting = invitations
                                .into_iter()
                                .map(|i| {
                                    let (name, email) = (i.display_name.clone(), i.email.clone());
                                    let choose = move |_| open.set(Some(Open::Invitation(i.clone())));
                                    view! { <li><button class="row" on:click=choose><Who name email badge=t!("Invitación enviada") /></button></li> }
                                })
                                .collect_view();
                            let admins = admin_list
                                .into_iter()
                                .map(|p| {
                                    let (name, email) = (p.display_name.clone(), p.email.clone());
                                    if !p.is_active {
                                        return view! { <li class="row"><Who name email badge=t!("Sin acceso") /></li> }.into_any();
                                    }
                                    let choose = move |_| open.set(Some(Open::Admin(p.clone())));
                                    view! { <li><button class="row" on:click=choose><Who name email /></button></li> }.into_any()
                                })
                                .collect_view();
                            view! { <ul class="rows">{waiting}{admins}</ul> }.into_any()
                        }}
                    </section>
                }
            })}
        {move || {
            let path = path.get_untracked();
            let done = Callback::new(move |()| company.reload());
            open.get()
                .map(|which| match which {
                    Open::Invite => {
                        view! { <Invite title=t!("Invitar administrador") path=format!("{path}/admins") done close /> }.into_any()
                    }
                    Open::Admin(person) => view! { <Recover person path close /> }.into_any(),
                    Open::Invitation(i) => {
                        let path = format!("{path}/invitations/{}/cancel", i.id);
                        view! { <Waiting name=i.display_name path done close /> }.into_any()
                    }
                    Open::Pause => view! {
                        <Confirm
                            title=t!("Pausar empresa")
                            text=t!("Nadie de esta empresa podrá entrar, y sus teléfonos guardan las visitas hasta que la reactives. No se borra nada.")
                            path=format!("{path}/suspend")
                            told=t!("Empresa en pausa")
                            done
                            close
                        />
                    }
                    .into_any(),
                })
        }}
    }
}

#[component]
fn Who(name: String, email: String, #[prop(optional)] badge: &'static str) -> impl IntoView {
    view! {
        <span class="with-face">
            <span class="avatar" aria-hidden="true">{initials(&name)}</span>
            <span class="two"><span>{name}</span><span class="soft">{email}</span></span>
        </span>
        <span class="end">{(!badge.is_empty()).then(|| view! { <span class="badge">{badge}</span> })}</span>
    }
}

/// The same for an organization and for the team. An account that already exists may join at once, without a link.
#[component]
fn Invite(title: &'static str, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(state());
    let (name, email) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let link = RwSignal::new(None::<String>);
    let path = StoredValue::new(path);
    let submit = move || {
        let body = Contact { email: email.get_untracked(), display_name: name.get_untracked() };
        let path = path.get_value();
        sending.run(async move { api::post::<Joining>(&path, &body).await }, move |new| {
            done.run(());
            if new.token.is_none() {
                close.run(());
                tell(t!("Ya tenía cuenta, así que entró al equipo"));
            }
            link.set(new.token);
        });
    };
    view! {
        <Panel title close>
            {move || match link.get() {
                Some(token) => view! { <Invited token name=name.get_untracked() /> }.into_any(),
                None => view! {
                    <Form sending action=t!("Crear invitación") submit>
                        <TextField label=t!("Nombre") value=name />
                        <TextField label=t!("Correo") value=email kind="email" />
                    </Form>
                }
                .into_any(),
            }}
        </Panel>
    }
}

#[component]
fn Waiting(name: String, path: String, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let text = t!("Todavía no usa su enlace. Si lo perdió, invita a la misma persona otra vez y recibirás uno nuevo.");
    view! { <Confirm title=name action=t!("Cancelar invitación") text path told=t!("Invitación cancelada") done close /> }
}

/// One question with one answer.
#[component]
fn Confirm(
    #[prop(into)] title: String,
    /// The text of the button, when it is not the title.
    #[prop(optional, into)]
    action: Option<String>,
    text: &'static str,
    path: String,
    told: &'static str,
    done: Callback<()>,
    close: Callback<()>,
) -> impl IntoView {
    let sending = Sending::new(state());
    let path = StoredValue::new(path);
    let submit = move || {
        let path = path.get_value();
        sending.run(async move { api::post::<()>(&path, &()).await }, move |()| {
            done.run(());
            close.run(());
            tell(told);
        });
    };
    let action = action.unwrap_or_else(|| title.clone());
    view! { <Panel title close><Form sending action submit><p>{text}</p></Form></Panel> }
}

#[component]
fn Recover(person: Person, path: String, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(state());
    let link = RwSignal::new(None::<String>);
    let path = StoredValue::new(format!("{path}/admins/{}/recovery", person.id));
    let submit = move || {
        let path = path.get_value();
        sending.run(async move { api::post::<NewLink>(&path, &()).await }, move |new| link.set(Some(new.token)));
    };
    view! {
        <Panel title=person.display_name close>
            {move || match link.get() {
                Some(token) => {
                    let text = t!(
                        "Envía este enlace a la persona para que elija una contraseña nueva. Sirve una vez y vence en 1 día."
                    );
                    view! { <Link token text=text.to_owned() /> }.into_any()
                }
                None => view! {
                    <Form sending action=t!("Crear enlace para recuperar la cuenta") submit>
                        <p>{t!("Para cuando perdió su contraseña o su teléfono y nadie más de su empresa puede ayudarle.")}</p>
                    </Form>
                }
                .into_any(),
            }}
        </Panel>
    }
}

#[derive(Clone)]
enum Member {
    New,
    Joined(Developer),
    Invited(Developer),
}

#[component]
fn TeamPage() -> impl IntoView {
    let me: Me = expect_context();
    let team: Remote<Team> = remote(state(), || Some("/api/developer/team".to_owned()));
    let open = RwSignal::new(None::<Member>);
    let close = Callback::new(move |()| open.set(None));
    let done = Callback::new(move |()| team.reload());
    view! {
        <header class="title">
            <h1>{t!("Equipo")}</h1>
            <button class="primary" on:click=move |_| open.set(Some(Member::New))>{t!("Agregar persona")}</button>
        </header>
        <p class="soft">{t!("Crea empresas, ayuda a quien las administra y manda las versiones de la app. No ve el trabajo de ninguna.")}</p>
        {team
            .show(move |team| {
                let waiting = team
                    .invitations
                    .into_iter()
                    .map(|d| {
                        let (name, email) = (d.display_name.clone(), d.email.clone());
                        let choose = move |_| open.set(Some(Member::Invited(d.clone())));
                        view! { <li><button class="row" on:click=choose><Who name email badge=t!("Invitación enviada") /></button></li> }
                    })
                    .collect_view();
                let people = team
                    .people
                    .into_iter()
                    .map(|d| {
                        let (name, email) = (d.display_name.clone(), d.email.clone());
                        if d.id == me.id {
                            return view! { <li class="row"><Who name email badge=t!("Tú") /></li> }.into_any();
                        }
                        let choose = move |_| open.set(Some(Member::Joined(d.clone())));
                        view! { <li><button class="row" on:click=choose><Who name email /></button></li> }.into_any()
                    })
                    .collect_view();
                view! { <ul class="rows">{waiting}{people}</ul> }
            })}
        {move || {
            open.get()
                .map(|which| match which {
                    Member::New => {
                        view! { <Invite title=t!("Agregar persona") path="/api/developer/team".to_owned() done close /> }.into_any()
                    }
                    Member::Invited(d) => {
                        let path = format!("/api/developer/team/invitations/{}/cancel", d.id);
                        view! { <Waiting name=d.display_name path done close /> }.into_any()
                    }
                    Member::Joined(d) => view! {
                        <Confirm
                            title=d.display_name
                            action=t!("Quitar del equipo")
                            text=t!("Ya no podrá entrar al panel de desarrollo. Conserva su cuenta y las empresas donde trabaja.")
                            path=format!("/api/developer/team/{}/remove", d.id)
                            told=t!("Ya no está en el equipo")
                            done
                            close
                        />
                    }
                    .into_any(),
                })
        }}
    }
}

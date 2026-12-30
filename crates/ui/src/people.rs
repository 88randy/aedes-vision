use aedes_domain::{
    access::Role,
    people::{Invitation, NewInvitation, NewLink, People as Everyone, Person, PersonChange},
};
use leptos::{prelude::*, task::spawn_local};
use uuid::Uuid;
use wasm_bindgen_futures::JsFuture;

use crate::picker::{Choice, Picker};
use crate::words::t;
use crate::{
    api,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, Search},
    parts::{Check, Form, Nothing, Panel, Remote, Sending, TextField, initials, matches, remote, work},
};

fn roles() -> [(Role, &'static str, &'static str); 4] {
    [
        (Role::Field, t!("Campo"), t!("Visita los puntos con el teléfono")),
        (Role::Lab, t!("Laboratorio"), t!("Recibe bolsas y cuenta huevos")),
        (Role::Supervisor, t!("Supervisión"), t!("Asigna visitas y revisa resultados")),
        (Role::Admin, t!("Administración"), t!("Administra centros, personas y puntos")),
    ]
}

pub fn role_name(role: Role) -> &'static str {
    roles().iter().find(|(r, ..)| *r == role).map_or("", |(_, name, _)| name)
}

#[derive(Clone)]
enum Open {
    Invite,
    Invitation(Invitation),
}

#[component]
pub fn People() -> impl IntoView {
    let everyone: Remote<Everyone> = remote(work().state, || Some("/api/people".to_owned()));
    let open = RwSignal::new(None::<Open>);
    let close = Callback::new(move |()| open.set(None));
    let [text, role, center, state] = ["text", "role", "center", "state"].map(Filter::new);
    let filters = Filters::new([text, role, center, state]);
    let centers = Signal::derive(move || {
        work().active_centers().into_iter().map(|c| Choice::new(c.id, c.name)).collect::<Vec<_>>()
    });
    let profiles: Vec<_> = roles().iter().map(|(role, name, _)| (role.as_str(), *name)).collect();
    let is_role = move |of: Role| role.get().is_empty() || role.get() == of.as_str();
    view! {
        <header class="title">
            <h1>{t!("Personas")}</h1>
            {work()
                .is_admin()
                .then(|| view! { <button class="primary" on:click=move |_| open.set(Some(Open::Invite))>{t!("Invitar persona")}</button> })}
        </header>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar persona") placeholder=t!("Nombre o correo") />
            <Few label=t!("Perfil") filter=role options=profiles />
            <Show when=move || centers.with(|centers| centers.len() > 1)>
                <Picker label=t!("Centro") choices=centers value=center.value() pick=Callback::new(move |id: String| center.set(id)) empty=t!("Todos") clears=true />
            </Show>
            <Few label=t!("Estado") filter=state any=t!("Todas") options=[("active", t!("Con acceso")), ("inactive", t!("Sin acceso")), ("invited", t!("Invitadas"))] />
        </FilterBar>
        {everyone.show(move |Everyone { members, invitations }| {
            let all = StoredValue::new((members, invitations));
            move || {
            let (mut members, mut invitations) = all.get_value();
            let (search, center, state) = (text.get(), center.get(), state.get());
            members.retain(|p| {
                matches(&search, &p.display_name, &p.email)
                    && is_role(p.role)
                    && (center.is_empty() || p.role.covers_every_center() || p.center_ids.iter().any(|id| id.to_string() == center))
                    && match state.as_str() {
                        "active" => p.is_active,
                        "inactive" => !p.is_active,
                        "invited" => false,
                        _ => true,
                    }
            });
            // An invitation does not say its centers here.
            invitations.retain(|i| {
                matches(&search, &i.display_name, &i.email)
                    && is_role(i.role)
                    && center.is_empty()
                    && matches!(state.as_str(), "" | "invited")
            });
            if members.is_empty() && invitations.is_empty() {
                return view! { <Nothing text=t!("Ninguna persona coincide.") /> }.into_any();
            }
            let members = members
                .into_iter()
                .map(|person| {
                    view! {
                        <li>
                            <a class="row" href=format!("/personas/{}", person.id)>
                                <Who
                                    name=person.display_name
                                    email=person.email
                                    role=person.role
                                    badge=if person.is_active { "" } else { t!("Sin acceso") }
                                />
                            </a>
                        </li>
                    }
                })
                .collect_view();
            let invitations = invitations
                .into_iter()
                .map(|invitation| {
                    let edit = invitation.clone();
                    view! {
                        <li>
                            <button class="row" on:click=move |_| open.set(Some(Open::Invitation(edit.clone())))>
                                <Who
                                    name=invitation.display_name
                                    email=invitation.email
                                    role=invitation.role
                                    badge=t!("Invitación enviada")
                                />
                            </button>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="rows">{invitations}{members}</ul> }.into_any()
            }
        })}
        {move || {
            open.get()
                .map(|which| match which {
                    Open::Invite => view! { <Invite everyone close /> }.into_any(),
                    Open::Invitation(invitation) => view! { <Pending invitation everyone close /> }.into_any(),
                })
        }}
    }
}

#[component]
fn Who(name: String, email: String, role: Role, badge: &'static str) -> impl IntoView {
    view! {
        <span class="with-face">
            <span class="avatar" aria-hidden="true">{initials(&name)}</span>
            <span class="two"><span>{name}</span><span class="soft">{email}</span></span>
        </span>
        <span class="end">
            {(!badge.is_empty()).then(|| view! { <span class="badge">{badge}</span> })}
            <span class="soft">{role_name(role)}</span>
        </span>
    }
}

/// Role and centers, the same when inviting and when editing.
#[component]
fn Access(role: RwSignal<Role>, centers: RwSignal<Vec<Uuid>>) -> impl IntoView {
    let work = work();
    let roles = roles()
        .iter()
        .map(|(value, name, about)| {
            let value = *value;
            view! {
                <label class="check">
                    <input type="radio" name="role" prop:checked=move || role.get() == value on:change=move |_| role.set(value) />
                    <span class="two"><span>{*name}</span><span class="soft">{*about}</span></span>
                </label>
            }
        })
        .collect_view();
    let choices = move || {
        work.active_centers()
            .into_iter()
            .map(|center| {
                let id = center.id;
                let change = Callback::new(move |on| {
                    centers.update(|list| {
                        list.retain(|c| *c != id);
                        if on {
                            list.push(id);
                        }
                    });
                });
                view! { <Check label=center.name checked=Signal::derive(move || centers.get().contains(&id)) change /> }
            })
            .collect_view()
    };
    view! {
        <fieldset><legend>{t!("Qué hace")}</legend>{roles}</fieldset>
        <Show when=move || !role.get().covers_every_center()>
            <fieldset><legend>{t!("Dónde trabaja")}</legend>{choices}</fieldset>
        </Show>
    }
}

#[component]
fn Invite(everyone: Remote<Everyone>, close: Callback<()>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let (name, email) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let role = RwSignal::new(Role::Field);
    // With a single center there is nothing to decide.
    let only = work.active_centers();
    let centers = RwSignal::new(if only.len() == 1 { only.iter().map(|c| c.id).collect() } else { Vec::new() });
    let link = RwSignal::new(None::<NewLink>);
    let submit = move || {
        let body = NewInvitation {
            email: email.get_untracked(),
            display_name: name.get_untracked(),
            role: role.get_untracked(),
            center_ids: centers.get_untracked(),
        };
        let request = async move { api::post::<NewLink>("/api/people/invitations", &body).await };
        sending.run(request, move |new| {
            link.set(Some(new));
            everyone.reload();
        });
    };
    view! {
        <Panel title=t!("Invitar persona") close>
            {move || match link.get() {
                Some(link) => {
                    let days = t!("El enlace sirve una vez y vence en 7 días.");
                    view! { <Link link text=t!("Envía este enlace a {}. {days}", name.get_untracked()) /> }.into_any()
                }
                None => view! {
                    <Form sending action=t!("Crear invitación") submit>
                        <TextField label=t!("Nombre") value=name />
                        <TextField label=t!("Correo") value=email kind="email" />
                        <Access role centers />
                    </Form>
                }
                .into_any(),
            }}
        </Panel>
    }
}

#[component]
pub fn Link(link: NewLink, text: String) -> impl IntoView {
    let copied = RwSignal::new(false);
    // After the # so that it never reaches server logs.
    let url = format!("{}/enlace#{}", window().location().origin().unwrap_or_default(), link.token);
    let text = if link.is_emailed {
        t!("Ya le enviamos el enlace por correo. Si no le llega, cópialo y envíaselo tú.").to_owned()
    } else {
        text
    };
    let copy = {
        let url = url.clone();
        move |_| {
            let writing = window().navigator().clipboard().write_text(&url);
            spawn_local(async move { copied.set(JsFuture::from(writing).await.is_ok()) });
        }
    };
    view! {
        <div class="stack">
            <p>{text}</p>
            <p class="code secret">{url}</p>
            <button class="primary" on:click=copy>
                <span aria-live="polite">{move || if copied.get() { t!("Enlace copiado") } else { t!("Copiar enlace") }}</span>
            </button>
        </div>
    }
}

#[component]
pub fn Edit(person: Person, done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let role = RwSignal::new(person.role);
    let centers = RwSignal::new(person.center_ids);
    let active = RwSignal::new(person.is_active);
    let link = RwSignal::new(None::<NewLink>);
    let id = person.id;
    let submit = move || {
        let body = PersonChange {
            role: role.get_untracked(),
            center_ids: centers.get_untracked(),
            is_active: active.get_untracked(),
        };
        let request = async move { api::put(&format!("/api/people/{id}"), &body).await };
        sending.run(request, move |()| {
            done.run(());
            close.run(());
            tell(t!("Cambios guardados"));
        });
    };
    let recover = move |_| {
        let request = async move { api::post::<NewLink>(&format!("/api/people/{id}/recovery"), &()).await };
        sending.run(request, move |new| link.set(Some(new)));
    };
    let was_active = person.is_active;
    view! {
            <Panel title=person.display_name.clone() close>
                {move || match link.get() {
                    Some(link) => {
                        let text = t!(
    "Envía este enlace a la persona para que elija una contraseña nueva. Sirve una vez y vence en 1 día."
    );
                        view! { <Link link text=text.to_owned() /> }.into_any()
                    }
                    None => view! {
                        <Form sending action=t!("Guardar cambios") submit>
                            <Access role centers />
                            <Check label=t!("Tiene acceso") checked=active change=Callback::new(move |v| active.set(v)) />
                        </Form>
                        {was_active
                            .then(|| {
                                view! {
                                    <button class="quiet" on:click=recover>{t!("Crear enlace para recuperar la cuenta")}</button>
                                }
                            })}
                    }
                    .into_any(),
                }}
            </Panel>
        }
}

#[component]
fn Pending(invitation: Invitation, everyone: Remote<Everyone>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(work().state);
    let id = invitation.id;
    let submit = move || {
        let request = async move { api::post::<()>(&format!("/api/people/invitations/{id}/cancel"), &()).await };
        sending.run(request, move |()| {
            everyone.reload();
            close.run(());
            tell(t!("Invitación cancelada"));
        });
    };
    view! {
        <Panel title=invitation.display_name.clone() close>
            <Form sending action=t!("Cancelar invitación") submit>
                <p>{t!("Todavía no usa su enlace. Si lo perdió, invita a la misma persona otra vez y recibirás uno nuevo.")}</p>
            </Form>
        </Panel>
    }
}

//! Messages to the phones of the field staff: writing one, and seeing who has read it.

use std::time::Duration;

use aedes_domain::messages::{Audience, Message, MessagePage, NewMessage, Reachable, Recipient};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use uuid::Uuid;

use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, Pages, Period, Search},
    incidents::LongText,
    measures::{count, number},
    parts::{Ask, Form, Nothing, Panel, Remote, Sending, Shape, remote, work},
    picker::{Choice, Picker},
    trail::name_page,
    words::t,
};

const EVERYONE: &str = "everyone";

#[component]
pub fn Messages() -> impl IntoView {
    let work = work();
    let people: Remote<Vec<Reachable>> = remote(work.state, || Some("/api/messages/people".to_owned()));
    let writing = RwSignal::new(false);
    let [text, from, to, person, pending, voided] =
        ["text", "from", "to", "person", "pending", "voided"].map(Filter::new);
    let filters = Filters::new([text, from, to, person, pending, voided]);
    let list: Pages<Message> =
        Pages::new(work, move || Some(format!("/api/messages?{}", filters.query().trim_start_matches('&'))));
    let of_people = Signal::derive(move || {
        let people = people.value().unwrap_or_default();
        people.into_iter().map(|person| Choice::new(person.id, person.name)).collect::<Vec<_>>()
    });
    view! {
        <header class="title">
            <h1>{t!("Mensajes")}</h1>
            <button class="primary" on:click=move |_| writing.set(true)>{t!("Escribir mensaje")}</button>
        </header>
        <p class="soft">{t!("Llegan a la app del teléfono, y cada quien marca Enterado cuando los lee.")}</p>
        <FilterBar filters>
            <Search filter=text label=t!("Buscar mensaje") placeholder=t!("Buscar por texto, persona o centro") />
            <Period from to />
            <Picker label=t!("Quién lo recibió") choices=of_people value=person.value() pick=Callback::new(move |id: String| person.set(id)) empty=t!("Todas") clears=true />
            <Few label=t!("Lectura") filter=pending options=[("true", t!("Falta alguien"))] />
            <Few label=t!("Estado") filter=voided any=t!("Enviados") options=[("true", t!("Retirados"))] />
        </FilterBar>
        {list
            .show(move |shown| {
                if shown.is_empty() {
                    let text = if filters.any() {
                        t!("Ningún mensaje coincide.")
                    } else {
                        t!("Todavía no hay mensajes. Escribe el primero para tu personal de campo.")
                    };
                    return view! { <Nothing text /> }.into_any();
                }
                view! { <Table shown /> }.into_any()
            })}
        <Show when=move || writing.get()>
            <Panel title=t!("Escribir mensaje") close=Callback::new(move |()| writing.set(false))>
                {people.show_after(Shape::Text, |people| view! { <Write people /> })}
            </Panel>
        </Show>
    }
}

fn audience_name(audience: &Audience<String>) -> String {
    match audience {
        Audience::Person { who } => who.clone(),
        Audience::Center { which } => t!("Todos en {}", which),
        Audience::Everyone => t!("Todo el personal de campo").to_owned(),
    }
}

/// How many have read it, in words.
fn progress(message: &Message) -> impl IntoView + use<> {
    let (seen, all) = (message.seen as usize, message.recipients as usize);
    match (message.voided_at, seen == all) {
        (Some(_), _) => view! { <span class="badge">{t!("Retirado")}</span> }.into_any(),
        (None, true) => view! { <span class="badge good">{t!("Todos enterados")}</span> }.into_any(),
        (None, false) => {
            let text = t!("{} de {} enterados", number(seen), number(all));
            view! { <span class="badge warn">{text}</span> }.into_any()
        }
    }
}

#[component]
fn Table(shown: Vec<Message>) -> impl IntoView {
    let rows = shown
        .into_iter()
        .map(|message| {
            let state = progress(&message);
            view! {
                <tr>
                    <td data-label=t!("Mensaje")>
                        <a class="open brief" href=format!("/mensajes/{}", message.id)>{message.body}</a>
                    </td>
                    <td data-label=t!("Para")>{audience_name(&message.audience)}</td>
                    <td data-label=t!("Enviado")>
                        <span class="two"><span>{dates::moment(message.at)}</span><span class="soft">{message.sent_by}</span></span>
                    </td>
                    <td data-label=t!("Lectura")>{state}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-box">
            <table class="ledger opens">
                <thead>
                    <tr>
                        <th scope="col">{t!("Mensaje")}</th>
                        <th scope="col">{t!("Para")}</th>
                        <th scope="col">{t!("Enviado")}</th>
                        <th scope="col">{t!("Lectura")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

/// Everyone, the centers and each person, in one list that can be searched.
#[component]
fn Write(people: Vec<Reachable>) -> impl IntoView {
    if people.is_empty() {
        let text = t!("Todavía no hay personal de campo. Invita a alguien desde Personas.");
        return view! { <Nothing text /> }.into_any();
    }
    let work = work();
    let sending = Sending::new(work.state);
    let navigate = StoredValue::new(use_navigate());
    let (to, body) = (RwSignal::new(EVERYONE.to_owned()), RwSignal::new(String::new()));
    let id = Uuid::now_v7();
    let centers = work.active_centers();
    let mut choices = vec![Choice::new(EVERYONE, t!("Todo el personal de campo"))];
    // With one center it would say the same twice.
    if centers.len() > 1 {
        let staffed = centers.into_iter().filter(|c| people.iter().any(|p| p.center_ids.contains(&c.id)));
        choices.extend(staffed.map(|c| Choice::new(c.id, t!("Todos en {}", c.name))));
    }
    choices.extend(people.iter().map(|p| Choice::new(p.id, p.name.clone())));
    let people = StoredValue::new(people);
    let reached = Memo::new(move |_| {
        let to = to.get();
        let id = to.parse::<Uuid>().ok();
        let is_reached = |p: &&Reachable| id.is_none_or(|id| p.id == id || p.center_ids.contains(&id));
        people.with_value(|people| {
            let reached: Vec<_> = people.iter().filter(is_reached).collect();
            (reached.len(), reached.iter().filter(|p| !p.has_phone).count())
        })
    });
    let told = move || {
        let (all, without) = reached.get();
        let receive = t!("Lo recibe: {}.", count(all, t!("persona"), t!("personas")));
        if without == 0 {
            return receive;
        }
        let without = count(without, t!("persona"), t!("personas"));
        format!("{receive} {}", t!("Sin teléfono conectado: {}. Le llega al conectarlo.", without))
    };
    let submit = move || {
        let audience = match to.get_untracked().parse::<Uuid>() {
            Err(_) => Audience::Everyone,
            Ok(who) if people.with_value(|people| people.iter().any(|p| p.id == who)) => Audience::Person { who },
            Ok(which) => Audience::Center { which },
        };
        let new = NewMessage { id, audience, body: body.get_untracked() };
        sending.run(async move { api::post::<Uuid>("/api/messages", &new).await }, move |id| {
            tell(t!("Mensaje enviado"));
            navigate.with_value(|go| go(&format!("/mensajes/{id}"), Default::default()));
        });
    };
    view! {
        <Form sending action=t!("Enviar mensaje") submit>
            <div class="field">
                <Picker label=t!("Para") choices value=to pick=Callback::new(move |id| to.set(id)) />
                <span class="soft" aria-live="polite">{told}</span>
            </div>
            <LongText label=t!("Mensaje") value=body />
        </Form>
    }
    .into_any()
}

#[component]
pub fn MessageDetail() -> impl IntoView {
    let work = work();
    let params = use_params_map();
    let path = Signal::derive(move || format!("/api/messages/{}", params.read().get("id").unwrap_or_default()));
    let page: Remote<MessagePage> = remote(work.state, move || Some(path.get()));
    // Phones answer on their own.
    if let Ok(timer) = set_interval_with_handle(move || page.refresh(), Duration::from_secs(15)) {
        on_cleanup(move || timer.clear());
    }
    let asking = RwSignal::new(false);
    let close = Callback::new(move |()| asking.set(false));
    let sending = Sending::new(work.state);
    let void = move || {
        let path = format!("{}/void", path.get_untracked());
        sending.run(async move { api::post::<()>(&path, &()).await }, move |()| {
            asking.set(false);
            page.reload();
            tell(t!("Mensaje retirado"));
        });
    };
    view! {
        {page
            .show_after(Shape::Text, move |MessagePage { message, people }| {
                let name = audience_name(&message.audience);
                name_page(name.clone());
                let state = progress(&message);
                let voided = message.voided_at.map(|at| {
                    let text = t!("Se retiró el {}. Ya no aparece en los teléfonos.", dates::moment(at));
                    view! { <p class="card">{text}</p> }
                });
                let is_voided = message.voided_at.is_some();
                view! {
                    <header class="title">
                        <div class="two">
                            <h1>{t!("Para: {}", name)}</h1>
                            <span class="chips">
                                <span class="soft">{format!("{}, {}", message.sent_by, dates::moment(message.at))}</span>
                                {state}
                            </span>
                        </div>
                        {(!is_voided)
                            .then(|| view! { <button class="secondary" on:click=move |_| asking.set(true)>{t!("Retirar mensaje")}</button> })}
                    </header>
                    {voided}
                    <p class="said card">{message.body}</p>
                    <section class="stack">
                        <h2>{t!("Quién lo ha leído")}</h2>
                        <ul class="rows">{people.into_iter().map(|person| view! { <Reader person /> }).collect_view()}</ul>
                    </section>
                }
            })}
        <Show when=move || asking.get()>
            <Ask title=t!("¿Retirar este mensaje?") close>
                <Form sending action=t!("Retirar mensaje") submit=void>
                    <p>{t!("Deja de verse en los teléfonos. Aquí queda guardado, con quién lo leyó.")}</p>
                </Form>
            </Ask>
        </Show>
    }
}

#[component]
fn Reader(person: Recipient) -> impl IntoView {
    let (look, text, at) = match person {
        Recipient { seen_at: Some(at), .. } => ("badge good", t!("Enterado"), Some(at)),
        Recipient { received_at: Some(at), .. } => ("badge warn", t!("Recibido, sin leer"), Some(at)),
        Recipient { has_phone: false, .. } => ("badge bad", t!("Sin teléfono conectado"), None),
        _ => ("badge", t!("Todavía no le llega"), None),
    };
    view! {
        <li>
            <a class="row" href=format!("/personas/{}", person.person_id)>
                <span class="two"><span>{person.name}</span><span class="soft">{at.map(dates::moment)}</span></span>
                <span class="end"><span class=look>{text}</span></span>
            </a>
        </li>
    }
}

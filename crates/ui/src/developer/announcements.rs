//! What the team writes to one organization or to everyone who uses the application.

use aedes_domain::{
    developer::Client,
    notices::{Announcement, NewAnnouncement},
};
use leptos::prelude::*;
use uuid::Uuid;

use super::{Confirm, state};
use crate::{
    api, dates,
    feedback::tell,
    filters::{Few, Filter, FilterBar, Filters, Search},
    incidents::LongText,
    measures::number,
    parts::{Form, Nothing, Panel, Remote, Sending, matches, remote},
    picker::{Choice, Picker},
    words::t,
};

const PATH: &str = "/api/developer/announcements";

#[component]
pub fn Announcements() -> impl IntoView {
    let sent: Remote<Vec<Announcement>> = remote(state(), || Some(PATH.to_owned()));
    let (writing, leaving) = (RwSignal::new(false), RwSignal::new(None::<Uuid>));
    let [text, voided] = ["text", "voided"].map(Filter::new);
    let filters = Filters::new([text, voided]);
    let done = Callback::new(move |()| sent.reload());
    view! {
        <header class="title">
            <h1>{t!("Avisos")}</h1>
            <button class="primary" on:click=move |_| writing.set(true)>{t!("Escribir aviso")}</button>
        </header>
        <p class="soft">{t!("En la web aparecen en la campana. En el teléfono, en la primera pantalla hasta marcar Enterado.")}</p>
        {sent
            .show(move |all| {
                if all.is_empty() {
                    let text = t!("Todavía no hay avisos. Sirven para avisar de cambios o de un mantenimiento.");
                    return view! { <Nothing text /> }.into_any();
                }
                let all = StoredValue::new(all);
                let rows = move || {
                    let (search, only_voided) = (text.get(), !voided.get().is_empty());
                    let shown: Vec<_> = all.with_value(|all| {
                        let takes = |sent: &&Announcement| {
                            let client = sent.client_name.as_deref().unwrap_or_default();
                            sent.voided_at.is_some() == only_voided && matches(&search, &sent.body, client)
                        };
                        all.iter().filter(takes).cloned().collect()
                    });
                    if shown.is_empty() {
                        return view! { <Nothing text=t!("Ningún aviso coincide.") /> }.into_any();
                    }
                    view! { <ul class="rows">{shown.into_iter().map(|sent| view! { <Row sent leaving /> }).collect_view()}</ul> }
                        .into_any()
                };
                view! {
                    <FilterBar filters>
                        <Search filter=text label=t!("Buscar aviso") placeholder=t!("Buscar por texto o empresa") />
                        <Few label=t!("Estado") filter=voided any=t!("Enviados") options=[("true", t!("Retirados"))] />
                    </FilterBar>
                    {rows}
                }
                    .into_any()
            })}
        <Show when=move || writing.get()>
            <Write done close=Callback::new(move |()| writing.set(false)) />
        </Show>
        {move || {
            leaving
                .get()
                .map(|id| {
                    view! {
                        <Confirm
                            title=t!("Retirar aviso")
                            text=t!("Deja de verse en la web y en los teléfonos. Aquí queda guardado.")
                            path=format!("{PATH}/{id}/void")
                            told=t!("Aviso retirado")
                            done
                            close=Callback::new(move |()| leaving.set(None))
                        />
                    }
                })
        }}
    }
}

#[component]
fn Row(sent: Announcement, leaving: RwSignal<Option<Uuid>>) -> impl IntoView {
    let Announcement { id, client_name, body, sent_by, at, voided_at, people, seen } = sent;
    let to = client_name.unwrap_or_else(|| t!("Todas las empresas").to_owned());
    let about = format!("{to}, {}, {sent_by}", dates::moment(at));
    let state = match voided_at {
        Some(at) => view! { <span class="soft">{t!("Retirado el {}", dates::moment(at))}</span> }.into_any(),
        None => view! {
            <span class="soft">{t!("{} de {} lo vieron", number(seen as usize), number(people as usize))}</span>
            <button class="quiet" on:click=move |_| leaving.set(Some(id))>{t!("Retirar")}</button>
        }
        .into_any(),
    };
    view! {
        <li class="row">
            <span class="two"><span class="said">{body}</span><span class="soft">{about}</span></span>
            <span class="end">{state}</span>
        </li>
    }
}

#[component]
fn Write(done: Callback<()>, close: Callback<()>) -> impl IntoView {
    let sending = Sending::new(state());
    let clients: Remote<Vec<Client>> = remote(state(), || Some("/api/developer/organizations".to_owned()));
    let choices = Signal::derive(move || {
        let clients = clients.value().unwrap_or_default();
        clients.into_iter().map(|client| Choice::new(client.id, client.name)).collect::<Vec<_>>()
    });
    let (to, body) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let id = Uuid::now_v7();
    let submit = move || {
        let new = NewAnnouncement { id, client_id: to.get_untracked().parse().ok(), body: body.get_untracked() };
        sending.run(async move { api::post::<()>(PATH, &new).await }, move |()| {
            done.run(());
            close.run(());
            tell(t!("Aviso enviado"));
        });
    };
    view! {
        <Panel title=t!("Escribir aviso") close>
            <Form sending action=t!("Enviar aviso") submit>
                <Picker label=t!("Para") choices value=to pick=Callback::new(move |id| to.set(id)) empty=t!("Todas las empresas") clears=true />
                <LongText label=t!("Aviso") value=body />
            </Form>
        </Panel>
    }
}

//! What the office writes to this person. Reading it is said with or without signal.

use aedes_domain::messages::FieldMessage;
use leptos::prelude::*;
use serde_json::json;

use super::{Problem, bridge::call, pieces::DONE, shared};
use crate::{dates, parts::Icon, words::t};

/// The ones that were not read yet, whole, because nothing else says that they are there.
#[component]
pub fn Unread(messages: Vec<FieldMessage>) -> impl IntoView {
    let unread: Vec<_> = messages.into_iter().filter(|message| !message.is_seen).collect();
    (!unread.is_empty()).then(|| {
        let cards = unread.into_iter().map(|message| view! { <Card message /> }).collect_view();
        view! { <section class="stack" aria-label=t!("Mensajes sin leer")>{cards}</section> }
    })
}

#[component]
fn Card(message: FieldMessage) -> impl IntoView {
    let shared = shared();
    let FieldMessage { id, body, sent_by, at, is_seen } = message;
    let sent_by = sent_by.unwrap_or_else(|| t!("Equipo de desarrollo").to_owned());
    let see = move |_| {
        shared.run(async move { call("see_message", &json!({ "today": dates::today(), "message": id })).await });
    };
    view! {
        <article class="letter" class:unread=!is_seen>
            <header><strong>{sent_by}</strong><span class="soft">{dates::moment(at)}</span></header>
            <p class="said">{body}</p>
            {(!is_seen)
                .then(|| {
                    view! {
                        <button class="secondary" disabled=shared.busy on:click=see>
                            <Icon path=DONE />
                            {t!("Enterado")}
                        </button>
                    }
                })}
        </article>
    }
}

/// All of the last days, to read one again.
#[component]
pub fn Messages(messages: Vec<FieldMessage>) -> impl IntoView {
    let shared = shared();
    view! {
        <main class="phone">
            <h1>{t!("Mensajes")}</h1>
            <section class="stack">{messages.into_iter().map(|message| view! { <Card message /> }).collect_view()}</section>
            <footer>
                <Problem />
                <button class="secondary" on:click=move |_| shared.back()>{t!("Volver")}</button>
            </footer>
        </main>
    }
}

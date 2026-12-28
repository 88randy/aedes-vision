//! The lab: scan a bag, mark each egg on its photo, save, scan the next one.

mod counting;
mod desk;
mod help;
mod marks;
mod upload;

use aedes_domain::lab::{Bag, PendingBag};
use leptos::{ev::SubmitEvent, html, prelude::*};

use crate::{
    api, dates,
    parts::{CenterChoice, Remote, Sending, count, remote, work},
};
use counting::Counting;

#[component]
pub fn Lab() -> impl IntoView {
    let open = RwSignal::new(None::<Bag>);
    let notice = RwSignal::new(String::new());
    let done = Callback::new(move |text: String| {
        notice.set(text);
        open.set(None);
    });
    move || match open.get() {
        Some(bag) => view! { <Counting bag done /> }.into_any(),
        None => view! { <Bags open notice /> }.into_any(),
    }
}

#[component]
fn Bags(open: RwSignal<Option<Bag>>, notice: RwSignal<String>) -> impl IntoView {
    let work = work();
    let sending = Sending::new(work.state);
    let code = RwSignal::new(String::new());
    let input = NodeRef::<html::Input>::new();
    // Barcode readers type into the field that has the focus.
    Effect::new(move |_| {
        if let Some(input) = input.get() {
            let _ = input.focus();
        }
    });
    let receive = move |code: String| {
        notice.set(String::new());
        let path = format!("/api/lab/bags/{}/receive", js_sys::encode_uri_component(code.trim()));
        sending.run(async move { api::post::<Bag>(&path, &()).await }, move |bag| open.set(Some(bag)));
    };
    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        receive(code.get_untracked());
        code.set(String::new());
    };
    let bags: Remote<Vec<PendingBag>> =
        remote(work.state, move || work.center().map(|id| format!("/api/lab/bags?center_id={id}")));
    view! {
        <header class="title"><h1>"Laboratorio"</h1><div class="actions"><CenterChoice /></div></header>
        <form class="scan" on:submit=submit>
            <label for="bag">"Escanea la bolsa o escribe su código"</label>
            <div>
                <input id="bag" node_ref=input class="code" required autocomplete="off" bind:value=code />
                <button class="primary" disabled=sending.busy>"Abrir"</button>
            </div>
            <p role="status">{notice}</p>
            <p class="message" role="alert">{sending.message}</p>
        </form>
        {bags.show(move |bags| {
            let (received, on_the_way): (Vec<_>, Vec<_>) = bags.into_iter().partition(|b| b.is_received);
            view! {
                <List title="Por contar" empty="No hay bolsas por contar." bags=received open=Some(Callback::new(receive)) />
                {(!on_the_way.is_empty())
                    .then(|| view! { <List title="Por llegar al laboratorio" empty="" bags=on_the_way open=None /> })}
            }
        })}
    }
}

const SHOWN: usize = 50;

/// Bags still on their way cannot be opened here: only scanning them proves that they arrived.
#[component]
fn List(
    title: &'static str,
    empty: &'static str,
    bags: Vec<PendingBag>,
    open: Option<Callback<String>>,
) -> impl IntoView {
    let total = bags.len();
    let rows = bags
        .into_iter()
        .take(SHOWN)
        .map(|bag| {
            let code = bag.code.clone();
            let about = view! {
                <span class="two"><span class="code">{bag.code}</span><span class="soft">{bag.point_name}</span></span>
                <span class="end soft">{format!("Recolectada {}", dates::moment(bag.collected_at))}</span>
            };
            match open {
                Some(open) => {
                    view! { <li><button class="row" on:click=move |_| open.run(code.clone())>{about}</button></li> }
                        .into_any()
                }
                None => view! { <li class="row">{about}</li> }.into_any(),
            }
        })
        .collect_view();
    view! {
        <section class="stack">
            <h2>{title}{(total > 0).then(|| format!(": {}", count(total, "bolsa", "bolsas")))}</h2>
            {if total == 0 { view! { <p>{empty}</p> }.into_any() } else { view! { <ul class="rows">{rows}</ul> }.into_any() }}
            {(total > SHOWN).then(|| view! { <p class="soft">"Se muestran las primeras 50. Para abrir otra, escanéala."</p> })}
        </section>
    }
}

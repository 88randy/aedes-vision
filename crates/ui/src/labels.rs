//! Labels to print: the codes that phones and the lab scan.

use aedes_domain::field::NewLabels;
use leptos::prelude::*;

use crate::{
    api,
    parts::{CenterChoice, Form, Sending, TextField, matches, work},
    points::{self, More, SHOWN},
    qr::Qr,
};

#[component]
pub fn Labels() -> impl IntoView {
    let for_bags = RwSignal::new(false);
    let choice = move |value: bool, text: &'static str| {
        view! {
            <label class="check">
                <input
                    type="radio"
                    name="kind"
                    prop:checked=move || for_bags.get() == value
                    on:change=move |_| for_bags.set(value)
                />
                <span>{text}</span>
            </label>
        }
    };
    view! {
        <header class="title">
            <h1>"Etiquetas"</h1>
            <div class="actions no-print"><Show when=move || !for_bags.get()><CenterChoice /></Show></div>
        </header>
        <fieldset class="filters no-print" aria-label="Para qué">
            {choice(false, "Para ovitrampas")} {choice(true, "Para bolsas")}
        </fieldset>
        {move || if for_bags.get() { view! { <Bags /> }.into_any() } else { view! { <Ovitraps /> }.into_any() }}
    }
}

#[component]
fn Ovitraps() -> impl IntoView {
    let points = points::load();
    let search = RwSignal::new(String::new());
    points.show(move |points| {
        let sheet = move || {
            let found: Vec<_> = points
                .iter()
                .filter(|p| p.is_active && matches(&search.get(), &p.code, &p.name))
                .map(|p| Label { code: p.code.clone(), name: p.name.clone(), detail: String::new() })
                .collect();
            let total = found.len();
            view! {
                <div class="no-print"><More total /></div>
                <Sheet labels=found.into_iter().take(SHOWN).collect() />
            }
        };
        view! {
            <div class="stack">
                <input
                    class="no-print"
                    type="search"
                    aria-label="Buscar punto"
                    placeholder="Buscar por código o nombre"
                    bind:value=search
                />
                {sheet}
            </div>
        }
    })
}

#[component]
fn Bags() -> impl IntoView {
    let sending = Sending::new(work().state);
    let count = RwSignal::new("40".to_owned());
    let labels = RwSignal::new(Vec::<String>::new());
    let submit = move || {
        let body = NewLabels { count: count.get_untracked().trim().parse().unwrap_or(0) };
        sending
            .run(async move { api::post::<Vec<String>>("/api/bags/labels", &body).await }, move |new| labels.set(new));
    };
    move || {
        let codes = labels.get();
        if codes.is_empty() {
            return view! {
                <div class="narrow">
                    <Form sending action="Crear etiquetas" submit>
                        <TextField label="Cuántas bolsas" value=count kind="number" />
                    </Form>
                </div>
            }
            .into_any();
        }
        view! { <Sheet labels=codes.into_iter().map(|code| Label { code, ..Label::default() }).collect() /> }.into_any()
    }
}

/// What one label says. The code is also its QR.
#[derive(Clone, Default)]
pub struct Label {
    pub code: String,
    pub name: String,
    pub detail: String,
}

#[component]
pub fn Sheet(labels: Vec<Label>) -> impl IntoView {
    if labels.is_empty() {
        return ().into_any();
    }
    let print = move |_| {
        let _ = window().print();
    };
    let labels = labels
        .into_iter()
        .map(|Label { code, name, detail }| {
            view! {
                <li>
                    <Qr text=code.clone() label=format!("Código {code}") />
                    <span class="two"><strong class="code">{code}</strong><span>{name}</span><span class="soft">{detail}</span></span>
                </li>
            }
        })
        .collect_view();
    view! {
        <div class="no-print"><button class="primary" on:click=print>"Imprimir"</button></div>
        <ul class="labels">{labels}</ul>
    }
    .into_any()
}

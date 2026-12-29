//! Labels to print: the codes that phones and the lab scan.

use aedes_domain::{field::NewLabels, traps::LabelKind};
use leptos::prelude::*;

use crate::words::t;
use crate::{
    api,
    parts::{CenterChoice, Form, Sending, TextField, matches, work},
    points::{self, More, SHOWN},
    qr::Qr,
};

fn kinds() -> [(LabelKind, &'static str, &'static str); 3] {
    [
        (LabelKind::Trap, t!("Ovitrampas"), t!("Cuántas ovitrampas")),
        (LabelKind::Paddle, t!("Papeletas"), t!("Cuántas papeletas")),
        (LabelKind::Bag, t!("Bolsas"), t!("Cuántas bolsas")),
    ]
}

#[component]
pub fn Labels() -> impl IntoView {
    // Points have their own code. The others get a new number each time.
    let made = RwSignal::new(None::<LabelKind>);
    let choice = move |value: Option<LabelKind>, text: &'static str| {
        view! {
            <button class="chip" aria-pressed=move || (made.get() == value).to_string() on:click=move |_| made.set(value)>
                {text}
            </button>
        }
    };
    view! {
        <header class="title">
            <h1>{t!("Etiquetas")}</h1>
            <div class="actions no-print"><Show when=move || made.get().is_none()><CenterChoice /></Show></div>
        </header>
        <div class="chips no-print" role="group" aria-label=t!("Para qué")>
            {choice(None, t!("Puntos"))} {kinds().map(|(kind, text, _)| choice(Some(kind), text))}
        </div>
        {move || match kinds().into_iter().find(|(kind, ..)| Some(*kind) == made.get()) {
            Some((kind, _, question)) => view! { <NewCodes kind question /> }.into_any(),
            None => view! { <OfPoints /> }.into_any(),
        }}
    }
}

#[component]
fn OfPoints() -> impl IntoView {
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
                    aria-label=t!("Buscar punto")
                    placeholder=t!("Buscar por código o nombre")
                    bind:value=search
                />
                {sheet}
            </div>
        }
    })
}

#[component]
fn NewCodes(kind: LabelKind, question: &'static str) -> impl IntoView {
    let sending = Sending::new(work().state);
    let count = RwSignal::new("40".to_owned());
    let labels = RwSignal::new(Vec::<String>::new());
    let submit = move || {
        let body = NewLabels { kind, count: count.get_untracked().trim().parse().unwrap_or(0) };
        sending.run(async move { api::post::<Vec<String>>("/api/labels", &body).await }, move |new| labels.set(new));
    };
    move || {
        let codes = labels.get();
        if codes.is_empty() {
            return view! {
                <div class="form-page">
                    <Form sending action=t!("Crear etiquetas") submit>
                        <TextField label=question value=count kind="number" />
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
                    <Qr text=code.clone() label=t!("Código {code}") />
                    <span class="two"><strong class="code">{code}</strong><span>{name}</span><span class="soft">{detail}</span></span>
                </li>
            }
        })
        .collect_view();
    view! {
        <div class="no-print"><button class="primary" on:click=print>{t!("Imprimir")}</button></div>
        <ul class="labels">{labels}</ul>
    }
    .into_any()
}

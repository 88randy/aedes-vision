//! Two applications with the same pieces: the web and the phone.

mod api;
mod blocks;
mod board;
mod brand;
mod centers;
mod coverage;
mod dates;
mod deeds;
mod dengue;
mod developer;
mod document;
mod entry;
mod feedback;
mod field;
mod filters;
mod help;
mod history;
mod incidents;
mod inventory;
mod lab;
mod labels;
mod leave;
mod link;
mod live;
mod look;
mod map;
mod measures;
mod messages;
mod monitoring;
mod motorcycles;
mod notices;
mod organization;
mod palette;
mod parts;
mod people;
mod person;
mod phones;
mod picker;
mod points;
mod programme;
mod qr;
mod region;
mod releases;
mod report;
mod results;
mod reviews;
mod scan;
mod shell;
mod signatures;
mod spreadsheet;
mod streets;
mod suppression;
mod territory;
mod trail;
mod traps;
mod visits;
mod weather;
mod wolbachia;
mod words;

use crate::words::t;
use aedes_domain::access::{Me, SecondFactor};
use leptos::{prelude::*, task::spawn_local};

use developer::DeveloperPanel;
use entry::{ChooseOrganization, SecondStep, SignIn};
use link::OpenLink;
use shell::Shell;

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Loading,
    Unreachable(&'static str),
    Out,
    In(Me),
}

pub fn web() {
    console_error_panic_hook::set_once();
    words::begin();
    leptos::mount::mount_to_body(Root);
    leptos::mount::mount_to_body(feedback::Feedback);
}

pub fn field() {
    console_error_panic_hook::set_once();
    words::begin();
    leptos::mount::mount_to_body(field::Field);
    leptos::mount::mount_to_body(feedback::Feedback);
}

#[component]
fn Root() -> impl IntoView {
    let state = RwSignal::new(State::Loading);
    let load = move || {
        spawn_local(async move {
            state.set(match api::get("/api/me").await {
                Ok(me) => State::In(me),
                Err(failure) if failure.is("unauthenticated") => State::Out,
                Err(failure) => State::Unreachable(failure.text()),
            });
        });
    };
    load();
    let link = RwSignal::new(link::token());
    move || match (state.get(), link.get()) {
        (State::Loading, _) => ().into_any(),
        (State::Unreachable(text), _) => view! {
            <main class="page">
                <h1>{text}</h1>
                <div><button class="primary" on:click=move |_| load()>{t!("Reintentar")}</button></div>
            </main>
        }
        .into_any(),
        // A pending second factor comes first, because without it nothing else is allowed.
        (State::In(me), _) if me.second_factor != SecondFactor::Done => {
            // The server names no organization while the step is required.
            let back = (!me.organizations.is_empty()).then(|| Me { second_factor: SecondFactor::Done, ..me.clone() });
            view! { <SecondStep state step=me.second_factor back /> }.into_any()
        }
        (_, Some(token)) => view! { <OpenLink state link token /> }.into_any(),
        (State::Out, None) => view! { <SignIn state /> }.into_any(),
        (State::In(me), None) if developer::is_here(&me) => view! { <DeveloperPanel state me /> }.into_any(),
        (State::In(me), None) if me.active_organization.is_none() => {
            view! { <ChooseOrganization state me /> }.into_any()
        }
        (State::In(me), None) => view! { <Shell state me /> }.into_any(),
    }
}

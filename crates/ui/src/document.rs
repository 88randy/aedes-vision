//! What is printed: vouchers, letters and reports share one sheet.

use leptos::prelude::*;

use crate::{
    State,
    brand::Brand,
    organization::Logo,
    parts::{Icon, work},
};

const PRINTER: &str =
    "M7 9V4h10v5M7 17H5a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-2M7 14h10v6H7Z";

#[component]
pub fn PrintButton(text: &'static str, #[prop(default = "secondary")] class: &'static str) -> impl IntoView {
    let print = move |_| {
        let _ = window().print();
    };
    view! { <button class=format!("{class} with-icon") on:click=print><Icon path=PRINTER />{text}</button> }
}

/// Who it is from, what it is, its facts and its content.
#[component]
pub fn Document(
    #[prop(into)] title: String,
    #[prop(optional, into)] folio: Option<String>,
    facts: Vec<(&'static str, String)>,
    /// Said at the foot.
    #[prop(optional)]
    note: &'static str,
    children: Children,
) -> impl IntoView {
    let organization = work().state.with_untracked(|state| match state {
        State::In(me) => me.organizations.iter().find(|o| Some(o.id) == me.active_organization).map(|o| o.name.clone()),
        _ => None,
    });
    let facts =
        facts.into_iter().map(|(name, value)| view! { <div><dt>{name}</dt><dd>{value}</dd></div> }).collect_view();
    view! {
        <article class="document">
            <header>
                <Logo />
                <div class="two"><span class="soft">{organization}</span><h1>{title}</h1></div>
                {folio.map(|folio| view! { <strong class="code">{folio}</strong> })}
            </header>
            <dl class="about">{facts}</dl>
            {children()}
            <footer><p class="soft">{note}</p><Brand wide=true /></footer>
        </article>
    }
}

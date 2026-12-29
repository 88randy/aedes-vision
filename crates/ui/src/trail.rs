//! Where the page on screen is, from its section to the record that is open.

use leptos::prelude::*;
use leptos_router::hooks::use_location;

use crate::{parts::Icon, words::t};

const HOME: &str = "M4 11 12 4l8 7M6 9.5V20h12V9.5M10 20v-6h4v6";

/// A name, and where it leads.
pub type Step = (String, &'static str);

/// The address of a record and its name.
#[derive(Clone, Copy)]
struct Named(RwSignal<(String, String)>);

/// The page of a record tells its name once it knows it.
pub fn name_page(name: impl Into<String>) {
    let (Some(Named(named)), path) = (use_context::<Named>(), use_location().pathname.get_untracked()) else { return };
    named.set((path, name.into()));
}

pub fn watch_names() {
    provide_context(Named(RwSignal::new(Default::default())));
}

/// `steps` answers with the pages above an address, up to the one in the menu.
#[component]
pub fn Trail(home: &'static str, steps: impl Fn(&str) -> Vec<Step> + Send + 'static) -> impl IntoView {
    let path = use_location().pathname;
    let Named(named) = expect_context();
    move || {
        let path = path.get();
        let steps = steps(&path);
        let is_record = steps.last().is_some_and(|(_, page)| path.trim_end_matches('/') != *page);
        let record = is_record.then(|| named.with(|(at, name)| (*at == path).then(|| name.clone()))).flatten();
        let last = steps.len().saturating_sub(1);
        let above = steps
            .into_iter()
            .enumerate()
            .map(|(n, (name, href))| {
                if n == last && !is_record {
                    view! { <li aria-current="page">{name}</li> }.into_any()
                } else {
                    view! { <li><a href=href>{name}</a></li> }.into_any()
                }
            })
            .collect_view();
        view! {
            <nav class="trail no-print" aria-label=t!("Dónde estás")>
                <ol>
                    <li><a href=home aria-label=t!("Inicio")><Icon path=HOME /></a></li>
                    {above}
                    {record.map(|name| view! { <li aria-current="page">{name}</li> })}
                </ol>
            </nav>
        }
    }
}

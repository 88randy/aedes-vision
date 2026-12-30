//! What a page looks for. It lives in its address, so going back to the page finds the same again.

use aedes_domain::filters::{Choices, NONE, Page};
use leptos::prelude::*;
use leptos_router::{NavigateOptions, hooks::query_signal_with_options};
use serde::de::DeserializeOwned;
use time::Duration;
use uuid::Uuid;

use crate::{
    api, dates,
    map::{QuadrantMap, center_map},
    parts::{Icon, MAP, Nothing, Panel, Remote, Sending, Shape, Work, remote, work},
    picker::{Choice, Picker},
    words::t,
};

/// Between two letters of the same word.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(250);

/// One thing to look for. Empty looks for anything.
#[derive(Clone, Copy)]
pub struct Filter {
    name: &'static str,
    value: Signal<String>,
    set: Callback<String>,
}

impl Filter {
    pub fn new(name: &'static str) -> Self {
        let stay = NavigateOptions { replace: true, scroll: false, ..Default::default() };
        let (value, set) = query_signal_with_options::<String>(name, stay);
        Self {
            name,
            value: Signal::derive(move || value.get().unwrap_or_default()),
            set: Callback::new(move |value: String| set.set(Some(value).filter(|value| !value.is_empty()))),
        }
    }

    /// For what opens over a page, which has nothing in the address.
    pub fn here(name: &'static str) -> Self {
        let value = RwSignal::new(String::new());
        Self { name, value: value.into(), set: Callback::new(move |new| value.set(new)) }
    }

    pub fn get(self) -> String {
        self.value.get()
    }

    /// The one already chosen is taken away.
    pub fn toggle(self, value: &str) {
        self.set(if self.value.get_untracked() == value { "" } else { value });
    }

    pub fn value(self) -> Signal<String> {
        self.value
    }

    /// Whether something of this quadrant, or of none, is what it looks for.
    pub fn takes(self, quadrant: Option<Uuid>) -> bool {
        match self.get().as_str() {
            "" => true,
            NONE => quadrant.is_none(),
            wanted => quadrant.is_some_and(|id| id.to_string() == wanted),
        }
    }

    pub fn set(self, value: impl Into<String>) {
        self.set.run(value.into());
    }
}

/// All the ones of a page.
#[derive(Clone, Copy)]
pub struct Filters(StoredValue<Vec<Filter>>);

impl Filters {
    pub fn new(filters: impl Into<Vec<Filter>>) -> Self {
        Self(StoredValue::new(filters.into()))
    }

    /// To add to the address of a request that already has something to look for.
    pub fn query(self) -> String {
        self.0.with_value(|filters| {
            let written = filters.iter().filter_map(|filter| {
                let value = filter.get();
                let value = (!value.is_empty()).then(|| String::from(js_sys::encode_uri_component(&value)))?;
                Some(format!("&{}={value}", filter.name))
            });
            written.collect()
        })
    }

    pub fn any(self) -> bool {
        self.0.with_value(|filters| filters.iter().any(|filter| !filter.get().is_empty()))
    }

    fn clear(self) {
        self.0.with_value(|filters| filters.iter().for_each(|filter| filter.set("")));
    }
}

/// The filters of a list, with the way to remove all of them.
#[component]
pub fn FilterBar(filters: Filters, children: Children) -> impl IntoView {
    view! {
        <div class="finders" role="search">
            {children()}
            <Show when=move || filters.any()>
                <button class="quiet" on:click=move |_| filters.clear()>{t!("Quitar filtros")}</button>
            </Show>
        </div>
    }
}

/// What someone writes, asked for when they stop writing.
#[component]
pub fn Search(filter: Filter, label: &'static str, placeholder: &'static str) -> impl IntoView {
    let written = RwSignal::new(filter.value.get_untracked());
    Effect::new(move |_| {
        // Taken away, or from the address.
        let value = filter.get();
        if value != written.get_untracked().trim() {
            written.set(value);
        }
    });
    let mut later = leptos::leptos_dom::helpers::debounce(PAUSE, move |text: String| filter.set(text.trim()));
    let write = move |event| {
        let text = event_target_value(&event);
        written.set(text.clone());
        later(text);
    };
    view! { <div class="field"><input type="search" aria-label=label placeholder=placeholder maxlength="100" prop:value=written on:input=write /></div> }
}

/// A filter with few values that never change.
#[component]
pub fn Few(
    label: &'static str,
    filter: Filter,
    #[prop(default = t!("Todos"))] any: &'static str,
    #[prop(into)] options: Vec<(&'static str, &'static str)>,
) -> impl IntoView {
    let id = format!("filter-{}", filter.name);
    let options = options
        .into_iter()
        .map(|(value, text)| view! { <option value=value prop:selected=move || filter.get() == value>{text}</option> })
        .collect_view();
    view! {
        <div class="field">
            <label for=id.clone()>{label}</label>
            <select id=id on:change=move |event| filter.set(event_target_value(&event))>
                <option value="" prop:selected=move || filter.get().is_empty()>{any}</option>
                {options}
            </select>
        </div>
    }
}

/// From one day to another, both included. The buttons write the usual ones.
#[component]
pub fn Period(from: Filter, to: Filter) -> impl IntoView {
    let today = dates::today();
    let usual = [(t!("Hoy"), 0), (t!("7 días"), 6), (t!("30 días"), 29)].map(|(text, days)| {
        let start = StoredValue::new((today - Duration::days(days)).to_string());
        let is_on = move || from.get() == start.get_value() && to.get().is_empty();
        let press = move |_| {
            from.set(if is_on() { String::new() } else { start.get_value() });
            to.set("");
        };
        view! { <button class="chip" aria-pressed=move || is_on().to_string() on:click=press>{text}</button> }
    });
    let day = |filter: Filter, label: &'static str| {
        let id = format!("filter-{}", filter.name);
        view! {
            <div class="field">
                <label for=id.clone()>{label}</label>
                <input id=id type="date" prop:value=filter.value on:change=move |event| filter.set(event_target_value(&event)) />
            </div>
        }
    };
    view! {
        <div class="dates">
            <div class="chips" role="group" aria-label=t!("Periodo")>{usual}</div>
            {day(from, t!("Desde"))}
            {day(to, t!("Hasta"))}
        </div>
    }
}

/// The quadrants and the people of the center on screen. Those of another center mean nothing in this one.
#[derive(Clone, Copy)]
pub struct InCenter(Remote<Choices>);

impl InCenter {
    pub fn new(belongs: &[Filter]) -> Self {
        let work = work();
        let belongs = belongs.to_vec();
        Effect::new(move |before: Option<Option<Uuid>>| {
            let center = work.center();
            if before.flatten().is_some_and(|before| Some(before) != center) {
                belongs.iter().for_each(|filter| filter.set(""));
            }
            center
        });
        Self(remote(work.state, move || work.center().map(|id| format!("/api/choices?center_id={id}"))))
    }
}

#[component]
pub fn QuadrantFilter(
    of: InCenter,
    filter: Filter,
    /// Nothing in the list is out of a quadrant.
    #[prop(optional)]
    always: bool,
    /// Inside a panel there is no place for another one with the map.
    #[prop(optional)]
    no_map: bool,
) -> impl IntoView {
    let choices = Signal::derive(move || {
        let known = of.0.value().map(|choices| choices.quadrants).unwrap_or_default();
        let none = (!always).then(|| Choice::new(NONE, t!("Sin cuadrante")));
        known.into_iter().map(|(id, code)| Choice::new(id, code)).chain(none).collect::<Vec<_>>()
    });
    let is_open = RwSignal::new(false);
    let map = center_map(work(), move || is_open.get());
    let close = Callback::new(move |()| is_open.set(false));
    let pick = Callback::new(move |id: String| {
        filter.set(id);
        close.run(());
    });
    view! {
        <div class="located">
            <Picker label=t!("Cuadrante") choices value=filter.value pick=filter.set empty=t!("Todos") clears=true />
            {(!no_map)
                .then(|| {
                    view! {
                        <button class="button square" aria-label=t!("Elegir en el mapa") data-tip=t!("Elegir en el mapa") on:click=move |_| is_open.set(true)>
                            <Icon path=MAP />
                        </button>
                    }
                })}
        </div>
        <Show when=move || is_open.get()>
            <Panel title=t!("Elegir cuadrante") close>
                {move || {
                    map.show(move |map| {
                        if map.quadrants.is_empty() {
                            return view! { <Nothing text=t!("Este centro todavía no tiene cuadrantes en el mapa.") /> }.into_any();
                        }
                        view! {
                            <div class="tall">
                                <QuadrantMap map=Signal::stored(Some(map)) value=filter.value pick />
                            </div>
                        }
                            .into_any()
                    })
                }}
            </Panel>
        </Show>
    }
}

#[component]
pub fn PersonFilter(
    of: InCenter,
    filter: Filter,
    #[prop(default = t!("Persona"))] label: &'static str,
) -> impl IntoView {
    let choices = Signal::derive(move || {
        let known = of.0.value().map(|choices| choices.people).unwrap_or_default();
        known.into_iter().map(|(id, name)| Choice::new(id, name)).collect::<Vec<_>>()
    });
    view! { <Picker label choices value=filter.value pick=filter.set empty=t!("Todas") clears=true /> }
}

/// A long list that arrives in parts, newest first.
pub struct Pages<T: Send + Sync + 'static> {
    first: Remote<Page<T>>,
    path: Signal<Option<String>>,
    /// The parts after the first one, and the address they belong to.
    others: RwSignal<(Option<String>, Vec<Page<T>>)>,
    sending: Sending,
}

impl<T: Send + Sync> Clone for Pages<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync> Copy for Pages<T> {}

impl<T: Clone + Send + Sync + DeserializeOwned> Pages<T> {
    pub fn new(work: Work, path: impl Fn() -> Option<String> + Send + Sync + 'static) -> Self {
        let path = Signal::from(Memo::new(move |_| path()));
        let pages = Self {
            first: remote(work.state, move || path.get()),
            path,
            others: RwSignal::new((None, Vec::new())),
            sending: Sending::new(work.state),
        };
        // Also when the first part is asked for again: what follows could be old.
        Effect::new(move |_| {
            pages.first.value();
            pages.others.set((path.get(), Vec::new()));
        });
        pages
    }

    pub fn reload(self) {
        self.first.reload();
    }

    pub fn show<V: IntoView + 'static>(self, view: impl Fn(Vec<T>) -> V + Send + 'static) -> impl IntoView {
        self.first.show_after(Shape::Table, move |first| {
            let others = self.others.get().1;
            let next = others.last().unwrap_or(&first).next;
            let rows = first.rows.into_iter().chain(others.into_iter().flat_map(|page| page.rows)).collect();
            let more = move |after: Uuid| {
                let path = self.path.get_untracked().unwrap_or_default();
                let request = format!("{path}&after={after}");
                self.sending.run(async move { api::get::<Page<T>>(&request).await }, move |page| {
                    self.others.update(|(of, pages)| {
                        if of.as_ref() == Some(&path) {
                            pages.push(page);
                        }
                    });
                });
            };
            view! {
                {view(rows)}
                {next
                    .map(|after| {
                        view! {
                            <button class="secondary rest" disabled=self.sending.busy on:click=move |_| more(after)>
                                {t!("Ver más")}
                            </button>
                        }
                    })}
                <Show when=move || !self.sending.message.get().is_empty()>
                    <p class="message" role="alert">{self.sending.message}</p>
                </Show>
            }
        })
    }
}

//! Pieces every screen uses. One component per job.

use aedes_domain::access::{Center, Me, Role};
use leptos::{ev::SubmitEvent, html, prelude::*, task::spawn_local};
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::{
    State,
    api::{self, Failure},
};

/// What every screen of an organization shares.
#[derive(Clone, Copy)]
pub struct Work {
    pub state: RwSignal<State>,
    pub role: Role,
    pub centers: Remote<Vec<Center>>,
    chosen: RwSignal<Option<Uuid>>,
}

impl Work {
    pub fn new(state: RwSignal<State>, me: &Me) -> Self {
        let role =
            me.organizations.iter().find(|o| Some(o.id) == me.active_organization).map_or(Role::Field, |o| o.role);
        let centers = remote(state, || Some("/api/centers".to_owned()));
        Self { state, role, centers, chosen: RwSignal::new(None) }
    }

    pub fn is_admin(self) -> bool {
        self.role == Role::Admin
    }

    pub fn active_centers(self) -> Vec<Center> {
        self.centers.value().into_iter().flatten().filter(|c| c.is_active).collect()
    }

    /// The center on screen: the chosen one, or the first.
    pub fn center(self) -> Option<Uuid> {
        let centers = self.active_centers();
        let chosen = self.chosen.get();
        centers.iter().find(|c| Some(c.id) == chosen).or(centers.first()).map(|c| c.id)
    }
}

pub fn work() -> Work {
    expect_context()
}

/// Data that a screen shows and can ask for again.
pub struct Remote<T: Send + Sync + 'static> {
    data: RwSignal<Option<Result<T, &'static str>>>,
    asked: RwSignal<u32>,
}

impl<T: Send + Sync> Clone for Remote<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync> Copy for Remote<T> {}

impl<T: Clone + Send + Sync> Remote<T> {
    pub fn value(self) -> Option<T> {
        self.data.get().and_then(Result::ok)
    }

    pub fn problem(self) -> Option<&'static str> {
        self.data.get().and_then(Result::err)
    }

    pub fn reload(self) {
        self.asked.update(|n| *n += 1);
    }

    /// Shows the skeleton, the problem or the data.
    pub fn show<V: IntoView + 'static>(self, view: impl Fn(T) -> V + Send + 'static) -> impl IntoView {
        move || {
            match self.data.get() {
            None => view! { <div class="rows"><div class="row" aria-label="Cargando"><div class="waiting"></div></div></div> }
                .into_any(),
            Some(Err(text)) => view! { <p class="message" role="alert">{text}</p> }.into_any(),
            Some(Ok(data)) => view(data).into_any(),
        }
        }
    }
}

/// Follows a path that can change. While there is no path there is nothing to ask for.
pub fn remote<T>(state: RwSignal<State>, path: impl Fn() -> Option<String> + Send + Sync + 'static) -> Remote<T>
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    let remote = Remote { data: RwSignal::new(None), asked: RwSignal::new(0) };
    let latest = StoredValue::new(0_u32);
    let path = Memo::new(move |_| path());
    Effect::new(move |previous: Option<Option<String>>| {
        remote.asked.track();
        let path = path.get();
        if previous.is_some_and(|previous| previous != path) {
            remote.data.set(None);
        }
        let request = latest.get_value() + 1;
        latest.set_value(request);
        if let Some(path) = path.clone() {
            spawn_local(async move {
                let result = api::get(&path).await;
                // An old answer must not replace a newer one, nor reach a screen already closed.
                if latest.try_get_value() != Some(request) {
                    return;
                }
                match result {
                    Err(failure) if failure.is("unauthenticated") => state.set(State::Out),
                    result => remote.data.set(Some(result.map_err(|failure| failure.text()))),
                }
            });
        }
        path
    });
    remote
}

/// Sends one thing at a time and keeps the problem to show.
#[derive(Clone, Copy)]
pub struct Sending {
    state: RwSignal<State>,
    pub busy: RwSignal<bool>,
    pub message: RwSignal<&'static str>,
}

impl Sending {
    pub fn new(state: RwSignal<State>) -> Self {
        Self { state, busy: RwSignal::new(false), message: RwSignal::new("") }
    }

    pub fn run<T: 'static>(
        self,
        request: impl Future<Output = Result<T, Failure>> + 'static,
        done: impl FnOnce(T) + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set("");
        spawn_local(async move {
            let result = request.await;
            // The form may have been closed while waiting.
            if self.busy.try_set(false).is_some() {
                return;
            }
            match result {
                Ok(value) => done(value),
                Err(failure) if failure.is("unauthenticated") => self.state.set(State::Out),
                Err(failure) => self.message.set(failure.text()),
            }
        });
    }
}

/// A form beside the page. Escape closes it and focus returns to where it was.
#[component]
pub fn Panel(#[prop(into)] title: String, close: Callback<()>, children: Children) -> impl IntoView {
    let dialog = NodeRef::<html::Dialog>::new();
    Effect::new(move |_| {
        if let Some(dialog) = dialog.get() {
            let _ = dialog.show_modal();
        }
    });
    view! {
        <dialog node_ref=dialog class="panel" aria-labelledby="panel-title" on:close=move |_| close.run(())>
            <header>
                <h2 id="panel-title">{title}</h2>
                <button type="button" class="quiet" on:click=move |_| close.run(())>"Cerrar"</button>
            </header>
            {children()}
        </dialog>
    }
}

/// Fields, the problem and the only button.
#[component]
pub fn Form(
    sending: Sending,
    #[prop(into)] action: Signal<String>,
    submit: impl Fn() + 'static,
    children: Children,
) -> impl IntoView {
    view! {
        <form
            class="stack"
            on:submit=move |event: SubmitEvent| {
                event.prevent_default();
                submit();
            }
        >
            {children()}
            <p class="message" role="alert">{sending.message}</p>
            <button class="primary" disabled=sending.busy>{action}</button>
        </form>
    }
}

#[component]
pub fn TextField(
    label: &'static str,
    value: RwSignal<String>,
    #[prop(default = "text")] kind: &'static str,
    #[prop(optional)] complete: &'static str,
    #[prop(optional)] disabled: bool,
) -> impl IntoView {
    let id = format!("field-{}", label.to_lowercase().replace(' ', "-"));
    view! {
        <div class="field">
            <label for=id.clone()>{label}</label>
            <input id=id type=kind autocomplete=complete required disabled=disabled bind:value=value />
        </div>
    }
}

/// The same yes or no control everywhere.
#[component]
pub fn Check(
    #[prop(into)] label: String,
    #[prop(into)] checked: Signal<bool>,
    change: Callback<bool>,
) -> impl IntoView {
    view! {
        <label class="check">
            <input type="checkbox" prop:checked=checked on:change=move |e| change.run(event_target_checked(&e)) />
            <span>{label}</span>
        </label>
    }
}

/// Appears only when there is something to choose.
#[component]
pub fn CenterChoice() -> impl IntoView {
    let work = work();
    move || {
        let centers = work.active_centers();
        (centers.len() > 1).then(|| {
            let current = work.center();
            let options = centers
                .into_iter()
                .map(|c| view! { <option value=c.id.to_string() selected=Some(c.id) == current>{c.name}</option> })
                .collect_view();
            view! {
                <select aria-label="Centro" on:change=move |e| work.chosen.set(event_target_value(&e).parse().ok())>
                    {options}
                </select>
            }
        })
    }
}

/// Lowercase text to search by code or name.
pub fn matches(search: &str, code: &str, name: &str) -> bool {
    let search = search.trim().to_lowercase();
    code.to_lowercase().contains(&search) || name.to_lowercase().contains(&search)
}

/// `1,250`
pub fn number(value: usize) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// `1 punto`, `1,250 puntos`
pub fn count(value: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(value), if value == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_thousands_separators() {
        assert_eq!(
            ["0", "999", "1,250", "1,000,000"],
            [0, 999, 1_250, 1_000_000].map(number).each_ref().map(String::as_str)
        );
        assert_eq!(count(1, "punto", "puntos"), "1 punto");
    }
}

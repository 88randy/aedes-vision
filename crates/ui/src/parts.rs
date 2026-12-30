//! Pieces every screen uses. One component per job.

pub use aedes_domain::text::plain;
use aedes_domain::{
    access::{Center, Me, Role},
    incidents::OpenIncidents,
    region::{Organization, Region},
    results::Reason,
};
use leptos::{
    ev::{Event, SubmitEvent},
    html,
    prelude::*,
    task::spawn_local,
};
use serde::de::DeserializeOwned;
use time::{Date, Duration};
use uuid::Uuid;

use crate::words::{self, t};
use crate::{
    State,
    api::{self, Failure},
    dates,
    feedback::tell,
    region,
};

/// What every screen of an organization shares.
#[derive(Clone, Copy)]
pub struct Work {
    pub state: RwSignal<State>,
    pub role: Role,
    pub centers: Remote<Vec<Center>>,
    /// Of the center on screen. The menu shows how many there are.
    pub problems: Remote<i64>,
    /// How many are open, also in the menu, and who can solve them.
    pub incidents: Remote<OpenIncidents>,
    pub organization: Remote<Organization>,
    chosen: RwSignal<Option<Uuid>>,
}

impl Work {
    pub fn new(state: RwSignal<State>, me: &Me) -> Self {
        let role =
            me.organizations.iter().find(|o| Some(o.id) == me.active_organization).map_or(Role::Field, |o| o.role);
        let centers = remote(state, || Some("/api/centers".to_owned()));
        let chosen = RwSignal::new(None);
        let watched =
            move || center_on_screen(centers, chosen).filter(|_| matches!(role, Role::Supervisor | Role::Admin));
        let problems = remote(state, move || watched().map(|id| format!("/api/problems/count?center_id={id}")));
        let incidents = remote(state, move || watched().map(|id| format!("/api/incidents/open?center_id={id}")));
        let organization = remote(state, || Some("/api/organization".to_owned()));
        Self { state, role, centers, problems, incidents, organization, chosen }
    }

    /// Everything is written with the clock and the map of the center on screen.
    pub fn settle(self) {
        let center = self.center();
        let place = self
            .centers
            .value()
            .into_iter()
            .flatten()
            .find(|c| Some(c.id) == center)
            .map(|c| c.place)
            .unwrap_or_default();
        self.state.with_untracked(|state| {
            if let State::In(me) = state
                && let Some(organization) = me.organizations.iter().find(|o| Some(o.id) == me.active_organization)
            {
                let zone = place.time_zone.as_ref().unwrap_or(&organization.region.time_zone);
                let language = words::chosen().unwrap_or(organization.region.language);
                region::enter(&Region { language, ..organization.region.clone() }, Some(zone), place.home);
            }
        });
    }

    fn choose(self, center: Option<Uuid>) {
        self.chosen.set(center);
        untrack(|| self.settle());
    }

    pub fn is_admin(self) -> bool {
        self.role == Role::Admin
    }

    pub fn active_centers(self) -> Vec<Center> {
        active(self.centers)
    }

    /// The center on screen: the chosen one, or the first.
    pub fn center(self) -> Option<Uuid> {
        center_on_screen(self.centers, self.chosen)
    }
}

fn active(centers: Remote<Vec<Center>>) -> Vec<Center> {
    centers.value().into_iter().flatten().filter(|c| c.is_active).collect()
}

fn center_on_screen(centers: Remote<Vec<Center>>, chosen: RwSignal<Option<Uuid>>) -> Option<Uuid> {
    let (centers, chosen) = (active(centers), chosen.get());
    centers.iter().find(|c| Some(c.id) == chosen).or(centers.first()).map(|c| c.id)
}

pub fn work() -> Work {
    expect_context()
}

/// Data that a screen shows and can ask for again.
pub struct Remote<T: Send + Sync + 'static> {
    data: RwSignal<Option<Result<T, &'static str>>>,
    asked: RwSignal<u32>,
    /// Nobody asked for it, so a failure is not worth losing what is on screen.
    is_quiet: StoredValue<bool>,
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

    /// The data for a form that opens over it. It waits for the first answer and follows no other,
    /// because the form would start again and lose what the person already wrote.
    pub fn for_form(self) -> Option<T> {
        self.data.get_untracked().and_then(Result::ok).or_else(|| self.value())
    }

    /// Whether there is an answer, good or bad.
    pub fn is_known(self) -> bool {
        self.data.with(Option::is_some)
    }

    pub fn problem(self) -> Option<&'static str> {
        self.data.get().and_then(Result::err)
    }

    pub fn reload(self) {
        self.is_quiet.set_value(false);
        self.asked.update(|n| *n += 1);
    }

    /// For a page that looks for news by itself. After a failure it keeps what it had.
    pub fn refresh(self) {
        self.is_quiet.set_value(true);
        self.asked.update(|n| *n += 1);
    }

    /// Shows the skeleton of a list, the problem or the data.
    pub fn show<V: IntoView + 'static>(self, view: impl Fn(T) -> V + Send + 'static) -> impl IntoView {
        self.show_after(Shape::List, view)
    }

    /// The same, for what does not look like a list.
    pub fn show_after<V: IntoView + 'static>(
        self,
        shape: Shape,
        view: impl Fn(T) -> V + Send + 'static,
    ) -> impl IntoView {
        move || match self.data.get() {
            None => view! { <Skeleton shape /> }.into_any(),
            Some(Err(text)) => view! { <p class="message" role="alert">{text}</p> }.into_any(),
            Some(Ok(data)) => view(data).into_any(),
        }
    }
}

/// What a page looks like while its data arrives, so nothing jumps after.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    List,
    Table,
    /// Numbers above and a table below.
    Figures,
    /// Numbers beside a map.
    Board,
    /// A block of text.
    Text,
}

/// The only one. It waits a moment before it appears, because most data is faster than that.
#[component]
pub fn Skeleton(shape: Shape) -> impl IntoView {
    let lines = |n: usize| (0..n).map(|_| view! { <i></i> }).collect_view();
    let rows = |n: usize| {
        let row = |_| view! { <div class="row"><span class="two">{lines(2)}</span>{lines(1)}</div> };
        view! { <div class="rows">{(0..n).map(row).collect_view()}</div> }
    };
    let table = |n: usize| {
        let row = |_| view! { <div class="line">{lines(4)}</div> };
        view! { <div class="table-box">{(0..n).map(row).collect_view()}</div> }
    };
    let tiles = || {
        let tile = |_| view! { <div class="figure">{lines(3)}</div> };
        view! { <div class="figures">{(0..4).map(tile).collect_view()}</div> }
    };
    let inside = match shape {
        Shape::List => rows(5).into_any(),
        Shape::Table => table(7).into_any(),
        Shape::Figures => view! { {tiles()} {table(6)} }.into_any(),
        Shape::Board => view! { <div class="board">{tiles()} <div class="block"></div></div> }.into_any(),
        Shape::Text => view! { <div class="card">{lines(5)}</div> }.into_any(),
    };
    view! { <div class="skeleton" role="status" aria-label=t!("Cargando")>{inside}</div> }
}

/// Follows a path that can change. While there is no path there is nothing to ask for.
pub fn remote<T>(state: RwSignal<State>, path: impl Fn() -> Option<String> + Send + Sync + 'static) -> Remote<T>
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    let remote = Remote { data: RwSignal::new(None), asked: RwSignal::new(0), is_quiet: StoredValue::new(false) };
    let latest = StoredValue::new(0_u32);
    let path = Memo::new(move |_| path());
    Effect::new(move |previous: Option<Option<String>>| {
        remote.asked.track();
        let path = path.get();
        if previous.is_some_and(|previous| previous != path) {
            remote.data.set(None);
            remote.is_quiet.set_value(false);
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
                    Err(_)
                        if remote.is_quiet.get_value() && remote.data.with_untracked(|d| matches!(d, Some(Ok(_)))) => {}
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

/// A dialog over the page. It closes before it is taken away, which is what returns the focus to where it was.
#[derive(Clone, Copy)]
pub struct Modal {
    pub node: NodeRef<html::Dialog>,
    close: Callback<()>,
    /// Something is being saved, and its answer would be lost.
    waits: RwSignal<bool>,
}

impl Modal {
    pub fn new(close: Callback<()>) -> Self {
        let node = NodeRef::<html::Dialog>::new();
        Effect::new(move |_| {
            let Some(dialog) = node.get() else { return };
            let _ = dialog.show_modal();
            let dialog = StoredValue::new_local(dialog);
            on_cleanup(move || dialog.with_value(|dialog| dialog.close()));
        });
        let modal = Self { node, close, waits: RwSignal::new(false) };
        provide_context(modal);
        modal
    }

    /// Keeps it open while this is being sent.
    pub fn wait_for(self, busy: RwSignal<bool>) {
        Effect::new(move |_| self.waits.set(busy.get()));
    }

    pub fn dismiss(self) {
        if let Some(dialog) = self.node.get_untracked().filter(|_| !self.waits.get_untracked()) {
            dialog.close();
        }
    }

    pub fn cancelled(self, event: &Event) {
        if self.waits.get_untracked() {
            event.prevent_default();
        }
    }

    /// The browser tells it later, when the dialog may already be gone and another one in its place.
    pub fn closed(self, event: &Event) {
        if event_target::<web_sys::Node>(event).is_connected() {
            self.close.run(());
        }
    }
}

pub const MAP: &str = "M9 4 3 6v14l6-2 6 2 6-2V4l-6 2-6-2ZM9 4v14M15 6v14";

/// A form beside the page. Escape closes it and focus returns to where it was.
#[component]
pub fn Panel(#[prop(into)] title: String, close: Callback<()>, children: Children) -> impl IntoView {
    let modal = Modal::new(close);
    view! {
        <dialog
            node_ref=modal.node
            class="panel"
            aria-labelledby="panel-title"
            on:cancel=move |e| modal.cancelled(&e)
            on:close=move |e| modal.closed(&e)
        >
            <header>
                <h2 id="panel-title">{title}</h2>
                <button type="button" class="quiet" disabled=modal.waits on:click=move |_| modal.dismiss()>{t!("Cerrar")}</button>
            </header>
            {children()}
        </dialog>
    }
}

/// A short question in the middle of the screen. Escape closes it.
#[component]
pub fn Ask(#[prop(into)] title: String, close: Callback<()>, children: Children) -> impl IntoView {
    let modal = Modal::new(close);
    view! {
        <dialog
            node_ref=modal.node
            class="ask"
            aria-labelledby="ask-title"
            on:cancel=move |e| modal.cancelled(&e)
            on:close=move |e| modal.closed(&e)
        >
            <h2 id="ask-title">{title}</h2>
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
    if let Some(modal) = use_context::<Modal>() {
        modal.wait_for(sending.busy);
    }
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

/// Nothing is deleted. What stops counting keeps the reason.
#[component]
pub fn WithReason(
    /// Also the text of the button.
    title: &'static str,
    /// What is answered once it is done.
    told: &'static str,
    text: &'static str,
    path: String,
    done: Callback<()>,
    close: Callback<()>,
) -> impl IntoView {
    let sending = Sending::new(work().state);
    let reason = RwSignal::new(String::new());
    let submit = move || {
        let (path, body) = (path.clone(), Reason { reason: reason.get_untracked() });
        sending.run(async move { api::post::<()>(&path, &body).await }, move |()| {
            done.run(());
            close.run(());
            tell(told);
        });
    };
    view! {
        <Panel title close>
            <Form sending action=title submit>
                <p>{text}</p>
                <TextField label=t!("Motivo") value=reason />
            </Form>
        </Panel>
    }
}

#[component]
pub fn TextField(
    label: &'static str,
    value: RwSignal<String>,
    #[prop(default = "text")] kind: &'static str,
    #[prop(optional)] complete: &'static str,
    #[prop(optional)] disabled: bool,
    #[prop(optional)] optional: bool,
    /// The smallest part of a number that can be written.
    #[prop(default = "1")]
    step: &'static str,
) -> impl IntoView {
    let id = format!("field-{}", label.to_lowercase().replace(' ', "-"));
    // While `5.` is written it is not a number, and a field of numbers would take the point away.
    let has_decimals = step.starts_with("0.");
    let (kind, keys) = if has_decimals { ("text", Some("decimal")) } else { (kind, None) };
    view! {
        <div class="field">
            <label for=id.clone()>{label}</label>
            <input
                id=id
                type=kind
                inputmode=keys
                autocomplete=complete
                required=!optional
                disabled=disabled
                step=step
                bind:value=value
            />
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

/// The days of a week, from the first one of the organization. Sunday is 0.
#[component]
pub fn DaysChoice(days: RwSignal<Vec<i16>>) -> impl IntoView {
    fn names() -> [&'static str; 7] {
        [t!("dom"), t!("lun"), t!("mar"), t!("mié"), t!("jue"), t!("vie"), t!("sáb")]
    }
    let first = region::week_start().number();
    let days = (0..7)
        .map(|n| (first + n) % 7)
        .map(|day| {
            let toggle = move |_| {
                days.update(|days| {
                    let before = days.len();
                    days.retain(|d| *d != day);
                    if days.len() == before {
                        days.push(day);
                    }
                });
            };
            view! {
                <button
                    type="button"
                    class="chip"
                    aria-pressed=move || days.with(|days| days.contains(&day)).to_string()
                    on:click=toggle
                >
                    {names()[usize::from(day.unsigned_abs())]}
                </button>
            }
        })
        .collect_view();
    view! { <span class="chips">{days}</span> }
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
                <select aria-label=t!("Centro") on:change=move |e| work.choose(event_target_value(&e).parse().ok())>
                    {options}
                </select>
            }
        })
    }
}

#[component]
pub fn WeekChoice(start: RwSignal<Date>) -> impl IntoView {
    let shift = move |days| start.update(|date| *date += Duration::days(days));
    let labels = (t!("Semana anterior"), t!("Semana siguiente"));
    view! {
        <Stepper
            labels
            text=Signal::derive(move || dates::week(start.get()))
            step=move |is_next| shift(if is_next { 7 } else { -7 })
        />
    }
}

/// The one before, the current one, and the one after.
#[component]
pub fn Stepper(
    labels: (&'static str, &'static str),
    text: Signal<String>,
    /// Whether it goes to the next one.
    step: impl Fn(bool) + Copy + 'static,
) -> impl IntoView {
    view! {
        <div class="week">
            <button class="quiet" aria-label=labels.0 on:click=move |_| step(false)>
                <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m15 5-7 7 7 7"></path></svg>
            </button>
            <span aria-live="polite">{text}</span>
            <button class="quiet" aria-label=labels.1 on:click=move |_| step(true)>
                <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 5 7 7-7 7"></path></svg>
            </button>
        </div>
    }
}

/// To search by code or name.
pub fn matches(search: &str, code: &str, name: &str) -> bool {
    let search = plain(search);
    plain(code).contains(&search) || plain(name).contains(&search)
}

/// Drawn on a grid of 24, like every icon of the application.
#[component]
pub fn Icon(path: &'static str) -> impl IntoView {
    view! { <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d=path></path></svg> }
}

/// Two letters stand for the person where there is no room for the name.
pub fn initials(name: &str) -> String {
    name.split_whitespace().take(2).filter_map(|word| word.chars().next()).flat_map(char::to_uppercase).collect()
}

/// A list that is still empty: what goes there, and the way to begin.
#[component]
pub fn Nothing(
    #[prop(into)] text: String,
    #[prop(default = "M4 13h4l2 3h4l2-3h4M4 13l3-8h10l3 8v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-5Z")] icon: &'static str,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    view! { <div class="nothing"><Icon path=icon /><p>{text}</p>{children.map(|children| children())}</div> }
}

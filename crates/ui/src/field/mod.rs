//! The phone of the field staff: today's points, one visit at a time.

mod bridge;
mod fuel;
mod help;
mod home;
mod messages;
mod pieces;
mod release;
mod report;
mod sign;
mod update;
mod visit;

use std::time::Duration;

use aedes_domain::{
    field::{FieldLot, Location},
    messages::FieldMessage,
    phone::{Phone, ReleaseStop, Stop, Today},
    region::Region,
    signatures::FieldPaper,
};
use leptos::{ev, prelude::*, task::spawn_local};
use serde_json::json;

use crate::words::{self, t};
use crate::{dates, feedback::quiet, measures::count, parts::Icon, region};
use bridge::{call, explain};
use fuel::Refuel;
use help::Help;
use home::Home;
use messages::Messages;
use pieces::{CODE, RECENT_MS};
use release::Release;
use report::Report;
use sign::Sign;
use visit::Visit;

#[derive(Clone, PartialEq)]
enum Screen {
    Home,
    Visit(Stop),
    /// With the lots of that moment, so a change while filling it in moves nothing.
    Release(ReleaseStop, Vec<FieldLot>),
    Report,
    Fuel,
    Messages,
    Help,
    Sign(FieldPaper),
    EndWorkday,
}

/// Only what the screen shows, so news about other things never disturb a visit being filled in.
#[derive(Clone, PartialEq)]
enum View {
    Loading,
    Connect(u32),
    Empty,
    Outdated,
    Home(Box<Today>),
    Visit { stop: Stop, working: bool },
    Release { stop: ReleaseStop, lots: Vec<FieldLot>, working: bool },
    Report,
    Fuel,
    Messages(Vec<FieldMessage>),
    Help,
    Sign(FieldPaper),
    EndWorkday { left: usize },
}

/// What every screen of the phone shares.
#[derive(Clone, Copy)]
struct Shared {
    phone: RwSignal<Option<Phone>>,
    screen: RwSignal<Screen>,
    problem: RwSignal<&'static str>,
    busy: RwSignal<bool>,
    on_map: RwSignal<bool>,
    /// The next version travels, and the work goes on.
    downloading: RwSignal<bool>,
    /// Where the person is and when it was known, to put the closest point first.
    here: RwSignal<Option<(Location, f64)>>,
}

fn shared() -> Shared {
    expect_context()
}

impl Shared {
    async fn reload(self) {
        match call("phone", &json!({ "today": dates::today() })).await {
            Ok(phone) => {
                // The person is where the points are, so the clock of the phone is the right one. So is its language.
                if let Phone::Ready(today) = &phone {
                    let language = words::device().unwrap_or(today.region.language);
                    region::enter(&Region { language, ..today.region.clone() }, None, None);
                }
                self.phone.set(Some(phone));
            }
            Err(code) => self.problem.set(explain(&code)),
        }
    }

    /// Runs one action at a time and shows its result.
    fn run(self, action: impl Future<Output = Result<(), String>> + 'static) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.problem.set("");
        quiet();
        spawn_local(async move {
            if let Err(code) = action.await {
                self.problem.set(explain(&code));
            }
            self.reload().await;
            self.busy.set(false);
        });
    }

    /// The back button of the phone returns to the list.
    fn open(self, screen: Screen) {
        self.problem.set("");
        quiet();
        if matches!(self.screen.get_untracked(), Screen::Home) {
            let _ = window().history().map(|h| h.push_state_with_url(&"open".into(), "", None));
        }
        self.screen.set(screen);
        window().scroll_to_with_x_and_y(0.0, 0.0);
    }

    fn back(self) {
        let _ = window().history().map(|h| h.back());
    }

    /// After saving, unless the person already left with the back button of the phone.
    /// The list is ready before it is seen, because a touch while it changes would be lost.
    async fn finish(self) {
        self.reload().await;
        if !matches!(self.screen.get_untracked(), Screen::Home) {
            self.back();
        }
    }

    /// Asks for the position again only when the last one is old.
    fn look_around(self) {
        let now = js_sys::Date::now();
        if self.here.get_untracked().is_none_or(|(_, at)| now - at > RECENT_MS) {
            spawn_local(async move {
                if let Some(found) = bridge::locate().await {
                    self.here.set(Some((found, js_sys::Date::now())));
                }
            });
        }
    }

    /// Apart from `run`, because it takes minutes and nobody has to wait for it.
    fn download_app(self) {
        if self.downloading.get_untracked() {
            return;
        }
        self.downloading.set(true);
        self.problem.set("");
        spawn_local(async move {
            if let Err(code) = call::<()>("download_app", &json!(null)).await {
                self.problem.set(explain(&code));
            }
            self.reload().await;
            self.downloading.set(false);
        });
    }

    fn start_workday(self) {
        self.run(async { call("start_workday", &json!({ "today": dates::today() })).await });
    }
}

#[component]
pub fn Field() -> impl IntoView {
    let shared = Shared {
        phone: RwSignal::new(None),
        screen: RwSignal::new(Screen::Home),
        problem: RwSignal::new(""),
        busy: RwSignal::new(false),
        on_map: RwSignal::new(false),
        downloading: RwSignal::new(false),
        here: RwSignal::new(None),
    };
    provide_context(shared);
    let returned = window_event_listener(ev::popstate, move |_| {
        shared.problem.set("");
        shared.screen.set(Screen::Home);
        // What comes next is at the top.
        window().scroll_to_with_x_and_y(0.0, 0.0);
    });
    let _ = window().history().map(|h| h.set_scroll_restoration(web_sys::ScrollRestoration::Manual));
    on_cleanup(move || returned.remove());
    let refresh = move || {
        if !document().hidden() && !shared.busy.get_untracked() {
            spawn_local(shared.reload());
        }
    };
    refresh();
    // Records are sent on their own, so the counters change without touching anything.
    let _ = set_interval_with_handle(refresh, Duration::from_secs(3));

    let shown = Memo::new(move |_| match (shared.phone.get(), shared.screen.get()) {
        (None, _) => View::Loading,
        (Some(Phone::Disconnected { waiting }), _) => View::Connect(waiting),
        (Some(Phone::Empty), _) => View::Empty,
        (Some(Phone::Outdated), _) => View::Outdated,
        (Some(Phone::Ready(today)), Screen::Home) => View::Home(today),
        (Some(Phone::Ready(today)), Screen::Visit(stop)) => {
            View::Visit { stop, working: today.workday_started_at.is_some() }
        }
        (Some(Phone::Ready(today)), Screen::Release(stop, lots)) => {
            View::Release { stop, lots, working: today.workday_started_at.is_some() }
        }
        (Some(Phone::Ready(_)), Screen::Report) => View::Report,
        (Some(Phone::Ready(_)), Screen::Fuel) => View::Fuel,
        (Some(Phone::Ready(today)), Screen::Messages) => View::Messages(today.messages),
        (Some(Phone::Ready(_)), Screen::Help) => View::Help,
        (Some(Phone::Ready(_)), Screen::Sign(paper)) => View::Sign(paper),
        (Some(Phone::Ready(today)), Screen::EndWorkday) => View::EndWorkday {
            left: today.stops.iter().filter(|s| s.done.is_none()).count()
                + today.releases.iter().filter(|s| s.done.is_none()).count(),
        },
    });
    move || {
        match shown.get() {
        View::Loading => view! { <main class="phone"><Problem /></main> }.into_any(),
        View::Connect(waiting) => view! { <Connect waiting /> }.into_any(),
        View::Empty => view! {
            <main class="phone">
                <h1>{t!("Descargando tus visitas")}</h1>
                <p>{t!("Necesita internet solo esta vez.")}</p>
            </main>
        }
        .into_any(),
        View::Outdated => view! {
            <main class="phone">
                <h1>{t!("Esta app es muy antigua")}</h1>
                <p>{t!("No entiende tu plan. Pide a quien administra tu organización que instale la versión nueva.")}</p>
            </main>
        }
        .into_any(),
        View::Home(today) => view! { <Home today=*today /> }.into_any(),
        View::Visit { stop, working } => view! { <Visit stop working /> }.into_any(),
        View::Release { stop, lots, working } => view! { <Release stop lots working /> }.into_any(),
        View::Report => view! { <Report /> }.into_any(),
        View::Fuel => view! { <Refuel /> }.into_any(),
        View::Messages(messages) => view! { <Messages messages /> }.into_any(),
        View::Help => view! { <Help /> }.into_any(),
        View::Sign(paper) => view! { <Sign paper /> }.into_any(),
        View::EndWorkday { left } => view! { <EndWorkday left /> }.into_any(),
    }
    }
}

#[component]
fn Problem() -> impl IntoView {
    view! { <p class="problem" role="alert">{shared().problem}</p> }
}

#[component]
fn Connect(waiting: u32) -> impl IntoView {
    let shared = shared();
    let scan = move |_| {
        shared.run(async {
            match bridge::scan().await? {
                Some(text) => call("connect", &text).await,
                None => Ok(()),
            }
        });
    };
    let kept = (waiting > 0).then(|| {
        let records = count(waiting as usize, t!("registro sin enviar"), t!("registros sin enviar"));
        view! { <p>{t!("Hay {records}. Se envían cuando la misma persona conecta este teléfono.")}</p> }
    });
    view! {
        <main class="phone welcome">
            <span class="emblem" aria-hidden="true"><Icon path=CODE /></span>
            <h1>{t!("Conecta este teléfono")}</h1>
            <p>{t!("Pide un código a quien administra tu organización y escanéalo.")}</p>
            {kept}
            <footer>
                <Problem />
                <button class="primary" disabled=shared.busy on:click=scan>{t!("Escanear código")}</button>
            </footer>
        </main>
    }
}

#[component]
fn EndWorkday(left: usize) -> impl IntoView {
    let shared = shared();
    let end = move |_| {
        shared.run(async move {
            call::<()>("end_workday", &()).await?;
            shared.finish().await;
            Ok(())
        });
    };
    view! {
        <main class="phone">
            <h1>{t!("¿Terminar la jornada?")}</h1>
            <p class="soft">{if left == 0 { t!("Visitaste todos tus puntos.").to_owned() } else { t!("Te faltan {}.", count(left, t!("punto"), t!("puntos"))) }}</p>
            <footer>
                <Problem />
                <button class="primary" disabled=shared.busy on:click=end>{t!("Terminar jornada")}</button>
                <button class="quiet" on:click=move |_| shared.back()>{t!("Seguir trabajando")}</button>
            </footer>
        </main>
    }
}

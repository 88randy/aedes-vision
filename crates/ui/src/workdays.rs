//! Where each person went on a day.

use aedes_domain::results::{WorkdayRoute, WorkdaySummary};
use leptos::prelude::*;
use uuid::Uuid;

use crate::{
    dates,
    map::{Mark, PointMap},
    parts::{CenterChoice, Remote, count, remote, work},
};

#[component]
pub fn Workdays() -> impl IntoView {
    let work = work();
    let on = RwSignal::new(dates::today().to_string());
    let open = RwSignal::new(None::<Uuid>);
    let days: Remote<Vec<WorkdaySummary>> = remote(work.state, move || {
        let on = dates::parse(&on.get())?;
        work.center().map(|id| format!("/api/workdays?center_id={id}&on={on}"))
    });
    Effect::new(move |_| {
        on.track();
        work.center();
        open.set(None);
    });
    view! {
        <header class="title">
            <h1>"Recorridos"</h1>
            <div class="actions">
                <CenterChoice />
                <input type="date" aria-label="Día" max=dates::today().to_string() bind:value=on />
            </div>
        </header>
        {move || open.get().map(|id| view! { <Route id /> })}
        {days
            .show(move |days| {
                if days.is_empty() {
                    return view! { <p>"Nadie inició jornada este día."</p> }.into_any();
                }
                let rows = days.into_iter().map(|day| view! { <Row day open /> }).collect_view();
                view! { <ul class="rows">{rows}</ul> }.into_any()
            })}
    }
}

#[component]
fn Row(day: WorkdaySummary, open: RwSignal<Option<Uuid>>) -> impl IntoView {
    let id = day.id;
    let start = dates::hour(day.started_at);
    let when = match day.ended_at {
        Some(end) => format!("{start} a {}", dates::hour(end)),
        None if day.is_open => format!("Desde las {start}"),
        None => format!("Desde las {start}, sin terminar"),
    };
    view! {
        <li>
            <button class="row" aria-pressed=move || (open.get() == Some(id)).to_string() on:click=move |_| open.set(Some(id))>
                <span class="two"><span>{day.person_name}</span><span class="soft">{when}</span></span>
                <span class="end">
                    {day.is_open.then(|| view! { <span class="now">"Trabajando"</span> })}
                    <span>{count(day.visits as usize, "visita", "visitas")}</span>
                </span>
            </button>
        </li>
    }
}

#[component]
fn Route(id: Uuid) -> impl IntoView {
    let route: Remote<WorkdayRoute> = remote(work().state, move || Some(format!("/api/workdays/{id}")));
    route.show(|route| {
        let marks: Vec<Mark> = route
            .stops
            .iter()
            .filter_map(|stop| {
                let (lat, lon) = stop.place?;
                let code = format!("{} {}", dates::hour(stop.at), stop.point_code);
                Some(Mark { id: stop.visit_id.to_string(), code, lat, lon, look: "selected" })
            })
            .collect();
        let note = match (route.is_whole, route.track.is_empty()) {
            (false, _) => "Esta persona también visitó otro centro. Aquí solo ves sus visitas en los tuyos.",
            (true, true) => "Esta jornada no tiene ruta, solo el lugar donde se guardó cada visita.",
            (true, false) => "",
        };
        if marks.is_empty() && route.track.is_empty() {
            return view! { <p>"Esta jornada no tiene ubicaciones."</p> }.into_any();
        }
        view! {
            <PointMap marks=Signal::stored(marks) line=route.track pick=Callback::new(|_| {}) />
            {(!note.is_empty()).then(|| view! { <p class="soft">{note}</p> })}
        }
        .into_any()
    })
}
